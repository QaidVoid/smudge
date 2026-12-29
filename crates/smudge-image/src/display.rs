//! Images that are decoded at the sizes they are drawn at.

use std::cell::{Cell, RefCell};
use std::path::Path;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::rc::{Rc, Weak as WeakRc};
use std::sync::{Arc, Weak};

use smudge_core::channel::{UiSender, channel};
use smudge_core::image::Image;
use smudge_core::reactive::{Owner, RwSignal, prelude::*};

#[cfg(all(not(target_arch = "wasm32"), not(all(test, feature = "png"))))]
use smudge_core::task::{Blocking, spawn_blocking};

use crate::cache::{Cache, Content, Key};
#[cfg(not(target_arch = "wasm32"))]
use crate::native;
use crate::{
    ImageError, ImageSource, LoadResult, LoadState, MAX_INPUT_BYTES, Source, app_cache,
    catch_decode, decode,
};

/// How often a file is read in a row that never holds still.
#[cfg(not(target_arch = "wasm32"))]
const ATTEMPTS: u8 = 8;

/// An image that is decoded at the sizes it is drawn at.
///
/// It keeps the encoded image, or the path to it, and reads the natural size
/// first, so layout waits for no pixels. Each [`view`](Self::view) is one place
/// that draws the image. It gets the pixels its size needs, never more than the
/// image has, and other ones when its size changes.
///
/// Clones are handles to the same image. It belongs to the service owner
/// selected at the call that made it, as an [`ImageSource`] does.
///
/// The facade crate's `display_image` element takes one and keeps its view.
/// See [`load_image_display`].
#[derive(Clone)]
pub struct DisplayImage(Option<Rc<Shared>>);

/// One place that draws a [`DisplayImage`], with the size it is drawn at.
///
/// Dropping it withdraws what it asked for. Each view of an animated image
/// plays on its own.
///
/// ```
/// use smudge_image::load_image_display;
/// use smudge_widgets::{ImageSizeExt, image};
///
/// let build = || {
///     let view = std::rc::Rc::new(load_image_display("photo.png").view());
///     let (size, drawn) = (view.clone(), view.clone());
///     image(move || view.image())
///         .natural_size(move || size.natural_size())
///         .on_drawn_size(move |width, height| drawn.set_drawn_size(width, height))
/// };
/// # let _ = build;
/// ```
pub struct DisplayView(Option<(Rc<Shared>, Rc<Viewer>)>);

/// Where the encoded image comes from.
#[derive(Clone)]
enum Origin {
    Bytes(Arc<Vec<u8>>),
    #[cfg(not(target_arch = "wasm32"))]
    File(PathBuf),
}

/// The content of an image and the step below its natural size to decode it at.
/// Together they tell the pixels.
type Pair = (Content, u8);

struct Shared {
    owner: Owner,
    live: Weak<()>,
    cache: Arc<Cache>,
    origin: Option<Origin>,
    /// The natural size that the newest header read told.
    natural: RwSignal<Option<(u32, u32)>>,
    error: RwSignal<Option<ImageError>>,
    /// Tells that a view shows other pixels.
    changed: RwSignal<()>,
    state: RefCell<State>,
    send: UiSender<Done>,
}

#[derive(Default)]
struct State {
    current: Option<Current>,
    /// The header read that runs.
    probe: Option<Probe>,
    /// How many header reads started since the image held still.
    attempts: u8,
    viewers: Vec<WeakRc<Viewer>>,
    /// The decodes that were handed over and have not come back, whether or not
    /// a view still needs them.
    running: Vec<Decode>,
    /// The decode each view waits to hand over, the oldest first.
    waiting: Vec<(u64, Pair)>,
    last_id: u64,
}

/// What the newest header read found.
struct Current {
    content: Content,
    size: decode::Raster,
    generation: u64,
}

struct Probe {
    generation: u64,
    /// Whether the file changed since the read was handed over.
    again: bool,
    _ticket: Option<Ticket>,
}

struct Decode {
    id: u64,
    /// The view that asked for it.
    viewer: u64,
    pair: Pair,
    ticket: Option<Ticket>,
}

struct Viewer {
    id: u64,
    pixels: ImageSource,
    drawn: Cell<Option<(u32, u32)>>,
    wanted: Cell<Option<Pair>>,
    shown: Cell<Option<Pair>>,
}

/// What a worker sends back. The outcome is `None` when the file changed while
/// it was read.
enum Done {
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    Probe(u64, Result<Option<(Content, decode::Raster)>, ImageError>),
    Decode(u64, Option<(Content, LoadResult)>),
}

