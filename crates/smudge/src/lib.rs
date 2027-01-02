//! A native Rust GUI library with a retained widget tree, fine-grained
//! reactive signals and damage-tracked repainting, built to stay fast on
//! machines without a usable GPU.
//!
//! # Quick start
//!
//! A counter: a button and a label bound to one signal. Each press writes the
//! signal, the label's text closure reruns, and the next frame repaints only
//! the label.
//!
//! ```no_run
//! # #[cfg(any(feature = "wayland", feature = "x11"))]
//! use smudge::prelude::*;
//!
//! # #[cfg(any(feature = "wayland", feature = "x11"))]
//! fn main() -> Result<(), PlatformError> {
//!     let count = RwSignal::new(0_u32);
//!     let press = count.clone();
//!     let shown = count.clone();
//!     let increment = move || press.update(|count| *count += 1);
//!
//!     run_with(
//!         WindowAttributes::new()
//!             .title("Counter")
//!             .size(Size::new(280.0, 140.0))
//!             .clear_color(Color::rgb(16, 17, 21)),
//!         move || {
//!             column()
//!                 .padding(px(24.0))
//!                 .gap(Size::new(0.0, 12.0))
//!                 .align_items(Align::Center)
//!                 .child(button("Count up").primary().on_press(increment))
//!                 .child(label(move || format!("Clicked {} times", shown.get())))
//!         },
//!         |app| app.set_color_scheme(Some(ColorScheme::Dark)),
//!     )
//! }
//! # #[cfg(not(any(feature = "wayland", feature = "x11")))]
//! # fn main() {}
//! ```
//!
//! The runnable versions of this and two larger applications live in
//! `crates/smudge/examples`. The same application also runs headless:
//! [`core::App`] takes the build closure, and its `frame` method advances it
//! one frame at a time, which is what tests and benchmarks drive.
//!
//! # The frame model
//!
//! Application state lives in signals ([`core::reactive::RwSignal`]). Styling
//! a widget with a closure, or handing a closure to [`text::label`], binds
//! that part of the widget to the signals the closure reads. A write to a
//! signal touches no widget directly. At the next `App::frame`, the rerun
//! bindings queue their updates, layout reruns for the nodes the updates
//! marked, the changed widgets regenerate their paint operations, and the
//! pipeline subtracts what stayed the same. What is left is the frame's
//! damage, the physical-pixel rectangles the frame changed, and the renderer
//! repaints exactly that onto the previous frame's pixels. A frame that
//! changes one small box rasterizes and presents one small box;
//! [`core::RepaintMode::Full`] turns the subtraction off when a
//! whole-surface redraw is wanted instead.
//!
//! # Platform support
//!
//! - **Desktop:** the CPU renderer presents through the window's buffer. With
//!   the `gpu` feature, a vello renderer draws the same display list on the
//!   GPU. Windows start on the CPU renderer either way, and
//!   `window::RendererChoice::Auto` asks for the GPU when the adapter is a
//!   real GPU, falling back to the CPU renderer on a software rasterizer.
//! - **Web:** the CPU renderer runs in a browser on `wasm32-unknown-unknown`;
//!   `crates/smudge-platform/examples/web` holds a buildable web example.
//! - **Android:** the frames are drawn through the system's canvas. `cargo smudge
//!   android` makes, packs and runs such an app.
//! - **Without a window system:** the `kms` feature shows an application on a
//!   display of Linux, and the `embed` feature runs one inside a host program.
//! - **Accessibility:** the AccessKit projection runs on the desktop and on
//!   Android, with the `a11y` feature, which is on by default. The web target
//!   has no accessibility backend in this version.
//! - **Text:** Chinese, Japanese, Thai, Lao, Khmer and Burmese break by word
//!   only with the `complex-scripts` feature, which compiles in the break
//!   dictionaries at about 3 MB per binary. Text needs a font source: a
//!   build in which the text crate gets no font feature fails to compile,
//!   whichever crate the feature is enabled on.
//! - **Hot reload:** with the `hot-reload` feature, on Linux, an application
//!   started through `window::run_view` or
//!   `window::run_view_with` under a patch builder remounts its
//!   root through the patched code after every patch, and keeps the state it
//!   passed in. Everywhere else both are plain runs.

pub mod prelude;

