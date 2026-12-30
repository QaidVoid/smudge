//! Load image files or encoded bytes and show them as they become ready.
//!
//! Start a load inside the application, for example in its view builder or
//! an input handler. Native builds read and decode on the threads that
//! [`spawn_blocking`](smudge_core::task) shares with the app.
//! On wasm, only bytes are supported and decoding runs on the UI thread,
//! one queued image per application frame. Loads whose sources are all gone
//! are dropped without taking a frame. Results reach the view during
//! the application's frame processing.
//!
//! The default feature is `png`. Enable `jpeg`, `gif`, `webp` or `ico` to
//! load those formats. GIF, animated PNG and animated WebP play their
//! animations. Playback advances on the app clock while a mounted image
//! binding reads the source, and reduced motion shows the still image. For an
//! animated PNG that is its default image, and otherwise the first frame. An
//! ICO shows its largest image.
//! Raster loaders identify a format from its bytes, not a filename
//! extension. Enable `svg` for sized SVG loads from a file or from bytes. On
//! wasm, use bytes because local paths are unavailable.
//!
//! Each application shares a decoded image cache across its loads. Identical
//! byte loads reuse cached pixels immediately. File loads open the file on a
//! worker and reuse pixels only if its metadata matches the cached revision.
//! Concurrent loads share the decode. The cache retains up to 64 MiB of
//! decoded pixels by default. Use [`set_cache_capacity`] to change the budget.
//!
//! [`load_image_display`] keeps the source and decodes it at the sizes it is
//! drawn at, for grids of thumbnails and for photos in a window.
//!
//! `copy_image` and [`paste_image`] take an image to and from the clipboard.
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

#[cfg(any(feature = "gif", feature = "png", feature = "webp"))]
mod animation;
mod cache;
mod clipboard;
mod decode;
mod display;
#[cfg(feature = "ico")]
mod ico;
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(feature = "svg")]
mod svg;
#[cfg(any(target_arch = "wasm32", test))]
mod web;

use std::error::Error;
use std::fmt;
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Weak};

use smudge_core::channel::{UiSender, channel};
use smudge_core::element::Value;
use smudge_core::image::Image;
use smudge_core::reactive::{Owner, RwSignal, prelude::*};

use cache::{Cache, Key, Request};

pub use clipboard::paste_image;
#[cfg(feature = "png")]
pub use clipboard::{copy_image, copy_image_with_text};
pub use display::{DisplayImage, DisplayView, load_image_bytes_display, load_image_display};

#[cfg(fuzzing)]
/// Decodes bytes using preview limits, without catching panics.
pub fn fuzz_decode(bytes: &[u8]) -> Result<Image, ImageError> {
    decode::decode_preview(bytes).map(|decoded| decoded.first)
}

#[cfg(fuzzing)]
/// Decodes bytes at a step below their natural size, without catching panics.
///
/// # Panics
///
/// Panics if the header and the decode disagree on the natural size.
pub fn fuzz_display(bytes: &[u8]) {
    let size = decode::natural_size(bytes).map(|size| size.sides());
    if let Ok(decoded) = decode::decode_step(bytes, (bytes.len() % 29) as u8) {
        assert_eq!(size, Ok(decoded.first.natural_size()), "one natural size");
    }
}

const MAX_INPUT_BYTES: usize = 64 * 1024 * 1024;

#[cfg(all(fuzzing, feature = "svg"))]
/// Renders SVG input with the loader's limits, without catching panics.
pub fn fuzz_svg(bytes: &[u8]) -> Result<Image, ImageError> {
    svg::render(bytes, 32)
}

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
    /// The requested file does not exist, or the path is a symbolic link whose
    /// target is missing.
    NotFound,
    /// The file could not be opened or read, or what opened is not a regular
    /// file. On wasm, where no path can be
    /// read, use [`load_image_bytes`] or, for SVG, `load_svg_bytes`.
    Unreadable,
    /// The format is unknown, disabled, or not supported by the decoder.
    UnsupportedFormat,
    /// The data is invalid or incomplete, or a decoder panicked.
    Corrupt,
    /// The input, source dimensions, decode work or retained pixels exceed
    /// a loader limit. Full-resolution loads do not resize to fit.
    TooLarge,
    /// The requested SVG size or application scale is not positive and finite.
    InvalidSize,
    /// The load was started outside a live application scope.
    NoApp,
    /// A background worker could not accept the request. No load fails with it
    /// today, because one that finds no worker runs on the calling thread.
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
            Self::InvalidSize => "image size must be positive and finite",
            Self::NoApp => "an image load needs a running application scope",
            Self::WorkerUnavailable => "no image loading worker is available",
        })
    }
}

