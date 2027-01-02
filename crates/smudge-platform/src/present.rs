//! Drawing or copying a frame into the window buffer, and choosing how much
//! of the surface a present has to carry.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::app::FrameOutput;
use smudge_core::geometry::PixelRect;
use smudge_core::paint::{FrameKey, FrameMoves, PixelMove};
use smudge_cpu::{CpuRenderer, XrgbRenderer};
#[cfg(feature = "gpu")]
use smudge_gpu::AdapterSummary;
use web_time::Instant;

#[cfg(all(
    feature = "_window",
    not(any(target_os = "android", target_os = "linux"))
))]
use crate::backend::winit::CpuPresenter;
#[cfg(not(target_arch = "wasm32"))]
use crate::backend::{ExternalPresenter, Outcome};
use crate::cover::Cover;
use crate::error::PlatformError;

/// How many past frames the damage ring keeps.
///
/// Softbuffer reports ages of at most 3 for the double and triple buffered
/// backends this library targets, so a longer ring could never be read.
const HISTORY: usize = 3;

/// How many presents in a row may find a buffer of unknown age before the
/// platform counts as one that never reports buffer ages.
///
/// A surface reports age 0 for each of its buffers after it was created or
/// resized. A triple-buffered one does so for three presents in a row, so
/// only a fourth present in a row at age 0 shows that the ages are unknown.
const UNKNOWN_AGE_PRESENTS: u8 = 4;

/// The bits of a word that hold the colors and not the alpha.
pub(crate) const COLORS: u32 = 0x00ff_ffff;

/// Returns what draws straight into a window buffer that takes the bits of
/// `kept`.
fn direct(kept: u32, width: u32, height: u32) -> CpuTarget {
    CpuTarget::Direct(match kept {
        COLORS => XrgbRenderer::new(width, height),
        _ => XrgbRenderer::with_alpha(width, height),
    })
}

/// Where the CPU renderer draws a frame before the window shows it.
enum CpuTarget {
    /// Straight into the window buffer, which then holds the only copy of
    /// the frame.
    ///
    /// The buffer's age says which frame it holds, and the rectangles that
    /// changed since are drawn again from the current frame. This is the
    /// default wherever the platform reports buffer ages, and it saves the
    /// memory of a second frame.
    Direct(XrgbRenderer),
    /// Into a pixmap that survives between frames, copied into the window
    /// buffer on every present.
    ///
    /// A platform that never reports a buffer's age gives no way to know what
    /// a buffer misses, so every present there carries the whole frame, and
    /// copying it from the pixmap is much cheaper than drawing it again. The
    /// damage overlay uses this target too, so its tint never reaches a
    /// pixel a later frame keeps.
    Pixmap(CpuRenderer),
}

/// The CPU renderer's part of a window's presents: it draws each frame into
/// the window buffer it is handed, from that buffer's age and the damage of
/// the frames presented before.
///
/// It holds no window or surface. The caller acquires a buffer, passes it to
/// [`CpuFrames::draw`] with its age, presents it, and then reports the
/// present with [`CpuFrames::presented`].
pub(crate) struct CpuFrames {
    /// How the frames reach the window buffer.
    target: CpuTarget,
    /// The surface width in physical pixels.
    width: u32,
    /// The surface height in physical pixels.
    height: u32,
    /// Whether every present tints the frame's damage in the window buffer.
    show_damage: bool,
    /// The bits of a word that the window takes: all, or only the colors.
    kept: u32,
    /// The damage the overlay tints, each pixel once.
    cover: Cover,
    /// The damage of the frames the window presented, most recent first.
    history: DamageHistory,
    /// The region the last drawn frame presents with damage.
    region: Vec<PixelRect>,
    /// What a window buffer copies instead of drawing it.
    moves: Moves,
    /// How many presents in a row, since the surface took its size, found a
    /// window buffer of unknown age.
    unknown_ages: u8,
    /// Whether the pixmap holds nothing it can keep, because it was just
    /// created or resized, so the next frame repaints all of it.
    pixmap_stale: bool,
    /// The renderer of a list drawn over every frame, such as the devtools
    /// overlay, while one is shown.
    #[cfg(feature = "_devtools")]
    overlay: Option<Overlay>,
}

/// A list drawn over every frame, rendered into a pixmap of its own and
/// composited over the window buffer, so none of it reaches the frames the
/// renderer keeps.
#[cfg(feature = "_devtools")]
struct Overlay {
    /// The renderer that holds the overlay's pixels.
    renderer: CpuRenderer,
    /// Whether its pixmap holds nothing it can keep, so the next overlay
    /// frame repaints all of it.
    stale: bool,
}

/// Reusable workspace for counting the pixels covered by redraw rectangles.
#[derive(Debug, Default)]
pub struct RasterCoverage(Cover);

impl RasterCoverage {
    /// Returns the number of distinct covered pixels, or `None` if the
    /// rectangles' edges exceed the supported coordinate range.
    pub fn pixels(&mut self, damage: &[PixelRect]) -> Option<u64> {
        raster_area(&mut self.0, damage)
    }
}

fn raster_area(cover: &mut Cover, damage: &[PixelRect]) -> Option<u64> {
    if damage.iter().any(|rect| {
        rect.width != 0
            && rect.height != 0
            && (rect
                .x
                .checked_add(rect.width)
                .is_none_or(|right| right == u32::MAX)
                || rect.y.checked_add(rect.height).is_none())
    }) {
        return None;
    }
    Some(match damage {
        [] => 0,
        [only] => only.area(),
        _ => cover.of(damage).iter().map(|rect| rect.area()).sum(),
    })
}

#[derive(Clone, Copy)]
pub(crate) enum RasterDraw {
    Repairs,
    Damage,
    Full,
}

/// What drawing one frame into a window buffer did.
pub(crate) struct Drawn {
    /// Whether the present carries only [`CpuFrames::region`], rather than
    /// the whole surface.
    pub(crate) with_damage: bool,
    /// How long the renderer took to draw the frame.
    pub(crate) raster: Duration,
    /// How long copying the frame from the pixmap took, zero when it was
    /// drawn straight into the buffer.
    pub(crate) copy: Duration,
    /// How many bytes were copied from the pixmap.
    pub(crate) bytes_copied: u64,
    /// How long drawing the overlay and compositing it took, zero with no
    /// overlay. It is the overlay's own time and none of the frame's.
    pub(crate) overlay: Duration,
    pub(crate) coverage: RasterDraw,
}

