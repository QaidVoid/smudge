//! Locking the session, with a surface of the app on every monitor.
//!
//! [`lock`] asks the compositor for the lock. Smudge shows a surface on each
//! monitor then, also on one that comes later, and the compositor shows nothing
//! else and gives the keyboard and the pointer to nobody else. The app draws the
//! surfaces and decides who may come in, and [`unlock`] ends the lock.
//!
//! Nothing else in the app unlocks the session. It stays locked when the app
//! panics, is killed or loses its connection, and nobody can unlock it from the
//! app anymore. The compositor can end the lock by itself, which the app hears as
//! [`LockState::Ended`]. A program that starts then can call [`lock`] to take the
//! session over, if the compositor allows it. So a lock screen is a program of its
//! own that something starts again when it dies.
//!
//! # Examples
//!
//! ```no_run
//! use smudge_core::element::Element;
//! use smudge_core::widget::{Panel, panel};
//! use smudge_core::window;
//! use smudge_platform::wayland::lock::{self, LockState};
//!
//! fn is_right(password: &str) -> bool {
//!     // Another process checks it.
//! #   password.is_empty()
//! }
//!
//! fn answer(password: &str) {
//!     if lock::state() == LockState::Locked && is_right(password) && lock::unlock().is_ok() {
//!         window::quit();
//!     }
//! }
//!
//! fn root() -> Element<Panel> {
//!     if let Err(error) = lock::lock(|_monitor| panel().on_press(|| answer("a password"))) {
//!         eprintln!("the session stays open: {error}");
//!         window::quit();
//!     }
//!     panel()
//! }
//! ```

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{AnyElement, IntoElement};
use smudge_core::hot;
use smudge_core::input::{GesturePhase, InputEvent};
use smudge_core::reactive::{Owner, RwSignal, prelude::*, write_back};
use smudge_core::window::{
    self, LayerAttributes, Output, OutputId, SurfaceId, WindowAttributes, WindowHandle,
};
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1::{
    self, ExtSessionLockManagerV1,
};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_surface_v1::{
    self, ExtSessionLockSurfaceV1,
};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_v1::{
    self, ExtSessionLockV1,
};
use web_time::Instant;

use super::pointer::Said;
use super::window::{Configure, Role, Shown};
use super::{Run, Shell, State, events};
use crate::backend::{Backend, BackendEvent};
use crate::driver::Driver;

/// How long a run that ends waits until the compositor has read that the session
/// is unlocked.
const PATIENCE: Duration = Duration::from_secs(1);

/// How long a monitor whose surface broke stays blank before it gets another.
const PAUSE: Duration = Duration::from_secs(1);

/// What builds the surface of a monitor.
type View = Rc<dyn Fn(Output) -> AnyElement>;

/// Asks the compositor to lock the session, and shows what `view` returns on
/// each monitor.
///
/// The session is locked once [`state`] is [`LockState::Locked`], and not when
/// this returns. Wait for that before the machine goes to sleep, because the
/// desktop can show until then.
///
/// `view` runs once for each monitor, and again for one that comes later, with
/// the monitor as it is then. The surfaces share their signals, so a password
/// that somebody types on one of them can show on all. They belong to the run
/// and not to the calling code, whose end changes nothing. A surface that cannot
/// be drawn leaves its monitor blank, and is built again after a second.
///
/// While the session is locked:
///
/// - [`window::close`] and the other window commands do nothing on the surface of a
///   monitor.
/// - The run does not end by itself. After [`window::quit`], or when a window
///   closes with which the run would end, it goes on until the lock is over.
/// - No popup opens beside the surface of a monitor, so a menu there has to be
///   part of the surface. Beside the other windows none opens that takes the
///   keyboard, and those that were open close.
/// - No other window of the app comes to the front with [`WindowHandle::focus`],
///   and no files drop into one.
///
/// The surfaces have the color of the theme's window behind them, and always
/// cover what is below them.
///
/// # Errors
///
/// Returns [`LockError::Unsupported`] where the compositor has no lock or the app
/// runs on no [`connection`](super::connection), and [`LockError::AlreadyLocked`]
/// while a lock of this app is not over. Another program that holds the lock
/// shows later, as [`LockState::Refused`].
pub fn lock<V: IntoElement>(view: impl Fn(Output) -> V + 'static) -> Result<(), LockError> {
    let shell = events::shell().ok_or(LockError::Unsupported)?;
    let lock = shell.lock.as_ref().ok_or(LockError::Unsupported)?;
    if lock.held.borrow().is_some() {
        return Err(LockError::AlreadyLocked);
    }
    let view = hot::wrap1(view);
    lock.held.replace(Some(Held {
        object: lock.manager.lock(&shell.queue, ()),
        view: Rc::new(move |output| view(output).into_any()),
        covers: Vec::new(),
    }));
    lock.asked.set(true);
    write_back(|| lock.state.set(LockState::Locking));
    Ok(())
}

