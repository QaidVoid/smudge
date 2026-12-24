//! The app of the process, and the view that shows it.
//!
//! The methods of [`Host`] are the native methods that the [`wire`] module
//! describes, and return what those return.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use smudge_core::app::{App, FrameOutput};
use smudge_core::clipboard::Clipboard;
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{PointerKind, TextTouch};
use smudge_core::style::{Edges, WritingDirection};
use smudge_core::text::TextScale;
use smudge_core::window::{BackEdge, BackProgress, Cursor, Locale};
use smudge_platform::PlatformError;
use smudge_platform::backend::{
    DriverHandle, ExternalEvent, ExternalPresenter, ExternalWindow, Outcome, SurfaceRequest,
};

use self::appearance::Appearance;
use self::bars::Bars;
use self::keyboard::{Call, Keyboard, Report, Source};
use self::saved::Restored;
use self::services::{Place, Services, SystemClipboard};
use crate::bitmaps::Pixels;
use crate::bridge::{Bridges, HostedSlot, Reply};
use crate::encode::Encoder;
use crate::motion::{Motion, Pointers};
use crate::{run, wire};

pub(crate) mod appearance;
mod bars;
pub(crate) mod keyboard;
mod menu;
#[cfg(feature = "a11y")]
mod reader;
pub(crate) mod saved;
mod services;

/// What the app assumes before a view says anything.
const NO_INSETS: (Edges<f32>, f32) = (Edges::all(0.0), 0.0);

/// How long the app may take for a call of the keyboard before a debug build
/// says so.
const SLOW: Duration = Duration::from_millis(16);

/// How long a time that has passed waits for the frame that is asked for. The
/// frame runs what is due, and may not come.
const LATE: Duration = Duration::from_millis(100);

/// The app and the view of this process.
pub(crate) struct Host {
    canvas: Rc<Canvas>,
    bridges: Rc<Bridges>,
    app: Option<DriverHandle>,
    view: Option<View>,
    /// The surface the app draws on: its size in physical pixels, and its
    /// scale.
    surface: Option<((u32, u32), f32)>,
    /// What the pointers over the view hold.
    pointers: Pointers,
    keyboard: Keyboard,
    #[cfg(feature = "a11y")]
    reader: reader::Reader,
    /// Whether the app knows itself as paused.
    paused: bool,
    /// What the app knows of the bars and the keyboard, in logical pixels.
    insets: (Edges<f32>, f32),
    /// Whether the app shows how far a back gesture has come.
    pulled: bool,
    /// When the app wants to turn again.
    until: Option<Instant>,
    /// Calls the app's `main`, which hands the app over.
    main: Box<dyn Fn()>,
    log: fn(&str),
    /// Whether the log has said that the app draws what this crate skips.
    told: bool,
    /// Whether the log says that a hosted view does not show.
    told_hidden: bool,
    /// The languages that the package of a debug build lists, until they are
    /// compared with the ones that the app names.
    listed: Option<String>,
    /// The state of the selection outside of a field that Java last ticked for.
    selection: Option<u64>,
    /// The same moment on the clocks of Rust and of Java. Taking it once keeps
    /// the steps between the refreshes exact.
    clock: Option<(Instant, i64)>,
    /// Readable while the app has work that no call brings.
    woken: UnixStream,
}

/// The view that shows the app now.
struct View {
    number: i32,
    size: (u32, u32),
    scale: f32,
    /// Whether its activity is on the screen.
    started: bool,
    /// Whether something else has the person's attention.
    paused: bool,
    /// What the system's bars and the cutout cover, in physical pixels.
    bars: Edges<i32>,
    /// How far the keyboard reaches from the bottom of the view.
    keyboard: i32,
}

impl Host {
    /// Creates a host without a view, which calls `main` for its first one
    /// and writes what goes wrong to `log`.
    ///
    /// # Errors
    ///
    /// Returns the error that kept the process from getting a pair of
    /// sockets.
    pub(crate) fn new(main: impl Fn() + 'static, log: fn(&str)) -> io::Result<Host> {
        let (woken, wake) = UnixStream::pair()?;
        woken.set_nonblocking(true)?;
        wake.set_nonblocking(true)?;
        let canvas = Rc::new(Canvas {
            encoder: RefCell::new(Encoder::new()),
            open: Cell::new(false),
            redraw: Cell::new(false),
            picture: Cell::new(false),
            light: Cell::default(),
            covered: Cell::default(),
            appearance: Cell::default(),
            locale: RefCell::default(),
            called: Cell::new(false),
            refresh_rate: Cell::default(),
            services: Rc::default(),
            restored: Restored::new(log),
            wake: Arc::new(wake),
        });
        let asked = Rc::downgrade(&canvas);
        let bridges = Bridges::host(move || {
            if let Some(canvas) = asked.upgrade().filter(|canvas| !canvas.called.get()) {
                ring(&*canvas.wake);
            }
        });
        Ok(Host {
            canvas,
            bridges,
            app: None,
            view: None,
            surface: None,
            pointers: Pointers::default(),
            keyboard: Keyboard::default(),
            #[cfg(feature = "a11y")]
            reader: reader::Reader::default(),
            paused: false,
            insets: NO_INSETS,
            pulled: false,
            until: None,
            main: Box::new(main),
            log,
            told: false,
            told_hidden: false,
            listed: None,
            selection: None,
            clock: None,
            woken,
        })
    }