impl CpuFrames {
    /// Creates the renderer for a surface of `width` by `height` physical
    /// pixels.
    ///
    /// Frames are drawn straight into the window buffer until
    /// [`UNKNOWN_AGE_PRESENTS`] presents in a row find a buffer of unknown
    /// age, and from then on through a pixmap, as [`CpuTarget`] explains.
    /// With `show_damage`, they always go through the pixmap.
    #[cfg_attr(
        all(target_os = "linux", not(feature = "x11")),
        allow(dead_code, reason = "a window on Wayland shows what is behind it")
    )]
    pub(crate) fn new(width: u32, height: u32, show_damage: bool) -> CpuFrames {
        CpuFrames::keeping(COLORS, width, height, show_damage)
    }

    /// Creates the renderer for a surface that shows what is behind it. Its
    /// words are `0xAARRGGBB` with the colors multiplied by the alpha.
    pub(crate) fn with_alpha(width: u32, height: u32, show_damage: bool) -> CpuFrames {
        CpuFrames::keeping(u32::MAX, width, height, show_damage)
    }

    fn keeping(kept: u32, width: u32, height: u32, show_damage: bool) -> CpuFrames {
        let target = if show_damage {
            CpuTarget::Pixmap(CpuRenderer::new(width, height))
        } else {
            direct(kept, width, height)
        };
        CpuFrames {
            target,
            width,
            height,
            show_damage,
            kept,
            cover: Cover::default(),
            history: DamageHistory::default(),
            region: Vec::new(),
            moves: Moves::default(),
            unknown_ages: 0,
            pixmap_stale: true,
            #[cfg(feature = "_devtools")]
            overlay: None,
        }
    }

    /// Returns whether a list is shown over every frame.
    fn overlay_shown(&self) -> bool {
        #[cfg(feature = "_devtools")]
        return self.overlay.is_some();
        #[cfg(not(feature = "_devtools"))]
        false
    }

    /// Shows a list over every frame from now on, or stops showing it.
    ///
    /// While one is shown, frames go through the pixmap, every present
    /// copies all of it and composites the overlay on top in the window
    /// buffer, so the overlay never reaches a pixel the renderer keeps.
    /// Showing one moves frames that went straight into the window buffer to
    /// a pixmap, which the next frame fills whole. Hiding it moves them back,
    /// unless the buffer ages are unknown or the damage overlay is on, and
    /// forgets the frames presented before, since their buffers hold overlay
    /// pixels, so the next present draws the whole surface.
    #[cfg(feature = "_devtools")]
    pub(crate) fn set_overlay(&mut self, shown: bool) {
        if shown == self.overlay.is_some() {
            return;
        }
        if shown {
            if matches!(self.target, CpuTarget::Direct(_)) {
                self.target = CpuTarget::Pixmap(CpuRenderer::new(self.width, self.height));
                self.pixmap_stale = true;
            }
            self.overlay = Some(Overlay {
                renderer: CpuRenderer::new(self.width, self.height),
                stale: true,
            });
        } else {
            self.overlay = None;
            if !self.show_damage && self.unknown_ages < UNKNOWN_AGE_PRESENTS {
                self.target = direct(self.kept, self.width, self.height);
            }
        }
        self.history.clear();
    }

    /// Takes the surface's new size.
    ///
    /// The frames presented before are forgotten, because a resized surface's
    /// buffers hold none of them, so the next presents draw everything until
    /// new frames are recorded.
    pub(crate) fn resize(&mut self, width: u32, height: u32) {
        match &mut self.target {
            CpuTarget::Direct(renderer) => renderer.resize(width, height),
            CpuTarget::Pixmap(renderer) => renderer.resize(width, height),
        }
        #[cfg(feature = "_devtools")]
        if let Some(overlay) = &mut self.overlay {
            overlay.renderer.resize(width, height);
            overlay.stale = true;
        }
        self.width = width;
        self.height = height;
        self.unknown_ages = 0;
        self.pixmap_stale = true;
        self.history.clear();
    }

    /// Whether `frame`, with `over` drawn over it, must skip its present.
    /// See [`present_skipped`]. A change of the overlay alone presents.
    pub(crate) fn skips(
        &self,
        frame: &FrameOutput<'_>,
        over: Option<&FrameOutput<'_>>,
        driven: bool,
    ) -> bool {
        present_skipped(frame.damage, driven, self.show_damage)
            && over.is_none_or(|over| over.damage.is_empty())
    }

    /// Returns the region the last drawn frame presents when
    /// [`Drawn::with_damage`] is set.
    pub(crate) fn region(&self) -> &[PixelRect] {
        &self.region
    }

    /// Draws `frame` into `buffer`, a window buffer whose contents are the
    /// frame presented `age` presents ago, or unknown at age 0.
    ///
    /// The frame's damage and the recorded damage of the frames the buffer
    /// missed decide what it is missing: when the buffer's age says which
    /// frame it holds and no full repaint happened since, only their union
    /// is drawn into the buffer, or copied from the pixmap, and the present
    /// carries it as damage. Every other case draws or copies the whole
    /// surface and presents all of it. A frame with no damage is the
    /// exception on a buffer of known age: it draws only what the buffer
    /// misses, because the buffer kept its pixels, and presents everything
    /// to restore a window that lost its contents. While the damage overlay
    /// is on, every present copies the whole pixmap and blends the tint over
    /// the frame's damage in the window buffer, so no tint reaches the pixmap
    /// a later frame repaints from. While a list is shown over the frames, as
    /// [`CpuFrames::set_overlay`] describes, `over` is its frame, which is
    /// drawn into its own pixmap and composited over the whole window buffer
    /// the same way.
    ///
    /// # Panics
    ///
    /// Panics when `buffer` does not hold one entry per pixel of the surface,
    /// or when the frame's damage reaches outside it, both of which mean the
    /// frame was produced for a surface of another size.
    pub(crate) fn draw(
        &mut self,
        frame: &FrameOutput<'_>,
        over: Option<&FrameOutput<'_>>,
        age: u8,
        buffer: &mut [u32],
    ) -> Drawn {
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: self.width,
            height: self.height,
        };
        self.unknown_ages = if age == 0 {
            self.unknown_ages.saturating_add(1)
        } else {
            0
        };
        if matches!(self.target, CpuTarget::Direct(_)) && self.unknown_ages >= UNKNOWN_AGE_PRESENTS
        {
            self.target = CpuTarget::Pixmap(CpuRenderer::new(self.width, self.height));
            self.pixmap_stale = true;
        }
        if self.history.held(1, key_of(frame)) == Held::Gap {
            self.pixmap_stale = true;
            self.history.clear();
        }
        let overlay_shown = self.overlay_shown();
        let raster_start = Instant::now();
        match &mut self.target {
            CpuTarget::Direct(renderer) => {
                let with_damage = draw_direct(
                    renderer,
                    frame,
                    age,
                    &self.history,
                    &mut self.moves,
                    &mut self.region,
                    buffer,
                );
                Drawn {
                    with_damage,
                    raster: raster_start.elapsed(),
                    copy: Duration::ZERO,
                    bytes_copied: 0,
                    overlay: Duration::ZERO,
                    coverage: RasterDraw::Repairs,
                }
            }
            CpuTarget::Pixmap(renderer) => {
                let coverage = if self.pixmap_stale {
                    renderer.render(&FrameOutput {
                        damage: &[whole],
                        ..*frame
                    });
                    self.pixmap_stale = false;
                    RasterDraw::Full
                } else {
                    if key_of(frame).is_some() {
                        renderer.render_moved(frame);
                    } else {
                        renderer.render(frame);
                    }
                    RasterDraw::Damage
                };
                let raster = raster_start.elapsed();
                let copy_start = Instant::now();
                debug_assert_eq!(
                    buffer.len(),
                    renderer.pixels().len() / 4,
                    "the window buffer must hold one entry per rendered pixel"
                );
                let with_damage = !self.show_damage
                    && !overlay_shown
                    && damage_region(
                        age,
                        frame.damage,
                        frame.full,
                        &self.history,
                        &mut self.region,
                    );
                if !with_damage {
                    self.region.clear();
                    self.region.push(whole);
                }
                let mut bytes_copied = 0;
                for &rect in &self.region {
                    bytes_copied += u64::from(rect.width) * u64::from(rect.height) * 4;
                    copy_rect(renderer.pixels(), self.width, buffer, rect, self.kept);
                }
                if self.show_damage {
                    tint_rects(buffer, self.width, self.cover.of(frame.damage), self.kept);
                }
                let copy = copy_start.elapsed();
                #[cfg(feature = "_devtools")]
                let overlay = {
                    let overlay_start = Instant::now();
                    if let (Some(overlay), Some(over)) = (&mut self.overlay, over) {
                        if overlay.stale {
                            overlay.renderer.render(&FrameOutput {
                                damage: &[whole],
                                ..*over
                            });
                            overlay.stale = false;
                        } else {
                            overlay.renderer.render(over);
                        }
                        composite_over(overlay.renderer.pixels(), buffer, self.kept);
                    }
                    overlay_start.elapsed()
                };
                #[cfg(not(feature = "_devtools"))]
                let overlay = {
                    let _ = over;
                    Duration::ZERO
                };
                Drawn {
                    with_damage,
                    raster,
                    copy,
                    bytes_copied,
                    overlay,
                    coverage,
                }
            }
        }
    }

    /// Counts the application raster area of the last successful present.
    pub(crate) fn raster_pixels(&mut self, coverage: RasterDraw) -> Option<u64> {
        match coverage {
            RasterDraw::Repairs | RasterDraw::Damage => {
                let drawn = match &self.target {
                    CpuTarget::Direct(renderer) => renderer.drawn(),
                    CpuTarget::Pixmap(renderer) => renderer.drawn(),
                };
                raster_area(&mut self.cover, drawn)
            }
            RasterDraw::Full => Some(u64::from(self.width) * u64::from(self.height)),
        }
    }

    /// Records that the buffer [`CpuFrames::draw`] drew `frame` into was
    /// presented.
    ///
    /// A frame that was drawn but never presented must not be recorded,
    /// because no buffer holds it.
    pub(crate) fn presented(&mut self, frame: &FrameOutput<'_>) {
        let shown = self.history.shown();
        self.history.push(frame.damage, frame.full);
        let entry = &mut self.history.entries[0];
        entry.key = key_of(frame).or(shown.filter(|_| frame.damage.is_empty()));
        if !cfg!(target_arch = "wasm32") {
            entry.moves.set(frame);
        }
    }
}