/// Unlocks the session.
///
/// This is the only way in which an app unlocks it. The surfaces of the monitors
/// go, and [`state`] is [`LockState::Unlocked`] once the compositor has read the
/// request. A run that ends meanwhile waits for that, for a second at most, so
/// the app can call [`window::quit`] right after this.
///
/// # Errors
///
/// Returns [`LockError::NotLocked`] unless [`state`] is [`LockState::Locked`],
/// and changes nothing then. A lock that is only asked for cannot be taken back,
/// so look at the state before the app takes a password.
pub fn unlock() -> Result<(), LockError> {
    let shell = events::shell().ok_or(LockError::NotLocked)?;
    let lock = shell.lock.as_ref().ok_or(LockError::NotLocked)?;
    if lock.state.read(|state| *state) != LockState::Locked {
        return Err(LockError::NotLocked);
    }
    if let Some(held) = lock.held.borrow().as_ref() {
        held.object.unlock_and_destroy();
    }
    shell.connection.display().sync(&shell.queue, Unlocked);
    lock.asked.set(true);
    lock.confirmed.set(false);
    lock.patience.set(Patience::Asked);
    lock.state.set(LockState::Unlocking);
    Ok(())
}

/// Reads how far the lock of this app is. A binding that reads this reruns when
/// that changes.
///
/// It knows nothing of the locks of other programs. Without a
/// [`connection`](super::connection) it is [`LockState::Unlocked`].
pub fn state() -> LockState {
    let shell = events::shell();
    let lock = shell.as_ref().and_then(|shell| shell.lock.as_ref());
    lock.map_or(LockState::Unlocked, |lock| lock.state.get())
}

/// How far the lock of the session is, as [`state`] tells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum LockState {
    /// The app holds no lock.
    #[default]
    Unlocked,
    /// The compositor was asked for the lock. The desktop can still show.
    Locking,
    /// The session is locked. Only the surfaces of the app show.
    Locked,
    /// [`unlock`] was called, and the compositor has not confirmed it yet.
    Unlocking,
    /// The compositor did not give the app the lock, most likely because another
    /// program has it. [`lock`] can ask again.
    Refused,
    /// The compositor ended the lock on its own.
    Ended,
}

/// Why [`lock`] or [`unlock`] did nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LockError {
    /// The compositor has no lock, or the app runs on no
    /// [`connection`](super::connection).
    Unsupported,
    /// A lock of this app is not over yet.
    AlreadyLocked,
    /// This app does not hold the lock, or not yet.
    NotLocked,
}

impl fmt::Display for LockError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            LockError::Unsupported => "the window system cannot lock the session",
            LockError::AlreadyLocked => "the app has asked for the lock already",
            LockError::NotLocked => "the app does not hold the lock",
        })
    }
}

impl std::error::Error for LockError {}

/// The lock of the session, as the app of this connection knows it.
pub(super) struct SessionLock {
    manager: ExtSessionLockManagerV1,
    state: RwSignal<LockState>,
    /// Keeps the state readable.
    owner: Owner,
    /// Missing while there is no lock.
    held: RefCell<Option<Held>>,
    /// Whether the app asked for something or the monitors changed since the loop
    /// last looked.
    asked: Cell<bool>,
    /// Whether the compositor has read that the session is unlocked.
    confirmed: Cell<bool>,
    patience: Cell<Patience>,
}

/// How long a run that ends still waits for the compositor.
#[derive(Clone, Copy, Default)]
enum Patience {
    /// The request leaves only when the app sleeps.
    #[default]
    Asked,
    Until(Instant),
    Over,
}

/// What the compositor says about a lock.
pub(super) enum Answer {
    /// The session is locked.
    Locked,
    /// The lock is over, or never began.
    Finished,
}

