use std::cell::RefCell;
use std::num::NonZeroU64;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gif::{ColorOutput, DecodeOptions, DisposalMethod, MemoryLimit, Repeat};
use smudge_core::image::Image;
use smudge_core::reactive::{Owner, prelude::*};
use smudge_core::timer::{self, TimerHandle};
use smudge_core::window;

use crate::decode::{MAX_RGBA_BYTES, buffer, image, rgba_len};
use crate::{Decoded, ImageError, Source};

const MAX_FRAMES: usize = 16_384;

pub(super) struct Animation {
    frames: Vec<Frame>,
    repeat: Repeat,
    bytes: usize,
}

struct Frame {
    image: Image,
    delay: Duration,
}

impl Animation {
    pub(super) fn bytes(&self) -> usize {
        self.bytes
    }

    pub(super) fn read(&self, source: &Rc<Source>, play: bool) -> Image {
        let reduced = source.owner.with(window::reduced_motion);
        let position = source.position.get();
        let frame = &self.frames[position % self.frames.len()];
        if play && let Some(owner) = Owner::widget_binding() {
            let next = if reduced { None } else { self.next(position) };
            schedule(
                &owner,
                source,
                position,
                next.map(|next| (next, frame.delay)),
            );
        }
        if reduced {
            self.frames[0].image.clone()
        } else {
            frame.image.clone()
        }
    }

    fn next(&self, position: usize) -> Option<usize> {
        let next = position.checked_add(1)?;
        match self.repeat {
            Repeat::Finite(repetitions) if next / self.frames.len() > usize::from(repetitions) => {
                None
            }
            _ => Some(next),
        }
    }
}

#[derive(Default)]
struct Pending(RefCell<Vec<Scheduled>>);

struct Scheduled {
    source: Weak<Source>,
    position: usize,
    _timer: TimerHandle,
}

fn schedule(owner: &Owner, source: &Rc<Source>, position: usize, next: Option<(usize, Duration)>) {
    let pending = owner.local_context::<Rc<Pending>>().or_else(|| {
        next?;
        let pending = Rc::new(Pending::default());
        owner.with(|| provide_context(Rc::clone(&pending)));
        Some(pending)
    });
    let Some(pending) = pending else { return };
    let mut scheduled = pending.0.borrow_mut();
    scheduled.retain(|timer| timer.source.strong_count() != 0);
    let weak = Rc::downgrade(source);
    if let Some(index) = scheduled
        .iter()
        .position(|timer| timer.source.ptr_eq(&weak))
    {
        if next.is_some() && scheduled[index].position == position {
            return;
        }
        scheduled.swap_remove(index);
    }
    let Some((next, delay)) = next else { return };
    let notify = weak.clone();
    let handle = owner.with(|| {
        timer::after_cancellable(delay, move || {
            if let Some(source) = notify.upgrade()
                && source.live.strong_count() != 0
                && source.position.read(|&current| current == position)
                && !window::reduced_motion()
            {
                source.position.set(next);
            }
        })
    });
    scheduled.push(Scheduled {
        source: weak,
        position,
        _timer: handle,
    });
}

pub(super) fn decode(bytes: &[u8]) -> Result<Decoded, ImageError> {
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::RGBA);
    options.check_frame_consistency(true);
    options.set_memory_limit(MemoryLimit::Bytes(
        NonZeroU64::new(MAX_RGBA_BYTES as u64).ok_or(ImageError::TooLarge)?,
    ));
    let mut decoder = options.read_info(bytes).map_err(gif_error)?;
    let (width, height) = (u32::from(decoder.width()), u32::from(decoder.height()));
    let len = rgba_len(width, height)?;
    let max_frames = (MAX_RGBA_BYTES / len).min(MAX_FRAMES);
    let mut frames = Vec::new();
    let mut canvas = buffer(len)?;
    let mut patch = Vec::new();
    while let Some(frame) = decoder.next_frame_info().map_err(gif_error)? {
        if frames.len() == max_frames {
            return Err(ImageError::TooLarge);
        }
        let (w, h, left, top) = (
            u32::from(frame.width),
            u32::from(frame.height),
            u32::from(frame.left),
            u32::from(frame.top),
        );
        let size = rgba_len(w, h)?;
        if left + w > width || top + h > height {
            return Err(ImageError::Corrupt);
        }
        let disposal = frame.dispose;
        let delay = Duration::from_millis(u64::from(frame.delay.max(1)) * 10);
        if patch.len() < size {
            patch
                .try_reserve_exact(size - patch.len())
                .map_err(|_| ImageError::TooLarge)?;
        }
        patch.resize(size, 0);
        decoder.read_into_buffer(&mut patch).map_err(gif_error)?;
        let mut pixels = buffer(len)?;
        pixels.copy_from_slice(&canvas);
        let row_len = w as usize * 4;
        let canvas_row = width as usize * 4;
        let start = top as usize * canvas_row + left as usize * 4;
        for (row, samples) in patch.chunks_exact(row_len).enumerate() {
            let start = start + row * canvas_row;
            for (dest, pixel) in pixels[start..start + row_len]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(samples.as_chunks::<4>().0)
            {
                if pixel[3] != 0 {
                    dest.copy_from_slice(pixel);
                }
            }
            match disposal {
                DisposalMethod::Previous => (),
                DisposalMethod::Background => canvas[start..start + row_len].fill(0),
                _ => {
                    canvas[start..start + row_len].copy_from_slice(&pixels[start..start + row_len])
                }
            }
        }
        frames.try_reserve(1).map_err(|_| ImageError::TooLarge)?;
        frames.push(Frame {
            image: image(width, height, pixels)?,
            delay,
        });
    }
    let first = frames.first().ok_or(ImageError::Corrupt)?.image.clone();
    if frames.len() == 1 {
        return Ok(Decoded::from(first));
    }
    let bytes = frames.len() * len;
    Ok(Decoded {
        first,
        animation: Some(Animation {
            frames,
            repeat: decoder.repeat(),
            bytes,
        }),
    })
}

fn gif_error(err: gif::DecodingError) -> ImageError {
    match err {
        gif::DecodingError::MemoryLimit | gif::DecodingError::OutOfMemory => ImageError::TooLarge,
        _ => ImageError::Corrupt,
    }
}