/// What the last present did.
///
/// The platform records one of these after every frame it presents and, when
/// the window was opened with a [`PresentStatsHandle`], publishes it there for
/// the application to read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PresentStats {
    /// The buffer age the platform reported, in presents.
    ///
    /// An age of 0 means the buffer contents were unknown and the present
    /// copied the whole surface.
    pub buffer_age: u8,
    /// Whether the present carried only the damaged region.
    ///
    /// A present without damage copied and presented the whole surface.
    pub with_damage: bool,
    /// How many surface bytes the present copied from the renderer's pixmap.
    ///
    /// Four bytes per pixel, so a full present of a 100 by 100 surface copies
    /// 40,000 bytes. The CPU path keeps a pixmap only where the platform
    /// reports no buffer ages, and while the damage overlay is on. Everywhere
    /// else it draws straight into the window buffer and, like the GPU path,
    /// reports none.
    pub bytes_copied: u64,
    /// The width of the presented surface in physical pixels.
    pub surface_width: u32,
    /// The height of the presented surface in physical pixels.
    pub surface_height: u32,
    /// How long the renderer took to paint this frame's damage into its
    /// surface.
    ///
    /// When the CPU path draws straight into the window buffer, this covers
    /// everything the buffer was missing, the rectangles an older buffer
    /// missed included, and the conversion to the window's pixel format. On
    /// the GPU path this is the whole draw, whose submission reaches the GPU
    /// asynchronously.
    pub raster: Duration,
    /// How long the platform waited for a free window buffer before the
    /// present could start.
    ///
    /// A compositor that still holds the previous buffers makes this wait,
    /// often for up to one display refresh. It is time spent blocked, not
    /// work.
    pub acquire: Duration,
    /// How long the present took, from holding a free window buffer to handing
    /// it back to the platform: the copy, if any, and the submission, without
    /// the wait that [`PresentStats::acquire`] holds or the drawing that
    /// [`PresentStats::raster`] holds.
    pub present: Duration,
    /// Which renderer presented the frame, as its name: `cpu`, `gpu`, or
    /// `external` for a window that another crate provides.
    ///
    /// Empty until the first present.
    pub renderer: &'static str,
}