/// A lock that the app asked for and that is not over.
struct Held {
    /// Nothing is sent when this goes, so that only a request unlocks.
    object: ExtSessionLockV1,
    view: View,
    covers: Vec<Cover>,
}

/// The surface of a monitor.
struct Cover {
    output: OutputId,
    window: WindowHandle,
    /// When the monitor gets another one, once this one broke.
    again: Option<Instant>,
}

impl Drop for SessionLock {
    fn drop(&mut self) {
        self.owner.cleanup();
    }
}

impl SessionLock {
    pub(super) fn new(manager: ExtSessionLockManagerV1) -> SessionLock {
        let owner = Owner::root();
        SessionLock {
            manager,
            state: owner.with(|| RwSignal::new(LockState::default())),
            owner,
            held: RefCell::default(),
            asked: Cell::default(),
            confirmed: Cell::default(),
            patience: Cell::default(),
        }
    }

    /// Makes the loop look at the monitors.
    pub(super) fn look(&self) {
        self.asked.set(true);
    }

    /// Returns whether `surface` may hear of anybody. While the session is locked
    /// only what covers a monitor does.
    pub(super) fn lets(&self, surface: SurfaceId) -> bool {
        self.state.read(|state| *state) != LockState::Locked || self.covers(surface)
    }

    /// Returns whether `surface` covers a monitor.
    fn covers(&self, surface: SurfaceId) -> bool {
        let held = self.held.borrow();
        let mut covers = held.iter().flat_map(|held| &held.covers);
        covers.any(|cover| cover.window.id() == surface)
    }

    /// Returns what makes `surface` cover its monitor, if it is for that.
    pub(super) fn guard(&self, surface: SurfaceId) -> Option<Guard> {
        let held = self.held.borrow();
        let held = held.as_ref()?;
        let mut covers = held.covers.iter();
        let cover = covers.find(|cover| cover.window.id() == surface)?;
        Some(Guard {
            lock: held.object.clone(),
            output: cover.output,
        })
    }

    /// Returns when the loop has to look at the lock again. The wait for the
    /// compositor starts now, because the request leaves only when the app sleeps,
    /// and so does the pause of a monitor whose surface broke.
    pub(super) fn next(&self) -> Option<Instant> {
        if self.asked.get() {
            return Some(Instant::now());
        }
        if self.state.read(|state| *state) == LockState::Unlocking {
            if let Patience::Asked = self.patience.get() {
                self.patience
                    .set(Patience::Until(Instant::now() + PATIENCE));
            }
            return match self.patience.get() {
                Patience::Until(until) => Some(until),
                _ => None,
            };
        }
        let mut held = self.held.borrow_mut();
        let covers = held.iter_mut().flat_map(|held| &mut held.covers);
        let broken = covers.filter(|cover| cover.window.state().is_over());
        broken
            .map(|cover| *cover.again.get_or_insert_with(|| Instant::now() + PAUSE))
            .min()
    }
}

/// Returns whether the run has to go on because of a lock, whatever the app
/// wants. Nobody could unlock the session after its end.
pub(crate) fn holds_run() -> bool {
    let shell = events::shell();
    let lock = shell.as_ref().and_then(|shell| shell.lock.as_ref());
    lock.is_some_and(|lock| {
        let over = matches!(lock.patience.get(), Patience::Over);
        lock.held.borrow().is_some()
            && !(over && lock.state.read(|state| *state) == LockState::Unlocking)
    })
}

/// Returns whether `surface` covers a monitor for a lock.
pub(crate) fn covers(surface: SurfaceId) -> bool {
    let shell = events::shell();
    let lock = shell.as_ref().and_then(|shell| shell.lock.as_ref());
    lock.is_some_and(|lock| lock.covers(surface))
}

/// What makes a window cover a monitor while the session is locked.
pub(super) struct Guard {
    lock: ExtSessionLockV1,
    pub(super) output: OutputId,
}

impl Guard {
    /// Makes `surface` cover the monitor, unless that is gone.
    pub(super) fn show(&self, surface: &WlSurface, shell: &Shell, key: u64) -> Option<Role> {
        let outputs = shell.outputs.borrow();
        let output = outputs.handle(self.output)?;
        let cover = self
            .lock
            .get_lock_surface(surface, output, &shell.queue, key);
        Some(Role::Lock(cover))
    }
}