    /// Returns a descriptor of its own that becomes readable when the app has
    /// work that no call brings, mostly from another thread. The first call
    /// also learns what `now` is on the clock of Java, in nanoseconds.
    ///
    /// # Errors
    ///
    /// Returns the error that kept the process from opening it.
    pub(crate) fn wakes(&mut self, now: i64) -> io::Result<OwnedFd> {
        self.clock.get_or_insert_with(|| (Instant::now(), now));
        self.woken.try_clone().map(OwnedFd::from)
    }

    pub(crate) fn create(&mut self, view: i32, width: i32, height: i32, density: f32) -> i32 {
        self.call(|host| {
            if host.app.is_none() {
                host.canvas.services.forget();
            }
            host.view = None;
            host.follow();
            host.turn();
            host.canvas.encoder.borrow_mut().forget();
            host.keyboard.leave_view(host.app.as_mut());
            #[cfg(feature = "a11y")]
            host.unread();
            host.view = Some(View {
                number: view,
                size: size(width, height),
                scale: scale(density),
                started: false,
                paused: false,
                bars: Edges::all(0),
                keyboard: 0,
            });
            if host.app.is_none() {
                host.launch();
            }
            host.follow();
            host.turn();
        })
    }

    pub(crate) fn started(&mut self, view: i32) -> i32 {
        self.change(view, |view| view.started = true)
    }

    pub(crate) fn resized(&mut self, view: i32, width: i32, height: i32, density: f32) -> i32 {
        self.change(view, |view| {
            view.size = size(width, height);
            view.scale = scale(density);
        })
    }

    pub(crate) fn stopped(&mut self, view: i32) -> i32 {
        self.change(view, |view| view.started = false)
    }

    pub(crate) fn destroyed(&mut self, view: i32, finishing: bool) -> i32 {
        self.call(|host| {
            if host.shows(view) {
                host.view = None;
                #[cfg(feature = "a11y")]
                host.unread();
                host.follow();
            }
            if finishing
                && host.view.is_none()
                && let Some(app) = &mut host.app
            {
                app.event(ExternalEvent::Closed);
            }
            host.turn();
        })
    }

    pub(crate) fn paused(&mut self, view: i32, paused: bool) -> i32 {
        self.change(view, |view| view.paused = paused)
    }

    pub(crate) fn insets(
        &mut self,
        view: i32,
        bars: Edges<i32>,
        keyboard: i32,
        ahead: bool,
    ) -> i32 {
        self.change(view, |view| {
            view.bars = bars;
            if !ahead {
                view.keyboard = keyboard;
            }
        })
    }

    pub(crate) fn font_scale(&mut self, sizes: [f32; TextScale::SAMPLED.len()]) -> i32 {
        self.call(|host| {
            if let Some(app) = &mut host.app {
                app.event(ExternalEvent::TextScale(TextScale::sampled(sizes)));
            }
            host.turn();
        })
    }

    /// Takes what Android's settings say, also before the app starts, so that
    /// its first frame fits them.
    pub(crate) fn appearance(&mut self, appearance: Appearance) -> i32 {
        self.call(|host| {
            if host.canvas.appearance.replace(appearance) != appearance {
                if let Some(app) = &mut host.app {
                    appearance.report(app.app());
                }
                host.follow_changes();
            }
            host.turn();
        })
    }

    /// Takes the person's languages, joined with commas, the one whose formats
    /// dates and numbers take, and whether their clock counts 24 hours, also
    /// before the app starts. `listed` has the languages that the package of a
    /// debug build lists, joined in the same way.
    pub(crate) fn locale(
        &mut self,
        languages: &str,
        formats: &str,
        hours_24: bool,
        listed: Option<String>,
    ) -> i32 {
        self.call(|host| {
            let mut locale = Locale::default();
            locale.languages = tags(languages).map(String::from).collect();
            locale.formats = tags(formats).next().map(String::from);
            locale.hours_24 = Some(hours_24);
            if *host.canvas.locale.borrow() != locale {
                host.canvas.locale.replace(locale.clone());
                if let Some(app) = &mut host.app {
                    app.app().set_system_locale(locale);
                }
                host.follow_changes();
            }
            if host.app.is_none() {
                host.listed = listed;
            }
            host.turn();
        })
    }