/// A shared slot the platform writes the latest [`PresentStats`] into.
///
/// Create one, clone it into the `stats` field of the window options, and keep
/// the original to read the statistics of the most recent present while the
/// window runs. The handle reports zeros until the first present.
///
/// # Examples
///
/// ```
/// use smudge_platform::PresentStatsHandle;
///
/// let handle = PresentStatsHandle::new();
/// let reader = handle.clone();
/// assert_eq!(reader.get().buffer_age, 0);
/// ```
#[derive(Clone, Debug, Default)]
pub struct PresentStatsHandle {
    /// The measurements of the most recent present.
    slot: Rc<RefCell<LastPresent>>,
    /// The GPU adapter the window presents through, reported once when the
    /// GPU path is created.
    #[cfg(feature = "gpu")]
    adapter: Rc<RefCell<Option<crate::AdapterSummary>>>,
}

#[derive(Clone, Copy, Debug, Default)]
struct LastPresent {
    stats: PresentStats,
    raster_pixels: Option<u64>,
}

impl PresentStatsHandle {
    /// Creates a handle that reports zeros until the first present.
    pub fn new() -> PresentStatsHandle {
        PresentStatsHandle::default()
    }

    /// Returns the statistics of the most recent present.
    pub fn get(&self) -> PresentStats {
        self.slot.borrow().stats
    }

    /// Returns the last present's application raster area in physical pixels,
    /// excluding presentation copies and any development overlay. Returns
    /// `None` when the coverage is unknown or nothing has presented yet.
    pub fn raster_pixels(&self) -> Option<u64> {
        self.slot.borrow().raster_pixels
    }

    /// Publishes the measurements of the same successful present together.
    pub(crate) fn store(&self, stats: PresentStats, raster_pixels: Option<u64>) {
        *self.slot.borrow_mut() = LastPresent {
            stats,
            raster_pixels,
        };
    }

    /// Returns the GPU adapter the window presents through, when it knows
    /// one.
    ///
    /// The platform reports the adapter each time it sets a presentation path
    /// up for the window, and only when the window was opened with a
    /// handle in its options. A window on the CPU renderer reports `None`,
    /// which is how a reader tells a GPU window from a CPU one.
    #[cfg(feature = "gpu")]
    pub fn adapter(&self) -> Option<crate::AdapterSummary> {
        self.adapter.borrow().clone()
    }

    /// Reports the adapter of the presentation path in use, or `None` for the
    /// CPU renderer.
    #[cfg(feature = "gpu")]
    pub(crate) fn set_adapter(&self, adapter: Option<crate::AdapterSummary>) {
        *self.adapter.borrow_mut() = adapter;
    }
}

/// Copies one rectangle of the surface into the window buffer.
///
/// `source` is the renderer's pixmap as premultiplied RGBA8, row-major with no
/// padding between rows, `source_width` pixels per row. `destination` is the
/// window buffer, one `u32` per pixel, with the same width as the pixmap. Each
/// destination entry becomes `0xAARRGGBB`, of which the bits of `kept` stay.
/// Pixels outside `rect` are left alone.
///
/// # Panics
///
/// Panics when `rect` reaches outside the surface, which means the frame was
/// produced for a surface of a different size. That is a broken invariant of
/// the caller, not input from outside the library.
pub(crate) fn copy_rect(
    source: &[u8],
    source_width: u32,
    destination: &mut [u32],
    rect: PixelRect,
    kept: u32,
) {
    let stride = source_width as usize;
    let width = rect.width as usize;
    for y in rect.y..rect.y + rect.height {
        let source_row = &source[(y as usize * stride + rect.x as usize) * 4..][..width * 4];
        let destination_row = &mut destination[y as usize * stride + rect.x as usize..][..width];
        for (pixel, [red, green, blue, alpha]) in destination_row
            .iter_mut()
            .zip(source_row.as_chunks::<4>().0)
        {
            *pixel = u32::from_be_bytes([*alpha, *red, *green, *blue]) & kept;
        }
    }
}

/// Blends `source`, premultiplied RGBA pixels, over `destination`, which
/// holds one entry per pixel of the same surface, as [`copy_rect`] writes it.
///
/// A pixel the source leaves transparent keeps the destination's.
#[cfg(feature = "_devtools")]
pub(crate) fn composite_over(source: &[u8], destination: &mut [u32], kept: u32) {
    for (pixel, rgba) in destination.iter_mut().zip(source.as_chunks::<4>().0) {
        if rgba[3] != 0 {
            *pixel = over(*pixel, *rgba) & kept;
        }
    }
}

/// Returns `rgba`, a premultiplied RGBA pixel, blended over `pixel`, a
/// premultiplied `0xAARRGGBB` entry.
fn over(pixel: u32, rgba: [u8; 4]) -> u32 {
    let keep = 255 - u32::from(rgba[3]);
    let blend = |source: u8, shift: u32| {
        let under = (pixel >> shift) & 0xff;
        (u32::from(source) + (under * keep + 127) / 255).min(255)
    };
    let colors = blend(rgba[0], 16) << 16 | blend(rgba[1], 8) << 8 | blend(rgba[2], 0);
    blend(rgba[3], 24) << 24 | colors
}