impl State {
    fn next_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    fn live(&self) -> Vec<Rc<Viewer>> {
        self.viewers.iter().filter_map(WeakRc::upgrade).collect()
    }
}

/// Loads a local raster image at the sizes it is drawn at.
///
/// A grid of thumbnails holds thumbnails, and a photo that fills the window
/// holds as many pixels as the window shows. See [`DisplayImage`]. File
/// handling, limits and formats are those of
/// [`load_image_preview`](crate::load_image_preview), and so is the
/// 64 MiB budget for the pixels of one size.
///
/// The file is read again for each size, which holds up no frame. If it was
/// replaced in the meantime, all views change to the new content, each in one
/// step with its natural size. A file that never holds still fails with
/// [`ImageError::Unreadable`] after eight attempts, keeps its last pixels, and is
/// tried again when a view changes its size.
///
/// ```
/// use smudge_image::{LoadState, load_image_display};
///
/// let build = || {
///     let photo = load_image_display("photo.png");
///     let failed = move || matches!(photo.state(), LoadState::Failed(_));
/// };
/// # let _ = build;
/// ```
pub fn load_image_display(path: impl AsRef<Path>) -> DisplayImage {
    #[cfg(not(target_arch = "wasm32"))]
    let start = Ok((Origin::File(path.as_ref().to_path_buf()), None));
    #[cfg(target_arch = "wasm32")]
    let start = {
        let _ = path;
        Err(ImageError::Unreadable)
    };
    DisplayImage::start(|_| start)
}

/// Loads encoded raster bytes at the sizes they are drawn at.
///
/// It keeps the encoded bytes as long as the image lives, to decode them again
/// for another size. The natural size is known when the call returns. Otherwise
/// it is the same as [`load_image_display`], and the bytes and limits are those
/// of [`load_image_bytes_preview`](crate::load_image_bytes_preview).
///
/// ```
/// use smudge_image::load_image_bytes_display;
///
/// let build = |bytes: Vec<u8>| load_image_bytes_display(bytes).natural_size();
/// # let _ = build;
/// ```
pub fn load_image_bytes_display(bytes: impl AsRef<[u8]> + Into<Vec<u8>>) -> DisplayImage {
    DisplayImage::start(|cache| {
        let encoded = bytes.as_ref();
        if encoded.len() > MAX_INPUT_BYTES {
            return Err(ImageError::TooLarge);
        }
        let size = decode::natural_size(encoded)?;
        let content = Content::Bytes(cache.hash(encoded), encoded.len());
        Ok((Origin::Bytes(Arc::new(bytes.into())), Some((content, size))))
    })
}

impl DisplayImage {
    fn start(
        origin: impl FnOnce(&Cache) -> Result<(Origin, Option<(Content, decode::Raster)>), ImageError>,
    ) -> DisplayImage {
        let Some((parent, root)) = Owner::app_scope() else {
            return DisplayImage(None);
        };
        let cache = app_cache(&root);
        let (origin, known, error) = match origin(&cache) {
            Ok((origin, known)) => (Some(origin), known, None),
            Err(error) => (None, None, Some(error)),
        };
        let owner = parent.child();
        let live = Arc::new(());
        let shared = Rc::new_cyclic(|weak: &WeakRc<Shared>| {
            let weak = weak.clone();
            let alive = Arc::downgrade(&live);
            owner.with(|| Shared {
                owner: owner.clone(),
                live: alive,
                cache,
                origin,
                natural: RwSignal::new(known.as_ref().map(|(_, size)| size.sides())),
                error: RwSignal::new(error),
                changed: RwSignal::new(()),
                state: RefCell::new(State {
                    current: known.map(|(content, size)| Current {
                        content,
                        size,
                        generation: 0,
                    }),
                    ..State::default()
                }),
                send: channel(move |done| {
                    if let Some(shared) = weak.upgrade().filter(|shared| shared.is_live()) {
                        shared.finish(done);
                    }
                }),
            })
        });
        owner.with(|| Owner::on_cleanup(move || drop(live)));
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(Origin::File(_)) = shared.origin {
            shared.probe();
        }
        DisplayImage(Some(shared))
    }

    fn shared(&self) -> Option<&Rc<Shared>> {
        self.0.as_ref().filter(|shared| shared.is_live())
    }

    /// Reads and tracks the size of the image in pixels, or `None` until its
    /// header was read.
    pub fn natural_size(&self) -> Option<(u32, u32)> {
        self.shared()?.natural.get()
    }