impl Shell {
    /// Returns whether the session is locked, from the answer of the compositor to
    /// the end of the lock. No window behind it may come to the front, move or take
    /// the keyboard with a press then.
    pub(super) fn is_locked(&self) -> bool {
        let state = self
            .lock
            .as_ref()
            .map(|lock| lock.state.read(|state| *state));
        matches!(state, Some(LockState::Locked | LockState::Unlocking))
    }

    /// Returns whether the app asked for the lock and the compositor has not answered.
    #[cfg(feature = "a11y")]
    pub(super) fn is_locking(&self) -> bool {
        let state = self.lock.as_ref().map(|lock| &lock.state);
        state.is_some_and(|state| state.read(|state| *state == LockState::Locking))
    }

    /// Returns the window that events call `key`, if it is open and may hear of them.
    /// While the session is locked only what covers a monitor does.
    pub(super) fn hearing(&self, key: u64) -> Option<Rc<Shown>> {
        let locked = self
            .lock
            .as_ref()
            .is_some_and(|lock| lock.state.read(|state| *state) == LockState::Locked);
        self.window(key)
            .filter(|window| !locked || window.guard.is_some())
    }
}

impl Run {
    /// Does what the compositor's `answer` about the lock means. An answer after
    /// [`unlock`] changes nothing.
    pub(super) fn hear_lock(&mut self, driver: &mut Driver, answer: Answer) {
        let shell = Rc::clone(&self.state.0);
        let Some(lock) = &shell.lock else {
            return;
        };
        let granted = match lock.state.read(|state| *state) {
            LockState::Locking => false,
            LockState::Locked => true,
            _ => return,
        };
        if let Answer::Locked = answer {
            self.take_desktop_away(driver);
            lock.state.set(LockState::Locked);
            #[cfg(feature = "a11y")]
            super::reader::follow(driver);
            return;
        }
        let Some(held) = lock.held.take() else {
            return;
        };
        if granted {
            held.object.unlock_and_destroy();
        } else {
            held.object.destroy();
        }
        lock.state.set(if granted {
            LockState::Ended
        } else {
            LockState::Refused
        });
        uncover(driver, held.covers);
        #[cfg(feature = "a11y")]
        super::reader::follow(driver);
        if granted {
            self.give_desktop_back(driver);
        }
        driver.release();
    }

    /// Keeps a surface on each monitor while there is a lock, and ends one that the
    /// app unlocked.
    pub(super) fn follow_lock(&mut self, driver: &mut Driver) {
        let shell = Rc::clone(&self.state.0);
        let Some(lock) = &shell.lock else {
            return;
        };
        let asked = lock.asked.take();
        if lock.state.read(|state| *state) != LockState::Unlocking {
            return self.cover(driver, lock, asked);
        }
        let covers = lock.held.borrow_mut().as_mut().map(|held| {
            let covers = &mut held.covers;
            std::mem::take(covers)
        });
        uncover(driver, covers.unwrap_or_default());
        if lock.confirmed.get() {
            lock.held.take();
            lock.state.set(LockState::Unlocked);
            #[cfg(feature = "a11y")]
            super::reader::follow(driver);
            driver.release();
        } else if let Patience::Until(until) = lock.patience.get()
            && until <= self.heard
        {
            lock.patience.set(Patience::Over);
            driver.release();
        }
    }

    /// Takes the pointer, the keyboard, the focus and the dragged files from the
    /// other windows of the app, so that what is held there is let go, what opened
    /// inside of them closes, and no press there counts for a menu later. They hear
    /// the end of everything here, because what the compositor says of it later is
    /// dropped. The menus close last, because the app can open one in answer to the
    /// rest.
    fn take_desktop_away(&mut self, driver: &mut Driver) {
        let shell = Rc::clone(&self.state.0);
        let below = |key| {
            let window = shell.window(key);
            window.is_none_or(|window| window.guard.is_none())
        };
        let mut left = Vec::new();
        {
            let mut seats = shell.seats.borrow_mut();
            seats.take_from(below);
            seats.take_inputs(&mut left);
        }
        self.hand_over(driver, &mut left);
        self.each(driver, |driver, surface, window| {
            if window.guard.is_none() {
                let away = vec![
                    InputEvent::WindowFocus(false),
                    InputEvent::FileHoverCancelled,
                    InputEvent::pointer_left(),
                    InputEvent::Pinch {
                        phase: GesturePhase::Cancelled,
                        scale: 1.0,
                    },
                ];
                driver.event(surface, BackendEvent::Input(away));
            }
        });
        self.state.0.kept.take();
        while !driver.closing()
            && let Some(menu) = self.state.0.last_menu()
        {
            self.close_menu(driver, &menu);
        }
    }