    pub(crate) fn back_moves(&mut self, view: i32, progress: f32, edge: i32) -> i32 {
        let edge = match edge {
            0 => Some(BackEdge::Left),
            1 => Some(BackEdge::Right),
            _ => None,
        };
        self.back_event(view, |host, app| {
            host.pulled = true;
            let progress = BackProgress::new(progress, edge);
            app.event(ExternalEvent::BackProgress(Some(progress)));
        })
    }

    pub(crate) fn back_stops(&mut self, view: i32) -> i32 {
        self.back_event(view, |host, app| {
            host.pulled = false;
            app.event(ExternalEvent::BackProgress(None));
        })
    }

    pub(crate) fn back(&mut self, view: i32) -> i32 {
        self.back_event(view, |host, app| {
            host.pulled = false;
            app.event(ExternalEvent::Back);
        })
    }

    pub(crate) fn frame(&mut self, view: i32, time: i64) -> i32 {
        self.call(|host| {
            if !host.shows(view) {
                return;
            }
            let refreshed = host.refreshed(time);
            if host.canvas.redraw.take()
                && let Some(app) = &mut host.app
            {
                app.event(ExternalEvent::Redraw { refreshed });
                host.keyboard.drawn(app.app());
                host.tell_reader();
            }
            host.turn();
        })
    }

    pub(crate) fn motion(&mut self, view: i32, motion: Motion<'_>) -> i32 {
        self.call(|host| {
            let Some((_, scale)) = host.surface.filter(|_| host.shows(view)) else {
                return;
            };
            let mut pointers = std::mem::take(&mut host.pointers);
            let spare = host
                .app
                .as_mut()
                .map(DriverHandle::spare_inputs)
                .unwrap_or_default();
            let now = Instant::now();
            let time = |time| host.moment(time).min(now);
            let inputs = pointers.read(motion, scale, time, spare);
            host.pointers = pointers;
            if let Some(app) = &mut host.app {
                if motion.action == wire::WHEEL {
                    host.keyboard.wheel(app, inputs, motion.buttons);
                } else {
                    host.keyboard.touch(app, inputs);
                }
            }
            host.turn();
        })
    }

    pub(crate) fn focus(&mut self, view: i32, focused: bool) -> i32 {
        self.with_keyboard(view, |keyboard, app| keyboard.focus(app, focused))
    }

    pub(crate) fn key(
        &mut self,
        view: i32,
        connection: i32,
        action: i32,
        code: i32,
        state: i32,
        character: i32,
    ) -> i32 {
        let services = Rc::clone(&self.canvas.services);
        let shown = self.surface.is_some();
        self.with_keyboard(view, |keyboard, app| {
            let source = Source::read(connection);
            let key = keyboard.key(app.app(), source, action, code, state, character);
            if let Some(input) = key {
                services::hand_over(&services, keyboard, app, source, shown, input);
            }
        })
    }

    pub(crate) fn connect(&mut self, view: i32) -> i32 {
        self.call(|host| {
            if host.shows(view)
                && let Some(app) = &mut host.app
            {
                host.keyboard.connect(app.app());
            }
            host.follow_changes();
        })
    }

    pub(crate) fn edit(&mut self, call: Call) -> i32 {
        self.call(|host| {
            let begun = Instant::now();
            if let Some(app) = &mut host.app {
                host.keyboard.edit(app, call);
            }
            host.tell_slow(begun);
            host.follow_changes();
            host.turn();
        })
    }

    /// Returns the answer to a question of the keyboard, whose memory stays
    /// there until the next call.
    pub(crate) fn read(&mut self, connection: i32, what: i32, a: i32, b: i32) -> Option<&[u8]> {
        let app = self.app.as_mut()?.app();
        let scale = self.view.as_ref().map_or(1.0, |view| view.scale);
        let answered = self.keyboard.read(app, connection, what, a, b, scale);
        self.follow_changes();
        answered.then(|| self.keyboard.memory())
    }

    pub(crate) fn long_press(&mut self, millis: i32) -> i32 {
        self.call(|host| {
            if let Some(app) = &mut host.app
                && let Ok(millis) = u64::try_from(millis)
            {
                app.event(ExternalEvent::LongPressTime(Duration::from_millis(millis)));
            }
            host.turn();
        })
    }

    pub(crate) fn refresh_rate(&mut self, rate: f32) -> i32 {
        self.call(|host| {
            host.canvas.refresh_rate.set(Some(rate));
            host.turn();
        })
    }

    /// Runs what another thread sent or what is due. The descriptor is emptied
    /// before that, so what arrives meanwhile makes it readable again.
    pub(crate) fn woke(&mut self) -> i32 {
        self.call(|host| {
            let mut bytes = [0; 64];
            while matches!((&host.woken).read(&mut bytes), Ok(read) if read > 0) {}
            host.turn();
        })
    }

