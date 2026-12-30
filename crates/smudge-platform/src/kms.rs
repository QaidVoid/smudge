//! An app full screen on a display without any window system, for kiosks, greeters and
//! devices with a screen of their own.
//!
//! [`run`] takes a graphics card and the input devices of the seat, sets the mode of one
//! monitor and shows the app there until it closes. There is no window system, so there is
//! one window, no input method and no clipboard that other programs see. A keyboard types
//! by the layout that `XKB_DEFAULT_LAYOUT` and its companions name, with the dead keys and
//! compose sequences of the locale.
//!
//! The CPU renderer draws every frame. Nothing here loads a C library, so a static program
//! can run this way.
//!
//! Linux has this module, with the `kms` feature.

use std::cell::{Cell, RefCell};
use std::io;
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustix::event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll};
use smudge_core::app::App;
use smudge_core::diagnostics::warn;
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Point, Size};
use smudge_core::window::{Cursor, Output, OutputId};

use crate::backend::{
    DriverHandle, ExternalEvent, ExternalPresenter, ExternalWindow, Setup, SurfaceRequest,
};
use crate::bus::login::Number;
use crate::error::BackendError;

pub use crate::error::PlatformError;
pub use crate::window::WindowOptions;

mod cursor;
mod device;
#[cfg(test)]
mod fake;
mod input;
mod keys;
mod nodes;
mod present;
mod seat;

use cursor::Picture;
use device::{Card, Monitor, capabilities};
use input::{Device, Inputs, Raw, Source};
use keys::Keys;
use nodes::Node;
use present::{Frames, Pointer, Shared};
use seat::{Seat, TakenCard, leave_desktops_alone};

/// How far apart the frames are of a display that does not tell its refresh rate.
const PERIOD: Duration = Duration::from_micros(16_667);

/// A resolution of a monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    /// How many pixels a row has.
    pub width: u32,
    /// How many rows there are.
    pub height: u32,
    /// How many times a second the picture refreshes, rounded, or `None` for any rate.
    pub refresh: Option<u32>,
}

/// How [`run`] shows an app.
#[derive(Debug, Default)]
pub struct KmsOptions {
    /// The connector of the monitor to show the app on, by the name the kernel has for it,
    /// such as `HDMI-A-1`. By default that is the first one with a monitor. Without a
    /// monitor on it the app runs and shows nothing until there is one.
    pub connector: Option<String>,
    /// The mode to set. By default, and where the monitor has no such mode, that is the one
    /// the monitor prefers.
    pub mode: Option<Mode>,
    /// How many pixels make a logical one. By default that is 2 on a monitor that tells of
    /// at least 192 pixels per inch, and 1 on every other. A number that is not positive
    /// counts as none.
    pub scale: Option<f32>,
    /// The settings of an app in a window. Those of the window itself have no effect here,
    /// apart from its clear color.
    pub window: WindowOptions,
}

/// Shows the app that `build` creates full screen on a monitor, until it closes.
///
/// The login manager gives the devices of the seat, and takes them while another terminal
/// shows. Where none knows this program, it needs the permission to open them. Inside of a
/// desktop this fails and touches nothing.
///
/// # Errors
///
/// Returns [`PlatformError::Backend`] inside of a desktop and when no graphics card can be
/// taken, with what is missing for each, and [`PlatformError::ClearColor`] for a translucent clear color. An
/// input device that cannot be taken is left out with a warning.
///
/// # Examples
///
/// ```no_run
/// use smudge_core::widget::panel;
/// use smudge_platform::kms::{self, KmsOptions};
///
/// kms::run(KmsOptions::default(), panel)?;
/// # Ok::<(), kms::PlatformError>(())
/// ```
pub fn run<E: IntoElement + 'static>(
    options: KmsOptions,
    build: impl FnOnce() -> E + 'static,
) -> Result<(), PlatformError> {
    run_with(options, build, |_| {})
}