impl Error for ImageError {}

/// A cheap, clonable handle to a load on the application's UI thread.
///
/// Clones observe the same request. An image widget accepts a source directly
/// or through a closure that reads [`Self::image`]. The load belongs to the
/// service owner selected at the call, including during an effect rerun.
/// Cleaning up that owner stops delivery. Other loads in the same app
/// share its cache.
///
/// Clones of an animated source share its playback position. The widgets of
/// one app that display them share the timer that advances it, and each app
/// follows its own reduced motion setting. Load the image again for a source
/// that plays on its own. It still shares the decoded frames through the
/// cache.
#[derive(Clone)]
pub struct ImageSource(Option<Rc<Source>>);

struct Source {
    owner: Owner,
    state: RwSignal<Option<LoadResult>>,
    live: Weak<()>,
    #[cfg(any(feature = "gif", feature = "png", feature = "webp"))]
    position: RwSignal<usize>,
    #[cfg(any(feature = "gif", feature = "png", feature = "webp"))]
    advances: animation::Advances,
}

impl ImageSource {
    /// Reads the current state and tracks it in a reactive binding.
    /// An animated source reports its current frame without starting a
    /// timer. Returns [`ImageError::NoApp`] as a failure after the source's
    /// owner has been cleaned up.
    pub fn state(&self) -> LoadState {
        self.read(false)
    }

    fn read(&self, _play: bool) -> LoadState {
        self.0
            .as_ref()
            .filter(|source| source.live.strong_count() != 0)
            .map_or(LoadState::Failed(ImageError::NoApp), |source| {
                source.state.with(|state| match state {
                    None => LoadState::Loading,
                    Some(Ok(decoded)) => {
                        #[cfg(any(feature = "gif", feature = "png", feature = "webp"))]
                        if let Some(animation) = &decoded.animation {
                            return LoadState::Ready(animation.read(source, _play));
                        }
                        LoadState::Ready(decoded.first.clone())
                    }
                    Some(Err(error)) => LoadState::Failed(*error),
                })
            })
    }