    /// Takes the next thing that a handler of the app shall do. Returns the
    /// memory of its record, which is empty after the last one.
    pub(crate) fn bridge(&self) -> (*const u8, usize) {
        self.bridges.take()
    }

    pub(crate) fn replied(&mut self, call: i32, reply: Reply) -> i32 {
        self.call(|host| {
            host.bridges.replied(call, reply);
            host.turn();
        })
    }

    pub(crate) fn event(&mut self, handler: i32, message: &[u8]) -> i32 {
        self.call(|host| {
            host.bridges.event(handler, message);
            host.turn();
        })
    }

    /// Returns the number of the hosted view that shows at this place with
    /// nothing above it, or zero. For a `finger` a scrollbar is not above it.
    pub(crate) fn view_at(&mut self, view: i32, x: f32, y: f32, finger: bool) -> i32 {
        let shows = self.shows(view);
        let Some((_, scale)) = self.surface.filter(|_| shows) else {
            return 0;
        };
        let position = Point {
            x: x / scale,
            y: y / scale,
        };
        let Some(app) = &mut self.app else {
            return 0;
        };
        if app.is_covered(position) {
            return 0;
        }
        let kind = if finger {
            PointerKind::Touch
        } else {
            PointerKind::Mouse
        };
        let number = |slot: &HostedSlot| if slot.has_view() { slot.number() } else { 0 };
        let number = app.app().widget_under(position, kind, number);
        number.unwrap_or(0)
    }

    /// Moves the app's focus to the slot of a hosted view that took Android's,
    /// unless something hides it from the keyboard.
    pub(crate) fn holds(&mut self, view: i32, number: i32) -> i32 {
        self.with_keyboard(view, |_, app| {
            let app = app.app();
            if let Some(slot) = HostedSlot::of(app, number) {
                app.focus_in_place(slot);
            }
        })
    }

    pub(crate) fn view_height(&mut self, number: i32, width: i32, pixels: i32) -> i32 {
        self.call(|host| {
            host.bridges.view_height(number, width, pixels);
            host.turn();
        })
    }

    pub(crate) fn trim(&mut self) -> i32 {
        self.call(|host| {
            if host.surface.is_none() {
                host.canvas.encoder.borrow_mut().trim();
            }
        })
    }

    /// Returns the integer stream's memory and its length. It stays there
    /// until a method returns another number.
    pub(crate) fn ints(&self) -> (*const Cell<i32>, usize) {
        let encoder = self.canvas.encoder.borrow();
        let data = encoder.ints();
        (data.as_ptr(), data.len())
    }

    /// Returns the float stream's memory like [`Host::ints`].
    pub(crate) fn floats(&self) -> (*const Cell<f32>, usize) {
        let encoder = self.canvas.encoder.borrow();
        let data = encoder.floats();
        (data.as_ptr(), data.len())
    }

    /// Returns the pixels of a bitmap that the last picture brings or changes,
    /// and how many bytes they are. They stay there until the next call.
    pub(crate) fn bitmap(&self, number: i32) -> (*const u8, usize) {
        let encoder = self.canvas.encoder.borrow();
        let pixels = encoder.bitmap(number);
        pixels.map_or((std::ptr::dangling(), 0), Pixels::memory)
    }

    /// Runs one call from Java and answers it. What the app asks for meanwhile
    /// travels in the answer.
    fn call(&mut self, run: impl FnOnce(&mut Host)) -> i32 {
        self.canvas.called.set(true);
        run(self);
        if self.bridges.sweep() {
            self.turn();
        }
        let memory = self.answer();
        self.canvas.called.set(false);
        memory
    }

    /// Returns the moment that Java's clock calls `time`, or this one when no
    /// call told the clock.
    fn moment(&self, time: i64) -> Instant {
        let now = Instant::now();
        let Some((anchor, zero)) = self.clock else {
            return now;
        };
        let apart = Duration::from_nanos(time.abs_diff(zero));
        let moment = if time < zero {
            anchor.checked_sub(apart)
        } else {
            anchor.checked_add(apart)
        };
        moment.unwrap_or(now)
    }

    /// Returns the moment of the refresh at `time`, and sets the clock right.
    ///
    /// A refresh that seems to lie ahead shows that the thread was held up
    /// between the two readings of the clocks, so Rust's was read too late by
    /// that much at least. The time of an input event shows nothing, because
    /// whatever made the event chose it.
    fn refreshed(&mut self, time: i64) -> Instant {
        let (moment, now) = (self.moment(time), Instant::now());
        let ahead = moment.saturating_duration_since(now);
        if let Some((anchor, _)) = &mut self.clock {
            *anchor = anchor.checked_sub(ahead).unwrap_or(*anchor);
        }
        moment.min(now)
    }

    /// Returns whether the app is shown by the view with this number.
    fn shows(&self, number: i32) -> bool {
        self.view.as_ref().is_some_and(|view| view.number == number)
    }