/// Does what [`run`] does, and hands the app to `configure` before its first frame.
///
/// # Errors
///
/// Returns the same errors as [`run`].
pub fn run_with<E: IntoElement + 'static>(
    options: KmsOptions,
    build: impl FnOnce() -> E + 'static,
    configure: impl FnOnce(&mut App) + 'static,
) -> Result<(), PlatformError> {
    leave_desktops_alone(|name| std::env::var(name).ok())?;
    let mut seat = Seat::open()?;
    let card = seat.take_card(options.connector.as_deref())?;
    let keys = Keys::from_environment();
    let mut kiosk = Kiosk::open(options, keys, seat, card, build, configure)?;
    kiosk.look();
    while kiosk.is_open() {
        let until = kiosk.turn();
        kiosk.sleep(until)?;
    }
    kiosk.finish()
}

/// What the app asks of its window.
#[derive(Default)]
struct Window {
    /// Whether the app wants a frame.
    wanted: Cell<bool>,
    cursor: Cell<Cursor>,
    hidden: Cell<bool>,
    locked: Cell<bool>,
    refresh: Cell<Option<u32>>,
    /// The card with an open monitor, for the next presenter.
    card: RefCell<Option<Rc<dyn Card>>>,
    shared: Rc<Shared>,
    /// The monitors, for the first build of the app.
    outputs: RefCell<Vec<Output>>,
}

impl ExternalWindow for Window {
    fn request(&self, request: SurfaceRequest<'_>) -> bool {
        match request {
            SurfaceRequest::Cursor(cursor) => self.cursor.set(cursor),
            SurfaceRequest::CursorVisible(visible) => self.hidden.set(!visible),
            SurfaceRequest::PointerLock(locked) => self.locked.set(locked),
            SurfaceRequest::InhibitIdle(_) => {}
            _ => return false,
        }
        true
    }

    fn prepare(&self, app: &mut App) {
        app.set_outputs(self.outputs.take());
        if let Some(card) = &*self.card.borrow() {
            app.set_capabilities(capabilities(&**card));
        }
    }

    fn refresh_rate(&self) -> Option<f32> {
        self.refresh.get().map(|rate| rate as f32)
    }

    fn request_redraw(&self) {
        self.wanted.set(true);
    }

    fn presenter(&self, size: (u32, u32)) -> Result<Box<dyn ExternalPresenter>, PlatformError> {
        let card = self.card.borrow().clone();
        let card = card.ok_or(PlatformError::Disconnected)?;
        Ok(Box::new(Frames::new(card, Rc::clone(&self.shared), size)))
    }
}

/// An input device that is taken.
struct Open {
    node: Node,
    /// The device, unless it is paused.
    source: Option<Box<dyn Source>>,
    device: Device,
}

impl Open {
    fn new(node: Node, source: Option<Box<dyn Source>>) -> Open {
        let about = source.as_ref().map(|source| source.about());
        Open {
            node,
            source,
            device: Device::new(about.unwrap_or_default()),
        }
    }

    /// Reads from `source` from now on, which starts with nothing held.
    fn go_on(&mut self, source: Box<dyn Source>) {
        self.device = Device::new(source.about());
        self.source = Some(source);
    }

    /// Whether it moves the pointer now.
    fn points(&self) -> bool {
        self.source.is_some() && self.device.points()
    }
}

/// The monitor that shows the app.
struct Shown {
    monitor: Monitor,
    mode: Mode,
    scale: f32,
}

/// An app on a bare display.
struct Kiosk {
    driver: DriverHandle,
    window: Rc<Window>,
    connector: Option<String>,
    mode: Option<Mode>,
    scale: Option<f32>,
    seat: Seat,
    /// The card that is taken, and the card itself unless it is paused.
    card_node: Option<Node>,
    card: Option<Rc<dyn Card>>,
    shown: Option<Shown>,
    /// The monitors that were there, so that one keeps its number.
    outputs: Vec<Output>,
    inputs: Inputs,
    devices: Vec<Open>,
    /// Ends a sleep, from any thread.
    waker: Arc<OwnedFd>,
    /// When the display refreshed last, and when a frame may come that no flip paces.
    refreshed: Instant,
    next: Instant,
    look: Look,
    /// Scratch for what a device tells.
    raw: Vec<Raw>,
}

/// How the pointer looks now.
#[derive(Default)]
struct Look {
    /// The picture, with the cursor it is of.
    picture: Option<(Cursor, Rc<Picture>)>,
    /// Where the card shows it by itself.
    on_card: Option<(i32, i32)>,
    /// Whether the card cannot, so that the frames have it.
    in_frames: bool,
}

