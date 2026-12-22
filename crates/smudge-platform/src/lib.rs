//! Window creation, event translation and frame presentation for desktop and
//! web targets.
//!
//! This crate is the only place that talks to the operating system's windowing
//! layer. It owns the run loop and hands each frame to the chosen renderer.
//!
//! Native windows read desktop styles before the first frame. Linux watches
//! the theme files. Other desktop systems check for changes on focus.
//! Web apps have no desktop origin and style themselves with app sheets.
//!
//! On Android the crate builds without a windowing library, a clipboard or an
//! accessibility adapter. It has no backend there yet, so the functions that
//! open a window and the `handle` module do not exist.
//!
//! Its only unsafe code is the hot reload receiver, compiled with the
//! `hot-reload` feature on Linux, which loads the patch libraries a patch
//! builder sends, the one system call that reads the reduced-motion
//! setting on Windows, and the one foreign-display call of the Wayland
//! drag-and-drop client, which adopts the display the windowing library
//! owns because a file drop reaches no other connection. Every other build
//! forbids unsafe code.

#![cfg_attr(
    not(any(
        all(feature = "hot-reload", target_os = "linux"),
        target_os = "windows",
        all(
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        )
    )),
    forbid(unsafe_code)
)]
#![cfg_attr(
    any(
        all(feature = "hot-reload", target_os = "linux"),
        target_os = "windows",
        all(
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        )
    ),
    deny(unsafe_code)
)]
#![cfg_attr(
    target_os = "android",
    expect(
        dead_code,
        unused_variables,
        reason = "no backend drives the run loop on Android yet"
    )
)]

mod backend;
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
mod clipboard;
#[cfg(all(
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
mod color_scheme;
mod cover;
#[cfg(not(target_family = "wasm"))]
mod desktop_theme;
#[cfg(feature = "_devtools")]
mod devtools;
mod driver;
mod error;
#[cfg(not(target_os = "android"))]
mod events;
#[cfg(feature = "gpu")]
mod gpu;
#[cfg(not(target_os = "android"))]
pub mod handle;
#[cfg(all(
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
#[allow(
    unsafe_code,
    reason = "The compositor sends selection and drag events to the window's existing display connection."
)]
mod wayland_data_device;
// Loading a patch library and calling the patched view are unsafe by nature,
// and the receiver is the one module that does either.
#[cfg(all(feature = "hot-reload", target_os = "linux"))]
#[allow(unsafe_code)]
mod hot;
mod present;
// Windows answers the reduced-motion setting only through a system call.
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
mod a11y_actions;
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
mod a11y_delivery;
#[cfg(any(target_os = "windows", target_os = "macos"))]
#[cfg_attr(target_os = "windows", allow(unsafe_code))]
mod reduced_motion;
mod renderer;
#[cfg(any(test, target_arch = "wasm32"))]
mod web_appearance;
#[cfg(target_arch = "wasm32")]
mod web_clipboard;
#[cfg(target_arch = "wasm32")]
mod web_drop;
mod window;

pub use error::PlatformError;
pub use present::{PresentStats, PresentStatsHandle, RasterCoverage};
pub use renderer::{RENDERER_ENVIRONMENT, RendererChoice};
pub use window::{EventHook, FrameHook, WindowOptions};
#[cfg(not(target_os = "android"))]
pub use window::{run, run_view, run_view_with, run_with, run_with_frame_script};

#[cfg(all(feature = "hot-reload", target_os = "linux"))]
pub use hot::{HOT_BUILD_ENVIRONMENT, HOT_SOCKET_ENVIRONMENT};

/// The GPU adapter a window presents through, as plain strings.
///
/// The platform reports one through [`PresentStatsHandle::adapter`] when it
/// sets the GPU presentation path up.
#[cfg(feature = "gpu")]
pub use smudge_gpu::AdapterSummary;