    /// Applies `change` to the view with this number, unless a newer one took
    /// its place.
    fn change(&mut self, number: i32, change: impl FnOnce(&mut View)) -> i32 {
        self.call(|host| {
            match &mut host.view {
                Some(view) if view.number == number => change(view),
                _ => return,
            }
            host.follow();
            host.turn();
        })
    }

    fn with_keyboard(
        &mut self,
        view: i32,
        run: impl FnOnce(&mut Keyboard, &mut DriverHandle),
    ) -> i32 {
        self.call(|host| {
            if host.shows(view)
                && let Some(app) = &mut host.app
            {
                let begun = Instant::now();
                run(&mut host.keyboard, app);
                host.tell_slow(begun);
            }
            host.follow_changes();
            host.turn();
        })
    }

    /// Logs in a debug build that handlers of the app kept the keyboard
    /// waiting, and that calls came for a field without the focus. It never
    /// says what was typed.
    fn tell_slow(&mut self, begun: Instant) {
        let (held, refused) = (begun.elapsed(), self.keyboard.refused());
        if !cfg!(debug_assertions) {
            return;
        }
        if held > SLOW {
            let held = held.as_millis();
            (self.log)(&format!("the app kept the keyboard waiting for {held} ms"));
        }
        if refused > 0 {
            (self.log)("the keyboard called for a field that lost the focus, which does nothing");
        }
    }

    /// Tells a screen reader what the app changed. The places of the widgets are
    /// right after a frame, and as long as none is due.
    fn tell_reader(&mut self) {
        #[cfg(feature = "a11y")]
        if let Some(app) = &mut self.app {
            self.reader.follow(app);
        }
    }

    /// Asks for the frame that shows what the keyboard changed.
    fn follow_changes(&mut self) {
        if let Some(app) = &mut self.app
            && app.app().needs_frame()
        {
            Window(Rc::clone(&self.canvas)).request_redraw();
        }
    }

    /// Runs `event` with an app that takes the back action in this view and
    /// has a surface there. A gesture can go on after the last handler or the
    /// surface went, and then it changes nothing.
    fn back_event(&mut self, view: i32, event: impl FnOnce(&mut Host, &mut DriverHandle)) -> i32 {
        self.call(|host| {
            if host.shows(view)
                && host.surface.is_some()
                && let Some(mut app) = host.app.take()
            {
                if app.takes_back() {
                    event(host, &mut app);
                }
                host.app = Some(app);
            }
            host.turn();
        })
    }

    /// Starts the app that `main` hands over.
    fn launch(&mut self) {
        self.bridges.open();
        self.start();
        if self.app.is_none() {
            self.bridges.end();
            self.bridges.close();
        }
    }

    fn start(&mut self) {
        (self.main)();
        let Some(setup) = run::take() else {
            (self.log)("main returned without running an app");
            return;
        };
        let wake = Arc::clone(&self.canvas.wake);
        let window = Rc::new(Window(Rc::clone(&self.canvas)));
        match DriverHandle::open(setup, window, move || ring(&*wake)) {
            Ok(mut app) => {
                app.app().point_by_finger();
                app.app().mark_pieces();
                self.keyboard.watch(app.app());
                self.compare_languages(app.app().languages());
                self.app = Some(app);
            }
            Err(error) => (self.log)(&format!("the app could not start: {error}")),
        }
    }

    /// Tells the log when the package lists other languages than `named`, the
    /// ones of the app. An app with one language needs no list.
    fn compare_languages(&mut self, named: &[String]) {
        let Some(listed) = self.listed.take() else {
            return;
        };
        let same = |tag: &str, other: &str| plain(tag) == plain(other);
        let missing = named
            .iter()
            .any(|name| !tags(&listed).any(|tag| same(tag, name)));
        let unknown = tags(&listed).any(|tag| !named.iter().any(|name| same(tag, name)));
        if unknown || missing && (named.len() > 1 || !listed.is_empty()) {
            (self.log)(&format!(
                "the package lists the languages [{}] and the app names [{}]. Android offers \
                 the person those of the package, so make the languages in \
                 [package.metadata.smudge.android] the same",
                tags(&listed).collect::<Vec<_>>().join(", "),
                named.join(", ")
            ));
        }
    }

    /// Gives the app what covers the view and the surface that it has now, or
    /// takes that away, and tells it whether it is paused. The surface comes
    /// before the pause, so an app that goes from a paused view to a new one
    /// never counts as active between.
    fn follow(&mut self) {
        self.follow_insets();
        self.follow_surface();
        let paused = self.view.as_ref().map_or(self.paused, |view| view.paused);
        if let Some(app) = self.app.as_mut().filter(|_| paused != self.paused) {
            self.paused = paused;
            app.event(ExternalEvent::Paused(paused));
        }
    }

