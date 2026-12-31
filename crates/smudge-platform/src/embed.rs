//! An app inside a host program, such as a compositor, a game or a plugin.
//!
//! The host owns the clock, the input, the places of the surfaces and the
//! pixels. [`Embedded`] owns the app and says what it needs. It opens no
//! window and no connection and never reads the environment. It keeps no
//! thread of its own, and the only calls that take long are the frames. A frame
//! that repaints 500,000 physical pixels or more is drawn by up to four
//! threads, which end before [`Embedded::render_cpu`] returns.
//!
//! A host goes round this loop:
//!
//! 1. It hands over the input with [`Embedded::handle_event`].
//! 2. It lets the app catch up with [`Embedded::advance`].
//! 3. It carries out what [`Embedded::take_requests`] returns.
//! 4. It draws each surface that [`Embedded::needs_render`] names, whenever
//!    the display of that surface takes a frame, with
//!    [`Embedded::render_cpu`], and says with [`Embedded::presented`] whether
//!    the frame was shown.
//! 5. It sleeps until [`Embedded::wants_advance`], until the function given to
//!    [`Embedded::set_waker`] is called, or until the display of a surface that
//!    needs a frame refreshes.
//!
//! A panic in the app's code passes through the call of the host that ran it.
//! The app is over then, and [`Embedded::has_panicked`] says so. A host that
//! catches the panic can go on calling: nothing of the app runs any more, and
//! nothing is drawn. It drops the [`Embedded`] and can start another one on the
//! same thread.
//!
//! ```
//! use std::time::Instant;
//!
//! use smudge_core::geometry::Size;
//! use smudge_core::widget::panel;
//! use smudge_core::window::WindowAttributes;
//! use smudge_platform::embed::{
//!     Embedded, HostRequest, PixelFormat, PixelTarget, Presentation,
//! };
//!
//! let mut app = Embedded::new(Instant::now, [], WindowAttributes::new(), panel);
//! let mut pixels = vec![0; 200 * 100 * 4];
//! for request in app.take_requests() {
//!     let HostRequest::OpenSurface { surface, .. } = request else {
//!         continue;
//!     };
//!     app.configure(surface, Size::new(100.0, 50.0), 2.0);
//!     let frame = app.render_cpu(
//!         surface,
//!         &mut PixelTarget {
//!             pixels: &mut pixels,
//!             width: 200,
//!             height: 100,
//!             stride: 800,
//!             format: PixelFormat::Xrgb8888,
//!             age: 0,
//!         },
//!     )?;
//!     let token = frame.token;
//!     app.presented(token, Presentation::Shown);
//! }
//! # Ok::<(), smudge_platform::embed::EmbedError>(())
//! ```

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use smudge_core::app::{App, FrameOutput};
use smudge_core::clipboard::Clipboard;
#[cfg(feature = "gpu")]
use smudge_core::diagnostics::warn;
use smudge_core::editor::EditorKey;
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Point, Size};
use smudge_core::image::Image;
use smudge_core::input::{InputEvent, PointerKind};
use smudge_core::timer::VirtualClock;
use smudge_core::window::{
    Capability, Cursor, PopupPlace, SurfaceError, SurfaceId, SurfaceState, WindowAttributes,
    WindowCommand, WindowHandle, WindowState,
};
use smudge_cpu::PixelRenderer;
#[cfg(feature = "gpu")]
use smudge_gpu::{GpuDevice, GpuError, wgpu};

use crate::backend::embedded::{EmbeddedWindow, Host};
use crate::backend::{Backend, BackendEvent, Waker};
use crate::driver::{Driver, Setup, earliest, usable};
use crate::present::{Attempt, PresentStats, PresentedFrame, Presenter, RasterDraw};
use crate::renderer::RendererChoice;
use crate::window::{RunUntil, WindowOptions};

mod drag;
mod keysym;
pub(crate) mod target;
pub(crate) mod text_input;

#[cfg(feature = "a11y")]
pub use accesskit;
#[cfg(unix)]
pub use drag::dropped_files;
pub use drag::{HostDrag, HostDragIcon};
pub use keysym::key_from_keysym;
use target::Frames;
pub use target::{BadTarget, FrameToken, PixelFormat, PixelTarget, Presentation, Rendered};
use text_input::News;
pub use text_input::{HostTextInput, InputMethodEdit, TextInputKey};

/// What an embedded app asks of its host. The host decides what each request
/// means, and it may ignore any but the first two.
#[derive(Clone)]
#[non_exhaustive]
pub enum HostRequest {
    /// The app opened a surface. It draws nothing until the host answers with
    /// [`Embedded::configure`] or turns it down with
    /// [`Embedded::refuse_surface`].
    OpenSurface {
        /// The name of the surface.
        surface: SurfaceId,
        /// The surface whose code opened it, or `None` for the app's first.
        parent: Option<SurfaceId>,
        /// What the app asks for.
        attributes: Box<WindowAttributes>,
    },
    /// A surface is gone, and the host forgets it.
    CloseSurface(SurfaceId),
    /// A command of the app for the window of a surface.
    ///
    /// [`WindowCommand::Close`] comes only for a surface that the host opened
    /// with [`Embedded::open_surface`]. That surface stays until the host
    /// calls [`Embedded::close_surface`], so a title bar can stand for the
    /// window of another program that refuses to close. A surface that the
    /// app opened closes at once, and the host gets
    /// [`HostRequest::CloseSurface`]. After [`WindowCommand::Quit`] the app
    /// goes on until the host drops it.
    Window(SurfaceId, WindowCommand),
    /// A surface has a new title.
    Title(SurfaceId, String),
    /// A surface has a new icon, or none.
    Icon(SurfaceId, Option<Image>),
    /// The pointer looks like this while it is over the surface.
    /// [`Embedded::cursor`] tells the same at any time.
    Cursor(SurfaceId, Cursor),
    /// The content of a surface may want another size than
    /// [`Embedded::wanted_size`] returned last. This comes once, and again
    /// only after the host asked for the new size.
    WantedSize(SurfaceId),
    /// The field that takes text on the surface with the focus is another one
    /// or has changed. Only a host with [`Capability::InputMethod`] gets this.
    ///
    /// The host passes the field to its input method and hands what that sends
    /// to [`Embedded::compose`]. `None` says that no field takes text on the
    /// surface any more. The app has dropped what was being composed, and the
    /// host resets its input method. When the focus goes from one field to
    /// another, `None` comes before the new one.
    TextInput(SurfaceId, Option<HostTextInput>),
    /// A drag that other programs may take began on a surface, and the host
    /// runs it from now on. Only a host with [`Capability::DragOut`] gets this.
    ///
    /// The surface hears nothing more of the pointer. The host tells where the
    /// drag is with [`Embedded::drag_over`], and ends it with
    /// [`Embedded::drop_drag`] on a surface of the app and with
    /// [`Embedded::end_drag`] anywhere else. `None` says that the app took the
    /// drag back, as it does when a surface gets Escape. The drag is over then
    /// and needs no answer.
    Drag(SurfaceId, Option<HostDrag>),
    /// The picture that goes along with the pointer during the drag that began
    /// on a surface. It comes once, after the next frame of that surface.
    DragIcon(SurfaceId, HostDragIcon),
}