/// Draws everything a window buffer of `age` is missing for `frame` straight
/// into `buffer`, and returns whether only `region` needs presenting.
///
/// The region is the one [`missing_region`] chooses, and the whole surface
/// when that region is unknown. The buffer then ends up equal to a full
/// repaint of the frame, because a rectangle the buffer missed is drawn
/// again from the frame being presented rather than copied from a kept
/// surface. The result follows [`damage_region`]: a frame with no damage
/// presents the whole buffer to restore a window that lost its contents, but
/// draws only what the buffer misses, because the buffer kept its pixels.
///
/// # Panics
///
/// Panics when `buffer` or the frame's damage does not match the renderer's
/// size. See [`XrgbRenderer::render_into`].
fn draw_direct(
    renderer: &mut XrgbRenderer,
    frame: &FrameOutput<'_>,
    age: u8,
    history: &DamageHistory,
    moves: &mut Moves,
    region: &mut Vec<PixelRect>,
    buffer: &mut [u32],
) -> bool {
    let known = missing_region(age, frame.damage, frame.full, history, region);
    if !known {
        region.push(PixelRect {
            x: 0,
            y: 0,
            width: renderer.width(),
            height: renderer.height(),
        });
    }
    let copied = moves.find(if known { age } else { 0 }, frame, history, region);
    let damage = if copied { &moves.raster } else { region };
    renderer.render_into_copied(&FrameOutput { damage, ..*frame }, buffer, &moves.copies);
    known && !frame.damage.is_empty()
}

/// Blends the damage overlay's tint over the frame's damage rectangles.
///
/// `buffer` holds one entry per pixel with `surface_width` entries per row, as
/// [`copy_rect`] writes it with the same `kept`. Only the pixels inside `rects` change.
/// The tint lives in the window buffer alone: the next present copies the whole
/// pixmap again, so no tint reaches the renderer's pixmap and none survives in
/// a reused window buffer.
///
/// # Panics
///
/// Panics when a rect reaches outside the surface, which means the frame was
/// produced for a surface of a different size. That is a broken invariant of
/// the caller, not input from outside the library.
pub(crate) fn tint_rects(buffer: &mut [u32], surface_width: u32, rects: &[PixelRect], kept: u32) {
    for rect in rects {
        let row_width = rect.width as usize;
        for y in rect.y..rect.y + rect.height {
            let row =
                &mut buffer[y as usize * surface_width as usize + rect.x as usize..][..row_width];
            for pixel in row {
                *pixel = over(*pixel, TINT) & kept;
            }
        }
    }
}

/// The tint of the damage overlay, the color `[255, 64, 64]` at an opacity
/// of 96 out of 255, as the premultiplied pixel the CPU renderer draws for
/// it over nothing. Blending that pixel the way the devtools overlay is
/// composited makes the overlay's run-time damage tint match this one.
const TINT: [u8; 4] = [96, 24, 24, 96];

/// The damage of the last few frames.
///
/// A buffer age of `N` means the window buffer holds the frame from `N`
/// presents ago. The pixels that differ between that frame and the current one
/// are exactly the damage of the current frame together with the damage of the
/// previous `N - 1` frames, so a present that copies that union updates only
/// the pixels the buffer is missing. The ring holds the frames an age of 1 to 3
/// can ask about and reuses the vectors between frames.
pub(crate) struct DamageHistory {
    /// The recorded frames, most recent first.
    entries: [Entry; HISTORY],
    /// How many entries hold a presented frame.
    filled: usize,
}

/// What the keys of the presented frames tell about a window buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    /// The buffer holds this frame, and every frame since was presented.
    Frame(FrameKey),
    /// A frame is missing between the presented ones and the next, or one of
    /// them had no key, so their damage may not be all that the buffer misses.
    Gap,
    /// The next frame has no key, or the age says nothing.
    Unproven,
}

/// The copies that a frame starts with, one after the other, and what it draws
/// after them.
#[derive(Default)]
pub(crate) struct Moves {
    pub(crate) copies: Vec<PixelMove>,
    pub(crate) raster: Vec<PixelRect>,
}

impl Moves {
    /// Takes those of `frame`, which are no copies and its damage where nothing
    /// moves.
    pub(crate) fn set(&mut self, frame: &FrameOutput<'_>) {
        self.copies.clear();
        self.raster.clear();
        match own_moves(frame) {
            Some(moves) => {
                self.copies.extend_from_slice(&moves.copies);
                self.raster.extend_from_slice(&moves.raster);
            }
            None => self.raster.extend_from_slice(frame.damage),
        }
    }

    /// Finds how a buffer that is one or two frames old gets to `frame`, and
    /// returns whether that copies something and draws at most half of
    /// `region`, which is all that the buffer misses. There are no copies
    /// otherwise.
    ///
    /// A buffer that is two frames old makes the copies of both frames in turn.
    /// What the frame between them drew is missing in it, so that is drawn
    /// where it was and also where the later copies take it.
    pub(crate) fn find(
        &mut self,
        age: u8,
        frame: &FrameOutput<'_>,
        history: &DamageHistory,
        region: &[PixelRect],
    ) -> bool {
        self.copies.clear();
        if cfg!(target_arch = "wasm32")
            || !(1..=2).contains(&age)
            || !matches!(history.held(age, key_of(frame)), Held::Frame(_))
        {
            return false;
        }
        self.set(frame);
        if age == 2 {
            let between = &history.entries[0].moves;
            for &drawn in &between.raster {
                for copy in &self.copies {
                    if let Some(part) = drawn.intersect(copy.source) {
                        let moved = PixelRect {
                            x: part.x.wrapping_add_signed(copy.dx),
                            y: part.y.wrapping_add_signed(copy.dy),
                            ..part
                        };
                        add_missing(&mut self.raster, moved);
                    }
                }
                add_missing(&mut self.raster, drawn);
            }
            self.copies.splice(0..0, between.copies.iter().copied());
        }
        let area = |rects: &[PixelRect]| rects.iter().map(|rect| rect.area()).sum::<u64>();
        if age == 2 && area(&self.raster) * 2 > area(region) {
            self.copies.clear();
        }
        !self.copies.is_empty()
    }
}

/// Returns the key of `frame`. A window on the web asks for none, because its
/// frames have no moves and it presents each one that it draws.
pub(crate) fn key_of(frame: &FrameOutput<'_>) -> Option<FrameKey> {
    if cfg!(target_arch = "wasm32") {
        None
    } else {
        frame.key()
    }
}