impl Kiosk {
    /// Starts the app on `card` of `seat`.
    fn open<E: IntoElement + 'static>(
        options: KmsOptions,
        keys: Keys,
        seat: Seat,
        TakenCard { node, card }: TakenCard,
        build: impl FnOnce() -> E + 'static,
        configure: impl FnOnce(&mut App) + 'static,
    ) -> Result<Kiosk, PlatformError> {
        let setup = Setup::new(options.window, build, configure)?;
        let flags = EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK;
        let waker = Arc::new(eventfd(0, flags).map_err(asleep)?);
        let monitors = card
            .as_ref()
            .and_then(|card| card.monitors().ok())
            .unwrap_or_default();
        let usable = |scale: &f32| scale.is_finite() && *scale > 0.0;
        let scale = options.scale.filter(usable);
        let outputs = outputs(&monitors, &[], options.mode, scale);
        let window = Rc::new(Window::default());
        window.outputs.replace(outputs.clone());
        window.card.replace(card.clone());
        let wake = Arc::clone(&waker);
        let shown: Rc<dyn ExternalWindow> = Rc::clone(&window) as _;
        let driver = DriverHandle::open(setup, shown, move || {
            let _ = rustix::io::write(&wake, &1_u64.to_ne_bytes());
        })?;
        let mut kiosk = Kiosk {
            driver,
            window,
            connector: options.connector,
            mode: options.mode,
            scale,
            seat,
            card_node: Some(node),
            card,
            shown: None,
            outputs,
            inputs: Inputs::new(keys),
            devices: Vec::new(),
            waker,
            refreshed: Instant::now(),
            next: Instant::now(),
            look: Look::default(),
            raw: Vec::new(),
        };
        kiosk.show(&monitors);
        Ok(kiosk)
    }

    /// Shows the app on the monitor of `monitors` that it is for, if that is there.
    fn show(&mut self, monitors: &[Monitor]) {
        let Some(card) = self.card.clone() else {
            return;
        };
        let Some(monitor) = self.wanted_of(monitors) else {
            return;
        };
        let at = monitor.choose(self.mode);
        let mode = monitor.modes[at];
        if let Err(error) = card.open(monitor, at) {
            return warn(&format!("{} shows nothing: {error}", monitor.name));
        }
        let scale = self.scale.unwrap_or_else(|| monitor.scale(mode));
        let size = Size::new(mode.width as f32 / scale, mode.height as f32 / scale);
        self.inputs.resize(size);
        self.window.refresh.set(mode.refresh);
        self.window.shared.flipping.set(false);
        self.window.shared.lit.set(false);
        let can = capabilities(&*card);
        self.window.card.replace(Some(card));
        self.look = Look::default();
        self.shown = Some(Shown {
            monitor: monitor.clone(),
            mode,
            scale,
        });
        self.next = Instant::now();
        let output = self.output_of(&monitor.name);
        self.driver.app().set_output(output);
        self.driver.app().set_capabilities(can);
        self.driver.event(ExternalEvent::SurfaceCreated {
            size: (mode.width, mode.height),
            scale,
        });
        self.window.wanted.set(true);
    }

    /// Returns the monitor of `monitors` that the app is for.
    fn wanted_of<'a>(&self, monitors: &'a [Monitor]) -> Option<&'a Monitor> {
        match &self.connector {
            Some(name) => monitors.iter().find(|monitor| monitor.name == *name),
            None => monitors.first(),
        }
    }

    fn output_of(&self, name: &str) -> Option<OutputId> {
        let named = |output: &&Output| output.name.as_deref() == Some(name);
        self.outputs.iter().find(named).map(|output| output.id)
    }

    /// Lets go of the input device `number`, and of what is held on it.
    fn drop_input(&mut self, number: Number) {
        self.pause_input(number);
        self.devices.retain(|open| open.node.number != number);
    }

    /// Reads the input device `number` no more, and lets go of what is held on it.
    fn pause_input(&mut self, number: Number) {
        if let Some(at) = self.device(number)
            && self.devices[at].source.take().is_some()
        {
            let mut inputs = self.driver.spare_inputs();
            self.inputs
                .release(&mut self.devices[at].device, &mut inputs);
            self.driver.event(ExternalEvent::Input(inputs));
        }
    }

    fn is_open(&self) -> bool {
        !self.driver.closing()
    }

    fn finish(mut self) -> Result<(), PlatformError> {
        self.drop_card();
        if let Some(login) = self.seat.login() {
            login.release_control();
        }
        self.driver.finish()
    }

    /// Runs what is due and draws the frame that is, and returns when to turn again if
    /// nothing happens before.
    fn turn(&mut self) -> Option<Instant> {
        self.follow_seat();
        let until = self.draw();
        let again = self.seat.again();
        until.map_or(again, |until| {
            Some(again.map_or(until, |again| again.min(until)))
        })
    }

    /// Does that for the app and its display.
    fn draw(&mut self) -> Option<Instant> {
        loop {
            let until = self.driver.turn();
            if self.driver.closing() {
                return None;
            }
            self.show_pointer();
            if self.shown.is_none() || !self.window.wanted.get() {
                return until;
            }
            if self.window.shared.flipping.get() {
                return None;
            }
            let now = Instant::now();
            if now < self.next {
                return Some(until.map_or(self.next, |until| until.clamp(now, self.next)));
            }
            self.window.wanted.set(false);
            let refreshed = self
                .refreshed
                .max(now.checked_sub(self.period()).unwrap_or(now));
            self.driver.event(ExternalEvent::Redraw { refreshed });
            if !self.window.shared.flipping.get() {
                self.refreshed = now;
                self.next = now + self.period();
            }
        }
    }

    fn period(&self) -> Duration {
        let rate = self.shown.as_ref().and_then(|shown| shown.mode.refresh);
        rate.map_or(PERIOD, |rate| Duration::from_secs(1) / rate)
    }

    /// Sleeps until a device tells something, another thread wakes this one or `until`
    /// has come, and takes in what happened.
    fn sleep(&mut self, until: Option<Instant>) -> Result<(), PlatformError> {
        if !self.is_open() {
            return Ok(());
        }
        let wait = until.map(|until| {
            let left = until.saturating_duration_since(Instant::now());
            Timespec::try_from(left).unwrap_or_default()
        });
        let card = self.card.clone();
        let changes = self.seat.changes();
        let idle = &*self.waker;
        let none = || PollFd::new(idle, PollFlags::empty());
        let watched = |fd| PollFd::from_borrowed_fd(fd, PollFlags::IN);
        let mut polled = vec![
            PollFd::new(idle, PollFlags::IN),
            card.as_ref().map_or_else(none, |card| watched(card.fd())),
            changes.map_or_else(none, watched),
            self.seat.watch().unwrap_or_else(none),
        ];
        let devices = self.devices.iter();
        polled.extend(devices.map(|open| {
            let source = open.source.as_ref();
            source.map_or_else(none, |source| watched(source.fd()))
        }));
        match poll(&mut polled, wait.as_ref()) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(error) => return Err(asleep(error).into()),
        }
        let told: Vec<bool> = polled.iter().map(|one| !one.revents().is_empty()).collect();
        drop(polled);
        if told[0] {
            let _ = rustix::io::read(&*self.waker, &mut [0; 8]);
        }
        if let Some(card) = &card
            && told[1]
        {
            self.take_flips(&**card);
        }
        self.read_inputs(&told[4..]);
        if told[3]
            && let Some(login) = self.seat.login()
        {
            login.listen();
        }
        if told[2] && self.seat.has_changed() {
            self.look();
        }
        Ok(())
    }

    fn take_flips(&mut self, card: &dyn Card) {
        match card.take_flips() {
            Ok(true) => {
                self.window.shared.flipping.set(false);
                self.refreshed = Instant::now();
                self.next = self.refreshed;
            }
            Ok(false) => {}
            Err(error) => {
                warn(&format!("the graphics card is gone: {error}"));
                self.drop_card();
                if self.seat.login().is_none() {
                    self.card_node = None;
                }
            }
        }
    }

    /// Lets go of the card, so that nothing shows until there is one again.
    fn drop_card(&mut self) {
        if self.shown.take().is_some() {
            self.driver.event(ExternalEvent::SurfaceLost);
        }
        self.window.card.take();
        self.card = None;
    }

    /// Hands the app what the devices tell that `told` names.
    fn read_inputs(&mut self, told: &[bool]) {
        let mut inputs = self.driver.spare_inputs();
        let mut gone = Vec::new();
        self.inputs.locked = self.window.locked.get();
        for (open, told) in self.devices.iter_mut().zip(told) {
            if !told {
                continue;
            }
            let Some(source) = &mut open.source else {
                continue;
            };
            let read = source.read(&mut self.raw);
            for raw in self.raw.drain(..) {
                self.inputs.take(&mut open.device, raw, &mut inputs);
            }
            if read.is_err() {
                gone.push(open.node.number);
            }
        }
        if !inputs.is_empty() {
            self.driver.event(ExternalEvent::Input(inputs));
        }
        for number in gone {
            if self.seat.login().is_some() {
                self.pause_input(number);
            } else {
                self.drop_input(number);
            }
        }
    }

    /// Shows the pointer as the app wants it, where it is.
    fn show_pointer(&mut self) {
        let (Some(shown), Some(card)) = (&self.shown, &self.card) else {
            return;
        };
        let shared = &self.window.shared;
        if !shared.lit.get() {
            return;
        }
        let points = self.devices.iter().any(|open| open.points());
        if !points || self.window.hidden.get() {
            if self.look.on_card.take().is_some() {
                let _ = card.set_cursor(None);
            }
            if shared.pointer.take().is_some() {
                self.window.wanted.set(true);
            }
            return;
        }
        let cursor = self.window.cursor.get();
        let known = self.look.picture.take().filter(|(of, _)| *of == cursor);
        let fresh = known.is_none();
        let (_, picture) =
            known.unwrap_or_else(|| (cursor, Rc::new(Picture::of(cursor, shown.scale))));
        let at = |at: f32, tip: u32| (at * shown.scale).round() as i32 - tip.cast_signed();
        let Point { x, y } = self.inputs.position;
        let corner = (at(x, picture.tip.0), at(y, picture.tip.1));
        if !self.look.in_frames && self.look.on_card.is_none_or(|old| fresh || old != corner) {
            let new = fresh || self.look.on_card.is_none();
            let set = if new {
                card.set_cursor(Some(&picture))
            } else {
                Ok(())
            };
            match set.and_then(|()| card.move_cursor(corner.0, corner.1)) {
                Ok(()) => self.look.on_card = Some(corner),
                Err(_) => {
                    let _ = card.set_cursor(None);
                    self.look.on_card = None;
                    self.look.in_frames = true;
                }
            }
        }
        if self.look.in_frames {
            let pointer = Pointer {
                picture: Rc::clone(&picture),
                corner,
            };
            let old = shared.pointer.replace(Some(pointer.clone()));
            if old != Some(pointer) {
                self.window.wanted.set(true);
            }
        }
        self.look.picture = Some((cursor, picture));
    }
}