    fn follow_insets(&mut self) {
        let Some((view, app)) = self.view.as_ref().zip(self.app.as_mut()) else {
            return;
        };
        let logical = |pixels: i32| pixels.max(0) as f32 / view.scale;
        let Edges {
            top,
            right,
            bottom,
            left,
        } = view.bars;
        let safe_area = Edges {
            top: logical(top),
            right: logical(right),
            bottom: logical(bottom),
            left: logical(left),
        };
        let keyboard = logical(view.keyboard.saturating_sub(bottom.max(0)));
        if self.insets != (safe_area, keyboard) {
            self.insets = (safe_area, keyboard);
            self.canvas.covered.set([safe_area.top, safe_area.bottom]);
            app.event(ExternalEvent::Insets {
                safe_area,
                keyboard,
            });
        }
    }

    fn follow_surface(&mut self) {
        let surface = self
            .view
            .as_ref()
            .filter(|view| view.started && view.size.0 > 0 && view.size.1 > 0)
            .map(|view| (view.size, view.scale));
        let Some(app) = self.app.as_mut().filter(|_| surface != self.surface) else {
            return;
        };
        self.canvas.open.set(surface.is_some());
        if self.surface.is_none() {
            self.canvas.services.awake.set(false);
            self.canvas.services.cursor.set((Cursor::Default, true));
        }
        app.event(match (self.surface, surface) {
            (_, None) => ExternalEvent::SurfaceLost,
            (None, Some((size, scale))) => ExternalEvent::SurfaceCreated { size, scale },
            (Some(_), Some((size, scale))) => ExternalEvent::Configured { size, scale },
        });
        if self.surface.is_some() && surface.is_some() {
            app.app().close_text_menu();
        }
        if surface.is_none() {
            if std::mem::take(&mut self.pulled) {
                app.event(ExternalEvent::BackProgress(None));
            }
            self.pointers = Pointers::default();
            self.canvas.redraw.set(false);
        }
        self.surface = surface;
    }

    /// Runs what is due in the app, and ends it once it closes. A back gesture
    /// that nothing takes anymore ends as well.
    fn turn(&mut self) {
        self.until = self.app.as_mut().and_then(DriverHandle::turn);
        if self.pulled
            && let Some(app) = self.app.as_mut().filter(|app| !app.takes_back())
        {
            self.pulled = false;
            app.event(ExternalEvent::BackProgress(None));
        }
        if let Some(app) = self.app.take_if(|app| app.closing()) {
            self.bridges.end();
            if let Err(error) = app.finish() {
                (self.log)(&format!("the app ended: {error}"));
            }
            self.bridges.close();
            self.canvas.open.set(false);
            self.canvas.redraw.set(false);
            self.surface = None;
            self.paused = false;
            self.insets = NO_INSETS;
            self.canvas.covered.take();
            self.pulled = false;
            self.until = None;
        }
    }

    /// Writes what the app wants from Android into the header, and returns
    /// the number of the streams' memory. A frame that is asked for runs what
    /// is due already, so a time that has passed is [`LATE`] with it.
    fn answer(&mut self) -> i32 {
        if !self.canvas.redraw.get() {
            self.tell_reader();
        }
        let scale = self.view.as_ref().map_or(1.0, |view| view.scale);
        let app = self.app.as_mut().map(DriverHandle::app);
        let keyboard = app.map_or_else(Report::default, |app| self.keyboard.report(app, scale));
        let menu = self.menu(scale);
        let ticks = self.end_moved();
        let holder = self.holder();
        let encoder = self.canvas.encoder.borrow();
        let redraw = self.canvas.redraw.get();
        let mut requests = keyboard.requests;
        if ticks {
            requests |= wire::TICK;
        }
        if redraw {
            requests |= wire::FRAME;
        }
        if self.canvas.picture.take() {
            requests |= wire::PICTURE;
            if self.bridges.has_views()
                && let Some(app) = &mut self.app
            {
                let app = app.app();
                encoder.cover(|number| HostedSlot::is_reached(app, number));
            }
            let [top, bottom] = self.canvas.light.get();
            if top {
                requests |= wire::DARK_ICONS;
            }
            if bottom {
                requests |= wire::DARK_ICONS_BELOW;
            }
        }
        if self.app.is_none() && self.view.is_some() {
            requests |= wire::FINISH;
        }
        if self.app.as_ref().is_some_and(DriverHandle::takes_back) {
            requests |= wire::BACK;
        }
        let direction = self.app.as_mut().map(|app| app.app().writing_direction());
        if direction == Some(WritingDirection::RightToLeft) {
            requests |= wire::MIRRORED;
        }
        if self.canvas.services.wait() {
            requests |= wire::SERVICES;
        }
        if self.bridges.wait() {
            requests |= wire::BRIDGE;
        }
        if self.bridges.has_views()
            && let Some(app) = &mut self.app
            && app.app().take_panning()
        {
            requests |= wire::PANS;
        }
        #[cfg(feature = "a11y")]
        if self.reader.has_events() {
            requests |= wire::TELL;
        }
        if self.surface.is_some() && self.canvas.services.awake.get() {
            requests |= wire::SCREEN_ON;
        }
        let app = self.app.as_mut().map(DriverHandle::app);
        if app.is_some_and(|app| app.frame_rate_limit().is_some()) {
            requests |= wire::LIMITED;
        }
        let now = Instant::now();
        let wait = self.until.map_or(-1, |until| {
            let wait = match until.saturating_duration_since(now) {
                Duration::ZERO if redraw => LATE,
                wait => wait,
            };
            i32::try_from(wait.as_nanos().div_ceil(1_000_000)).unwrap_or(i32::MAX)
        });
        let icon = self.canvas.services.icon();
        encoder.ask(requests, wait, keyboard.numbers, menu, icon, holder);
        let (skipped, memory) = (encoder.skipped(), encoder.memory());
        let hides = encoder.hides();
        drop(encoder);
        self.tell(skipped);
        if cfg!(debug_assertions) && hides && !self.told_hidden {
            self.told_hidden = true;
            (self.log)(
                "a hosted view does not show while it or something around it is faded or has rounded corners",
            );
        }
        memory
    }