    /// Reads and tracks what became of the image. It is
    /// [`LoadState::Loading`] until a view shows it, and then has the largest
    /// pixels that a view shows. After a failure the views keep the pixels they
    /// have.
    pub fn state(&self) -> LoadState {
        let Some(shared) = self.shared() else {
            return LoadState::Failed(ImageError::NoApp);
        };
        shared.changed.with(|_| ());
        if let Some(error) = shared.error.get() {
            return LoadState::Failed(error);
        }
        let viewers = shared.state.borrow().live();
        let shown = viewers.iter().filter_map(|viewer| viewer.decoded());
        shown
            .max_by_key(|image| image.pixels().len())
            .map_or(LoadState::Loading, LoadState::Ready)
    }

    /// Creates a place that draws the image. It asks for no pixels until
    /// [`DisplayView::set_drawn_size`] tells how many it needs.
    pub fn view(&self) -> DisplayView {
        DisplayView(self.shared().map(|shared| {
            let mut state = shared.state.borrow_mut();
            let viewer = Rc::new(Viewer {
                id: state.next_id(),
                pixels: ImageSource(Some(Source::new(&shared.owner, None))),
                drawn: Cell::new(None),
                wanted: Cell::new(None),
                shown: Cell::new(None),
            });
            state.viewers.push(Rc::downgrade(&viewer));
            (Rc::clone(shared), viewer)
        }))
    }
}

impl DisplayView {
    fn live(&self) -> Option<&(Rc<Shared>, Rc<Viewer>)> {
        self.0.as_ref().filter(|(shared, _)| shared.is_live())
    }

    /// Tells how many physical pixels the image is drawn over. The view keeps
    /// what it shows until the pixels for this size are ready. A size of zero
    /// changes nothing.
    pub fn set_drawn_size(&self, width: u32, height: u32) {
        let Some((shared, viewer)) = self.live() else {
            return;
        };
        if width == 0
            || height == 0
            || viewer.drawn.replace(Some((width, height))) == Some((width, height))
        {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if matches!(shared.origin, Some(Origin::File(_))) && shared.error.read(Option::is_some) {
            shared.state.borrow_mut().attempts = 0;
            shared.probe();
            return;
        }
        shared.want(viewer);
        shared.pump();
    }

    /// Reads and tracks the best pixels for the size of the view so far, or
    /// `None` before the first ones are ready. An animation plays as with
    /// [`ImageSource::image`], and other pixels keep its frame.
    pub fn image(&self) -> Option<Image> {
        self.live()?.1.pixels.image()
    }

    /// Reads and tracks the natural size of the content that the view shows.
    /// It changes together with [`image`](Self::image). Before the first pixels
    /// it is that of the source.
    pub fn natural_size(&self) -> Option<(u32, u32)> {
        let (shared, viewer) = self.live()?;
        match viewer.decoded() {
            Some(image) => Some(image.natural_size()),
            None => shared.natural.get(),
        }
    }
}

impl Drop for DisplayView {
    fn drop(&mut self) {
        let Some((shared, viewer)) = self.0.take() else {
            return;
        };
        {
            let mut state = shared.state.borrow_mut();
            state
                .viewers
                .retain(|other| other.as_ptr() != Rc::as_ptr(&viewer));
            state.waiting.retain(|(id, _)| *id != viewer.id);
        }
        if shared.is_live() {
            shared.pump();
        }
    }
}

impl Viewer {
    /// Reads the still image of what the view shows.
    fn decoded(&self) -> Option<Image> {
        let source = self.pixels.0.as_ref()?;
        if source.live.strong_count() == 0 {
            return None;
        }
        source.state.with(|state| match state {
            Some(Ok(decoded)) => Some(decoded.first.clone()),
            _ => None,
        })
    }

    fn show(&self, pair: Pair, decoded: Arc<crate::Decoded>) {
        let Some(source) = &self.pixels.0 else { return };
        let shown = self.shown.replace(Some(pair));
        #[cfg(any(feature = "gif", feature = "png", feature = "webp"))]
        if shown.is_some_and(|(content, _)| content != pair.0) {
            source.position.set(0);
        }
        #[cfg(not(any(feature = "gif", feature = "png", feature = "webp")))]
        let _ = shown;
        source.state.set(Some(Ok(decoded)));
    }
}

impl Shared {
    fn is_live(&self) -> bool {
        self.live.strong_count() != 0
    }

