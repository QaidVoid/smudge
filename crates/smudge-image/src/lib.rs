//! Load image files or encoded bytes and show them as they become ready.
//!
//! Start a load inside the application, for example in its view builder or
//! an input handler. Native builds read and decode on a small worker pool.
//! On wasm, only bytes are supported and decoding runs on the UI thread,
//! one queued image per application frame. Results reach the view during
//! the application's frame processing.
//!
//! The default feature is `png`. Enable `jpeg` or `gif` to load those formats.
//! GIF and animated PNG show only the first image. The loaders identify a
//! format from its bytes, not a filename extension.
//!
//! # Examples
//!
//! Give the source directly to an image widget. The background shows until
//! the pixels arrive. Read [`ImageSource::state`] to show a distinct error.
//!
//! ```
//! use smudge_core::geometry::Color;
//! use smudge_core::style::px;
//! use smudge_image::{LoadState, load_image};
//! use smudge_widgets::image;
//!
//! let build = || {
//!     let source = load_image("avatar.png");
//!     let status = source.clone();
//!     image(source).width(px(64.0)).height(px(64.0)).background(move || {
//!         match status.state() {
//!             LoadState::Failed(_) => Color::rgb(126, 42, 48),
//!             _ => Color::rgb(48, 50, 56),
//!         }.into()
//!     })
//! };
//! # let _ = build;
//! ```

#![forbid(unsafe_code)]

mod decode;
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(any(target_arch = "wasm32", test))]
mod web;

use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Weak};

use smudge_core::channel::{UiSender, channel};
use smudge_core::element::Value;
use smudge_core::image::Image;
use smudge_core::reactive::{Owner, RwSignal, prelude::*};

#[cfg(fuzzing)]
/// Decodes bytes using the same limits as the loader, without catching panics.
pub fn fuzz_decode(bytes: &[u8]) -> Result<Image, ImageError> {
    decode::decode(bytes)
}

const MAX_INPUT_BYTES: usize = 64 * 1024 * 1024;

/// The current result of loading an image.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum LoadState {
    /// The request is queued, decoding, or waiting to reach the next frame.
    Loading,
    /// Decoding finished and the premultiplied pixels are available.
    Ready(Image),
    /// The request ended without producing pixels.
    Failed(ImageError),
}

/// Why a load could not produce an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImageError {
    /// The requested file does not exist.
    NotFound,
    /// The file could not be opened or read. On wasm use [`load_image_bytes`].
    Unreadable,
    /// The format is unknown, disabled, or not supported by the decoder.
    UnsupportedFormat,
    /// The data is invalid or incomplete, or a decoder panicked.
    Corrupt,
    /// The encoded input or decoded image exceeds a size limit.
    TooLarge,
    /// The load was started outside a live application scope.
    NoApp,
    /// A background worker could not accept the request.
    WorkerUnavailable,
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotFound => "image file not found",
            Self::Unreadable => "image file could not be read",
            Self::UnsupportedFormat => "unsupported image format",
            Self::Corrupt => "invalid image data",
            Self::TooLarge => "image exceeds the loader's size limits",
            Self::NoApp => "an image load needs a running application scope",
            Self::WorkerUnavailable => "no image loading worker is available",
        })
    }
}

impl Error for ImageError {}

/// A cheap, clonable handle to a load on the application's UI thread.
///
/// Clones observe the same request. An image widget accepts a source directly
/// or through a closure that reads [`Self::image`]. If the owner that started
/// the load is cleaned up before delivery, no result is applied to the source.
#[derive(Clone)]
pub struct ImageSource(Option<Rc<Source>>);

struct Source {
    owner: Owner,
    state: RwSignal<LoadState>,
    live: Arc<()>,
}

impl ImageSource {
    /// Reads the current state and tracks it in a reactive binding.
    pub fn state(&self) -> LoadState {
        self.0
            .as_ref()
            .map_or(LoadState::Failed(ImageError::NoApp), |source| {
                source.state.get()
            })
    }