/// Why a surface was not drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EmbedError {
    /// The surface is closed, was never configured, or has no pixels.
    NotConfigured,
    /// The target cannot take the frame, and nothing was drawn into it.
    BadTarget(BadTarget),
    /// The code of the app panicked earlier, so it draws no more.
    Panicked,
    /// There is no device to draw with. [`Embedded::set_gpu`] sets one.
    #[cfg(feature = "gpu")]
    NoDevice,
    /// The device is lost. The host sets another one with
    /// [`Embedded::set_gpu`].
    #[cfg(feature = "gpu")]
    DeviceLost,
    /// The device refused the frame, for example because the texture was
    /// destroyed or belongs to another device. The reason is in the diagnostics
    /// of the app.
    #[cfg(feature = "gpu")]
    Refused,
}

impl std::fmt::Display for EmbedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EmbedError::NotConfigured => f.write_str("the surface has no size to draw at"),
            EmbedError::BadTarget(reason) => reason.fmt(f),
            EmbedError::Panicked => f.write_str("the app panicked"),
            #[cfg(feature = "gpu")]
            EmbedError::NoDevice => f.write_str("the app has no GPU device"),
            #[cfg(feature = "gpu")]
            EmbedError::DeviceLost => f.write_str("the GPU device is lost"),
            #[cfg(feature = "gpu")]
            EmbedError::Refused => f.write_str("the GPU device refused the frame"),
        }
    }
}

impl std::error::Error for EmbedError {}

/// Whether the app has work from another thread, and how the host hears of it.
#[derive(Default)]
struct Inbox {
    waiting: AtomicBool,
    wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl Inbox {
    /// Notes the work, and wakes the host when it is the first since the host
    /// last looked.
    fn post(&self) {
        if self.waiting.swap(true, Ordering::AcqRel) {
            return;
        }
        let wake = self
            .wake
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(wake) = wake {
            wake();
        }
    }
}

/// Notes in `panicked` when the code that runs while it lives panics.
struct Watch {
    panicked: Rc<Cell<bool>>,
    /// Whether the host itself was unwinding already.
    unwinds: bool,
}

impl Drop for Watch {
    fn drop(&mut self) {
        if !self.unwinds && std::thread::panicking() {
            self.panicked.set(true);
        }
    }
}

/// An app that a host program drives and draws.
///
/// One of them holds any number of surfaces, which share the app's signals,
/// its clock and one renderer. That is the way to draw many small surfaces,
/// such as the title bars of a compositor's windows. Several of them suit apps
/// that have nothing to do with each other. On one thread they still run each
/// other's effects, so the host tells all of them the time before it draws any.
///
/// The host's clock is the only one. Every call that hands the app something
/// reads it first, so a timer that a press starts counts from that press. A
/// timer fires in the first [`advance`](Self::advance) or the first frame after
/// its deadline, and in no other call.
///
/// The app and its surfaces belong to the thread that created them.
pub struct Embedded {
    driver: Driver,
    host: Rc<Host>,
    /// The time the app has, which stands still between two calls.
    clock: VirtualClock,
    now: Box<dyn Fn() -> Instant>,
    inbox: Arc<Inbox>,
    renderer: PixelRenderer,
    /// The surface that the mouse is on, as far as the app was told.
    pointed: Option<SurfaceId>,
    /// The state that the field has if the input method alone changed it since
    /// the host heard of it.
    composed: Option<EditorKey>,
    /// The number of the next field that the host hears of.
    next_stay: u64,
    /// When the driver has work again, as it said last.
    until: Option<Instant>,
    /// Whether code of the app panicked.
    panicked: Rc<Cell<bool>>,
    /// What draws into the textures of the host.
    #[cfg(feature = "gpu")]
    gpu: Option<GpuDevice>,
}

impl Embedded {
    /// Creates an app whose first surface asks for the
    /// [`window`](WindowOptions::window) of `options` and shows what `build`
    /// returns. [`WindowAttributes`] alone suit too. Of the other options only
    /// the [`languages`](WindowOptions::languages) count, because the host
    /// decides about the rest.
    ///
    /// `now` is the host's clock, which is `Instant::now` for most. A host that
    /// pauses its app or replays a recording gives a clock that does so. One
    /// that goes back leaves the app's time where it is.
    ///
    /// `capabilities` name what the host can do, which
    /// [`window::supports`](smudge_core::window::supports) reads. They hold
    /// from the start, because `build` may read them and open a window. An app
    /// whose host shows more than one surface needs
    /// [`Capability::SeveralWindows`]. Every host has [`Capability::Toplevel`].
    ///
    /// The first surface reaches the host as a [`HostRequest::OpenSurface`]
    /// like every other. A host that opens all of its surfaces itself, with
    /// [`open_surface`](Self::open_surface), leaves the first one without a
    /// size, and then it costs nothing.
    pub fn new<E: IntoElement + 'static>(
        now: impl Fn() -> Instant + 'static,
        capabilities: impl IntoIterator<Item = Capability>,
        options: impl Into<WindowOptions>,
        build: impl FnOnce() -> E + 'static,
    ) -> Embedded {
        let WindowOptions {
            window: attributes,
            languages,
            ..
        } = options.into();
        let capabilities = std::iter::once(Capability::Toplevel).chain(capabilities);
        let host = Rc::new(Host::new(capabilities.collect()));
        let clock = VirtualClock::new(now());
        let inbox = Arc::new(Inbox::default());
        let app_clock = clock.clone();
        let setup = Setup {
            options: WindowOptions {
                window: attributes.clone(),
                languages,
                run_until: RunUntil::Quit,
                ..WindowOptions::default()
            },
            renderer: RendererChoice::Cpu,
            #[cfg(feature = "_window")]
            desktop_theme: None,
            build: Box::new(|config, prepare| {
                App::prepared(config, app_clock.into(), prepare, build)
            }),
            configure: Box::new(|_| {}),
            script: None,
            #[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
            remount: None,
        };
        let window = EmbeddedWindow::new(Rc::clone(&host), None, &attributes);
        let posted = Arc::clone(&inbox);
        let waker = Waker::new(move |_| posted.post());
        let driver = Driver::open(setup, Backend::Embedded(window), waker, Vec::new(), None)
            .expect("an app without a surface opens nothing that can fail");
        let mut embedded = Embedded {
            driver,
            host,
            clock,
            now: Box::new(now),
            inbox,
            renderer: PixelRenderer::new(),
            pointed: None,
            composed: None,
            next_stay: 0,
            until: None,
            panicked: Rc::default(),
            #[cfg(feature = "gpu")]
            gpu: None,
        };
        embedded.catch_up();
        embedded
    }

