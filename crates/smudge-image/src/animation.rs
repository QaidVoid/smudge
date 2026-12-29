use std::cell::RefCell;
#[cfg(feature = "gif")]
use std::num::NonZeroU64;
use std::rc::{Rc, Weak};
use std::time::Duration;

use smudge_core::image::Image;
use smudge_core::reactive::{Owner, prelude::*};
use smudge_core::timer::{self, TimerHandle};
use smudge_core::window;

use crate::decode::{Budgets, Raster, Resolution, buffer};
use crate::{Decoded, ImageError, Source};

const MAX_FRAMES: usize = 16_384;

/// The shortest delay a frame shows for. Shorter delays, including zero,
/// are raised to it.
const MIN_DELAY: Duration = Duration::from_millis(10);

/// Retained snapshots of an animation's composited canvas.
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
        let bytes = (frames.len() + usize::from(still.is_some()))
            .checked_mul(len)
            .ok_or(ImageError::TooLarge)?;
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
        let preference = window::try_reduced_motion();
        let reduced = preference.unwrap_or_else(|| source.owner.with(window::reduced_motion));
        let position = source.position.get();
        let frame = &self.frames[position % self.frames.len()];
        if play
            && preference.is_some()
            && let Some(owner) = Owner::widget_binding()
        {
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

fn frame_limit(len: usize, budgets: Budgets) -> usize {
    (budgets.animation / len).min(MAX_FRAMES)
}

fn animation_target(source: Raster, count: usize, budgets: Budgets) -> Result<Raster, ImageError> {
    if count == 0 {
        return Err(ImageError::Corrupt);
    }
    if count > frame_limit(source.len(), budgets) {
        return Err(ImageError::TooLarge);
    }
    match budgets.resolution {
        Resolution::Full => {
            let bytes = count
                .checked_mul(source.len())
                .ok_or(ImageError::TooLarge)?;
            if bytes > budgets.retained {
                return Err(ImageError::TooLarge);
            }
            Ok(source)
        }
        Resolution::Preview => source.fit(budgets.retained / count),
        Resolution::Step(step) => source.step(step).fit(budgets.retained / count),
    }
}

fn frame_buffer(count: usize) -> Result<Vec<Frame>, ImageError> {
    let mut frames = Vec::new();
    frames
        .try_reserve_exact(count)
        .map_err(|_| ImageError::TooLarge)?;
    Ok(frames)
}

#[cfg(test)]
thread_local! {
    /// How many frame advances this thread has put on an app's timers.
    pub(super) static SCHEDULED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The advances a widget waits for. Cleaning up the widget drops them.
#[derive(Default)]
struct Pending(RefCell<Vec<Rc<Advance>>>);

/// Identifies an app by a value its root owner holds.
#[derive(Clone, Default)]
struct AppId(Rc<()>);

/// The advances apps have scheduled for one source. Each is alive while a
/// widget waits for it.
#[derive(Default)]
pub(super) struct Advances(RefCell<Vec<Weak<Advance>>>);

/// One scheduled step past `position`, shared by the widgets of an app that
/// show the source. Dropping the last reference cancels its timer.
struct Advance {
    app: AppId,
    source: Weak<Source>,
    position: usize,
    timer: RefCell<Option<TimerHandle>>,
}

impl Advance {
    fn new(
        root: &Owner,
        app: AppId,
        source: &Rc<Source>,
        position: usize,
        (next, delay): (usize, Duration),
    ) -> Rc<Self> {
        let advance = Rc::new(Self {
            app,
            source: Rc::downgrade(source),
            position,
            timer: RefCell::new(None),
        });
        let weak = Rc::downgrade(&advance);
        let timer = root.with(|| {
            timer::after_cancellable(delay, move || {
                let Some(advance) = weak.upgrade() else {
                    return;
                };
                advance.timer.take();
                if let Some(source) = advance.source.upgrade()
                    && source.live.strong_count() != 0
                    && source.position.read(|&current| current == position)
                    && !window::reduced_motion()
                {
                    source.position.set(next);
                }
            })
        });
        #[cfg(test)]
        SCHEDULED.with(|count| count.set(count.get() + 1));
        advance.timer.replace(Some(timer));
        advance
    }

    fn is_pending(&self) -> bool {
        self.timer.borrow().is_some()
    }
}

fn schedule(owner: &Owner, source: &Rc<Source>, position: usize, next: Option<(usize, Duration)>) {
    let pending = owner.local_context::<Rc<Pending>>().or_else(|| {
        next?;
        let pending = Rc::new(Pending::default());
        owner.with(|| provide_context(Rc::clone(&pending)));
        Some(pending)
    });
    let Some(pending) = pending else { return };
    let mut waiting = pending.0.borrow_mut();
    waiting.retain(|advance| advance.is_pending() && advance.source.strong_count() != 0);
    if let Some(index) = waiting
        .iter()
        .position(|advance| std::ptr::eq(advance.source.as_ptr(), Rc::as_ptr(source)))
    {
        if next.is_some() && waiting[index].position == position {
            return;
        }
        waiting.swap_remove(index);
    }
    let Some(next) = next else { return };
    let Some(root) = Owner::app_root() else {
        return;
    };
    let app = root.local_context::<AppId>().unwrap_or_else(|| {
        let app = AppId::default();
        root.with(|| provide_context(app.clone()));
        app
    });
    let mut advances = source.advances.0.borrow_mut();
    advances.retain(|advance| advance.upgrade().is_some_and(|live| live.is_pending()));
    let shared = advances
        .iter()
        .filter_map(Weak::upgrade)
        .find(|advance| advance.position == position && Rc::ptr_eq(&advance.app.0, &app.0));
    waiting.push(shared.unwrap_or_else(|| {
        let advance = Advance::new(&root, app, source, position, next);
        advances.push(Rc::downgrade(&advance));
        advance
    }));
}

/// Counts GIF descriptors without decoding pixels, then composites and retains snapshots.
#[cfg(feature = "gif")]
pub(super) fn decode_gif(bytes: &[u8], budgets: Budgets) -> Result<Decoded, ImageError> {
    use gif::{ColorOutput, DecodeOptions, DisposalMethod, MemoryLimit, Repeat};
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::RGBA);
    options.check_frame_consistency(true);
    options.set_memory_limit(MemoryLimit::Bytes(
        NonZeroU64::new(budgets.full as u64).ok_or(ImageError::TooLarge)?,
    ));
    let mut metadata_options = options.clone();
    metadata_options.skip_frame_decoding(true);
    let mut metadata = metadata_options.read_info(bytes).map_err(gif_error)?;
    let (width, height) = (u32::from(metadata.width()), u32::from(metadata.height()));
    let source = Raster::new(width, height)?;
    let len = source.full(budgets)?;
    let max = frame_limit(len, budgets);
    let mut count = 0;
    while metadata.next_frame_info().map_err(gif_error)?.is_some() {
        if count >= max {
            return Err(ImageError::TooLarge);
        }
        count += 1;
    }
    drop(metadata);
    let target = animation_target(source, count, budgets)?;

    let mut decoder = options.read_info(bytes).map_err(gif_error)?;
    let mut frames = frame_buffer(count)?;
    let mut canvas = buffer(len)?;
    let mut patch = Vec::new();
    let mut saved = Vec::new();
    let canvas_row = width as usize * 4;
    for _ in 0..count {
        let frame = decoder
            .next_frame_info()
            .map_err(gif_error)?
            .ok_or(ImageError::Corrupt)?;
        let (w, h, left, top) = (
            u32::from(frame.width),
            u32::from(frame.height),
            u32::from(frame.left),
            u32::from(frame.top),
        );
        let size = Raster::new(w, h)?.len();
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
        let row_len = w as usize * 4;
        let start = top as usize * canvas_row + left as usize * 4;
        let rows = || {
            (0..h as usize).map(|row| start + row * canvas_row..start + row * canvas_row + row_len)
        };
        if disposal == DisposalMethod::Previous {
            saved.clear();
            saved
                .try_reserve_exact(size)
                .map_err(|_| ImageError::TooLarge)?;
            for range in rows() {
                saved.extend_from_slice(&canvas[range]);
            }
        }
        for (range, samples) in rows().zip(patch.chunks_exact(row_len)) {
            for (dest, pixel) in canvas[range]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(samples.as_chunks::<4>().0)
            {
                if pixel[3] != 0 {
                    dest.copy_from_slice(pixel);
                }
            }
        }
        let image = source.straight(target, &canvas)?;
        match disposal {
            DisposalMethod::Background => {
                for range in rows() {
                    canvas[range].fill(0);
                }
            }
            DisposalMethod::Previous => {
                for (range, samples) in rows().zip(saved.chunks_exact(row_len)) {
                    canvas[range].copy_from_slice(samples);
                }
            }
            _ => (),
        }
        frames.push(Frame { image, delay });
    }
    if decoder.next_frame_info().map_err(gif_error)?.is_some() {
        return Err(ImageError::Corrupt);
    }
    let plays = match decoder.repeat() {
        Repeat::Infinite => None,
        Repeat::Finite(repetitions) => Some(u32::from(repetitions) + 1),
    };
    Animation::decoded(frames, None, plays, target.len())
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
pub(super) fn decode_png(bytes: &[u8], budgets: Budgets) -> Result<Decoded, ImageError> {
    use png::{BlendOp, DisposeOp};

    use crate::decode::{png_error, png_frame, png_reader, png_still};

    let mut reader = png_reader(bytes, budgets)?;
    let (width, height) = reader.info().size();
    let Some(control) = reader.info().animation_control().copied() else {
        return png_still(&mut reader, budgets).map(Decoded::from);
    };
    let source = Raster::new(width, height)?;
    let len = source.full(budgets)?;
    let hidden = reader.info().frame_control().is_none();
    let count = control.num_frames as usize;
    if count == 0 {
        return Err(ImageError::Corrupt);
    }
    let held = count
        .checked_add(usize::from(hidden))
        .ok_or(ImageError::TooLarge)?;
    let target = animation_target(source, held, budgets)?;
    let still = if hidden {
        let (w, h, rgba) = png_frame(&mut reader, budgets)?;
        if (w, h) != (width, height) {
            return Err(ImageError::Corrupt);
        }
        Some(source.straight_owned(target, rgba)?)
    } else {
        None
    };
    let canvas_row = width as usize * 4;
    let mut canvas = buffer(len)?;
    let mut saved = Vec::new();
    let mut frames = frame_buffer(count)?;
    for _ in 0..count {
        let (w, h, patch) = png_frame(&mut reader, budgets)?;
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
        let image = source.straight(target, &canvas)?;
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
        frames.push(Frame {
            image,
            delay: apng_delay(control.delay_num, control.delay_den),
        });
    }
    reader.finish().map_err(png_error)?;
    let plays = (control.num_plays != 0).then_some(control.num_plays);
    Animation::decoded(frames, still, plays, target.len())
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
    source: Raster,
    budgets: Budgets,
) -> Result<Decoded, ImageError> {
    use image_webp::LoopCount;

    use crate::decode::{expand, webp_error};

    let len = source.full(budgets)?;
    let count = decoder.num_frames() as usize;
    let target = animation_target(source, count, budgets)?;
    let channels = if decoder.has_alpha() { 4 } else { 3 };
    let size = decoder
        .output_buffer_size()
        .filter(|&size| size == len / 4 * channels)
        .ok_or(ImageError::Corrupt)?;
    let mut frames = frame_buffer(count)?;
    for _ in 0..count {
        let mut samples = buffer(size)?;
        let millis = decoder.read_frame(&mut samples).map_err(webp_error)?;
        frames.push(Frame {
            image: source.straight_owned(target, expand(samples, channels, len)?)?,
            delay: Duration::from_millis(u64::from(millis)).max(MIN_DELAY),
        });
    }
    let plays = match decoder.loop_count() {
        LoopCount::Forever => None,
        LoopCount::Times(times) => Some(u32::from(times.get())),
    };
    Animation::decoded(frames, None, plays, target.len())
}
