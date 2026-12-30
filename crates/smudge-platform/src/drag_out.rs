//! Drags that the window system runs for the app, between its windows and other apps.

use smudge_core::app::{App, DragOut, DragPreview};
use smudge_core::drag::DragAction;
use smudge_core::geometry::Point;
use smudge_core::window::SurfaceId;
use smudge_cpu::CpuRenderer;

use crate::backend::Backend;
use crate::driver::Driver;
use crate::driver::pane::Pane;

/// What became of the drag that the window system runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DragNews {
    /// The window system runs the drag that began on this surface and that the app went
    /// on with until now.
    #[cfg(all(
        feature = "wayland",
        unix,
        not(any(
            target_os = "redox",
            target_family = "wasm",
            target_os = "android",
            target_os = "ios",
            target_os = "macos"
        ))
    ))]
    Started(SurfaceId),
    /// It is over this place of a window of the app, or over none.
    Over(Option<(SurfaceId, Point)>),
    /// It fell on this place of a window of the app, and is over.
    Dropped(SurfaceId, Point),
    /// It is over. Another app did this with it, or nobody took it.
    Ended(Option<DragAction>),
}

/// The picture beside the pointer during a drag.
pub(crate) struct DragIcon {
    /// The premultiplied `0xAARRGGBB` pixels.
    pub(crate) pixels: Vec<u32>,
    /// The size in pixels, which are whole multiples of `scale`.
    pub(crate) size: (u32, u32),
    /// How many pixels a logical one has on each side.
    pub(crate) scale: u32,
    /// Where it begins from the pointer, in logical pixels.
    pub(crate) at: (i32, i32),
}

impl DragIcon {
    /// Draws `preview`.
    fn draw(preview: &DragPreview<'_>) -> Option<DragIcon> {
        let whole = preview.frame.damage.first()?;
        let size = (whole.width, whole.height);
        let mut renderer = CpuRenderer::new(size.0, size.1);
        renderer.render(&preview.frame);
        let (pixels, _) = renderer.pixels().as_chunks::<4>();
        let argb =
            |&[red, green, blue, alpha]: &[u8; 4]| u32::from_be_bytes([alpha, red, green, blue]);
        Some(DragIcon {
            pixels: pixels.iter().map(argb).collect(),
            size,
            scale: preview.frame.scale as u32,
            at: (
                preview.area.x0.round() as i32,
                preview.area.y0.round() as i32,
            ),
        })
    }

    /// Returns the premultiplied RGBA8 pixels for a screen of `scale`, and their size.
    /// A pixel is the mean of those that it covers.
    #[cfg(any(test, all(feature = "_window", not(target_os = "linux"))))]
    pub(crate) fn at_scale(&self, scale: f32) -> (Vec<u8>, (u32, u32)) {
        let ratio = f64::from(self.scale) / f64::from(scale.max(f32::MIN_POSITIVE));
        let long = |side: u32| ((f64::from(side) / ratio).round() as u32).clamp(1, side.max(1));
        let (width, height) = (long(self.size.0), long(self.size.1));
        let covered = |at: u32, long: u32, side: u32| {
            let [from, to] = [at, at + 1]
                .map(|edge| (u64::from(edge) * u64::from(side) / u64::from(long)) as usize);
            from..to
        };
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for x in 0..width {
                let mut sums = [0_u32; 4];
                let mut count = 0;
                for row in covered(y, height, self.size.1) {
                    let start = row * self.size.0 as usize;
                    for column in covered(x, width, self.size.0) {
                        let pixel = self.pixels.get(start + column).copied().unwrap_or(0);
                        let [alpha, red, green, blue] = pixel.to_be_bytes();
                        for (sum, channel) in sums.iter_mut().zip([red, green, blue, alpha]) {
                            *sum += u32::from(channel);
                        }
                        count += 1;
                    }
                }
                rgba.extend(sums.map(|sum| (sum / count.max(1)) as u8));
            }
        }
        (rgba, (width, height))
    }
}

impl Backend {
    /// Lets the window system run `out`, which began in this window, and returns
    /// whether it may.
    fn start_drag(&self, out: &DragOut) -> bool {
        match self {
            #[cfg(all(feature = "_window", not(target_os = "linux")))]
            Backend::Winit(window) => window.start_drag(out),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(window) => window.start_drag(out),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(window) => window.start_drag(out),
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(window) => window.start_drag(out),
            #[cfg(all(test, feature = "_window"))]
            Backend::Fake(window) => window.start_drag(out),
            _ => false,
        }
    }

    /// Shows `icon` beside the pointer for as long as the drag goes on.
    fn show_drag(&self, icon: &DragIcon) {
        match self {
            #[cfg(all(feature = "_window", not(target_os = "linux")))]
            Backend::Winit(window) => window.show_drag(icon),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(window) => window.show_drag(icon),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(window) => window.show_drag(icon),
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(window) => window.show_drag(icon),
            #[cfg(all(test, feature = "_window"))]
            Backend::Fake(window) => window.show_drag(icon),
            _ => {}
        }
    }

    /// Takes the drag back from the window system.
    fn end_drag(&self) {
        match self {
            #[cfg(all(feature = "_window", not(target_os = "linux")))]
            Backend::Winit(window) => window.end_drag(),
            #[cfg(all(feature = "wayland", target_os = "linux"))]
            Backend::Layer(window) => window.end_drag(),
            #[cfg(all(feature = "x11", target_os = "linux"))]
            Backend::X11(window) => window.end_drag(),
            #[cfg(all(
                feature = "embed",
                not(any(target_arch = "wasm32", target_os = "android"))
            ))]
            Backend::Embedded(window) => window.end_drag(),
            #[cfg(all(test, feature = "_window"))]
            Backend::Fake(window) => window.end_drag(),
            _ => {}
        }
    }
}

impl Pane {
    /// Hands the drag that began with the last input over to the window system, or
    /// takes back the one that this input ended, if the app was `dragging` before.
    pub(crate) fn follow_drag(&self, app: &mut App, dragging: bool) {
        if let Some(out) = app.take_drag_out() {
            if self.backend.start_drag(&out) {
                app.drag_out_started(out.surface);
            }
        } else if dragging && !app.is_dragging_out() {
            self.backend.end_drag();
        }
    }
}

impl Driver {
    /// Tells the app what became of the drag that the window system runs for it.
    pub(crate) fn hear_of_drag(&mut self, news: DragNews) {
        match news {
            #[cfg(all(
                feature = "wayland",
                unix,
                not(any(
                    target_os = "redox",
                    target_family = "wasm",
                    target_os = "android",
                    target_os = "ios",
                    target_os = "macos"
                ))
            ))]
            DragNews::Started(surface) => self.app.drag_out_started(surface),
            DragNews::Over(at) => self.app.drag_over(at),
            DragNews::Dropped(surface, position) => self.app.drop_carried(surface, position),
            DragNews::Ended(action) => self.app.end_drag_out(action),
        }
        self.redraw_if_needed();
        self.run_requests();
    }

    /// Shows the preview of the drag beside the pointer, once the frame of `surface`
    /// that has it ran.
    pub(crate) fn show_drag_preview(&mut self, surface: SurfaceId) {
        if self.app.previews_drag() == Some(surface)
            && let Some(icon) = self.app.drag_preview().as_ref().and_then(DragIcon::draw)
            && let Some(pane) = self.panes.iter().find(|pane| pane.id == surface)
        {
            pane.backend.show_drag(&icon);
        }
    }
}

#[cfg(all(test, feature = "_window"))]
#[path = "drag_out_tests.rs"]
mod tests;