    /// Tells the other windows of the app who came back to them before the
    /// compositor said that the lock is over.
    fn give_desktop_back(&mut self, driver: &mut Driver) {
        let mut inputs = Vec::new();
        for pane in &driver.panes {
            if let Backend::Layer(window) = &pane.backend {
                inputs.extend(window.0.greeting());
            }
        }
        self.hand_over(driver, &mut inputs);
    }

    /// Gives each monitor a surface that has none, and takes away those whose
    /// monitor is gone. Looks at the monitors only if the app or the compositor
    /// `asked` for that, or when one has waited long enough for another surface.
    ///
    /// The app opens such a surface as what the compositor has, a layer surface or
    /// an ordinary window, since it would refuse to open anything else.
    fn cover(&mut self, driver: &mut Driver, lock: &SessionLock, asked: bool) {
        let heard = self.heard;
        let mut gone = Vec::new();
        let (mut bare, mut view) = (Vec::new(), None);
        if let Some(held) = lock.held.borrow_mut().as_mut() {
            let waited = |cover: &Cover| cover.again.is_some_and(|again| again <= heard);
            if !asked && !held.covers.iter().any(waited) {
                return;
            }
            let outputs = self.state.0.outputs.borrow().list();
            held.covers.retain(|cover| {
                let there = outputs.iter().any(|output| output.id == cover.output);
                if !there {
                    gone.push(cover.window.id());
                }
                there && !waited(cover)
            });
            let covered = |output: &Output| held.covers.iter().any(|one| one.output == output.id);
            bare.extend(outputs.into_iter().filter(|output| !covered(output)));
            view = Some(Rc::clone(&held.view));
        }
        for surface in gone {
            driver.event(surface, BackendEvent::Closed);
        }
        let Some(view) = view.filter(|_| !bare.is_empty()) else {
            return;
        };
        for output in bare {
            let attributes = WindowAttributes::new()
                .size(output.size)
                .output(output.id)
                .decorations(false);
            let attributes = if self.state.0.layers.is_some() {
                attributes.layer(LayerAttributes::default())
            } else {
                attributes
            };
            let (id, view) = (output.id, Rc::clone(&view));
            driver.app.configure(|_| {
                let window = window::open(attributes, move || view(output));
                if let Some(held) = lock.held.borrow_mut().as_mut() {
                    held.covers.push(Cover {
                        output: id,
                        window,
                        again: None,
                    });
                }
            });
        }
    }
}

/// Takes the surfaces of the monitors away.
fn uncover(driver: &mut Driver, covers: Vec<Cover>) {
    for cover in covers {
        driver.event(cover.window.id(), BackendEvent::Closed);
    }
}

impl Dispatch<ExtSessionLockV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ExtSessionLockV1,
        event: ext_session_lock_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let answer = match event {
            ext_session_lock_v1::Event::Locked => Answer::Locked,
            ext_session_lock_v1::Event::Finished => Answer::Finished,
            _ => return,
        };
        let mut seats = state.0.seats.borrow_mut();
        seats.hear_said(Said::Lock(answer));
    }
}

impl Dispatch<ExtSessionLockSurfaceV1, u64> for State {
    fn event(
        state: &mut Self,
        _: &ExtSessionLockSurfaceV1,
        event: ext_session_lock_surface_v1::Event,
        key: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_session_lock_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
            && let Some(window) = state.0.window(*key)
        {
            window.configure.set(Some(Configure {
                serial,
                size: (width, height),
            }));
        }
    }
}

/// Names the answer that comes once the compositor has read that the session is
/// unlocked.
struct Unlocked;

impl Dispatch<WlCallback, Unlocked> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        _: &Unlocked,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_callback::Event::Done { .. })
            && let Some(lock) = &state.0.lock
        {
            lock.confirmed.set(true);
        }
    }
}

impl Dispatch<ExtSessionLockManagerV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ExtSessionLockManagerV1,
        _: ext_session_lock_manager_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
