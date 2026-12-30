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
//! The `window` feature, on by default, holds all of that. Without it the
//! crate links no window system, and an app runs in a host program through the
//! `embed` module or in a window of another crate through [`backend`]. On Linux
//! and the BSDs it stands for the `wayland` and the `x11` feature. One of them
//! alone opens its windows on that window system only. Elsewhere each of the three is the same.
//!
//! With the `kms` feature an app shows on a display of Linux without any window system.
//!
//! On Android the crate builds without a windowing library, a clipboard, an
//! accessibility adapter or desktop styles. Another crate provides the window
//! there, through the `backend` module, so the functions that open one and the
//! `handle` module do not exist.
//!
//! Its only unsafe code is the hot reload receiver, compiled with the
//! `hot-reload` feature on Linux, which loads the patch libraries a patch
//! builder sends, the one system call that reads the reduced-motion
//! setting on Windows, and the one foreign-display call of the Wayland
//! drag-and-drop client on the BSDs, which adopts the display the windowing
//! library owns because a file drop reaches no other connection, and the lines that
//! lend a window's Wayland surface or the number of an X11 window to a dialog
//! library, because its handle types can be made only with unsafe code, and the
//! three calls on macOS that hand a frame with alpha to a layer of the window.
//! Every other build forbids unsafe code.