    /// Moves what `viewer` asks for to the current content and its size.
    fn want(&self, viewer: &Viewer) {
        let Some((width, height)) = viewer.drawn.get() else {
            return;
        };
        let pair = self.state.borrow().current.as_ref().map(|current| {
            let step = current.size.step_for(width, height);
            (current.content, step)
        });
        if viewer.wanted.replace(pair) == pair {
            return;
        }
        self.state
            .borrow_mut()
            .waiting
            .retain(|(id, _)| *id != viewer.id);
        let Some(pair) = pair.filter(|pair| viewer.shown.get() != Some(*pair)) else {
            return;
        };
        if let Some(decoded) = self.cache.get(&Key::Display(pair)) {
            self.state.borrow_mut().attempts = 0;
            viewer.show(pair, decoded);
            self.changed.set(());
        } else {
            self.state.borrow_mut().waiting.push((viewer.id, pair));
        }
    }

    /// Takes back decodes that nothing needs, and hands over the ones there is
    /// room for: one for each view, and no more than there are views.
    fn pump(self: &Rc<Self>) {
        let mut state = self.state.borrow_mut();
        let viewers = state.live();
        state.running.retain_mut(|decode| {
            let wanted = |viewer: &Rc<Viewer>| viewer.wanted.get() == Some(decode.pair);
            if viewers.iter().any(wanted) {
                return true;
            }
            decode.ticket = decode
                .ticket
                .take()
                .and_then(|ticket| ticket.cancel().err());
            decode.ticket.is_some()
        });
        loop {
            let State {
                running, waiting, ..
            } = &mut *state;
            waiting.retain(|(_, pair)| running.iter().all(|decode| decode.pair != *pair));
            if running.len() >= viewers.len() {
                return;
            }
            let free = |(id, _): &(u64, Pair)| running.iter().all(|decode| decode.viewer != *id);
            let Some(at) = waiting.iter().position(free) else {
                return;
            };
            let (viewer, pair) = waiting.remove(at);
            let id = state.next_id();
            let ticket = self.decode(id, &pair);
            state.running.push(Decode {
                id,
                viewer,
                pair,
                ticket: Some(ticket),
            });
        }
    }

    fn decode(&self, id: u64, (content, step): &Pair) -> Ticket {
        let (send, cache, content, step) =
            (self.send.clone(), Arc::clone(&self.cache), *content, *step);
        let origin = self.origin.clone();
        self.hand_over(move || {
            let found = origin.and_then(|origin| match origin {
                Origin::Bytes(bytes) => Some((content, bytes)),
                #[cfg(not(target_arch = "wasm32"))]
                Origin::File(path) => {
                    let read = native::read_display(&cache, path, false);
                    let read = read.ok().flatten()?;
                    Some((read.content, Arc::new(read.bytes)))
                }
            });
            #[cfg(target_arch = "wasm32")]
            let _ = &cache;
            let done = found.map(|(content, bytes)| {
                (content, catch_decode(|| decode::decode_step(&bytes, step)))
            });
            let _ = send.send(Done::Decode(id, done));
        })
    }

    /// Reads the header of the file, unless such a read is still on its way.
    /// Only this changes the current content.
    #[cfg(not(target_arch = "wasm32"))]
    fn probe(&self) {
        let Some(Origin::File(path)) = &self.origin else {
            return;
        };
        let mut state = self.state.borrow_mut();
        if let Some(probe) = &mut state.probe {
            probe.again = true;
            return;
        }
        if state.attempts == ATTEMPTS {
            drop(state);
            self.fail(ImageError::Unreadable);
            return;
        }
        state.attempts += 1;
        let generation = state.next_id();
        let (send, cache, path) = (self.send.clone(), Arc::clone(&self.cache), path.clone());
        let ticket = self.hand_over(move || {
            let read = native::read_display(&cache, path, true);
            let found = read.map(|read| read.and_then(|read| Some((read.content, read.size?))));
            let _ = send.send(Done::Probe(generation, found));
        });
        state.probe = Some(Probe {
            generation,
            again: false,
            _ticket: Some(ticket),
        });
    }

    #[cfg(target_arch = "wasm32")]
    fn probe(&self) {}

    /// Reports `error`. The next size that a view asks for starts over.
    fn fail(&self, error: ImageError) {
        let viewers = self.state.borrow().live();
        for viewer in viewers {
            viewer.wanted.take();
            viewer.drawn.take();
        }
        self.state.borrow_mut().waiting.clear();
        self.error.set(Some(error));
    }

    fn finish(self: &Rc<Self>, done: Done) {
        match done {
            Done::Probe(generation, found) => self.probed(generation, found),
            Done::Decode(id, done) => self.decoded(id, done),
        }
        self.pump();
    }