    /// Sets the function that ends the host's sleep when another thread has
    /// something for the app.
    ///
    /// It runs on that thread, once for all the work that arrives until the
    /// next [`advance`](Self::advance), and it must not wait for the app's
    /// thread. A timer never calls it, because
    /// [`wants_advance`](Self::wants_advance) tells when one is due.
    pub fn set_waker(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        let mut held = self
            .inbox
            .wake
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *held = Some(Arc::new(wake));
    }

    /// Gives the app a clipboard. Without one, what it copies stays inside it.
    pub fn set_clipboard(&mut self, clipboard: Box<dyn Clipboard>) {
        self.driver.app.set_clipboard(clipboard);
    }

    /// Runs `act` with the app and inside its first surface, where it can set a
    /// stylesheet, create timers and take a sender for another thread.
    ///
    /// After a panic of the app only `act` runs, and nothing follows from it.
    pub fn with_app<R>(&mut self, act: impl FnOnce(&mut App) -> R) -> R {
        let Some(_watch) = self.enter() else {
            return act(&mut self.driver.app);
        };
        let mut result = None;
        let had_tick = self.driver.app.has_tick();
        self.driver.app.configure(|app| result = Some(act(app)));
        let root = self.driver.root();
        if !had_tick && self.driver.app.has_tick() {
            self.driver.redraw_root();
        }
        self.driver.redraw_if_needed();
        self.driver.settle(root);
        self.catch_up();
        result.expect("the setup runs before the call returns")
    }