pub use smudge_core as core;
/// Reactive image loading, available with the `image` feature.
#[cfg(feature = "image")]
pub use smudge_image as image;
/// Creates an image that is decoded at the size it is drawn at.
///
/// The element measures as an [`image`](smudge_widgets::image()) of the natural
/// size, as soon as the header of the source was read. It asks for pixels when
/// it has a size, and for others when that size, its padding or the scale of
/// the window changes. Until those are ready it stretches the ones it has. Its
/// share in the source ends when it is unmounted.
///
/// Several elements can draw one source, each at its own size. Available with
/// the `image` feature.
///
/// ```
/// use smudge::display_image;
/// use smudge::image::load_image_display;
/// use smudge::prelude::*;
///
/// let build = || {
///     let photo = load_image_display("photo.jpg");
///     row()
///         .child(display_image(photo.clone()).width(px(96.0)))
///         .child(display_image(photo).width(px(960.0)))
/// };
/// # let _ = build;
/// ```
#[cfg(feature = "image")]
#[track_caller]
pub fn display_image(
    source: smudge_image::DisplayImage,
) -> smudge_core::element::Element<smudge_widgets::ImageView> {
    use smudge_widgets::ImageSizeExt;

    let view = std::rc::Rc::new(source.view());
    let (size, drawn) = (view.clone(), view.clone());
    smudge_widgets::image(move || view.image())
        .natural_size(move || size.natural_size())
        .on_drawn_size(move |width, height| drawn.set_drawn_size(width, height))
}

pub use smudge_text as text;
pub use smudge_widgets as widgets;

/// Hot reload helpers for applications.
///
/// [`call`](self::hot::call) runs one step of a loop on a thread the
/// application spawned itself, so the step picks up the patched code on the
/// next iteration. [`on_hot_patch`](self::hot::on_hot_patch) registers a
/// hook the window runs after it applied a patch and remounted, so an
/// application restarts the workers it created outside the build. Both are
/// for applications started through [`window::run_view`] or
/// [`window::run_view_with`] with the `hot-reload` feature on
/// Linux; everywhere else `call` runs the body and `on_hot_patch` drops the
/// hook.
pub mod hot {
    pub use smudge_core::hot::{call, on_hot_patch};
}

/// The commands an application sends to its window from a handler, the
/// window state it reads, and the pointer cursors.
///
/// This is the core's window module under a name that does not clash with
/// `window`, the windowing layer that applies the commands.
///
/// ```
/// use smudge::commands::{self, ResizeEdge};
/// use smudge::prelude::*;
///
/// let header = row()
///     .height(px(36.0))
///     .on_pointer_down(|_| commands::start_move())
///     .child(
///         panel()
///             .width(px(6.0))
///             .cursor(Cursor::Resize(ResizeEdge::East))
///             .hidden(commands::maximized)
///             .on_pointer_down(|_| commands::start_resize(ResizeEdge::East)),
///     )
///     .child(button("Close").on_press(commands::close));
/// ```
pub use smudge_core::window as commands;

/// Window creation, input and presentation, available with the `window`,
/// the `wayland` or the `x11` feature.
#[cfg(all(
    any(feature = "wayland", feature = "x11"),
    not(any(target_os = "android", target_os = "linux"))
))]
pub use smudge_platform as window;

/// Window creation, input and presentation, available with the `window`,
/// the `wayland` or the `x11` feature.
///
/// The functions here that run an app put a
/// [`window_frame`](crate::widgets::window_frame) in
/// [`WindowOptions::client_frame`](self::window::WindowOptions::client_frame)
/// if the app leaves it empty.
#[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "linux"))]
pub mod window;

#[cfg(all(
    feature = "embed",
    not(any(feature = "wayland", feature = "x11")),
    any(target_arch = "wasm32", target_os = "android")
))]
use smudge_platform as _;
/// Running an app inside a host program, such as a compositor or a game, that
/// brings the clock, the input and the pixels. Available with the `embed`
/// feature, but not on the web and on Android.
#[cfg(all(
    feature = "embed",
    not(any(target_arch = "wasm32", target_os = "android"))
))]
pub use smudge_platform::embed;

#[cfg(all(
    feature = "kms",
    not(any(feature = "wayland", feature = "x11")),
    not(target_os = "linux")
))]
use smudge_platform as _;
/// An app full screen on a display without any window system. Available with the `kms`
/// feature, on Linux.
#[cfg(all(feature = "kms", target_os = "linux"))]
pub use smudge_platform::kms;

