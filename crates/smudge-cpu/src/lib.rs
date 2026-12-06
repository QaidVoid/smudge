//! CPU rasterizer that keeps a persistent pixmap and repaints only the damaged
//! regions of each frame.
//!
//! The rasterizer replays a display list into a premultiplied RGBA surface that
//! survives between frames, so untouched pixels cost nothing. Each damaged
//! rectangle is cleared and redrawn in place, with drawing clipped to it.
//! Glyphs are drawn from a cache of alpha masks that rasterizes each glyph
//! once per size and subpixel phase. Offset scopes in the display list move
//! the operations and clips they wrap.
//!
//! Redrawing a rectangle on its own produces the same pixels as a full
//! repaint, because each pixel's coverage is computed from its absolute
//! position and the shape covering it, not from the area being drawn.
//! Clip edges that fall inside a physical pixel draw that pixel partly
//! covered by the same rule.
//!
//! [`XrgbRenderer`] draws the same pixels straight into a window buffer of
//! `0x00RRGGBB` words instead, so a window needs no second copy of the frame.

#![forbid(unsafe_code)]

mod color_glyph;
mod draw;
mod glyph_cache;
mod renderer;
mod xrgb;

pub use renderer::CpuRenderer;
pub use xrgb::XrgbRenderer;