    /// Opens a surface of the host's own, and returns its handle beside what
    /// `build` keeps for the host.
    ///
    /// `build` creates the state of the surface and its view. What it creates
    /// goes when the surface closes, while a signal that the host creates
    /// outside of the app stays until the thread ends. The host sizes the
    /// surface with [`configure`](Self::configure) and gets no
    /// [`HostRequest::OpenSurface`] for it. It also closes the surface, with
    /// [`close_surface`](Self::close_surface). The app can only ask for that.
    ///
    /// ```
    /// # use std::time::Instant;
    /// # use smudge_core::geometry::Size;
    /// # use smudge_core::widget::panel;
    /// use smudge_core::geometry::Color;
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::window::WindowAttributes;
    /// use smudge_platform::embed::Embedded;
    ///
    /// # use smudge_core::window::Capability;
    /// # let several = [Capability::SeveralWindows];
    /// # let mut app = Embedded::new(Instant::now, several, WindowAttributes::new(), panel);
    /// let (bar, active) = app.open_surface(WindowAttributes::new(), || {
    ///     let active = RwSignal::new(true);
    ///     let shown = active.clone();
    ///     let color = move || if shown.get() { Color::WHITE } else { Color::BLACK };
    ///     (active, panel().background(move || color().into()))
    /// })?;
    /// app.configure(bar.id(), Size::new(320.0, 28.0), 1.0);
    /// active.set(false);
    /// # Ok::<(), smudge_core::window::SurfaceError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`SurfaceError::Unsupported`] and never runs `build` when the
    /// host was created without [`Capability::SeveralWindows`], or without
    /// the one that the role needs, such as [`Capability::Popup`]. After a panic
    /// of the app it returns [`SurfaceError::Lost`].
    pub fn open_surface<S: 'static, E: IntoElement>(
        &mut self,
        attributes: WindowAttributes,
        build: impl FnOnce() -> (S, E) + 'static,
    ) -> Result<(WindowHandle, S), SurfaceError> {
        if self.panicked.get() {
            return Err(SurfaceError::Lost);
        }
        let kept = Rc::new(Cell::new(None));
        let keep = Rc::clone(&kept);
        let host = Rc::clone(&self.host);
        let window = self.with_app(|app| {
            let window = app.open_surface(attributes, move || {
                let (state, view) = build();
                keep.set(Some(state));
                view
            });
            host.own.borrow_mut().insert(window.id());
            window
        });
        self.host.answered(window.id());
        match kept.take() {
            Some(state) => Ok((window, state)),
            None => {
                self.host.own.borrow_mut().remove(&window.id());
                Err(match window.state() {
                    SurfaceState::Failed(reason) => reason,
                    _ => SurfaceError::Unsupported(Capability::SeveralWindows),
                })
            }
        }
    }

    /// Takes what the app asked for since the last call, oldest first.
    pub fn take_requests(&mut self) -> Vec<HostRequest> {
        self.host.requests.take()
    }

    /// Returns the open surfaces, including those without a size.
    pub fn surfaces(&self) -> impl Iterator<Item = SurfaceId> + '_ {
        self.driver.surfaces()
    }

    /// Gives a surface its size in logical pixels and the number of physical
    /// pixels each of them takes.
    ///
    /// The first call answers [`HostRequest::OpenSurface`] and shows the
    /// surface, and one that was not taken yet is withdrawn. A later call
    /// resizes it. Whenever the size or the scale changes, the next frame
    /// repaints everything. An empty or unusable size leaves the surface
    /// without pixels until the next call. Until then it hears no input, and
    /// a press that is held on it ends.
    pub fn configure(&mut self, surface: SurfaceId, size: Size, scale: f32) {
        let Some(_watch) = self.enter() else {
            return;
        };
        self.host.answered(surface);
        let (size, scale) = physical(size, scale);
        let had_pixels = self.pixel_size(surface).is_some();
        let is_empty = size.0 == 0 || size.1 == 0;
        if had_pixels && is_empty {
            self.driver.let_go(surface);
        }
        if let Some(window) = self.driver.embedded(surface) {
            window.is_empty = is_empty;
        }
        if let Some(wanted) = self.driver.take_wanted_for(surface) {
            let host = Rc::clone(&self.host);
            let mut window = EmbeddedWindow::new(host, Some(surface), &wanted.attributes);
            window.is_empty = is_empty;
            self.host.asked(surface, &wanted.attributes);
            let info = self.host.info(surface, size, scale);
            self.driver
                .opened(wanted, Backend::Embedded(window), Some(info));
        } else if let Some(pane) = self.driver.pane(surface) {
            let event = if pane.is_shown() {
                BackendEvent::Configured {
                    size,
                    scale,
                    maximized: self.host.state(surface).maximized,
                }
            } else {
                BackendEvent::SurfaceCreated(self.host.info(surface, size, scale))
            };
            self.driver.event(surface, event);
        }
        if !had_pixels && self.host.focused.get() == Some(surface) {
            self.input(surface, InputEvent::WindowFocus(true));
        }
        self.catch_up();
    }

    /// Returns the size in logical pixels that the content of a surface would
    /// like to have, at most `room`, or `None` when the surface is closed. A
    /// host gives it to [`configure`](Self::configure) for a menu that fits its
    /// items.
    ///
    /// The width and height of the surface's root element count, and content
    /// that is wider than the room wraps. The host may ask before the first
    /// [`configure`](Self::configure). Until then a surface that the app opened
    /// measures its text at the scale of the one whose code opened it, and one
    /// that the host opened at that of the app's first.
    ///
    /// The app draws nothing for this, but it lays the surface out, which
    /// takes as long as the layout of a frame, twice that when the content
    /// wraps, and three times that when the root element has a padding or a
    /// margin in percent. What the surface shows stays as it is. The same
    /// question gets its answer without a layout until something changes the
    /// size.
    /// [`HostRequest::WantedSize`] says when that may be so.
    ///
    /// # Examples
    ///
    /// ```
    /// # use std::time::Instant;
    /// # use smudge_core::widget::panel;
    /// use smudge_core::geometry::{Rect, Size};
    /// use smudge_core::window::{Capability, PopupPlace, WindowAttributes};
    /// use smudge_platform::embed::Embedded;
    ///
    /// # let several = [Capability::SeveralWindows];
    /// # let mut app = Embedded::new(Instant::now, several, WindowAttributes::new(), panel);
    /// let (menu, ()) = app.open_surface(WindowAttributes::new(), || {
    ///     ((), panel().size(Size::new(120.0, 60.0)))
    /// })?;
    /// let output = Rect::new(0.0, 0.0, 800.0, 600.0);
    /// let room = Size::new(output.width(), output.height());
    /// let size = app.wanted_size(menu.id(), room).expect("the menu is open");
    /// let button = Rect::new(700.0, 4.0, 760.0, 24.0);
    /// let place = PopupPlace::new(button).place(size, output);
    /// assert_eq!(place, Rect::new(680.0, 24.0, 800.0, 84.0));
    /// app.configure(menu.id(), Size::new(place.width(), place.height()), 1.0);
    /// # Ok::<(), smudge_core::window::SurfaceError>(())
    /// ```
    pub fn wanted_size(&mut self, surface: SurfaceId, room: Size) -> Option<Size> {
        let _watch = self.enter()?;
        self.ask_wanted(surface, |app| app.wanted_size(room))
    }

    /// Returns where a popup goes beside its parent and the size that its content
    /// would like to have there, or `None` for a surface that is closed or no
    /// popup.
    ///
    /// `room` is as large as what [`PopupPlace::place`] gets. The answer can
    /// change as that of [`wanted_size`](Self::wanted_size) does, and
    /// [`HostRequest::WantedSize`] says so too.
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_core::geometry::{Rect, Size};
    /// use smudge_core::window::SurfaceId;
    /// use smudge_platform::embed::Embedded;
    ///
    /// /// Returns the area of `menu` in the coordinates of its parent.
    /// fn place(app: &mut Embedded, menu: SurfaceId, output: Rect) -> Option<Rect> {
    ///     let room = Size::new(output.width(), output.height());
    ///     let (place, size) = app.wanted_popup(menu, room)?;
    ///     Some(place.place(size, output))
    /// }
    /// ```
    pub fn wanted_popup(&mut self, surface: SurfaceId, room: Size) -> Option<(PopupPlace, Size)> {
        let _watch = self.enter()?;
        self.ask_wanted(surface, |app| app.wanted_popup(room))?
    }

    /// Tells a popup where the host put it, which is its top left corner on the
    /// surface it goes beside, in logical pixels. The corner is that of the whole
    /// surface with its shadow, as [`PopupPlace::place`] returns it.
    ///
    /// The app needs it for a drag that begins on the window and goes on over a
    /// menu that shows beside it, because the host sends all of that drag to the
    /// window. A host that never calls this has working menus all the same. The
    /// app then takes the place that a menu gets where there is room on every
    /// side, so only such a drag misses when the menu had to go elsewhere.
    pub fn set_popup_position(&mut self, surface: SurfaceId, position: Point) {
        let Some(_watch) = self.enter() else {
            return;
        };
        if let Some(mut app) = self.driver.app.surface_mut(surface) {
            app.set_popup_position(position);
        }
        self.catch_up();
    }

    /// Asks the content of an open surface what it wants, and tells the host when
    /// that changes.
    fn ask_wanted<T>(&mut self, surface: SurfaceId, ask: impl FnOnce(&mut App) -> T) -> Option<T> {
        let is_open = |app: &Embedded| app.surfaces().any(|open| open == surface);
        if !is_open(self) {
            return None;
        }
        let answer = ask(&mut *self.driver.app.surface_mut(surface)?);
        self.host.measured(surface);
        self.catch_up();
        is_open(self).then_some(answer)
    }

    /// Tells a surface the state of the window it stands for, such as that of
    /// the window whose title bar it is. The app reads it with
    /// [`window::maximized`](smudge_core::window::maximized) and the functions
    /// beside it.
    ///
    /// [`WindowState::size`] is ignored, because
    /// [`configure`](Self::configure) reports the size. A command such as
    /// [`WindowCommand::ToggleMaximize`] changes nothing until the host
    /// carried it out and reports the new state. Which window is the active
    /// one is told with [`set_focus`](Self::set_focus).
    pub fn set_window_state(&mut self, surface: SurfaceId, state: WindowState) {
        let Some(_watch) = self.enter() else {
            return;
        };
        if !self.surfaces().any(|open| open == surface) {
            return;
        }
        self.host.states.borrow_mut().insert(surface, state);
        let reported = self
            .driver
            .on(surface, |pane, app| pane.set_window_state(app, state));
        if reported.is_none()
            && let Some(mut app) = self.driver.app.surface_mut(surface)
        {
            app.set_window_state(state.with_size(Size::default()));
        }
        self.catch_up();
    }

    /// Tells a surface the title of the window it stands for, which the app
    /// reads with [`window::title`](smudge_core::window::title).
    ///
    /// It does not come back as a [`HostRequest::Title`].
    pub fn set_title(&mut self, surface: SurfaceId, title: impl Into<String>) {
        let Some(_watch) = self.enter() else {
            return;
        };
        let title = title.into();
        if let Some(mut app) = self.driver.app.surface_mut(surface) {
            app.set_window_title(title.clone());
        }
        if let Some(window) = self.driver.embedded(surface) {
            window.title.clone_from(&title);
        }
        if let Some(wanted) = self.driver.wanted(surface) {
            wanted.attributes.title.clone_from(&title);
        }
        if let Some(pane) = self.driver.pane(surface) {
            pane.set_title(title);
        }
        self.catch_up();
    }

    /// Returns the width and height in physical pixels that a target of the
    /// surface has, or `None` while it has none.
    pub fn pixel_size(&self, surface: SurfaceId) -> Option<(u32, u32)> {
        let pane = self.driver.panes.iter().find(|pane| pane.id == surface)?;
        pane.pixel_size()
    }

    /// Turns down a surface the app opened. Its [`WindowHandle`] reads the
    /// `reason`, its cleanup runs, and the app may open another one instead.
    /// A surface that [`configure`](Self::configure) showed already stays as
    /// it is.
    pub fn refuse_surface(&mut self, surface: SurfaceId, reason: SurfaceError) {
        let mut panes = self.driver.panes.iter();
        if panes.any(|pane| pane.id == surface && pane.is_shown()) {
            return;
        }
        let Some(_watch) = self.enter() else {
            return;
        };
        self.host.ending.set(Some(surface));
        self.driver.refused(surface, reason, &reason);
        self.host.ending.set(None);
        self.catch_up();
    }

    /// Closes a surface, as the close button of a window does. The app sees it
    /// closed, and its cleanup runs. The app goes on without its first surface
    /// as well, and that one does not come back.
    pub fn close_surface(&mut self, surface: SurfaceId) {
        let Some(_watch) = self.enter() else {
            return;
        };
        self.host.ending.set(Some(surface));
        self.driver.event(surface, BackendEvent::Closed);
        self.host.ending.set(None);
        self.catch_up();
    }

    /// Says whether anything of a surface can be seen, as it can at first.
    ///
    /// The frames of a hidden surface no longer wake the host, so an animation
    /// on it costs nothing. Its timers and effects go on, and what changed
    /// meanwhile is drawn once it shows again.
    pub fn set_visible(&mut self, surface: SurfaceId, visible: bool) {
        if let Some(window) = self.driver.embedded(surface) {
            window.visible = visible;
        }
    }

    /// Tells the surfaces which of them has the keyboard focus, if any.
    ///
    /// The app shows a caret only there. The keys do not follow by themselves,
    /// because the host picks the surface of each event. The name of a closed
    /// surface changes nothing.
    pub fn set_focus(&mut self, surface: Option<SurfaceId>) {
        if surface.is_some_and(|surface| self.surfaces().all(|open| open != surface)) {
            return;
        }
        let before = self.host.focused.replace(surface);
        if before == surface {
            return;
        }
        let Some(_watch) = self.enter() else {
            return;
        };
        if let Some(before) = before {
            self.input(before, InputEvent::WindowFocus(false));
        }
        if let Some(surface) = surface {
            self.input(surface, InputEvent::WindowFocus(true));
        }
        self.catch_up();
    }

    /// Hands an input event to a surface, with positions in its logical
    /// pixels. A surface without a size hears nothing.
    ///
    /// The host picks the surface of every event. For a key that is the one it
    /// gave the focus with [`set_focus`](Self::set_focus), and
    /// [`InputEvent::WindowFocus`] does the same as that call. For the pointer
    /// it is the one below it, or the one that a button was pressed on until
    /// that button comes up. The surface that the mouse was on before hears that
    /// it left. The host sends [`InputEvent::PointerLeft`] itself when the mouse
    /// goes to something else than a surface of the app.
    pub fn handle_event(&mut self, surface: SurfaceId, event: InputEvent) {
        let Some(_watch) = self.enter() else {
            return;
        };
        match event {
            InputEvent::WindowFocus(true) => return self.set_focus(Some(surface)),
            InputEvent::WindowFocus(false) => {
                if self.host.focused.get() == Some(surface) {
                    self.set_focus(None);
                }
                return;
            }
            event => {
                self.follow_mouse(surface, &event);
                self.input(surface, event);
            }
        }
        self.catch_up();
    }

    /// Lets the surface that the mouse was on hear that `event` finds it on
    /// `surface`.
    fn follow_mouse(&mut self, surface: SurfaceId, event: &InputEvent) {
        match *event {
            InputEvent::PointerMoved { pointer, .. } | InputEvent::PointerDown { pointer, .. }
                if pointer.kind == PointerKind::Mouse =>
            {
                let before = self.pointed.replace(surface);
                if let Some(before) = before.filter(|before| *before != surface) {
                    self.input(before, InputEvent::pointer_left());
                }
            }
            InputEvent::PointerLeft { pointer } if pointer.kind == PointerKind::Mouse => {
                self.pointed.take_if(|pointed| *pointed == surface);
            }
            _ => {}
        }
    }

    /// Returns what the pointer looks like over a surface, as
    /// [`HostRequest::Cursor`] said last. A closed surface has the default.
    pub fn cursor(&self, surface: SurfaceId) -> Cursor {
        let mut panes = self.driver.panes.iter();
        let pane = panes.find(|pane| pane.id == surface);
        match pane.map(|pane| &pane.backend) {
            Some(Backend::Embedded(window)) => window.cursor(),
            _ => Cursor::Default,
        }
    }

    fn input(&mut self, surface: SurfaceId, event: InputEvent) {
        let pane = self.driver.pane(surface);
        let Some(pane) = pane.filter(|pane| pane.pixel_size().is_some()) else {
            return;
        };
        let mut inputs = std::mem::take(&mut pane.spare_inputs);
        if matches!(
            event,
            InputEvent::ImeEdit { .. }
                | InputEvent::ImePreedit { .. }
                | InputEvent::ImeCommit { .. }
        ) {
            let before = self.newest(surface);
            let after = self.driver.on(surface, |pane, app| {
                pane.input(app, event);
                app.editor_key(surface)
            });
            let told = self.host.field.borrow();
            let told = told.as_ref().map(|told| told.key.editor);
            if before == self.composed || before == told {
                self.composed = after.flatten();
            }
        } else {
            inputs.push(event);
        }
        self.driver.event(surface, BackendEvent::Input(inputs));
    }

    /// Returns the key of the focused field of a surface, with all that the
    /// app wrote in it.
    fn newest(&mut self, surface: SurfaceId) -> Option<EditorKey> {
        self.driver.app.surface_mut(surface)?.apply_updates();
        self.driver.app.editor_key(surface)
    }

    /// Applies what the input method sent in one go to the field that `key`
    /// names, and returns the key for what it sends next.
    ///
    /// `key` is that of the newest [`HostTextInput`] the input method knew
    /// when it sent this. The parts apply in the order of the Wayland
    /// protocols: the composed text goes, then the text around the selection
    /// is deleted, the finished text replaces the selection, and the new
    /// composed text shows behind it. What changes the text of the field is
    /// one change for the app and at most one step to undo. The composed text
    /// is drawn and stays out of the app's value until it is finished.
    ///
    /// When something else changed the field since `key`, the input method
    /// counted its deletion in an old text. The deletion is left out then, and
    /// the rest applies, so no word is lost. On either side of the selection it
    /// is also left out when it reaches past the text that the host got or cuts
    /// a character. The host gets no text of a secret, so nothing is deleted
    /// there.
    ///
    /// Returns `None` and changes nothing when the field `key` names no longer
    /// has the focus or takes no text now, as while a number is dragged. The
    /// host resets its input method then. It also returns `None` when the field
    /// is gone after the change.
    ///
    /// # Examples
    ///
    /// ```
    /// use smudge_platform::embed::{Embedded, HostTextInput, InputMethodEdit};
    ///
    /// fn finish(app: &mut Embedded, field: &mut HostTextInput, word: &str) {
    ///     let mut edit = InputMethodEdit::default();
    ///     edit.commit = word.to_owned();
    ///     if let Some(key) = app.compose(field.key, edit) {
    ///         field.key = key;
    ///     }
    /// }
    /// ```
    pub fn compose(&mut self, key: TextInputKey, edit: InputMethodEdit) -> Option<TextInputKey> {
        let _watch = self.enter()?;
        let surface = key.editor.surface;
        let current = self.field_of(key)?;
        let purpose = self.driver.app.surface_mut(surface)?.ime_purpose();
        let field = self.driver.app.focused_editor(current.editor)?;
        let known = text_input::shared(&field, purpose).filter(|_| current == key);
        let text = edit.of_text(&field.span(), known.as_ref());
        let changes = text.is_some();
        if let Some(edit) = text {
            let key = current.editor;
            self.input(surface, InputEvent::ImeEdit { key, edit });
            if self.driver.app.editor_key(surface) == Some(key) {
                self.catch_up();
                return None;
            }
        }
        if (!changes || !edit.preedit.is_empty()) && self.field_of(key).is_some() {
            let cursor = edit.preedit_cursor.filter(|_| !edit.preedit.is_empty());
            let text = edit.preedit;
            self.input(surface, InputEvent::ImePreedit { text, cursor });
        }
        self.catch_up();
        self.field_of(key)
    }

    /// Returns the newest key of the field that `key` names, if that takes
    /// text.
    fn field_of(&mut self, key: TextInputKey) -> Option<TextInputKey> {
        let surface = key.editor.surface;
        let told = self.host.field.borrow().as_ref().map(|told| told.key.stay);
        if told != Some(key.stay) {
            return None;
        }
        let editor = self.newest(surface)?;
        text_input::is_same_field(editor, key.editor).then_some(TextInputKey { editor, ..key })
    }

    /// Tells the host which field takes text now.
    fn tell_field(&mut self) {
        if !self.host.capabilities.contains(&Capability::InputMethod) {
            return;
        }
        let told = self.host.field.take();
        self.next_stay += 1;
        let stay = self.next_stay;
        let field = self.host.focused.get().and_then(|surface| {
            self.driver.pane(surface)?.pixel_size()?;
            let mut app = self.driver.app.surface_mut(surface)?;
            text_input::read(&mut app, surface, told.as_ref(), self.composed, stay)
        });
        self.host.field.replace(told);
        match field {
            Some(News::None) => {}
            Some(News::Field(field)) => self.host.tell_field(Some(field)),
            None => self.host.tell_field(None),
        }
    }

    /// Lets the app catch up: fires the timers that are due, delivers what
    /// other threads sent, polls the tasks that are ready, and runs what a
    /// signal the host wrote set off.
    pub fn advance(&mut self) {
        let Some(_watch) = self.enter() else {
            return;
        };
        if self.inbox.waiting.swap(false, Ordering::AcqRel) {
            self.driver.app.deliver_messages();
        }
        self.driver.run_tasks();
        self.driver.run_timers();
        if self.driver.app.has_waiting_work() {
            self.driver.app.run_waiting_work();
        }
        self.driver.redraw_if_needed();
        self.until = self.driver.catch_up();
        self.tell_field();
        self.tell_wanted();
    }

    /// Returns whether the code of the app panicked.
    ///
    /// The app is over then. Nothing of it runs or is drawn any more, and what
    /// the host still hands it has no effect. A frame during which it panicked
    /// may have left anything in its target. The host closes the surfaces on its
    /// side and drops the app, which runs the cleanup of what is left.
    pub fn has_panicked(&self) -> bool {
        self.panicked.get()
    }

    /// Moves the app's time to that of the host's clock, and watches for a panic
    /// of the code that runs from here on. Returns `None` when one happened
    /// before.
    fn enter(&self) -> Option<Watch> {
        if self.panicked.get() {
            return None;
        }
        let watch = Watch {
            panicked: Rc::clone(&self.panicked),
            unwinds: std::thread::panicking(),
        };
        let passed = (self.now)().saturating_duration_since(self.clock.now());
        self.clock.advance(passed);
        Some(watch)
    }

    /// Follows what a call set off, apart from the timers, which wait for
    /// [`advance`](Self::advance).
    fn catch_up(&mut self) {
        self.until = self.driver.catch_up();
        self.tell_field();
        self.tell_wanted();
    }

    /// Tells the host which of the sizes it asked for are out of date.
    fn tell_wanted(&mut self) {
        let mut measured = self.host.measured.take();
        measured.retain(|&surface| {
            let Some(mut app) = self.driver.app.surface_mut(surface) else {
                return false;
            };
            let changed = app.take_wanted_change();
            if changed {
                self.host.push(HostRequest::WantedSize(surface));
            }
            !changed
        });
        self.host.measured.replace(measured);
    }

    /// Returns when the host goes round its loop again if nothing happens
    /// before, or `None` when the app waits for nothing.
    ///
    /// That is the deadline of the next timer, for which the host calls
    /// [`advance`](Self::advance). It is an instant that has come while the
    /// app has something for the host now: a request that waits for
    /// [`take_requests`](Self::take_requests), work of another thread, or what
    /// the host set off itself, such as the effects of a signal it wrote.
    ///
    /// The frames are not part of it. Each surface that
    /// [`needs_render`](Self::needs_render) names waits for the next refresh
    /// of the display it is on, however many timers are due before that.
    pub fn wants_advance(&self) -> Option<Instant> {
        let requests = !self.host.requests.borrow().is_empty();
        if self.panicked.get() {
            return requests.then(|| self.clock.now());
        }
        if requests || self.inbox.waiting.load(Ordering::Acquire) || self.driver.waits() {
            return Some(self.clock.now());
        }
        earliest(self.until, self.driver.app.next_deadline())
    }

    /// Returns whether a surface has changed since it was drawn last and is
    /// not hidden, so its display takes a frame at the next refresh.
    ///
    /// An animation wants its next frame as soon as one is drawn, so the
    /// display sets the pace.
    pub fn needs_render(&self, surface: SurfaceId) -> bool {
        if self.panicked.get() {
            return false;
        }
        let mut panes = self.driver.panes.iter();
        panes.any(|pane| match &pane.backend {
            Backend::Embedded(window) => {
                pane.id == surface
                    && window.visible
                    && window.wanted.get()
                    && pane.pixel_size().is_some()
            }
            _ => false,
        })
    }

    /// Runs a frame of a surface and draws it into `target`.
    ///
    /// Only the pixels in [`Rendered::written`] are written, which is what the
    /// frame changed together with what the buffer missed by its age. Every
    /// frame is answered with [`presented`](Self::presented) before the next
    /// one of the same surface. Without an answer, the next frame repaints
    /// everything.
    ///
    /// # Errors
    ///
    /// Returns [`EmbedError::NotConfigured`] for a surface without a size,
    /// also when the frame itself closed it, [`EmbedError::BadTarget`] for
    /// a target that does not fit the surface, and [`EmbedError::Panicked`]
    /// after a panic of the app. A target that does not fit is left alone, and
    /// no frame runs.
    pub fn render_cpu(
        &mut self,
        surface: SurfaceId,
        target: &mut PixelTarget<'_>,
    ) -> Result<Rendered<'_>, EmbedError> {
        let watch = self.enter().ok_or(EmbedError::Panicked)?;
        let size = self.pixel_size(surface).ok_or(EmbedError::NotConfigured)?;
        target.check(size).map_err(EmbedError::BadTarget)?;
        self.draw(surface, watch, |frames, frame, renderer| {
            frames.draw(frame, target, renderer);
            Ok(())
        })
    }

    /// Runs a frame of a surface, which `draw` draws, and describes it.
    fn draw(
        &mut self,
        surface: SurfaceId,
        _watch: Watch,
        draw: impl FnOnce(&mut Frames, &FrameOutput<'_>, &mut PixelRenderer) -> Result<(), EmbedError>,
    ) -> Result<Rendered<'_>, EmbedError> {
        if let Some(window) = self.driver.embedded(surface) {
            window.wanted.set(false);
        }
        let renderer = &mut self.renderer;
        let mut drawn = Ok(());
        self.driver.render(surface, |presenter, frame| {
            let Presenter::Embedded(frames) = presenter else {
                return Attempt::Skipped;
            };
            drawn = draw(frames, frame, renderer);
            Attempt::Presented((
                PresentedFrame {
                    stats: PresentStats::default(),
                    coverage: RasterDraw::Full,
                },
                Duration::ZERO,
            ))
        });
        self.catch_up();
        let pane = self.driver.pane(surface);
        let pane = pane.ok_or(EmbedError::NotConfigured)?;
        if drawn.is_err() {
            pane.request_redraw();
        }
        drawn?;
        let frames = pane.frames().ok_or(EmbedError::NotConfigured)?;
        Ok(frames.rendered(surface))
    }

    /// Gives the app the device that [`render_gpu`](Self::render_gpu) draws with,
    /// or takes it away. The host keeps its own device, queue and textures.
    ///
    /// Create the [`GpuDevice`] once, with the adapter, the device and the queue
    /// of the host, and clone it for other apps on the thread. That compiles the
    /// shaders, which can take a second, and reads and writes the pipeline cache
    /// of the user if the device has the feature for it. Everything on the device
    /// before is let go. The next frame of every surface repaints everything.
    #[cfg(feature = "gpu")]
    pub fn set_gpu(&mut self, device: Option<GpuDevice>) {
        self.gpu = device;
        for pane in &mut self.driver.panes {
            if let Some(frames) = pane.frames() {
                frames.leave_gpu();
                frames.reset();
                pane.request_redraw();
            }
        }
    }

    /// Runs a frame of a surface and draws it into a texture of the host.
    ///
    /// The texture comes from the device given to [`set_gpu`](Self::set_gpu). It
    /// is as large as [`pixel_size`](Self::pixel_size) says, with two dimensions,
    /// one layer and one sample for each pixel, the usage `RENDER_ATTACHMENT` and
    /// the format `Rgba8Unorm` or `Bgra8Unorm`. Its first mip level is drawn. The
    /// colors are multiplied by their alpha.
    ///
    /// Every frame is drawn whole, so [`Rendered::written`] is the whole surface
    /// and the texture may hold anything before. [`Rendered::damage`] is what
    /// changed on the screen, as with [`render_cpu`](Self::render_cpu), and the
    /// host answers with [`presented`](Self::presented) in the same way. The two
    /// can take turns on a surface.
    ///
    /// The commands are submitted to the queue of the host when this returns, and
    /// nothing waits for the GPU. What the host submits afterwards sees the
    /// finished frame.
    ///
    /// ```
    /// use smudge_core::window::SurfaceId;
    /// use smudge_gpu::wgpu;
    /// use smudge_platform::embed::{EmbedError, Embedded, Presentation};
    ///
    /// fn draw(
    ///     app: &mut Embedded,
    ///     surface: SurfaceId,
    ///     texture: &wgpu::Texture,
    /// ) -> Result<(), EmbedError> {
    ///     let token = app.render_gpu(surface, texture)?.token;
    ///     app.presented(token, Presentation::Shown);
    ///     Ok(())
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`EmbedError::NoDevice`], [`EmbedError::NotConfigured`] and
    /// [`EmbedError::BadTarget`] before a frame runs, and
    /// [`EmbedError::Panicked`] after a panic of the app.
    ///
    /// [`EmbedError::Refused`] and [`EmbedError::DeviceLost`] come after it. The
    /// texture may hold anything then. The frame counts as discarded and needs no
    /// answer, and the surface needs another one. The handler of the host for
    /// uncaptured errors hears of neither. A texture from another instance of wgpu
    /// cannot be told apart, and wgpu may panic on it.
    #[cfg(feature = "gpu")]
    pub fn render_gpu(
        &mut self,
        surface: SurfaceId,
        texture: &wgpu::Texture,
    ) -> Result<Rendered<'_>, EmbedError> {
        let watch = self.enter().ok_or(EmbedError::Panicked)?;
        let size = self.pixel_size(surface).ok_or(EmbedError::NotConfigured)?;
        let device = self.gpu.clone().ok_or(EmbedError::NoDevice)?;
        target::check_texture(texture, size).map_err(EmbedError::BadTarget)?;
        self.draw(surface, watch, |frames, frame, _| {
            let drawn = frames.draw_gpu(frame, texture, &device);
            drawn.map_err(|error| {
                warn(&format!("a frame was not drawn: {error}"));
                match error {
                    GpuError::SurfaceLost => EmbedError::DeviceLost,
                    _ => EmbedError::Refused,
                }
            })
        })
    }

    /// Takes what became of the frame that `token` names.
    ///
    /// The ages of a surface's buffers count shown frames only. What a
    /// discarded frame changed is part of the next one, which is due at once. A
    /// token counts once, and only until the next frame of its surface.
    ///
    /// For a frame without damage both answers are right. Nothing on the screen
    /// changed, so the frame does not count and no other one is due for it.
    pub fn presented(&mut self, token: FrameToken, outcome: Presentation) {
        let Some(pane) = self.driver.pane(token.surface) else {
            return;
        };
        let Some(frames) = pane.frames() else {
            return;
        };
        if frames.presented(token, outcome) {
            pane.request_redraw();
        }
    }

    /// Forgets what the targets of a surface show, so its next frame repaints
    /// everything. The host calls this after it created new targets or drew
    /// into one.
    pub fn target_changed(&mut self, surface: SurfaceId) {
        if let Some(pane) = self.driver.pane(surface)
            && let Some(frames) = pane.frames()
        {
            frames.reset();
            pane.request_redraw();
        }
    }

    /// Returns what changed in the accessibility tree of a surface since the
    /// last call, or `None` when nothing did. The first call returns the whole
    /// tree.
    ///
    /// The tree follows the frames, so the host asks after each one.
    #[cfg(feature = "a11y")]
    pub fn accessibility(&mut self, surface: SurfaceId) -> Option<accesskit::TreeUpdate> {
        let _watch = self.enter()?;
        self.driver.take_a11y_update(surface, false)
    }

    /// Carries out an action that the user of an assistive tool asked for.
    ///
    /// It does nothing before the first call of
    /// [`accessibility`](Self::accessibility), because nobody has seen the tree
    /// it speaks of.
    #[cfg(feature = "a11y")]
    pub fn accessibility_action(&mut self, surface: SurfaceId, request: accesskit::ActionRequest) {
        let Some(_watch) = self.enter() else {
            return;
        };
        self.driver.a11y_action(surface, request);
        self.catch_up();
    }
}

/// Returns the extent in physical pixels of a surface of `size` logical pixels
/// and its scale, or an empty one when there is none.
fn physical(size: Size, scale: f32) -> ((u32, u32), f32) {
    let pixels = |length: f32| (length * scale).round().max(0.0) as u32;
    usable((pixels(size.width), pixels(size.height)), scale)
}

#[cfg(test)]
#[path = "embed_tests.rs"]
mod tests;