    /// Reads and tracks the decoded image. Returns `None` while loading or
    /// after a failure.
    pub fn image(&self) -> Option<Image> {
        match self.state() {
            LoadState::Ready(image) => Some(image),
            _ => None,
        }
    }
}

impl From<ImageSource> for Value<Option<Image>> {
    fn from(source: ImageSource) -> Self {
        (move || source.image()).into()
    }
}

/// Starts loading a local file in the current application.
///
/// Call from a view builder or handler. See the [module example](self).
/// File reading and decoding run on background workers. On wasm, where local
/// paths are unavailable, an in-app call reports [`ImageError::Unreadable`].
/// A call without an application owner reports [`ImageError::NoApp`].
///
/// Pass paths to regular files. The loader checks the path before opening
/// it, but replacing it with a named pipe during that interval can block
/// the worker that opens it. It does not block the UI thread.
pub fn load_image(path: impl AsRef<Path>) -> ImageSource {
    start(Input::Path(path.as_ref().to_path_buf()))
}

/// Starts loading owned encoded bytes in the current application.
///
/// Call from a view builder or handler, for example
/// `image(load_image_bytes(include_bytes!("avatar.png").as_slice()))`.
/// Bytes can come from an asset or be fetched by the application. A `Vec<u8>`
/// is moved into the request. A slice is copied before the call returns.
/// A call without an application owner reports [`ImageError::NoApp`].
///
/// Both loaders accept at most 64 MiB of encoded input, and at most 64 MiB of
/// RGBA pixels with neither dimension exceeding 16,384 pixels.
pub fn load_image_bytes(bytes: impl AsRef<[u8]> + Into<Vec<u8>>) -> ImageSource {
    if bytes.as_ref().len() > MAX_INPUT_BYTES {
        return start(Input::TooLarge);
    }
    start(Input::Bytes(bytes.into()))
}

enum Input {
    Path(PathBuf),
    Bytes(Vec<u8>),
    TooLarge,
    #[cfg(test)]
    Test(Box<dyn FnOnce() -> Result<Image, ImageError> + Send>),
}

struct Job {
    input: Input,
    send: UiSender<Result<Image, ImageError>>,
    live: Weak<()>,
}

impl Job {
    fn run(self) {
        if self.live.strong_count() != 0 {
            let result = catch_decode(|| load(self.input));
            let _ = self.send.send(result);
        }
    }
}

fn catch_decode(run: impl FnOnce() -> Result<Image, ImageError>) -> Result<Image, ImageError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or(Err(ImageError::Corrupt))
}

fn load(input: Input) -> Result<Image, ImageError> {
    match input {
        Input::Bytes(bytes) => decode::decode(&bytes),
        Input::TooLarge => Err(ImageError::TooLarge),
        #[cfg(test)]
        Input::Test(run) => run(),
        Input::Path(path) => {
            #[cfg(not(target_arch = "wasm32"))]
            {
                decode::decode(&native::read_file(&path)?)
            }
            #[cfg(target_arch = "wasm32")]
            {
                drop(path);
                Err(ImageError::Unreadable)
            }
        }
    }
}

fn start(input: Input) -> ImageSource {
    let Some(root) = Owner::app_root() else {
        return ImageSource(None);
    };
    let owner = Owner::current().unwrap_or_else(|| root.clone()).child();
    let state = owner.with(|| RwSignal::new(LoadState::Loading));
    let source = Rc::new(Source {
        owner,
        state,
        live: Arc::new(()),
    });
    let weak = Rc::downgrade(&source);
    let send = source.owner.with(|| {
        channel(move |result| {
            if let Some(source) = weak.upgrade() {
                source.state.set(match result {
                    Ok(image) => LoadState::Ready(image),
                    Err(error) => LoadState::Failed(error),
                });
            }
        })
    });
    let job = Job {
        input,
        send,
        live: Arc::downgrade(&source.live),
    };
    #[cfg(not(target_arch = "wasm32"))]
    if !native::submit(job) {
        source
            .state
            .set(LoadState::Failed(ImageError::WorkerUnavailable));
    }
    #[cfg(target_arch = "wasm32")]
    web::submit(&root, job);
    ImageSource(Some(source))
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
