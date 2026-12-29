//! The masks and the places of glyphs, for a renderer that draws them itself.
//!
//! The module is for Smudge's own renderers, which put the masks into
//! textures and show the same text as [`CpuRenderer`](crate::CpuRenderer) to
//! the pixel. Apps have no use for it, and it can change in any release. The
//! web build leaves it out.
//!
//! [`Glyphs::place`] names the glyphs of a run and says where they lie, and
//! [`Glyphs::mask`] rasterizes one of them. A renderer keeps the pixels under
//! the [`GlyphKey`] and asks for a mask only once.

use std::hash::{Hash, Hasher};

use smudge_core::geometry::{Color, Point};
use smudge_core::paint::{GlyphRun, Shift};

use crate::draw::GlyphPlacement;
use crate::glyph_cache::{GlyphCache, MaskKey, Pixels, with_foreground};

/// The memory for masks that were rasterized already, in bytes. A caller
/// keeps the pixels itself, so this only helps one that has to ask again.
const BUDGET: usize = 512 * 1024;

/// What decides the pixels of a rasterized glyph: its font, its variable
/// instance, its size, its synthesis and the part of a pixel it starts at.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct GlyphKey {
    mask: MaskKey,
    /// How often the numbers of the variable instances had started over when
    /// the key's instance got its number, or zero for the default instance.
    round: u32,
}

/// Leaves out the round, which differs only between keys of a variable
/// instance that got its number anew.
impl Hash for GlyphKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.mask.hash(state);
    }
}

impl GlyphKey {
    /// Returns the key of the same glyph drawn in the color of its text. Only
    /// a glyph whose mask is [`GlyphMask::tinted`] has pixels under it.
    pub fn tinted(self, color: Color) -> GlyphKey {
        GlyphKey {
            mask: with_foreground(self.mask, color),
            ..self
        }
    }
}

/// The pixels of one glyph, and where they lie around its origin.
#[derive(Copy, Clone, Debug)]
pub struct GlyphMask<'a> {
    /// The width in pixels, or zero for a glyph without ink.
    pub width: u32,
    /// The height in pixels, or zero for a glyph without ink.
    pub height: u32,
    /// The distance from the glyph's origin to the left edge.
    pub left: i32,
    /// The distance from the glyph's origin to the top edge.
    pub top: i32,
    /// The rows from the top, without padding.
    pub pixels: &'a [u8],
    /// Whether a pixel is four bytes of premultiplied RGBA, drawn at the
    /// alpha of the text. Otherwise it is one byte of coverage, drawn in the
    /// color of the text.
    pub color: bool,
    /// Whether the pixels hold the color of the text, so another color gives
    /// others. They belong under [`GlyphKey::tinted`] then.
    pub tinted: bool,
}

/// Places and rasterizes glyphs exactly as the CPU renderer does.
pub struct Glyphs {
    cache: GlyphCache,
    /// How often the numbers of the variable instances started over.
    rounds: u32,
}

impl Default for Glyphs {
    fn default() -> Glyphs {
        Glyphs::new()
    }
}

impl Glyphs {
    /// Creates one that has rasterized nothing yet.
    pub fn new() -> Glyphs {
        Glyphs {
            cache: GlyphCache::with_budget(BUDGET),
            rounds: 0,
        }
    }

    /// Calls `on_glyph` with every glyph of `run` that can be drawn, in paint
    /// order, and its origin in whole physical pixels from the corner of the
    /// surface.
    ///
    /// `origin` and `color` are those of the operation that draws the run.
    /// `scale` is the number of physical pixels per logical pixel, and `shift`
    /// how far the scopes around the run move it.
    pub fn place(
        &mut self,
        run: &GlyphRun,
        origin: Point,
        color: Color,
        scale: f32,
        shift: Shift,
        mut on_glyph: impl FnMut(GlyphKey, i64, i64),
    ) {
        let Some(placement) = GlyphPlacement::new(run, origin, color, scale, shift) else {
            return;
        };
        let known = self.cache.instances();
        let instance = self.cache.instance(&run.coords);
        if self.cache.instances() < known {
            self.rounds = self.rounds.wrapping_add(1);
        }
        let round = if instance == 0 { 0 } else { self.rounds };
        for (mask, x, y) in placement.positions(instance) {
            on_glyph(GlyphKey { mask, round }, x, y);
        }
    }

    /// Returns the pixels of the glyph `key`, which the last
    /// [`Glyphs::place`] named for `run` in `color`, or `None` when its font
    /// cannot be read or it is too large to draw.
    pub fn mask(&mut self, key: GlyphKey, run: &GlyphRun, color: Color) -> Option<GlyphMask<'_>> {
        let found = self
            .cache
            .resolve(key.mask, &run.font, &run.coords, color)?;
        let mask = self.cache.cached(found)?;
        Some(GlyphMask {
            width: mask.width(),
            height: mask.height(),
            left: mask.left(),
            top: mask.top(),
            pixels: mask.data(),
            color: mask.pixels() == Pixels::Color,
            tinted: found.foreground.is_some(),
        })
    }
}

#[cfg(test)]
#[path = "glyphs_tests.rs"]
mod tests;
