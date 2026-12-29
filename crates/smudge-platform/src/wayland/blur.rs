//! The blur behind the windows, for a compositor that blurs.

use std::cell::RefCell;

use smudge_core::geometry::{Corners, Rect};
use smudge_core::window::BlurRegion;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::{self, Capability, ExtBackgroundEffectManagerV1},
    ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
};

use super::{Shell, State};

/// The most rectangles that one window sends. More of them can fill the socket, and
/// older versions of the system's Wayland library then end the connection.
const MOST: usize = 4096;

/// What the compositor knows of the blur behind one surface.
#[derive(Default)]
pub(super) struct Blurred {
    /// Missing until something blurs.
    effect: Option<ExtBackgroundEffectSurfaceV1>,
    /// The corner and the size of the window that `rects` are for. Missing when there
    /// is another region to tell.
    known: Option<[u32; 4]>,
    /// The rectangles that blur, in logical pixels.
    rects: Vec<[i32; 4]>,
    /// Whether the compositor dropped them, because it did not blur for a while.
    lapsed: bool,
    /// Memory for the next ones.
    next: Vec<[i32; 4]>,
}

impl Drop for Blurred {
    fn drop(&mut self) {
        if let Some(effect) = &self.effect {
            effect.destroy();
        }
    }
}

impl Blurred {
    /// Makes the next [`tell`](Blurred::tell) look at the region again.
    pub(super) fn change(&mut self) {
        self.known = None;
    }

    /// Makes the next [`tell`](Blurred::tell) send the region again, also the same one.
    fn lapse(&mut self) {
        self.known = None;
        self.lapsed = true;
    }

    /// Tells the compositor to blur `region` of `surface`, whose content has the corner
    /// and the size `frame`. Returns whether that changes anything with the next
    /// commit.
    pub(super) fn tell(
        &mut self,
        shell: &Shell,
        surface: &WlSurface,
        region: &RefCell<Option<BlurRegion>>,
        frame: [u32; 4],
    ) -> bool {
        let Some(manager) = shell.effects.as_ref().filter(|_| shell.blurs.get()) else {
            return false;
        };
        if self.known.replace(frame) == Some(frame) {
            return false;
        }
        self.next.clear();
        if let Some(region) = &*region.borrow() {
            cover(region, frame, &mut self.next);
        }
        if self.next == self.rects && !self.lapsed {
            return false;
        }
        self.lapsed = false;
        std::mem::swap(&mut self.next, &mut self.rects);
        if self.rects.is_empty() {
            let Some(effect) = &self.effect else {
                return false;
            };
            effect.set_blur_region(None);
            return true;
        }
        let queue = &shell.queue;
        let effect = self
            .effect
            .get_or_insert_with(|| manager.get_background_effect(surface, queue, ()));
        let object = shell.compositor.create_region(queue, ());
        for [x, y, width, height] in &self.rects {
            object.add(*x, *y, *width, *height);
        }
        effect.set_blur_region(Some(&object));
        object.destroy();
        true
    }
}

/// Fills `rects` with the whole pixels of `region` in a window whose content has the
/// corner and the size `frame`.
pub(super) fn cover(region: &BlurRegion, frame: [u32; 4], rects: &mut Vec<[i32; 4]>) {
    let [x, y, width, height] = frame.map(|length| i32::try_from(length).unwrap_or(i32::MAX));
    let whole = [x, y, x.saturating_add(width), y.saturating_add(height)];
    match region {
        BlurRegion::Window(corners) => {
            let [x0, y0, x1, y1] = whole.map(|edge| edge as f32);
            cover_part(Rect::new(x0, y0, x1, y1), *corners, whole, rects);
        }
        BlurRegion::Parts(parts) => {
            for (part, corners) in parts {
                cover_part(*part, *corners, whole, rects);
                if rects.len() >= MOST {
                    break;
                }
            }
        }
        _ => {}
    }
}

/// Adds to `rects` the pixels between the edges `within` that lie wholly inside `part`
/// and its round `corners`, in rectangles as high as rows of one length make them.
fn cover_part(part: Rect, corners: Corners, within: [i32; 4], rects: &mut Vec<[i32; 4]>) {
    let edges = [part.x0, part.y0, part.x1, part.y1].map(f64::from);
    let [x0, y0, x1, y1] = edges;
    if !edges.into_iter().all(f64::is_finite) || x0 >= x1 || y0 >= y1 {
        return;
    }
    let across = |inset: [f64; 2]| {
        let left = within[0].max((x0 + inset[0]).ceil() as i32);
        let right = within[2].min((x1 - inset[1]).floor() as i32);
        (left, right)
    };
    let (left, right) = across([0.0; 2]);
    if left >= right {
        return;
    }
    let limit = (x1 - x0).min(y1 - y0) / 2.0;
    let fit = |radius: f32| f64::from(radius).max(0.0).min(limit);
    let top = [corners.top_left, corners.top_right].map(fit);
    let bottom = [corners.bottom_left, corners.bottom_right].map(fit);
    let above = y0 + top[0].max(top[1]);
    let below = y1 - bottom[0].max(bottom[1]);
    let mut row = within[1].max(y0.ceil() as i32);
    let last = within[3].min(y1.floor() as i32);
    while row < last && rects.len() < MOST {
        let (start, end) = (f64::from(row), f64::from(row) + 1.0);
        let next = if start >= above && end <= below {
            last.min(below.floor() as i32)
        } else {
            row + 1
        };
        let (left, right) = across([0, 1].map(|side| {
            let up = into_corner(top[side], y0 + top[side] - start);
            up.max(into_corner(bottom[side], end - (y1 - bottom[side])))
        }));
        if left < right {
            let (width, height) = (right - left, next - row);
            match rects.last_mut() {
                Some(last) if (last[0], last[2], last[1] + last[3]) == (left, width, row) => {
                    last[3] += height;
                }
                _ => rects.push([left, row, width, height]),
            }
        }
        row = next;
    }
}

/// Returns how far a corner of `radius` is from the straight edge beside it, at a place
/// that is `far` from the middle of its circle.
fn into_corner(radius: f64, far: f64) -> f64 {
    if far <= 0.0 {
        return 0.0;
    }
    radius - (radius * radius - far * far).max(0.0).sqrt()
}

impl Dispatch<ExtBackgroundEffectManagerV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ExtBackgroundEffectManagerV1,
        event: ext_background_effect_manager_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let ext_background_effect_manager_v1::Event::Capabilities { flags } = event else {
            return;
        };
        let shell = &state.0;
        let blurs = match flags {
            WEnum::Value(flags) => flags.contains(Capability::Blur),
            WEnum::Unknown(flags) => flags & Capability::Blur.bits() != 0,
        };
        if shell.blurs.replace(blurs) == blurs {
            return;
        }
        shell.offers.set(true);
        if blurs {
            for (_, window) in shell.windows.borrow().iter() {
                if let Some(window) = window.upgrade() {
                    window.change_blur(Blurred::lapse);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "blur_tests.rs"]
mod tests;
