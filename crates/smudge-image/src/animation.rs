use std::cell::RefCell;
#[cfg(feature = "gif")]
use std::num::NonZeroU64;
use std::rc::{Rc, Weak};
use std::time::Duration;

use smudge_core::image::Image;
use smudge_core::reactive::{Owner, prelude::*};
use smudge_core::timer::{self, TimerHandle};
use smudge_core::window;

use crate::decode::{MAX_RGBA_BYTES, buffer, image, rgba_len};
use crate::{Decoded, ImageError, Source};

const MAX_FRAMES: usize = 16_384;

/// The shortest delay a frame shows for. Shorter delays, including zero,
/// are raised to it.
const MIN_DELAY: Duration = Duration::from_millis(10);

/// Composited full frames of an animation, decoded from any animated format.
pub(super) struct Animation {
    frames: Vec<Frame>,
    /// The image shown under reduced motion. It is the first frame unless the
    /// file has a still image that is not part of the animation.
    still: Image,
    /// How many times the frames play in total, or `None` to play forever.
    plays: Option<u32>,
    bytes: usize,
}

/// One composited frame and how long it shows.
struct Frame {
    image: Image,
    delay: Duration,
}

impl Animation {
    /// Wraps decoded frames, or returns the still image alone when there is
    /// nothing to play.
    fn decoded(
        frames: Vec<Frame>,
        still: Option<Image>,
        plays: Option<u32>,
        len: usize,
    ) -> Result<Decoded, ImageError> {
        let first = frames.first().ok_or(ImageError::Corrupt)?.image.clone();
        if frames.len() == 1 && still.is_none() {
            return Ok(Decoded::from(first));
        }
        let bytes = (frames.len() + usize::from(still.is_some())) * len;
        let still = still.unwrap_or(first);
        Ok(Decoded {
            first: still.clone(),
            animation: Some(Animation {
                frames,
                still,
                plays,
                bytes,
            }),
        })
    }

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
            self.still.clone()
        } else {
            frame.image.clone()
        }
    }

    fn next(&self, position: usize) -> Option<usize> {
        if self.frames.len() == 1 {
            return None;
        }
        let next = position.checked_add(1)?;
        match self.plays {
            Some(plays) if next / self.frames.len() >= plays as usize => None,
            _ => Some(next),
        }
    }
}

/// The number of full frames of `len` bytes an animation may hold.
fn max_frames(len: usize) -> usize {
    (MAX_RGBA_BYTES / len).min(MAX_FRAMES)
}

