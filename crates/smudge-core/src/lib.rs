//! Geometry, the element builder, the widget tree, style, layout, paint,
//! damage tracking and the frame pipeline.
//!
//! Everything in this crate is independent of a window, a GPU or a rasterizer,
//! so it builds for any target the standard library supports.

#![cfg_attr(all(feature = "hot-reload", target_os = "linux"), deny(unsafe_code))]
#![cfg_attr(
    not(all(feature = "hot-reload", target_os = "linux")),
    forbid(unsafe_code)
)]

pub mod animation;
pub mod app;
mod back;
mod border;
mod box_gradient;
pub mod brush;
pub mod channel;
pub mod clipboard;
mod damage;
pub mod diagnostics;
pub mod drag;
pub mod dropped_file;
pub mod dropped_text;
pub mod editor;
pub mod element;
pub mod filter;
pub mod geometry;
/// Hot reload of the closures the tree stores, for the facade to re-export.
pub mod hot;
pub mod image;
pub mod input;
#[cfg(feature = "devtools")]
pub mod inspect;
#[cfg_attr(
    any(target_arch = "wasm32", target_os = "android"),
    allow(dead_code, reason = "a frame there has no moves")
)]
mod moves;
pub mod paint;
pub mod path;
pub mod reactive;
pub mod renderer;
pub mod restore;
pub mod selector;
pub mod semantics;
#[doc(hidden)]
pub mod sort;
pub mod style;
pub mod stylesheet;
pub mod task;
pub mod text;
pub mod theme;
pub mod timer;
pub mod transform;
pub mod tree;
pub mod variants;
pub mod widget;
pub mod widget_text;
pub mod window;

pub use app::{App, AppConfig, FrameOutput, FrameStats, RepaintMode};

/// Returns the built-in palette, root text and painted part rules.
///
/// Each app already has this sheet. Calls on the same thread share the parsed
/// rules. Adding tokens to a copy makes it an ordinary sheet without the
/// special permission to define root rules in a widget library's defaults.
///
/// # Panics
///
/// Panics during thread shutdown if the thread's sheet is being destroyed.
///
/// ```
/// let sheet = smudge_core::default_stylesheet();
/// assert!(sheet.diagnostics().is_empty());
/// ```
pub fn default_stylesheet() -> stylesheet::Stylesheet {
    stylesheet::default_sheet()
}