/// Describes `monitors` for the app, side by side, in the mode that each has or would get.
/// One that is in `before` keeps its number.
fn outputs(
    monitors: &[Monitor],
    before: &[Output],
    mode: Option<Mode>,
    scale: Option<f32>,
) -> Vec<Output> {
    let mut left = 0.0;
    let describe = |monitor: &Monitor| {
        let mode = monitor.modes[monitor.choose(mode)];
        let scale = scale.unwrap_or_else(|| monitor.scale(mode));
        let mut known = before.iter();
        let known = known.find(|output| output.name.as_ref() == Some(&monitor.name));
        let mut output = Output::new(known.map_or_else(OutputId::unique, |known| known.id));
        output.name = Some(monitor.name.clone());
        output.position = Point { x: left, y: 0.0 };
        output.size = Size::new(mode.width as f32 / scale, mode.height as f32 / scale);
        output.scale = scale;
        output.refresh_rate = mode.refresh.map(|rate| rate as f32);
        left += output.size.width;
        output
    };
    monitors.iter().map(describe).collect()
}

/// Says that the run loop cannot sleep because of `error`.
fn asleep(error: rustix::io::Errno) -> BackendError {
    BackendError::new("the run loop could not wait", io::Error::from(error))
}

#[cfg(test)]
#[path = "kms_tests.rs"]
mod tests;