#![cfg_attr(
    not(any(
        all(feature = "hot-reload", feature = "_window", target_os = "linux"),
        all(feature = "_window", any(target_os = "windows", target_os = "macos")),
        all(feature = "x11", not(feature = "gpu"), target_os = "linux"),
        all(feature = "wayland", feature = "gpu", target_os = "linux"),
        all(
            feature = "wayland",
            unix,
            not(any(
                target_os = "linux",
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
        all(feature = "hot-reload", feature = "_window", target_os = "linux"),
        all(feature = "_window", any(target_os = "windows", target_os = "macos")),
        all(feature = "x11", not(feature = "gpu"), target_os = "linux"),
        all(feature = "wayland", feature = "gpu", target_os = "linux"),
        all(
            feature = "wayland",
            unix,
            not(any(
                target_os = "linux",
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
#[cfg(all(target_arch = "wasm32", not(feature = "_window")))]
compile_error!(
    "smudge-platform needs its `window` feature on the web, where no other crate provides a window"
);

#[cfg(all(target_arch = "wasm32", feature = "headless-cli"))]
compile_error!(
    "the `headless-cli` feature of smudge-platform has no effect on the web, where a page has no environment to read"
);

#[cfg(all(feature = "gpu", target_os = "linux", target_feature = "crt-static"))]
compile_error!(
    "the `gpu` feature needs the graphics driver of the machine, which is a library that a static \
     program on Linux cannot load: leave out `gpu`, and the CPU renderer draws every window, or \
     build for a target with a dynamic C library, such as x86_64-unknown-linux-gnu"
);

#[cfg(all(
    feature = "hot-reload",
    target_os = "linux",
    target_feature = "crt-static"
))]
compile_error!(
    "the `hot-reload` feature loads each patch as a library, which a static program on Linux \
     cannot do: leave out `hot-reload` and `dev`, which are for development, or build for a \
     target with a dynamic C library, such as x86_64-unknown-linux-gnu"
);

#[cfg(target_arch = "wasm32")]
#[expect(unreachable_pub, reason = "no other crate provides a window there")]
mod backend;
#[cfg(not(target_arch = "wasm32"))]
pub mod backend;
#[cfg(all(feature = "_window", target_os = "linux"))]
mod bell;
#[cfg(any(
    all(
        feature = "_window",
        unix,
        not(any(
            target_os = "redox",
            target_family = "wasm",
            target_os = "android",
            target_os = "ios",
            target_os = "macos"
        ))
    ),
    all(feature = "kms", target_os = "linux")
))]
#[cfg_attr(
    not(feature = "_window"),
    expect(
        dead_code,
        reason = "a display without a desktop has no settings to follow"
    )
)]
mod bus;
#[cfg(all(
    feature = "_window",
    not(any(target_arch = "wasm32", target_os = "android")),
    any(feature = "wayland", not(target_os = "linux"))
))]
mod clipboard;
#[cfg(any(
    all(
        feature = "_window",
        unix,
        not(any(
            target_os = "redox",
            target_family = "wasm",
            target_os = "android",
            target_os = "ios",
            target_os = "macos"
        ))
    ),
    all(feature = "kms", target_os = "linux")
))]
#[cfg_attr(
    not(feature = "_window"),
    expect(
        dead_code,
        reason = "a display without a desktop has no settings to follow"
    )
)]
mod color_scheme;
mod cover;
#[cfg(all(
    any(feature = "wayland", feature = "x11", feature = "kms"),
    target_os = "linux"
))]
mod cursor_theme;
#[cfg(all(
    feature = "_window",
    not(any(target_family = "wasm", target_os = "android"))
))]
mod desktop_theme;
#[cfg(feature = "_devtools")]
mod devtools;
#[cfg(any(
    all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    ),
    all(feature = "x11", target_os = "linux"),
    all(
        feature = "wayland",
        unix,
        not(any(
            target_os = "redox",
            target_family = "wasm",
            target_os = "android",
            target_os = "ios",
            target_os = "macos"
        ))
    )
))]
mod drag_out;
mod driver;
#[cfg(all(
    feature = "embed",
    not(any(target_arch = "wasm32", target_os = "android"))
))]
pub mod embed;
mod error;
#[cfg(all(
    feature = "_window",
    not(target_os = "android"),
    any(all(test, not(target_env = "musl")), not(target_os = "linux"))
))]
mod events;
#[cfg(all(
    feature = "_window",
    not(any(target_arch = "wasm32", target_os = "android")),
    any(all(test, not(target_env = "musl")), not(target_os = "linux"))
))]
mod file_drag;
#[cfg(all(
    any(feature = "_window", feature = "embed"),
    not(any(target_arch = "wasm32", target_os = "android"))
))]
mod file_uri;
pub mod files;
#[cfg(feature = "gpu")]
#[cfg_attr(
    not(all(feature = "_window", not(target_os = "android"))),
    expect(
        dead_code,
        reason = "no window there presents through the GPU renderer"
    )
)]
mod gpu;
#[cfg(all(feature = "_window", not(target_os = "android")))]
pub mod handle;
#[cfg(all(
    feature = "headless-cli",
    feature = "_window",
    not(any(target_arch = "wasm32", target_os = "android"))
))]
mod headless_cli;
#[cfg(all(
    feature = "_window",
    not(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))
))]
mod instance;
#[cfg(all(
    any(feature = "wayland", feature = "x11", feature = "kms"),
    target_os = "linux"
))]
mod keymap;
#[cfg(any(
    all(
        any(feature = "wayland", feature = "x11", feature = "kms"),
        target_os = "linux"
    ),
    all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    )
))]
mod keysym;
#[cfg(all(feature = "kms", target_os = "linux"))]
pub mod kms;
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
#[cfg_attr(
    not(target_os = "linux"),
    allow(
        unsafe_code,
        reason = "The compositor sends selection and drag events to the window's existing display connection."
    )
)]
#[cfg_attr(
    not(target_os = "linux"),
    expect(dead_code, reason = "the windowing library runs the drags there")
)]
mod wayland_data_device;
// Loading a patch library and calling the patched view are unsafe by nature,
// and the receiver is the one module that does either.
#[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
#[allow(unsafe_code)]
mod hot;
// The presentation library drops the alpha of the pixels on macOS.
#[cfg(all(feature = "_window", target_os = "macos"))]
#[allow(unsafe_code)]
mod layer_present;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod locale;
pub mod notify;
pub mod permissions;
#[cfg_attr(
    not(all(feature = "_window", not(target_os = "android"))),
    allow(
        dead_code,
        unused_variables,
        reason = "a window from another crate brings its own presenter"
    )
)]
mod present;
#[cfg(all(
    target_os = "linux",
    any(feature = "wayland", all(feature = "x11", not(feature = "gpu")))
))]
#[cfg_attr(
    any(feature = "gpu", feature = "x11"),
    allow(
        unsafe_code,
        reason = "a handle can be made from a pointer or a number only with unsafe code"
    )
)]
mod raw_handle;
// Windows answers the reduced-motion setting only through a system call.
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
mod a11y_actions;
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
mod a11y_delivery;
#[cfg(any(
    all(
        feature = "embed",
        unix,
        not(any(target_family = "wasm", target_os = "android"))
    ),
    all(feature = "x11", target_os = "linux"),
    all(
        feature = "wayland",
        unix,
        not(any(
            target_os = "redox",
            target_family = "wasm",
            target_os = "android",
            target_os = "ios",
            target_os = "macos"
        ))
    )
))]
#[cfg_attr(
    not(any(
        all(feature = "x11", target_os = "linux"),
        all(
            feature = "wayland",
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
    expect(
        dead_code,
        reason = "a host program needs the names of the types alone"
    )
)]
mod exchange;
#[cfg(all(feature = "_window", target_os = "linux"))]
mod icon;
#[cfg(all(
    feature = "a11y",
    any(feature = "wayland", feature = "x11"),
    target_os = "linux"
))]
mod reader;
#[cfg(all(feature = "_window", any(target_os = "windows", target_os = "macos")))]
#[cfg_attr(target_os = "windows", allow(unsafe_code))]
mod reduced_motion;
mod renderer;
#[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "linux"))]
mod rhythm;
#[cfg(all(
    test,
    target_os = "linux",
    any(feature = "x11", all(feature = "wayland", feature = "gpu"))
))]
mod sealed;
#[cfg(any(
    all(feature = "wayland", target_os = "linux"),
    all(
        feature = "embed",
        not(any(target_arch = "wasm32", target_os = "android"))
    )
))]
mod secret;
#[cfg(all(feature = "_window", target_os = "linux"))]
mod shm;
#[cfg(all(feature = "wayland", target_os = "linux"))]
pub mod wayland;
#[cfg(any(test, target_arch = "wasm32"))]
mod web_appearance;
#[cfg(target_arch = "wasm32")]
mod web_clipboard;
#[cfg(target_arch = "wasm32")]
mod web_drop;
mod window;
#[cfg(all(feature = "x11", target_os = "linux"))]
mod x11;