    fn probed(
        &self,
        generation: u64,
        found: Result<Option<(Content, decode::Raster)>, ImageError>,
    ) {
        let again = {
            let mut state = self.state.borrow_mut();
            let own = state.probe.take_if(|probe| probe.generation == generation);
            own.is_some_and(|probe| probe.again)
        };
        let again = match found {
            Ok(Some((content, size))) => {
                self.adopt(generation, content, size);
                again
            }
            Ok(None) => true,
            Err(error) => {
                if !again {
                    self.fail(error);
                }
                again
            }
        };
        if again {
            self.probe();
        }
    }

    fn adopt(&self, generation: u64, content: Content, size: decode::Raster) {
        let viewers = {
            let mut state = self.state.borrow_mut();
            let known = state.current.as_ref();
            if known.is_some_and(|known| known.generation >= generation) {
                return;
            }
            state.current = Some(Current {
                content,
                size,
                generation,
            });
            state.live()
        };
        self.natural.set(Some(size.sides()));
        self.error.set(None);
        for viewer in viewers {
            viewer.wanted.take();
            self.want(&viewer);
        }
    }

    fn decoded(&self, id: u64, done: Option<(Content, LoadResult)>) {
        let (decode, viewers, is_current) = {
            let mut state = self.state.borrow_mut();
            let Some(at) = state.running.iter().position(|decode| decode.id == id) else {
                return;
            };
            let decode = state.running.remove(at);
            let is_current = state
                .current
                .as_ref()
                .zip(done.as_ref())
                .is_some_and(|(current, (content, _))| current.content == *content);
            (decode, state.live(), is_current)
        };
        let Some((content, result)) = done.filter(|_| is_current) else {
            self.probe();
            return;
        };
        let pair = (content, decode.pair.1);
        let wanted = |viewer: &Rc<Viewer>| viewer.wanted.get() == Some(pair);
        let mut viewers = viewers.into_iter().filter(wanted).peekable();
        if viewers.peek().is_none() {
            return;
        }
        match result {
            Ok(decoded) => {
                self.state.borrow_mut().attempts = 0;
                let decoded = self.cache.keep(Key::Display(pair), decoded);
                let mut others = Vec::new();
                for viewer in viewers {
                    viewer.show(pair, Arc::clone(&decoded));
                    others.push(viewer.id);
                }
                self.state
                    .borrow_mut()
                    .waiting
                    .retain(|(id, _)| !others.contains(id));
                if self.error.read(Option::is_some) {
                    self.error.set(None);
                }
                self.changed.set(());
            }
            Err(error) => self.error.set(Some(error)),
        }
    }

    #[cfg(all(not(target_arch = "wasm32"), not(all(test, feature = "png"))))]
    fn hand_over(&self, work: impl FnOnce() + Send + 'static) -> Ticket {
        Ticket(spawn_blocking(work))
    }

    #[cfg(target_arch = "wasm32")]
    fn hand_over(&self, work: impl FnOnce() + Send + 'static) -> Ticket {
        let alive = Arc::new(());
        let job = crate::Job::Display(Box::new(work), Arc::downgrade(&alive));
        self.owner.with(|| {
            if let Some(root) = Owner::app_root() {
                crate::submit(&root, job);
            }
        });
        Ticket(alive)
    }

    #[cfg(all(not(target_arch = "wasm32"), test, feature = "png"))]
    fn hand_over(&self, work: impl FnOnce() + Send + 'static) -> Ticket {
        tests::hand_over(Box::new(work))
    }
}

/// Work that was handed over. Dropping it takes back what has not started.
#[cfg(all(not(target_arch = "wasm32"), not(all(test, feature = "png"))))]
struct Ticket(Blocking<()>);

#[cfg(target_arch = "wasm32")]
struct Ticket(#[allow(dead_code)] Arc<()>);

#[cfg(all(not(target_arch = "wasm32"), test, feature = "png"))]
use tests::Ticket;

#[cfg(not(all(test, feature = "png")))]
impl Ticket {
    /// Takes the work back, or gives the ticket back when it has started.
    fn cancel(self) -> Result<(), Ticket> {
        #[cfg(not(target_arch = "wasm32"))]
        return self.0.try_cancel().map_err(Ticket);
        #[cfg(target_arch = "wasm32")]
        Ok(())
    }
}

#[cfg(all(test, feature = "png"))]
pub(super) use tests::{before_lookup, is_weak};

#[cfg(all(test, feature = "png"))]
#[path = "display_tests.rs"]
mod tests;