    /// Returns what stands at [`wire::HOLDER`].
    fn holder(&mut self) -> [i32; 2] {
        let app = self.app.as_mut().map(DriverHandle::app);
        let holder = app.and_then(|app| {
            let id = app.focused().filter(|id| app.is_projected(*id))?;
            let number = app.read_widget(id, HostedSlot::number)?;
            let own = HostedSlot::of(app, number) == Some(id);
            Some([if own { number } else { 0 }, id.as_u64() as i32])
        });
        holder.unwrap_or_default()
    }

    /// Returns whether a finger moved an end of a selection outside of a field
    /// since the last answer.
    fn end_moved(&mut self) -> bool {
        let app = self.app.as_mut().map(DriverHandle::app);
        let dragged = app
            .filter(|app| app.text_touch() == TextTouch::Drags)
            .and_then(|app| app.touch_selection());
        dragged.is_some_and(|selection| {
            let now = Some(selection.revision());
            std::mem::replace(&mut self.selection, now) != now
        })
    }

    /// Returns what the menu over the focused text holds and where it stands,
    /// clear of the bars and the keyboard.
    fn menu(&mut self, scale: f32) -> menu::Report {
        let services = &self.canvas.services;
        let ((width, height), app) = match (&self.surface, &mut self.app) {
            (Some((size, _)), Some(app)) => (*size, app.app()),
            _ => return menu::Report::default(),
        };
        let (bars, keyboard) = self.insets;
        let room = Rect::new(
            bars.left,
            bars.top,
            width as f32 / scale - bars.right,
            height as f32 / scale - bars.bottom - keyboard,
        );
        if app.text_touch() != TextTouch::Menu {
            services.closed.set(false);
        }
        if services.closed.get() {
            services.menu.set(None);
            return menu::Report::default();
        }
        let menu = menu::report(app, services.has_text.get(), room, scale);
        let open = menu[0] != 0;
        services.menu.set(open.then(|| Place::of(app)));
        menu
    }

    /// Logs once that pictures leave operations out.
    fn tell(&mut self, skipped: u32) {
        if skipped > 0 && !self.told {
            self.told = true;
            (self.log)(&format!(
                "left {skipped} drawing operations out, which this version does not know"
            ));
        }
    }
}

/// Runs `call` with the host of a thread, or returns `None` while another call
/// has it.
#[cfg(feature = "a11y")]
pub(crate) fn lend<R>(
    host: &RefCell<Option<Host>>,
    call: impl FnOnce(&mut Host) -> R,
) -> Option<R> {
    host.try_borrow_mut().ok()?.as_mut().map(call)
}

/// Returns the line about a panic for the log. A message can quote what
/// somebody typed, so one that was put together at run time stays out unless
/// `all` is set.
pub(crate) fn describe_panic(place: &str, message: &(dyn Any + Send), all: bool) -> String {
    let message = if let Some(literal) = message.downcast_ref::<&'static str>() {
        literal
    } else if let Some(built) = message.downcast_ref::<String>().filter(|_| all) {
        built
    } else {
        "a message that a release build leaves out, because it can hold typed text"
    };
    format!("panicked at {place}: {message}")
}

/// A size from Java, where a negative one is empty.
fn size(width: i32, height: i32) -> (u32, u32) {
    let whole = |length: i32| u32::try_from(length).unwrap_or(0);
    (whole(width), whole(height))
}

/// A density from Java, or one where it is no sensible number.
fn scale(density: f32) -> f32 {
    if (0.1..=100.0).contains(&density) {
        density
    } else {
        1.0
    }
}

