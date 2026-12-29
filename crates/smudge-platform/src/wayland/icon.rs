//! The icon of a window, for a compositor that shows one for each window.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use smudge_core::geometry::PixelRect;
use smudge_core::image::Image;
use wayland_client::protocol::wl_shm::Format;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::toplevel_icon::v1::client::xdg_toplevel_icon_manager_v1::{
    self, XdgToplevelIconManagerV1,
};

use super::{Shell, State};
use crate::icon::square;
use crate::shm::OutgoingBuffer;

impl Shell {
    /// Gives the window `toplevel` this icon, or takes it away, and returns whether
    /// the compositor shows icons. The next commit of the window makes it count.
    pub(super) fn set_icon(&self, toplevel: &XdgToplevel, image: Option<&Image>) -> bool {
        let Some(manager) = &self.icons else {
            return false;
        };
        let Some(image) = image else {
            manager.set_icon(toplevel, None);
            return true;
        };
        let icon = manager.create_icon(&self.queue, ());
        let scale = self.outputs.borrow().largest_scale();
        let sides = sides(image, &self.icon_sizes.borrow(), scale);
        let copies = sides.into_iter().filter_map(|(side, scale)| {
            let mut memory = OutgoingBuffer::new(side, side).ok()?;
            let whole = PixelRect {
                x: 0,
                y: 0,
                width: side,
                height: side,
            };
            memory.write(&square(image, side), &[whole]).ok()?;
            let released = Arc::new(AtomicBool::new(false));
            let buffer = self.buffer(&memory, (side, side), Format::Argb8888, released);
            icon.add_buffer(&buffer, scale as i32);
            Some(buffer)
        });
        let copies: Vec<_> = copies.collect();
        manager.set_icon(toplevel, Some(&icon));
        icon.destroy();
        for buffer in copies {
            buffer.destroy();
        }
        true
    }
}

/// Returns the sides in pixels of the squares that show `image`, each with its scale.
/// One has all pixels of the image. The others are smaller and have the `preferred`
/// sizes at every whole scale up to `scale`.
fn sides(image: &Image, preferred: &[u32], scale: u32) -> Vec<(u32, u32)> {
    let side = image.width().max(image.height());
    let smaller = preferred.iter().flat_map(|size| {
        let each = (1..=scale).map(|scale| (size.saturating_mul(scale), scale));
        each.filter(|(pixels, _)| (1..side).contains(pixels))
    });
    std::iter::once((side, 1)).chain(smaller).collect()
}

impl Dispatch<XdgToplevelIconManagerV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &XdgToplevelIconManagerV1,
        event: xdg_toplevel_icon_manager_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel_icon_manager_v1::Event::IconSize { size } = event
            && let Ok(size) = u32::try_from(size)
        {
            state.0.icon_sizes.borrow_mut().push(size);
        }
    }
}

#[cfg(test)]
#[path = "icon_tests.rs"]
mod tests;