/// Returns the moves of `frame`, which lead to it from the frame before.
fn own_moves<'a>(frame: &FrameOutput<'a>) -> Option<&'a FrameMoves> {
    let list = frame.list;
    frame.moves_from(Some(list.moves()?.from))?;
    list.moves()
}

/// Adds a rectangle that a buffer misses to `out`. It is merged into one that it
/// overlaps when their union holds no more pixels than the two hold together.
fn add_missing(out: &mut Vec<PixelRect>, rect: PixelRect) {
    let overlapping = out.iter_mut().find(|kept| {
        kept.intersect(rect).is_some() && kept.union(rect).area() <= kept.area() + rect.area()
    });
    match overlapping {
        Some(kept) => *kept = kept.union(rect),
        None => out.push(rect),
    }
}

/// The recorded damage of one past frame.
struct Entry {
    /// The rectangles the frame changed.
    damage: Vec<PixelRect>,
    /// Whether the frame repainted the whole surface.
    full: bool,
    /// The key of the frame, if it had one.
    key: Option<FrameKey>,
    /// How the frame came from the one before, when it has a key.
    moves: Moves,
}

impl Default for DamageHistory {
    fn default() -> DamageHistory {
        DamageHistory {
            entries: [const {
                Entry {
                    damage: Vec::new(),
                    full: false,
                    key: None,
                    moves: Moves {
                        copies: Vec::new(),
                        raster: Vec::new(),
                    },
                }
            }; HISTORY],
            filled: 0,
        }
    }
}

impl DamageHistory {
    /// Records a presented frame and drops the oldest entry.
    pub(crate) fn push(&mut self, damage: &[PixelRect], full: bool) {
        self.entries.rotate_right(1);
        let entry = &mut self.entries[0];
        entry.damage.clear();
        entry.damage.extend_from_slice(damage);
        entry.full = full;
        entry.key = None;
        self.filled = (self.filled + 1).min(HISTORY);
    }

    /// Records a shown frame with its `key` and the `moves` that led to it, and
    /// leaves the storage of older ones in their place.
    #[cfg(all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    pub(crate) fn push_moved(
        &mut self,
        damage: &[PixelRect],
        full: bool,
        key: Option<FrameKey>,
        moves: &mut Moves,
    ) {
        self.push(damage, full);
        let entry = &mut self.entries[0];
        entry.key = key;
        std::mem::swap(&mut entry.moves, moves);
    }

    /// Returns what a buffer of `age` holds, as the keys of the frames that were
    /// presented since tell, before the frame `key` is drawn into it.
    fn held(&self, age: u8, key: Option<FrameKey>) -> Held {
        let since = self.entries[..self.filled].get(..usize::from(age));
        let (Some(mut next), Some(since)) = (key, since) else {
            return Held::Unproven;
        };
        let mut unchanged = false;
        for entry in since {
            match entry.key {
                Some(key) if next.follows(key) || unchanged && next == key => next = key,
                _ => return Held::Gap,
            }
            unchanged = entry.damage.is_empty();
        }
        Held::Frame(next)
    }

    /// Returns the key of the frame that the window shows, if it is known.
    fn shown(&self) -> Option<FrameKey> {
        self.entries[..self.filled].first()?.key
    }

    /// Forgets every recorded frame, keeping the vectors for reuse.
    pub(crate) fn clear(&mut self) {
        self.filled = 0;
    }
}

/// What became of a frame handed to a presenter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Attempt<T> {
    /// The frame was presented.
    Presented(T),
    /// The window already shows the frame, so there was nothing to present.
    Skipped,
    /// The surface had nothing to draw onto for the moment, so the window
    /// still owes the frame.
    #[cfg(any(feature = "gpu", test, not(target_arch = "wasm32")))]
    Missed,
    /// The window is covered, so it owes the frame until it shows again.
    #[cfg(any(feature = "gpu", all(test, feature = "_window")))]
    Covered,
}

/// Why a window draws a frame, which decides what becomes of one that changed nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameCause {
    /// The app draws frames on its own, so an unchanged one is skipped.
    Driven,
    /// Something changed, or the window system wants the window drawn again. An
    /// unchanged frame is skipped only by a presenter that knows that the window still
    /// shows the last one.
    Asked,
    /// The window closes after a number of frames, so an unchanged one presents the
    /// last picture again and counts.
    Counted,
}

impl FrameCause {
    /// Returns whether a frame that changed nothing is skipped, where the presenter
    /// knows that the window `shows` the last one.
    pub(crate) fn skips_unchanged(self, shows: bool) -> bool {
        match self {
            FrameCause::Driven => true,
            FrameCause::Asked => shows,
            FrameCause::Counted => false,
        }
    }
}

/// Whether the frame the last redraw rendered must skip its present.
///
/// A frame with no damage while the app draws frames on its own, through a
/// tick, an event hook or a moving spring, changed nothing, and the window
/// still shows what the last present left, so a present would copy the
/// whole surface only to write the same pixels again. A frame with no damage
/// otherwise is how the window system asks for a redraw, for example
/// after an X11 window was uncovered, and the full present it gets restores
/// the window's contents. While the damage overlay is on, no present is
/// skipped, so the previous frame's tint never outlives that frame.
pub(crate) fn present_skipped(damage: &[PixelRect], driven: bool, show_damage: bool) -> bool {
    damage.is_empty() && driven && !show_damage
}

/// Chooses the region a present of `age` has to draw or copy, writing it to
/// `out`.
///
/// `current` is the damage of the frame being presented and `current_full`
/// says whether it repainted the whole surface. Returns `true` when `out`
/// holds the rectangles to draw or copy and to present with damage, and
/// `false` when the whole surface must be drawn or copied and presented
/// instead. The whole-surface cases are those of [`missing_region`] and a
/// current frame with no damage.
///
/// A frame with no damage is mostly a redraw the window system asked for,
/// such as an X11 window being shown again after it was minimized or covered.
/// Without a compositor such a window has lost its contents, while the
/// buffer age still reports the buffer as current, so only a full present
/// restores it.
pub(crate) fn damage_region(
    age: u8,
    current: &[PixelRect],
    current_full: bool,
    history: &DamageHistory,
    out: &mut Vec<PixelRect>,
) -> bool {
    out.clear();
    !current.is_empty() && missing_region(age, current, current_full, history, out)
}