    /// Reads and tracks the decoded image. Returns `None` while loading or
    /// after a failure. Reading an animated source in a mounted widget
    /// property binding plays the animation. If the binding skips the read,
    /// its pending frame timer can fire once. Only another read schedules
    /// the following frame. A read outside a mounted binding observes
    /// the current frame without starting a timer. Reduced motion shows
    /// the still image, which is an animated PNG's default image when it
    /// is not part of the animation and the first frame otherwise, and
    /// pauses playback in the displaying widget. A read from another app
    /// uses that app's motion setting. Outside an app the source uses the
    /// setting of the app that loaded it.
    pub fn image(&self) -> Option<Image> {
        match self.read(true) {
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
/// Opening, checking, reading and decoding the file run on background
/// workers. The source starts in [`LoadState::Loading`] even on a cache hit.
///
/// The path must lead to a regular file. The worker opens it first and then
/// checks the open file, so the file it checks is the one it reads. A target
/// that opens but is not a regular file, such as a named pipe, fails with
/// [`ImageError::Unreadable`]. A missing target, including that of a dangling
/// symbolic link, fails with [`ImageError::NotFound`].
///
/// On Unix, opening a named pipe does not wait for a writer. On other systems
/// an open can block. A blocked open or a slow read holds up a worker and
/// other queued loads and [blocking work](smudge_core::task), but not the UI
/// thread.
///
/// Pixels are reused when the path and the metadata of the open file match an
/// earlier load. On Unix the metadata is the device, inode, size,
/// modification time and change time. On other systems it is only the size and
/// modification time, so an edit that preserves both can reuse old pixels.
/// Paths are not watched or canonicalized, so load the image again to pick up
/// an edit.
///
/// On wasm, where local paths are unavailable, an in-app call reports
/// [`ImageError::Unreadable`]. A call without an application owner reports
/// [`ImageError::NoApp`].
pub fn load_image(path: impl AsRef<Path>) -> ImageSource {
    load_raster(path, LoadResolution::Full)
}

/// Starts loading a local raster image, reducing its pixel dimensions only
/// if needed to fit the 64 MiB retained pixel budget.
///
/// The preview keeps the original dimensions in [`Image::natural_size`].
/// Use [`load_image`] when you need the original pixel grid. File handling
/// and platform support are the same as for that loader.
pub fn load_image_preview(path: impl AsRef<Path>) -> ImageSource {
    load_raster(path, LoadResolution::Preview)
}

fn load_raster(path: impl AsRef<Path>, mode: LoadResolution) -> ImageSource {
    let Some((parent, root)) = Owner::app_scope() else {
        return ImageSource(None);
    };
    let source = Source::new(&parent, None);
    #[cfg(not(target_arch = "wasm32"))]
    let job = Job::File(
        app_cache(&root),
        path.as_ref().to_path_buf(),
        FileFormat::Raster(mode),
        source.waiter(),
    );
    #[cfg(target_arch = "wasm32")]
    let job = {
        let _ = (path, mode);
        Job::UnsupportedPath(source.waiter())
    };
    submit(&root, job);
    ImageSource(Some(source))
}

/// Renders a local SVG with its longest side sized in logical pixels.
///
/// The worker preserves the document's aspect ratio. The longest side is
/// rounded up after multiplying by the current application scale. A change
/// that produces a different pixel size starts a new request, sets the
/// source back to [`LoadState::Loading`], and replaces the pixels when the
/// result reaches a frame. Each pixel size has its own file cache entry.
/// A nonpositive or nonfinite size or scale fails with
/// [`ImageError::InvalidSize`]. A raster over 64 MiB of RGBA pixels or
/// over 16,384 pixels on either side fails with [`ImageError::TooLarge`].
///
/// Only uncompressed UTF-8 SVG vector artwork is supported. Text and image
/// references are not rendered. XML document types are not supported. Input
/// is limited to 4 MiB, 100,000 XML nodes and 64 levels of SVG nesting.
/// Pass a regular file as with [`load_image`]. On wasm this reports
/// [`ImageError::Unreadable`], since the browser cannot read local paths.
/// A call outside a live application reports [`ImageError::NoApp`].
///
/// ```
/// use smudge_core::style::px;
/// use smudge_image::load_svg;
/// use smudge_widgets::image;
///
/// let build = || image(load_svg("assets/save.svg", 24.0))
///     .width(px(24.0)).height(px(24.0));
/// # let _ = build;
/// ```
#[cfg(feature = "svg")]
pub fn load_svg(path: impl AsRef<Path>, size: f32) -> ImageSource {
    #[cfg(not(target_arch = "wasm32"))]
    return svg::load(path.as_ref(), size, LoadResolution::Full);
    #[cfg(target_arch = "wasm32")]
    {
        let _ = size;
        load_image(path)
    }
}

/// Renders SVG bytes with their longest side sized in logical pixels.
///
/// The bytes are the same document [`load_svg`] reads from a file, embedded
/// with `include_bytes!` or fetched by the application, and render to the
/// same pixels under the same caps: 4 MiB of input, 100,000 XML nodes, 64
/// levels of SVG nesting and 64 MiB of RGBA pixels. The size, the scale and
/// the errors are as [`load_svg`] describes. Input over 4 MiB fails with
/// [`ImageError::TooLarge`] before any hashing.
///
/// The render is cached by content, length and pixel size, so a source of
/// equal bytes at the same size is ready at once, and one at another size
/// renders again. Native rendering runs on a worker. On wasm, rendering
/// runs on the UI thread through the same queue as raster decoding, with
/// one queued image processed per application frame. SVG text and image
/// references are not rendered on either target. A call without an
/// application owner reports [`ImageError::NoApp`].
///
/// ```
/// use smudge_core::style::px;
/// use smudge_image::load_svg_bytes;
/// use smudge_widgets::image;
///
/// const ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="red"/></svg>"#;
/// let build = || image(load_svg_bytes(ICON, 24.0))
///     .width(px(24.0)).height(px(24.0));
/// # let _ = build;
/// ```
#[cfg(feature = "svg")]
pub fn load_svg_bytes(bytes: impl AsRef<[u8]> + Into<Vec<u8>>, size: f32) -> ImageSource {
    svg::load_bytes(bytes, size, LoadResolution::Full)
}

/// Renders a local SVG, reducing the raster if it exceeds the pixel budget.
///
/// The requested physical dimensions remain the image's natural size.
/// Path, size and document limits are otherwise the same as [`load_svg`].
#[cfg(feature = "svg")]
pub fn load_svg_preview(path: impl AsRef<Path>, size: f32) -> ImageSource {
    #[cfg(not(target_arch = "wasm32"))]
    return svg::load(path.as_ref(), size, LoadResolution::Preview);
    #[cfg(target_arch = "wasm32")]
    {
        let _ = size;
        load_image_preview(path)
    }
}

/// Renders SVG bytes, reducing the raster if it exceeds the pixel budget.
///
/// The requested physical dimensions remain the image's natural size.
/// Size and document limits are otherwise the same as [`load_svg_bytes`].
#[cfg(feature = "svg")]
pub fn load_svg_bytes_preview(bytes: impl AsRef<[u8]> + Into<Vec<u8>>, size: f32) -> ImageSource {
    svg::load_bytes(bytes, size, LoadResolution::Preview)
}

/// Starts loading owned encoded bytes in the current application.
///
/// Call from a view builder or handler, for example
/// `image(load_image_bytes(include_bytes!("avatar.png").as_slice()))`.
/// Bytes can come from an asset or be fetched by the application. The loader
/// hashes the entire input on the calling thread even on a cache hit. For
/// repeated use of a large asset, keep and clone its [`ImageSource`] instead.
/// A hit returns [`LoadState::Ready`] immediately. On a miss a `Vec<u8>` is
/// moved into the request, and a slice is copied before the call returns.
/// A call without an application owner reports [`ImageError::NoApp`].
///
/// Both loaders accept at most 64 MiB of encoded input, and at most 64 MiB of
/// RGBA pixels with neither dimension exceeding 16,384 pixels.
pub fn load_image_bytes(bytes: impl AsRef<[u8]> + Into<Vec<u8>>) -> ImageSource {
    load_raster_bytes(bytes, LoadResolution::Full)
}

/// Starts loading encoded raster bytes, reducing pixel dimensions if needed
/// to fit 64 MiB of retained pixels across the still or animation.
///
/// The result reports the original dimensions via [`Image::natural_size`].
/// Use [`load_image_bytes`] when you need the original pixel grid. Source
/// dimension, encoded input and transient decode limits still apply.
pub fn load_image_bytes_preview(bytes: impl AsRef<[u8]> + Into<Vec<u8>>) -> ImageSource {
    load_raster_bytes(bytes, LoadResolution::Preview)
}

fn load_raster_bytes(bytes: impl AsRef<[u8]> + Into<Vec<u8>>, mode: LoadResolution) -> ImageSource {
    let Some((parent, root)) = Owner::app_scope() else {
        return ImageSource(None);
    };
    let encoded = bytes.as_ref();
    if encoded.len() > MAX_INPUT_BYTES {
        return ImageSource(Some(Source::new(&parent, Some(Err(ImageError::TooLarge)))));
    }
    let cache = app_cache(&root);
    let key = cache.bytes_key(encoded, mode);
    if let Some(image) = cache.get(&key) {
        return ImageSource(Some(Source::new(&parent, Some(Ok(image)))));
    }
    let source = Source::new(&parent, None);
    let bytes = bytes.into();
    if let Some(image) = start_bytes(
        &cache,
        &root,
        key,
        move || bytes,
        source.waiter(),
        |cache, key, bytes| Job::Bytes(cache, key, bytes, mode),
    ) {
        source.state.set(Some(Ok(image)));
    }
    ImageSource(Some(source))
}

/// Serves the image of `key` to `waiter`, from the cache when it is there
/// and otherwise by decoding the bytes `bytes` gives in `job`. Returns the
/// image when it is ready at once, and `None` when the waiter will receive
/// the result.
fn start_bytes(
    cache: &Arc<Cache>,
    root: &Owner,
    key: Key,
    bytes: impl FnOnce() -> Vec<u8>,
    waiter: Waiter,
    job: impl FnOnce(Arc<Cache>, Key, Vec<u8>) -> Job,
) -> Option<Arc<Decoded>> {
    if let Some(image) = cache.get(&key) {
        return Some(image);
    }
    match cache.request(&key, waiter) {
        Request::Hit(image, waiter) => {
            drop(waiter);
            Some(image)
        }
        Request::Pending => None,
        Request::Decode => {
            submit(root, job(Arc::clone(cache), key, bytes()));
            None
        }
    }
}

/// Sets the current application's decoded image cache capacity in bytes.
///
/// Call in an application builder or in `App::configure`, for example
/// `app.configure(|_| smudge_image::set_cache_capacity(16 * 1024 * 1024));`.
/// Calls outside a live application have no effect. The default is 64 MiB.
/// The budget counts decoded pixels retained by the cache, not pixels held by
/// live sources or renderers. Least recently used images that no source holds
/// are discarded first. New images do not displace held entries. When an
/// image cannot fit in the cache, a live source keeps its pixels and can
/// still share them with new loads.
///
/// Lowering the capacity trims the cache at once. Images that a source holds
/// go last, and the cache stops retaining them too if the new budget requires
/// it. Their sources keep the pixels and still share them. A capacity of zero
/// keeps only this sharing and does not retain unused images.
pub fn set_cache_capacity(bytes: usize) {
    if let Some(root) = Owner::app_root() {
        app_cache(&root).set_capacity(bytes);
    }
}

fn app_cache(root: &Owner) -> Arc<Cache> {
    root.with(|| {
        root.local_context::<Arc<Cache>>().unwrap_or_else(|| {
            let cache = Arc::new(Cache::default());
            provide_context(Arc::clone(&cache));
            cache
        })
    })
}

struct Decoded {
    first: Image,
    #[cfg(any(feature = "gif", feature = "png", feature = "webp"))]
    animation: Option<animation::Animation>,
}

impl From<Image> for Decoded {
    fn from(first: Image) -> Self {
        Self {
            first,
            #[cfg(any(feature = "gif", feature = "png", feature = "webp"))]
            animation: None,
        }
    }
}

impl Decoded {
    fn bytes(&self) -> usize {
        #[cfg(any(feature = "gif", feature = "png", feature = "webp"))]
        if let Some(animation) = &self.animation {
            return animation.bytes();
        }
        self.first.pixels().len()
    }
}

type LoadResult = Result<Arc<Decoded>, ImageError>;

impl Source {
    fn new(parent: &Owner, initial: Option<LoadResult>) -> Rc<Self> {
        let owner = parent.child();
        let live = Arc::new(());
        let weak = Arc::downgrade(&live);
        let state = owner.with(|| {
            Owner::on_cleanup(move || drop(live));
            RwSignal::new(initial)
        });
        Rc::new(Self {
            #[cfg(any(feature = "gif", feature = "png", feature = "webp"))]
            position: owner.with(|| RwSignal::new(0)),
            #[cfg(any(feature = "gif", feature = "png", feature = "webp"))]
            advances: animation::Advances::default(),
            owner,
            state,
            live: weak,
        })
    }

    fn receiver(self: &Rc<Self>) -> UiSender<Delivery> {
        let weak = Rc::downgrade(self);
        self.owner.with(|| {
            channel(move |Delivery { live, result }| {
                if live.strong_count() != 0
                    && let Some(source) = weak.upgrade()
                    && source.live.strong_count() != 0
                {
                    source.state.set(Some(result));
                }
            })
        })
    }

    fn waiter(self: &Rc<Self>) -> Waiter {
        Waiter {
            send: self.receiver(),
            live: self.live.clone(),
        }
    }
}

struct Delivery {
    live: Weak<()>,
    result: LoadResult,
}

struct Waiter {
    send: UiSender<Delivery>,
    live: Weak<()>,
}

impl Waiter {
    fn is_live(&self) -> bool {
        self.live.strong_count() != 0
    }

    fn deliver(self, result: LoadResult) {
        if self.is_live() {
            let _ = self.send.send(Delivery {
                live: self.live,
                result,
            });
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum LoadResolution {
    Full,
    Preview,
}

impl LoadResolution {
    fn raster(self, bytes: &[u8]) -> Result<Decoded, ImageError> {
        match self {
            Self::Full => decode::decode(bytes),
            Self::Preview => decode::decode_preview(bytes),
        }
    }

    #[cfg(feature = "svg")]
    fn svg(self, bytes: &[u8], pixels: u32) -> Result<Decoded, ImageError> {
        match self {
            Self::Full => svg::render(bytes, pixels),
            Self::Preview => svg::render_preview(bytes, pixels),
        }
        .map(Decoded::from)
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum FileFormat {
    Raster(LoadResolution),
    #[cfg(feature = "svg")]
    Svg(u32, LoadResolution),
}

#[cfg(not(target_arch = "wasm32"))]
impl FileFormat {
    fn max_input(self) -> usize {
        match self {
            Self::Raster(_) => MAX_INPUT_BYTES,
            #[cfg(feature = "svg")]
            Self::Svg(..) => svg::MAX_INPUT_BYTES,
        }
    }

    fn decode(self, bytes: &[u8]) -> Result<Decoded, ImageError> {
        match self {
            Self::Raster(mode) => mode.raster(bytes),
            #[cfg(feature = "svg")]
            Self::Svg(pixels, mode) => mode.svg(bytes, pixels),
        }
    }
}

enum Job {
    Bytes(Arc<Cache>, Key, Vec<u8>, LoadResolution),
    #[cfg(feature = "svg")]
    SvgBytes(Arc<Cache>, Key, Vec<u8>, u32, LoadResolution),
    #[cfg(not(target_arch = "wasm32"))]
    File(Arc<Cache>, PathBuf, FileFormat, Waiter),
    #[cfg(target_arch = "wasm32")]
    UnsupportedPath(Waiter),
    #[cfg(target_arch = "wasm32")]
    Display(Box<dyn FnOnce()>, Weak<()>),
    #[cfg(test)]
    Test(
        Box<dyn FnOnce() -> Result<Decoded, ImageError> + Send>,
        Waiter,
    ),
}

impl Job {
    /// Whether a source still waits for the result. When none does, the
    /// cache forgets the load, so the job must be dropped and a later
    /// request for the same image starts over.
    fn is_live(&self) -> bool {
        match self {
            Self::Bytes(cache, key, ..) => cache.needed(key),
            #[cfg(feature = "svg")]
            Self::SvgBytes(cache, key, ..) => cache.needed(key),
            #[cfg(not(target_arch = "wasm32"))]
            Self::File(.., waiter) => waiter.is_live(),
            #[cfg(target_arch = "wasm32")]
            Self::UnsupportedPath(waiter) => waiter.is_live(),
            #[cfg(target_arch = "wasm32")]
            Self::Display(_, needed) => needed.strong_count() != 0,
            #[cfg(test)]
            Self::Test(_, waiter) => waiter.is_live(),
        }
    }

    fn run(self) {
        if !self.is_live() {
            return;
        }
        match self {
            Self::Bytes(cache, key, bytes, mode) => {
                decode_bytes(cache, key, &bytes, |bytes| mode.raster(bytes));
            }
            #[cfg(feature = "svg")]
            Self::SvgBytes(cache, key, bytes, pixels, mode) => {
                decode_bytes(cache, key, &bytes, |bytes| mode.svg(bytes, pixels));
            }
            #[cfg(not(target_arch = "wasm32"))]
            Self::File(cache, path, format, waiter) => {
                native::load_file(&cache, path, format, waiter)
            }
            #[cfg(target_arch = "wasm32")]
            Self::UnsupportedPath(waiter) => waiter.deliver(Err(ImageError::Unreadable)),
            #[cfg(target_arch = "wasm32")]
            Self::Display(work, _) => work(),
            #[cfg(test)]
            Self::Test(run, waiter) => waiter.deliver(catch_decode(run)),
        }
    }
}

fn decode_bytes(
    cache: Arc<Cache>,
    key: Key,
    bytes: &[u8],
    decode: impl FnOnce(&[u8]) -> Result<Decoded, ImageError>,
) {
    let result = catch_decode(|| decode(bytes));
    cache.finish(key, result, true);
}

fn catch_decode(run: impl FnOnce() -> Result<Decoded, ImageError>) -> LoadResult {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
        .unwrap_or(Err(ImageError::Corrupt))
        .map(Arc::new)
}

fn submit(_root: &Owner, job: Job) {
    #[cfg(not(target_arch = "wasm32"))]
    smudge_core::task::spawn_blocking(move || job.run()).detach();
    #[cfg(target_arch = "wasm32")]
    web::submit(_root, job);
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

#[cfg(all(test, feature = "svg", not(target_arch = "wasm32")))]
#[path = "svg_tests.rs"]
mod svg_tests;

#[cfg(all(test, any(feature = "gif", feature = "png", feature = "webp")))]
#[path = "animation_tests.rs"]
mod animation_tests;