/// What the window and its frames leave for the next answer.
struct Canvas {
    encoder: RefCell<Encoder>,
    /// Whether there is a surface.
    open: Cell<bool>,
    /// Whether the app asked for a frame.
    redraw: Cell<bool>,
    /// Whether the encoder holds a picture that Java has not been told of.
    picture: Cell<bool>,
    /// Whether that picture is light behind the bar at the top and behind the
    /// one at the bottom.
    light: Cell<[bool; 2]>,
    /// How much those two cover, in logical pixels.
    covered: Cell<[f32; 2]>,
    /// What Android's settings say about the look of apps.
    appearance: Cell<Appearance>,
    /// The languages and the clock that the person chose.
    locale: RefCell<Locale>,
    /// Whether a call from Java runs.
    called: Cell<bool>,
    /// How often the display refreshes in a second, once Java told.
    refresh_rate: Cell<Option<f32>>,
    services: Rc<Services>,
    restored: Restored,
    /// Ends the sleep of the thread, through the other end of
    /// [`Host::woken`].
    wake: Arc<UnixStream>,
}

/// Makes the other end readable. A wake that finds the socket full is dropped,
/// because a socket with bytes in it is readable already. One that a signal
/// interrupts is repeated.
fn ring(mut wake: impl Write) {
    while matches!(wake.write(&[1]), Err(error) if error.kind() == io::ErrorKind::Interrupted) {}
}

/// The language tags in a list that Java joined with commas.
fn tags(list: &str) -> impl Iterator<Item = &str> {
    list.split(',').filter(|tag| !tag.is_empty())
}

/// The tag as Android writes it, in small letters. Android knows three languages
/// by an old code too.
fn plain(tag: &str) -> String {
    let tag = tag.to_ascii_lowercase().replace('_', "-");
    let (language, rest) = tag.split_at(tag.find('-').unwrap_or(tag.len()));
    let language = match language {
        "in" => "id",
        "iw" => "he",
        "ji" => "yi",
        now => now,
    };
    format!("{language}{rest}")
}

/// The window of the app, which only notes what the driver asks for.
struct Window(Rc<Canvas>);

impl ExternalWindow for Window {
    fn request(&self, request: SurfaceRequest<'_>) -> bool {
        self.0.services.request(request)
    }

    fn input_done(&self) {
        self.0.services.input_done();
    }

    fn has_input_method(&self) -> bool {
        true
    }

    fn prepare(&self, app: &mut App) {
        self.0.appearance.get().report(app);
        app.set_system_locale(self.0.locale.borrow().clone());
        self.0.restored.give(app);
    }

    fn refresh_rate(&self) -> Option<f32> {
        self.0.refresh_rate.get()
    }

    fn clipboard(&self) -> Box<dyn Clipboard> {
        Box::new(SystemClipboard(Rc::clone(&self.0.services)))
    }

    /// Notes the wish, which travels in the answer to the call that runs. Other
    /// native code on this thread can write a signal between two calls, and
    /// then the wish has to bring a call itself.
    fn request_redraw(&self) {
        let canvas = &self.0;
        if canvas.open.get() && !canvas.redraw.replace(true) && !canvas.called.get() {
            ring(&*canvas.wake);
        }
    }

    fn presenter(&self, size: (u32, u32)) -> Result<Box<dyn ExternalPresenter>, PlatformError> {
        Ok(Box::new(Frames {
            canvas: Rc::clone(&self.0),
            size,
            overlaid: false,
            stale: true,
            bars: Bars::default(),
        }))
    }
}

/// Encodes the frames of one surface.
struct Frames {
    canvas: Rc<Canvas>,
    size: (u32, u32),
    /// Whether the last picture had an overlay.
    overlaid: bool,
    /// Whether the surface has no picture of its size yet.
    stale: bool,
    bars: Bars,
}

impl ExternalPresenter for Frames {
    fn reads_areas(&self) -> bool {
        false
    }

    /// Encodes the frame, unless the picture that Java holds shows it already.
    fn present(&mut self, frame: &FrameOutput<'_>, overlay: Option<&FrameOutput<'_>>) -> Outcome {
        let damaged = |frame: &FrameOutput<'_>| frame.full || !frame.damage.is_empty();
        let changed = self.stale
            || self.overlaid != overlay.is_some()
            || damaged(frame)
            || overlay.is_some_and(damaged);
        if !changed {
            return Outcome::Unchanged;
        }
        self.canvas
            .encoder
            .borrow_mut()
            .encode(frame, overlay, self.size);
        self.canvas.picture.set(true);
        let covered = self.canvas.covered.get();
        self.canvas
            .light
            .set(self.bars.read(frame, self.size, covered));
        self.overlaid = overlay.is_some();
        self.stale = false;
        Outcome::Shown
    }

    fn resize(&mut self, size: (u32, u32)) {
        self.stale |= self.size != size;
        self.size = size;
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