/// Writes to `out` the rectangles a window buffer of `age` is missing, and
/// returns whether its contents are known well enough to tell.
///
/// The region is the damage of the current frame together with the damage
/// of the frames the buffer missed. It is unknown, and the result `false`,
/// for an age outside 1 to 3, a full repaint of the current frame, a full
/// repaint within the frames the region covers, or a history that does not
/// hold the frame the buffer shows.
///
/// A past rectangle that overlaps a rectangle already in `out` is merged into
/// it when their union holds no more pixels than the two hold together, which
/// includes a past rectangle the kept one contains. A region that changes on
/// every frame is then drawn or copied once rather than once per frame the
/// buffer missed. Measured on a 1270 by 1388 window at age 2, a frame whose
/// damage covered the whole surface copied 14.1 MB and took 1525
/// microseconds to present, against 716 microseconds for a full present.
/// Drawing pays for every rectangle as well as for its pixels, so merging
/// the overlapping strips of the scroll benchmark scene took its median
/// raster at age 2 from 247 to 187 microseconds. Other rectangles are kept
/// apart, and writing a pixel twice changes nothing.
pub(crate) fn missing_region(
    age: u8,
    current: &[PixelRect],
    current_full: bool,
    history: &DamageHistory,
    out: &mut Vec<PixelRect>,
) -> bool {
    out.clear();
    if !(1..=HISTORY as u8).contains(&age) || current_full {
        return false;
    }
    let previous = age as usize - 1;
    // The buffer shows a recorded frame only when at least `age` frames were
    // presented since the history was last cleared.
    if age as usize > history.filled || history.entries[..previous].iter().any(|entry| entry.full) {
        return false;
    }
    out.extend_from_slice(current);
    for entry in &history.entries[..previous] {
        for &rect in &entry.damage {
            add_missing(out, rect);
        }
    }
    true
}

/// A frame that reached the window.
#[derive(Clone, Copy)]
pub(crate) struct PresentedFrame {
    pub(crate) stats: PresentStats,
    /// Which part of the surface the renderer drew for it.
    pub(crate) coverage: RasterDraw,
}

#[cfg(any(feature = "gpu", all(test, feature = "_window")))]
impl PresentedFrame {
    pub(crate) fn full_surface_pixels(self) -> u64 {
        u64::from(self.stats.surface_width) * u64::from(self.stats.surface_height)
    }
}

/// The renderer and presentation path a window presents with.
///
/// Both paths are boxed: the wgpu handles of the GPU path and the renderer
/// state of the CPU path dwarf a boxed pointer, and the enum only dispatches.
pub(crate) enum Presenter {
    /// The CPU renderer, presenting through the software surface.
    #[cfg(all(
        feature = "_window",
        not(any(target_os = "android", target_os = "linux"))
    ))]
    Cpu(Box<CpuPresenter>),
    /// The GPU renderer, presenting through a wgpu surface.
    #[cfg(feature = "gpu")]
    Gpu(Box<crate::gpu::GpuPath>),
    /// The presenter of a window that another crate provides.
    #[cfg(not(target_arch = "wasm32"))]
    External(ExternalFrames),
    /// The frames of a surface that a host program draws.
    #[cfg(all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ))]
    Embedded(Box<crate::embed::target::Frames>),
    /// The CPU renderer, presenting through memory shared with a Wayland
    /// compositor.
    #[cfg(all(feature = "wayland", target_os = "linux"))]
    Shm(Box<crate::wayland::ShmPresenter>),
    /// The CPU renderer, presenting to a window of an X11 server.
    #[cfg(all(feature = "x11", target_os = "linux"))]
    X11(Box<crate::x11::X11Presenter>),
    /// The CPU renderer, presenting to a surface in memory.
    #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
    Fake(Box<crate::backend::fake::FakePresenter>),
}

impl Presenter {
    /// Returns whether this presenter reads which areas of a frame changed.
    pub(crate) fn reads_areas(&self) -> bool {
        match self {
            #[cfg(not(target_arch = "wasm32"))]
            Presenter::External(external) => external.presenter.reads_areas(),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Presenter::Fake(fake) => fake.reads_areas(),
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Presenter::Cpu(_) => true,
            #[cfg(feature = "gpu")]
            Presenter::Gpu(_) => true,
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Presenter::Embedded(_) => true,
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Presenter::Shm(_) => true,
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Presenter::X11(_) => true,
        }
    }