pub use error::{BackendError, PlatformError};
#[cfg(all(
    feature = "_window",
    not(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))
))]
pub use instance::{Instance, InstanceError, InstanceGuard, single_instance};
pub use present::{PresentStats, PresentStatsHandle, RasterCoverage};
pub use renderer::{RENDERER_ENVIRONMENT, RendererChoice};
pub use window::{ClientFrame, EventHook, FrameHook, RunUntil, WindowOptions};
#[cfg(all(any(feature = "wayland", feature = "x11"), not(target_os = "android")))]
pub use window::{draws_frames, run, run_view, run_view_with, run_with, run_with_frame_script};

#[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
pub use hot::{HOT_BUILD_ENVIRONMENT, HOT_SOCKET_ENVIRONMENT};

#[cfg(all(
    fuzzing,
    feature = "headless-cli",
    feature = "_window",
    not(any(target_arch = "wasm32", target_os = "android"))
))]
/// Reads `input` as the environment and the script of a run without a window.
pub fn fuzz_headless(input: &str) {
    headless_cli::fuzz(input);
}

/// The GPU adapter a window presents through, as plain strings.
///
/// The platform reports one through [`PresentStatsHandle::adapter`] when it
/// sets the GPU presentation path up.
#[cfg(feature = "gpu")]
pub use smudge_gpu::AdapterSummary;