/// Appends a frame, failing once the animation holds `max` frames.
fn push(frames: &mut Vec<Frame>, max: usize, frame: Frame) -> Result<(), ImageError> {
    if frames.len() >= max {
        return Err(ImageError::TooLarge);
    }
    frames.try_reserve(1).map_err(|_| ImageError::TooLarge)?;
    frames.push(frame);
    Ok(())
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

#[cfg(feature = "gif")]
pub(super) fn decode_gif(bytes: &[u8]) -> Result<Decoded, ImageError> {
    use gif::{ColorOutput, DecodeOptions, DisposalMethod, MemoryLimit, Repeat};
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::RGBA);
    options.check_frame_consistency(true);
    options.set_memory_limit(MemoryLimit::Bytes(
        NonZeroU64::new(MAX_RGBA_BYTES as u64).ok_or(ImageError::TooLarge)?,
    ));
    let mut decoder = options.read_info(bytes).map_err(gif_error)?;
    let (width, height) = (u32::from(decoder.width()), u32::from(decoder.height()));
    let len = rgba_len(width, height)?;
    let max_frames = max_frames(len);
    let mut frames = Vec::new();
    let mut canvas = buffer(len)?;
    let mut patch = Vec::new();
    while let Some(frame) = decoder.next_frame_info().map_err(gif_error)? {
        if frames.len() >= max_frames {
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
        let delay = Duration::from_millis(u64::from(frame.delay) * 10).max(MIN_DELAY);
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
        push(
            &mut frames,
            max_frames,
            Frame {
                image: image(width, height, pixels)?,
                delay,
            },
        )?;
    }
    let plays = match decoder.repeat() {
        Repeat::Infinite => None,
        Repeat::Finite(repetitions) => Some(u32::from(repetitions) + 1),
    };
    Animation::decoded(frames, None, plays, len)
}

#[cfg(feature = "gif")]
fn gif_error(err: gif::DecodingError) -> ImageError {
    match err {
        gif::DecodingError::MemoryLimit | gif::DecodingError::OutOfMemory => ImageError::TooLarge,
        _ => ImageError::Corrupt,
    }
}

/// Decodes a PNG, playing its frames when it is an animated PNG.
#[cfg(feature = "png")]
pub(super) fn decode_png(bytes: &[u8]) -> Result<Decoded, ImageError> {
    use png::{BlendOp, DisposeOp};

    use crate::decode::{png_error, png_frame, png_reader};

    let mut reader = png_reader(bytes)?;
    let (width, height) = reader.info().size();
    let Some(control) = reader.info().animation_control().copied() else {
        let (_, _, rgba) = png_frame(&mut reader)?;
        reader.finish().map_err(png_error)?;
        return image(width, height, rgba).map(Decoded::from);
    };
    let len = rgba_len(width, height)?;
    let max_frames = max_frames(len);
    let hidden = reader.info().frame_control().is_none();
    let held = (control.num_frames as usize).saturating_add(usize::from(hidden));
    if held > max_frames {
        return Err(ImageError::TooLarge);
    }
    let still = if hidden {
        let (_, _, rgba) = png_frame(&mut reader)?;
        Some(image(width, height, rgba)?)
    } else {
        None
    };
    let canvas_row = width as usize * 4;
    let mut canvas = buffer(len)?;
    let mut saved = Vec::new();
    let mut frames = Vec::new();
    for _ in 0..control.num_frames {
        let (w, h, patch) = png_frame(&mut reader)?;
        let control = reader
            .info()
            .frame_control()
            .copied()
            .ok_or(ImageError::Corrupt)?;
        let (left, top) = (control.x_offset, control.y_offset);
        if (w, h) != (control.width, control.height)
            || left.checked_add(w).is_none_or(|right| right > width)
            || top.checked_add(h).is_none_or(|bottom| bottom > height)
        {
            return Err(ImageError::Corrupt);
        }
        let row_len = w as usize * 4;
        let start = top as usize * canvas_row + left as usize * 4;
        let rows = || {
            (0..h as usize).map(|row| start + row * canvas_row..start + row * canvas_row + row_len)
        };
        let dispose = match control.dispose_op {
            DisposeOp::Previous if frames.is_empty() => DisposeOp::Background,
            dispose => dispose,
        };
        if dispose == DisposeOp::Previous {
            saved.clear();
            saved
                .try_reserve_exact(row_len * h as usize)
                .map_err(|_| ImageError::TooLarge)?;
            for range in rows() {
                saved.extend_from_slice(&canvas[range]);
            }
        }
        for (range, samples) in rows().zip(patch.chunks_exact(row_len)) {
            let dest = &mut canvas[range];
            match control.blend_op {
                BlendOp::Source => dest.copy_from_slice(samples),
                BlendOp::Over => {
                    for (dest, pixel) in dest
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .zip(samples.as_chunks::<4>().0)
                    {
                        *dest = over(*pixel, *dest);
                    }
                }
            }
        }
        let mut pixels = buffer(len)?;
        pixels.copy_from_slice(&canvas);
        match dispose {
            DisposeOp::None => (),
            DisposeOp::Background => {
                for range in rows() {
                    canvas[range].fill(0);
                }
            }
            DisposeOp::Previous => {
                for (range, samples) in rows().zip(saved.chunks_exact(row_len)) {
                    canvas[range].copy_from_slice(samples);
                }
            }
        }
        let delay = apng_delay(control.delay_num, control.delay_den);
        push(
            &mut frames,
            max_frames,
            Frame {
                image: image(width, height, pixels)?,
                delay,
            },
        )?;
    }
    reader.finish().map_err(png_error)?;
    let plays = (control.num_plays != 0).then_some(control.num_plays);
    Animation::decoded(frames, still, plays, len)
}

/// The delay of an animated PNG frame, given as a fraction of a second whose
/// zero denominator means hundredths.
#[cfg(feature = "png")]
fn apng_delay(numerator: u16, denominator: u16) -> Duration {
    let denominator = if denominator == 0 { 100 } else { denominator };
    let nanos = u64::from(numerator) * 1_000_000_000 / u64::from(denominator);
    Duration::from_nanos(nanos).max(MIN_DELAY)
}

/// Composites straight-alpha `source` over straight-alpha `dest`.
#[cfg(feature = "png")]
fn over(source: [u8; 4], dest: [u8; 4]) -> [u8; 4] {
    match source[3] {
        255 => return source,
        0 => return dest,
        _ => (),
    }
    let (sa, da) = (u32::from(source[3]), u32::from(dest[3]));
    let weight = da * (255 - sa);
    let alpha = sa * 255 + weight;
    let channel = |i: usize| {
        let value = u32::from(source[i]) * sa * 255 + u32::from(dest[i]) * weight;
        ((value + alpha / 2) / alpha) as u8
    };
    [
        channel(0),
        channel(1),
        channel(2),
        ((alpha + 127) / 255) as u8,
    ]
}

/// Decodes the frames of an animated WebP. The decoder composites each frame
/// onto its canvas.
#[cfg(feature = "webp")]
pub(super) fn decode_webp(
    mut decoder: image_webp::WebPDecoder<std::io::Cursor<&[u8]>>,
    width: u32,
    height: u32,
) -> Result<Decoded, ImageError> {
    use image_webp::LoopCount;

    use crate::decode::{expand, webp_error};

    let len = rgba_len(width, height)?;
    let max_frames = max_frames(len);
    if decoder.num_frames() as usize > max_frames {
        return Err(ImageError::TooLarge);
    }
    let size = decoder
        .output_buffer_size()
        .filter(|&size| size <= len)
        .ok_or(ImageError::Corrupt)?;
    let channels = if decoder.has_alpha() { 4 } else { 3 };
    let mut frames = Vec::new();
    for _ in 0..decoder.num_frames() {
        let mut samples = buffer(size)?;
        let millis = decoder.read_frame(&mut samples).map_err(webp_error)?;
        push(
            &mut frames,
            max_frames,
            Frame {
                image: image(width, height, expand(samples, channels, len)?)?,
                delay: Duration::from_millis(u64::from(millis)).max(MIN_DELAY),
            },
        )?;
    }
    let plays = match decoder.loop_count() {
        LoopCount::Forever => None,
        LoopCount::Times(times) => Some(u32::from(times.get())),
    };
    Animation::decoded(frames, None, plays, len)
}
