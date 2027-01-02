//! CPU rasterizer that keeps a persistent pixmap and repaints only the damaged
//! regions of each frame.
//!
//! The rasterizer replays a display list into a premultiplied RGBA surface that
//! survives between frames, so untouched pixels cost nothing. Each damaged
//! rectangle is redrawn in place, with drawing clipped to it.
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
//! On native targets, `PixelRenderer` draws into pixels of the caller's own
//! layout and channel order.

#![forbid(unsafe_code)]

mod color_glyph;
mod draw;
mod filters;
pub mod glows;
mod glyph_cache;
#[cfg(not(target_family = "wasm"))]
pub mod glyphs;
mod gradients;
mod inset;
mod paths;
#[cfg(not(target_family = "wasm"))]
mod pixels;
mod renderer;
#[cfg(not(target_family = "wasm"))]
pub mod shadows;
mod turned;
mod xrgb;

#[cfg(not(target_family = "wasm"))]
pub use pixels::{ChannelOrder, PixelRenderer, PixelsError};
pub use renderer::CpuRenderer;
pub use xrgb::XrgbRenderer;
