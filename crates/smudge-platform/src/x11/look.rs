//! How the pixels of a window look to the server.

use x11rb::protocol::xproto::{ImageOrder, Screen, Setup, VisualClass, Visualid, Visualtype};

/// The order of bytes that the numbers in this program have.
const OWN_ORDER: ImageOrder = if cfg!(target_endian = "big") {
    ImageOrder::MSB_FIRST
} else {
    ImageOrder::LSB_FIRST
};

/// The parts of a word `0xAARRGGBB` that hold red, green and blue.
const COLORS: [u32; 3] = [0xff_0000, 0xff00, 0xff];

/// What a window is made of, which stays for as long as it is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Look {
    pub(super) visual: Visualid,
    pub(super) depth: u8,
    pub(super) layout: Layout,
}

/// How the pixels of an image lie in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Layout {
    /// The bytes of a pixel.
    bytes: usize,
    /// The bytes that the length of a row is a multiple of.
    pad: usize,
    order: ImageOrder,
    /// The bits of a pixel that hold red, green and blue.
    masks: [u32; 3],
}

impl Look {
    /// Returns the look of a window on `screen`: that of its root window, or the first
    /// other one that this backend can draw for. Returns `None` where there is none.
    pub(super) fn opaque(setup: &Setup, screen: &Screen) -> Option<Look> {
        let known = |own: bool| {
            let each = screen.allowed_depths.iter();
            let mut each =
                each.flat_map(|depth| depth.visuals.iter().map(|one| (depth.depth, one)));
            each.find_map(|(depth, visual)| {
                let is_own = visual.visual_id == screen.root_visual;
                if own != is_own || (!own && depth > 24) {
                    return None;
                }
                Some(Look {
                    visual: visual.visual_id,
                    depth,
                    layout: Layout::of(setup, depth, visual)?,
                })
            })
        };
        known(true).or_else(|| known(false))
    }
}

impl Look {
    /// Returns the look of a window on `screen` that lets through what is behind it
    /// where its pixels have an alpha, or `None` where there is none.
    pub(super) fn translucent(setup: &Setup, screen: &Screen) -> Option<Look> {
        let depth = screen.allowed_depths.iter().find(|one| one.depth == 32)?;
        depth.visuals.iter().find_map(|visual| {
            let layout = Layout::of(setup, depth.depth, visual)?;
            layout.is_direct().then_some(Look {
                visual: visual.visual_id,
                depth: depth.depth,
                layout,
            })
        })
    }
}

impl Layout {
    /// Returns the layout of images of `depth` for `visual`, or `None` for one that
    /// has no colors of its own, such as one with a palette.
    fn of(setup: &Setup, depth: u8, visual: &Visualtype) -> Option<Layout> {
        let format = setup.pixmap_formats.iter().find(|one| one.depth == depth)?;
        let masks = [visual.red_mask, visual.green_mask, visual.blue_mask];
        let bytes = usize::from(format.bits_per_pixel) / 8;
        let bits = bytes as u32 * 8;
        let fits = |mask: &u32| {
            let run = mask.checked_shr(mask.trailing_zeros()).unwrap_or(0);
            *mask != 0 && run & run.wrapping_add(1) == 0 && 32 - mask.leading_zeros() <= bits
        };
        let known = visual.class == VisualClass::TRUE_COLOR
            && matches!(format.bits_per_pixel, 16 | 24 | 32)
            && matches!(format.scanline_pad, 8 | 16 | 32)
            && masks.iter().all(fits);
        known.then_some(Layout {
            bytes,
            pad: usize::from(format.scanline_pad) / 8,
            order: setup.image_byte_order,
            masks,
        })
    }

    /// Returns whether a pixel is the word `0xAARRGGBB` as it is here, so that nothing
    /// has to be converted.
    pub(super) fn is_direct(self) -> bool {
        self.bytes == 4 && self.order == OWN_ORDER && self.masks == COLORS
    }

    /// Returns the bytes of a pixel.
    pub(super) fn pixel(self) -> usize {
        self.bytes
    }

    /// Returns how many bytes a row of `width` pixels takes.
    pub(super) fn row(self, width: usize) -> usize {
        (width * self.bytes).next_multiple_of(self.pad)
    }

    /// Appends the pixels of a `row`, each a word `0xAARRGGBB`, as the server reads
    /// them.
    pub(super) fn write(self, row: &[u32], out: &mut Vec<u8>) {
        let end = out.len() + self.row(row.len());
        if self.is_direct() {
            out.extend_from_slice(bytemuck::cast_slice(row));
        } else {
            for word in row {
                let mut pixel = 0;
                for (own, mask) in COLORS.into_iter().zip(self.masks) {
                    let value = u64::from((word & own) >> own.trailing_zeros());
                    let most = u64::from(mask >> mask.trailing_zeros());
                    let value = ((value * most + 127) / 255) as u32;
                    pixel |= value << mask.trailing_zeros();
                }
                if self.order == ImageOrder::LSB_FIRST {
                    out.extend_from_slice(&pixel.to_le_bytes()[..self.bytes]);
                } else {
                    out.extend_from_slice(&pixel.to_be_bytes()[4 - self.bytes..]);
                }
            }
        }
        out.resize(end, 0);
    }
}

#[cfg(test)]
#[path = "look_tests.rs"]
mod tests;