/// Window creation, input and presentation, available with the `window`,
/// the `wayland` or the `x11` feature.
#[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "android"))]
pub mod window {
    pub use crate::files;
    pub use crate::notify;
    pub use crate::permissions;
    pub use smudge_android::{run, run_view, run_view_with, run_with};
    pub use smudge_platform::*;
}

/// What the person has to allow before an app can use it, such as the camera.
///
/// Elsewhere there is nothing to ask for beforehand, so these functions answer
/// that everything is granted, and shared code needs no `cfg`.
#[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "android"))]
pub mod permissions {
    pub use smudge_android::permissions::{open_settings, request, state};
    pub use smudge_platform::permissions::{Permission, PermissionState};
}

#[cfg(all(any(feature = "wayland", feature = "x11"), not(target_os = "android")))]
pub use smudge_platform::permissions;

/// Files that the person picks, in the dialogs of a desktop and the screens of
/// Android.
///
/// Android saves, shares and opens files, and a desktop of Linux or a BSD has the
/// dialogs of `FileDialog`. Elsewhere each request fails, so shared code needs no
/// `cfg`.
#[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "android"))]
pub mod files {
    pub use smudge_android::files::{open, save, share, share_text, supported};
    pub use smudge_platform::files::{
        DialogError, DialogResult, Export, FileDialog, FileError, OpenResult, SaveResult,
        dialogs_supported,
    };
}

#[cfg(all(any(feature = "wayland", feature = "x11"), not(target_os = "android")))]
pub use smudge_platform::files;

/// Notifications that an app posts by itself, at once or every day at a time.
///
/// Android does all of it, and a desktop of Linux or a BSD posts at once. Elsewhere
/// each request fails, so shared code needs no `cfg`.
#[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "android"))]
pub mod notify {
    pub use smudge_android::notify::{
        cancel, capabilities, channels, on_click, on_tap, schedule, send, supported,
    };
    pub use smudge_platform::notify::{
        Action, Capabilities, Channel, Click, Importance, Notification, NotifyError, Schedule,
    };
}

#[cfg(all(any(feature = "wayland", feature = "x11"), not(target_os = "android")))]
pub use smudge_platform::notify;

#[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "android"))]
pub use smudge_android::android_main;

/// What only an app on Android can do.
#[cfg(all(any(feature = "wayland", feature = "x11"), target_os = "android"))]
pub mod android {
    pub use smudge_android::{bridge, files_dir};
}

/// Lets Android start the app through its `main`. It does nothing on other
/// systems, where the binary of the app calls the same function.
///
/// Write it once in the `src/lib.rs` of an app. It takes a function without
/// arguments that returns a [`Result`]:
///
/// ```no_run
/// use smudge::prelude::*;
///
/// smudge::android_main!(main);
///
/// pub fn main() -> Result<(), PlatformError> {
///     run(WindowOptions::default(), || label("Hello"))
/// }
/// ```
///
/// On Android, `run` hands the app over to the activity and returns at once.
/// An error that `main` returns, and the message of a panic, go to Android's
/// log under the tag `smudge`.
#[cfg(all(any(feature = "wayland", feature = "x11"), not(target_os = "android")))]
#[macro_export]
macro_rules! android_main {
    ($main:path) => {};
}

// With a window the platform crate says so first.
#[cfg(all(feature = "gpu", target_os = "linux", target_feature = "crt-static"))]
compile_error!(
    "the `gpu` feature needs the graphics driver of the machine, which is a library that a static \
     program on Linux cannot load: leave out `gpu`, or build for a target with a dynamic C \
     library, such as x86_64-unknown-linux-gnu"
);

/// GPU rendering and drawing into GPU views, available with the `gpu` feature.
#[cfg(feature = "gpu")]
pub use smudge_gpu as gpu;

/// Markdown rendered from a source that grows while it shows, as a reply
/// streamed in tokens does. With the `markdown` feature.
#[cfg(feature = "markdown")]
pub use smudge_markdown as markdown;

/// Texts in several languages, and numbers, dates and times in the way of each.
/// With the `locale` feature.
#[cfg(feature = "locale")]
pub use smudge_locale as locale;

/// Devtools drawn over a running app's window. With the `devtools` feature.
#[cfg(feature = "devtools")]
pub use smudge_devtools as devtools;