    /// Renders the frame and presents it, returning the statistics of a
    /// presented frame.
    ///
    /// A frame that changed nothing while the app draws frames on its own is
    /// skipped, and so is any frame of a surface without pixels. [`FrameCause`]
    /// tells what becomes of other frames that changed nothing. The GPU
    /// renderer misses a frame when its surface has no texture to give, and
    /// the presenter of another crate when it says so.
    ///
    /// `over` is a frame drawn over `frame`, the devtools overlay's, which
    /// never reaches what the renderer keeps of `frame`. The CPU renderer
    /// draws it apart, and the time that takes comes back beside the
    /// statistics, which leave it out. The GPU renderer draws both in one
    /// render, so there the raster time includes it and the time beside the
    /// statistics is zero.
    pub(crate) fn render_and_present(
        &mut self,
        frame: &FrameOutput<'_>,
        over: Option<&FrameOutput<'_>>,
        cause: FrameCause,
    ) -> Result<Attempt<(PresentedFrame, Duration)>, PlatformError> {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Presenter::Cpu(ref mut cpu) => Ok(cpu
                .render_and_present(frame, over, cause)?
                .map_or(Attempt::Skipped, Attempt::Presented)),
            #[cfg(not(target_arch = "wasm32"))]
            Presenter::External(ref mut external) => Ok(external.present(frame, over)),
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Presenter::Embedded(_) => Ok(Attempt::Skipped),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Presenter::Shm(ref mut shm) => shm.render_and_present(frame, over, cause),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Presenter::X11(ref mut shm) => shm.render_and_present(frame, over, cause),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Presenter::Fake(ref mut fake) => Ok(fake.render_and_present(frame, over, cause)),
            #[cfg(feature = "gpu")]
            Presenter::Gpu(ref mut gpu) => {
                Ok(match gpu.render_and_present(frame, over, cause)? {
                    Attempt::Presented((stats, overlay)) => Attempt::Presented((
                        PresentedFrame {
                            stats,
                            coverage: RasterDraw::Full,
                        },
                        overlay,
                    )),
                    Attempt::Skipped => Attempt::Skipped,
                    Attempt::Missed => Attempt::Missed,
                    Attempt::Covered => Attempt::Covered,
                })
            }
        }
    }

    /// Returns how many pixels the renderer drew for `presented`, the last
    /// frame, or `None` when that is unknown.
    pub(crate) fn raster_pixels(&mut self, presented: PresentedFrame) -> Option<u64> {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Presenter::Cpu(ref mut cpu) => cpu.frames.raster_pixels(presented.coverage),
            #[cfg(not(target_arch = "wasm32"))]
            Presenter::External(_) => None,
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Presenter::Embedded(_) => None,
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Presenter::Shm(ref mut shm) => shm.frames.raster_pixels(presented.coverage),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Presenter::X11(ref mut shm) => shm.frames.raster_pixels(presented.coverage),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Presenter::Fake(ref mut fake) => fake.frames.raster_pixels(presented.coverage),
            #[cfg(feature = "gpu")]
            Presenter::Gpu(_) => Some(presented.full_surface_pixels()),
        }
    }

    /// Returns whether another crate provides the presenter.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn is_external(&self) -> bool {
        matches!(self, Presenter::External(_))
    }

    /// Returns whether the last present found the surface gone, which only
    /// the presenter of another crate tells.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn lost_surface(&self) -> bool {
        matches!(self, Presenter::External(external) if external.lost)
    }

    /// Prepares for a frame drawn over every frame from now on, or for none.
    #[cfg(feature = "_devtools")]
    pub(crate) fn set_overlay(&mut self, shown: bool) {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Presenter::Cpu(ref mut cpu) => cpu.frames.set_overlay(shown),
            #[cfg(not(target_arch = "wasm32"))]
            Presenter::External(_) => {}
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Presenter::Embedded(_) => {}
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Presenter::Shm(ref mut shm) => shm.frames.set_overlay(shown),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Presenter::X11(ref mut shm) => shm.frames.set_overlay(shown),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Presenter::Fake(ref mut fake) => fake.frames.set_overlay(shown),
            #[cfg(feature = "gpu")]
            Presenter::Gpu(_) => {}
        }
    }

    /// Takes the window's new extent.
    pub(crate) fn resize(
        &mut self,
        width: NonZeroU32,
        height: NonZeroU32,
    ) -> Result<(), PlatformError> {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Presenter::Cpu(ref mut cpu) => cpu.resize(width, height),
            #[cfg(not(target_arch = "wasm32"))]
            Presenter::External(ref mut external) => {
                external.resize((width.get(), height.get()));
                Ok(())
            }
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Presenter::Embedded(ref mut frames) => {
                frames.resize((width.get(), height.get()));
                Ok(())
            }
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Presenter::Shm(ref mut shm) => shm.resize(width, height),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Presenter::X11(ref mut shm) => shm.resize(width, height),
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Presenter::Fake(ref mut fake) => fake.resize(width.get(), height.get()),
            #[cfg(feature = "gpu")]
            Presenter::Gpu(ref mut gpu) => gpu.resize(width.get(), height.get()),
        }
    }

    /// Returns the GPU adapter this presenter draws on, when it has one.
    #[cfg(feature = "gpu")]
    pub(crate) fn adapter_summary(&self) -> Option<AdapterSummary> {
        match *self {
            #[cfg(all(
                feature = "_window",
                not(any(target_os = "android", target_os = "linux"))
            ))]
            Presenter::Cpu(_) => None,
            #[cfg(not(target_arch = "wasm32"))]
            Presenter::External(_) => None,
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Presenter::Embedded(_) => None,
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Presenter::Shm(_) => None,
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Presenter::X11(_) => None,
            #[cfg(all(test, feature = "_window", not(target_arch = "wasm32")))]
            Presenter::Fake(_) => None,
            Presenter::Gpu(ref gpu) => Some(gpu.adapter_summary()),
        }
    }
}

/// The frames of a window that another crate provides, with what the
/// statistics tell about them.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct ExternalFrames {
    presenter: Box<dyn ExternalPresenter>,
    /// The extent in physical pixels.
    size: (u32, u32),
    /// Whether the last present found the surface gone.
    lost: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl ExternalFrames {
    /// Presents through `presenter` to a surface of `size` physical pixels.
    pub(crate) fn new(presenter: Box<dyn ExternalPresenter>, size: (u32, u32)) -> ExternalFrames {
        ExternalFrames {
            presenter,
            size,
            lost: false,
        }
    }

    fn present(
        &mut self,
        frame: &FrameOutput<'_>,
        over: Option<&FrameOutput<'_>>,
    ) -> Attempt<(PresentedFrame, Duration)> {
        let started = Instant::now();
        match self.presenter.present(frame, over) {
            Outcome::Shown => {}
            Outcome::Unchanged => return Attempt::Skipped,
            Outcome::Missed => return Attempt::Missed,
            Outcome::SurfaceLost => {
                self.lost = true;
                return Attempt::Skipped;
            }
        }
        let stats = PresentStats {
            surface_width: self.size.0,
            surface_height: self.size.1,
            raster: started.elapsed(),
            renderer: "external",
            ..PresentStats::default()
        };
        let coverage = RasterDraw::Full;
        Attempt::Presented((PresentedFrame { stats, coverage }, Duration::ZERO))
    }

    fn resize(&mut self, size: (u32, u32)) {
        self.size = size;
        self.presenter.resize(size);
    }
}

#[cfg(test)]
#[path = "present_tests.rs"]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "present_scroll_tests.rs"]
mod scroll_tests;
