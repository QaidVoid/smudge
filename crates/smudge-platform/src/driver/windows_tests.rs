//! Tests for several windows in one run, on a window system in memory.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use smudge_core::channel::channel;
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{
    Handled, InputEvent, Key, KeyEvent, Modifiers, Pointer, PointerButton, PointerId,
};
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::style::{Edges, pct, px};
use smudge_core::text::{TextRole, TextScale, text_scale};
use smudge_core::theme::{ColorScheme, ColorToken};
use smudge_core::timer;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{
    self, Activity, Capability, FitContent, LayerAttributes, Output, OutputId, SurfaceError,
    SurfaceId, SurfaceRole, SurfaceState, ToplevelKind, WindowAttributes, WindowCommand,
    WindowHandle,
};

use crate::backend::fake::{FakeLoop, Screen};
use crate::backend::{BackendEvent, SurfaceInfo};
use crate::driver::{DEFAULT_PERIOD, Driver};
use crate::error::BackendError;
use crate::handle::raw_window_handle::HandleError;
use crate::handle::with_window_handles;
use crate::{RunUntil, WindowOptions};

const MS: Duration = Duration::from_millis(1);
const AT: Point = Point { x: 5.0, y: 5.0 };

/// The attributes of a window of 80 by 60 pixels.
fn small(title: &str) -> WindowAttributes {
    WindowAttributes::new()
        .title(title)
        .size(Size::new(80.0, 60.0))
        .clear_color(Color::WHITE)
}

/// A bar as wide as `width` says.
fn bar(width: &RwSignal<f32>) -> Element<Panel> {
    let width = width.clone();
    panel()
        .width(move || px(width.get()))
        .height(px(10.0))
        .background(Color::BLACK)
}

/// Everything a handler covers.
fn pad() -> Element<Panel> {
    panel().width(pct(100.0)).height(pct(100.0))
}

fn click() -> BackendEvent {
    let button = PointerButton::Primary;
    BackendEvent::Input(vec![
        InputEvent::pointer_moved(AT),
        InputEvent::pointer_down(AT, button),
        InputEvent::pointer_up(AT, button),
    ])
}

fn key() -> BackendEvent {
    BackendEvent::Input(vec![InputEvent::Key(KeyEvent {
        key: Key::Enter,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        text: None,
    })])
}

/// The shortcut that shows and hides the devtools.
#[cfg(feature = "_devtools")]
fn devtools_key() -> BackendEvent {
    BackendEvent::Input(vec![InputEvent::Key(KeyEvent {
        key: Key::Character("d".into()),
        pressed: true,
        repeat: false,
        modifiers: Modifiers {
            shift: true,
            control: !cfg!(target_os = "macos"),
            meta: cfg!(target_os = "macos"),
            alt: false,
        },
        text: None,
    })])
}

/// Starts an app with a window of 120 by 80 pixels.
fn start(
    run_until: RunUntil,
    build: impl FnOnce() -> Element<Panel> + 'static,
) -> (FakeLoop, Driver) {
    let mut system = FakeLoop::new();
    let options = WindowOptions {
        run_until,
        ..WindowOptions::default()
    };
    let mut driver = system.start_with(options, build, |_| {});
    system.create(&mut driver, 120, 80, 1.0);
    (system, driver)
}

/// Opens a window from code of the app and lets the loop settle.
fn open(
    system: &mut FakeLoop,
    driver: &mut Driver,
    attributes: WindowAttributes,
    build: impl FnOnce() -> Element<Panel> + 'static,
) -> WindowHandle {
    let mut handle = None;
    driver
        .app
        .configure(|_| handle = Some(window::open(attributes, build)));
    system.settle(driver);
    handle.expect("the configure step ran")
}

fn presents(screen: &Screen) -> usize {
    screen.presents.borrow().len()
}

/// Returns the address of the handles the calling code borrows.
fn borrowed() -> Result<*const (), HandleError> {
    with_window_handles(|handles| std::sync::Arc::as_ptr(&handles.window).cast())
}

#[test]
fn a_closed_window_cleans_up_once_and_the_others_keep_drawing() {
    let width = RwSignal::new(10.0);
    let first = width.clone();
    let (mut system, mut driver) = start(RunUntil::default(), move || bar(&first));
    let cleanups = Rc::new(Cell::new(0));
    let mut handles = Vec::new();
    for title in ["Left", "Middle", "Right"] {
        let (width, cleaned) = (width.clone(), Rc::clone(&cleanups));
        let handle = open(&mut system, &mut driver, small(title), move || {
            Owner::on_cleanup(move || cleaned.set(cleaned.get() + 1));
            bar(&width)
        });
        assert_eq!(handle.state(), SurfaceState::Open);
        handles.push(handle);
    }
    let screens: Vec<_> = handles
        .iter()
        .map(|handle| system.screen_of(handle.id()))
        .collect();
    assert!(screens.iter().all(|screen| presents(screen) == 1));

    system.send_to(&mut driver, handles[1].id(), BackendEvent::Closed);
    assert_eq!(handles[1].state(), SurfaceState::Closed);
    assert_eq!(cleanups.get(), 1);
    assert_eq!(screens[1].presenters.get(), 0);
    assert!(!driver.closing());

    let before = presents(&system.screen);
    width.set(20.0);
    system.settle(&mut driver);
    assert_eq!(presents(&system.screen), before + 1);
    assert_eq!(presents(&screens[0]), 2);
    assert_eq!(presents(&screens[1]), 1, "nothing draws a closed window");
    assert_eq!(presents(&screens[2]), 2);
    assert_eq!(cleanups.get(), 1);
}

#[test]
fn an_idle_app_with_three_windows_sleeps_without_an_end() {
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    for title in ["Left", "Right"] {
        open(&mut system, &mut driver, small(title), pad);
    }
    assert_eq!(system.settle(&mut driver), None);
    let screens = system.others.clone();
    assert!(screens.iter().all(|(_, screen)| presents(screen) == 1));
    let redraws: Vec<_> = screens
        .iter()
        .map(|(_, screen)| screen.redraws.get())
        .collect();
    system.clock.advance(10_000 * MS);
    assert_eq!(system.settle(&mut driver), None);
    assert!(
        screens
            .iter()
            .map(|(_, screen)| screen.redraws.get())
            .eq(redraws)
    );
}

#[test]
fn a_tick_draws_only_the_window_that_runs_it() {
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    let other = open(&mut system, &mut driver, small("Other"), pad);
    let screen = system.screen_of(other.id());
    let ticks = Rc::new(Cell::new(0));
    let counted = Rc::clone(&ticks);
    driver.app.set_tick(move |_| counted.set(counted.get() + 1));
    driver.request_redraws();
    system.settle(&mut driver);
    let before = screen.redraws.get();
    system.pass(&mut driver, 200 * MS);
    assert!(ticks.get() > 5);
    assert_eq!(screen.redraws.get(), before);
}

#[test]
fn the_app_is_active_while_one_of_its_windows_is() {
    use Activity::{Active, Paused, Stopped};
    let heard = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&heard);
    let (mut system, mut driver) = start(RunUntil::LastWindowCloses, move || {
        RenderEffect::new(move || log.borrow_mut().push(window::activity()));
        pad()
    });
    let other = open(&mut system, &mut driver, small("Other"), pad).id();
    let (root, screen) = (driver.root(), system.screen_of(other));
    system.screen.stops.set(true);
    screen.stops.set(true);
    let (ticks, rings) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (ticked, rang) = (Rc::clone(&ticks), Rc::clone(&rings));
    driver.app.set_tick(move |_| ticked.set(ticked.get() + 1));
    driver
        .app
        .configure(|_| timer::every(10 * MS, move || rang.set(rang.get() + 1)).detach());
    let run = |system: &mut FakeLoop, driver: &mut Driver| {
        system.settle(driver);
        ticks.set(0);
        rings.set(0);
        system.pass(driver, 200 * MS);
        (heard.take(), ticks.get() > 5, rings.get() > 5)
    };
    driver.request_redraws();
    assert_eq!(run(&mut system, &mut driver), (vec![Active], true, true));

    system.send(&mut driver, BackendEvent::Paused(true));
    assert_eq!(run(&mut system, &mut driver), (vec![], true, true));
    system.send_to(&mut driver, other, BackendEvent::Paused(true));
    assert_eq!(run(&mut system, &mut driver), (vec![Paused], false, true));

    screen.open.set(false);
    system.send_to(&mut driver, other, BackendEvent::SurfaceLost);
    assert_eq!(run(&mut system, &mut driver), (vec![], false, true));
    system.lose(&mut driver);
    assert_eq!(run(&mut system, &mut driver), (vec![Stopped], false, false));

    system.create(&mut driver, 120, 80, 1.0);
    system.send_to(&mut driver, other, BackendEvent::Paused(false));
    assert_eq!(run(&mut system, &mut driver), (vec![Paused], false, true));
    system.send_to(&mut driver, root, BackendEvent::Paused(false));
    assert_eq!(run(&mut system, &mut driver), (vec![Active], true, true));

    system.send_to(&mut driver, root, BackendEvent::Closed);
    assert_eq!(run(&mut system, &mut driver), (vec![Stopped], false, false));
    assert!(!driver.closing(), "a window is left");
}

#[test]
fn insets_and_the_back_action_concern_one_window_and_the_text_scale_all() {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let watch = |name: &'static str| {
        let (reads, backs) = (Rc::clone(&heard), Rc::clone(&heard));
        move || {
            window::on_back(move || backs.borrow_mut().push((name, "back", 0.0)));
            RenderEffect::new(move || {
                let mut reads = reads.borrow_mut();
                reads.push((name, "keyboard", window::keyboard_inset()));
            });
            pad()
                .width(|| px(text_scale().scaled(10.0, TextRole::Body)))
                .background(Color::BLACK)
        }
    };
    let (mut system, mut driver) = start(RunUntil::default(), watch("first"));
    let other = open(&mut system, &mut driver, small("Other"), watch("other")).id();
    let (screen, root) = (system.screen_of(other), driver.root());
    heard.take();

    let insets = |keyboard| BackendEvent::Insets {
        safe_area: Edges::all(0.0),
        keyboard,
    };
    system.send_to(&mut driver, other, insets(30.0));
    system.send_to(&mut driver, root, insets(20.0));
    system.send_to(&mut driver, other, BackendEvent::Back);
    system.send_to(&mut driver, root, BackendEvent::Back);
    assert_eq!(
        heard.take(),
        [
            ("other", "keyboard", 30.0),
            ("first", "keyboard", 20.0),
            ("other", "back", 0.0),
            ("first", "back", 0.0),
        ]
    );

    let before = [presents(&system.screen), presents(&screen)];
    let twice = TextScale::sampled(TextScale::SAMPLED.map(|size| size * 2.0));
    system.send_to(&mut driver, other, BackendEvent::TextScale(twice));
    let after = [presents(&system.screen), presents(&screen)];
    assert_eq!(after, before.map(|count| count + 1), "both draw it");
}

#[test]
fn code_borrows_the_handles_of_its_own_window() {
    let borrows = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&borrows);
    let (mut system, mut driver) = start(RunUntil::default(), move || {
        pad().on_press(move || log.borrow_mut().push(borrowed()))
    });
    let fired = Rc::new(Cell::new(0));
    let (log, counted) = (Rc::clone(&borrows), Rc::clone(&fired));
    let other = open(&mut system, &mut driver, small("Other"), move || {
        timer::every(10 * MS, move || counted.set(counted.get() + 1)).detach();
        pad().on_press(move || log.borrow_mut().push(borrowed()))
    });
    let root = driver.root();
    system.send_to(&mut driver, other.id(), click());
    system.send_to(&mut driver, root, click());
    let lent: Vec<_> = borrows.take().into_iter().flatten().collect();
    assert_eq!(lent.len(), 2);
    assert_ne!(lent[0], lent[1], "each window has handles of its own");
    driver.app.configure(|_| {
        assert_eq!(borrowed().ok(), Some(lent[1]));
    });

    system.pass(&mut driver, 25 * MS);
    assert_eq!(fired.get(), 2);
    let outside = Rc::clone(&borrows);
    let now = system.clock.now();
    driver.add_deadline(
        now,
        Box::new(move |_| outside.borrow_mut().push(borrowed())),
    );
    system.settle(&mut driver);
    assert!(matches!(
        borrows.take().as_slice(),
        [Err(HandleError::Unavailable)]
    ));

    system.send_to(&mut driver, other.id(), BackendEvent::Closed);
    system.pass(&mut driver, 100 * MS);
    assert_eq!(fired.get(), 2, "the timers of a closed window stop");
    assert!(driver.app.surface_mut(other.id()).is_none());
    drop(driver);
    assert!(matches!(borrowed(), Err(HandleError::Unavailable)));
}

#[test]
fn windows_without_the_focus_keep_their_focused_nodes() {
    let (mut system, mut driver) = start(RunUntil::default(), || pad().focusable());
    let other = open(&mut system, &mut driver, small("Other"), || {
        pad().focusable()
    });
    let surfaces = [driver.root(), other.id()];
    for surface in surfaces {
        system.send_to(&mut driver, surface, click());
        let left = BackendEvent::Input(vec![InputEvent::WindowFocus(false)]);
        system.send_to(&mut driver, surface, left);
    }
    for surface in surfaces {
        let mut app = driver.app.surface_mut(surface).expect("it is open");
        assert!(app.focused().is_some());
        app.frame();
    }
    let focused = Rc::new(Cell::new(true));
    let read = Rc::clone(&focused);
    driver.app.configure(|_| read.set(window::focused()));
    assert!(!focused.get());
}

#[test]
fn a_modal_dialog_blocks_the_window_that_opened_it() {
    let heard = Rc::new(Cell::new(0));
    let (pressed, typed) = (Rc::clone(&heard), Rc::clone(&heard));
    let (mut system, mut driver) = start(RunUntil::default(), move || {
        pad()
            .on_press(move || pressed.set(pressed.get() + 1))
            .on_key(move |_| {
                typed.set(typed.get() + 1);
                Handled::Yes
            })
    });
    let dialog = SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true });
    let ask = open(&mut system, &mut driver, small("Ask").role(dialog), || {
        pad().on_press(window::close)
    });
    let root = driver.root();
    system.send_to(&mut driver, root, click());
    system.send_to(&mut driver, root, key());
    assert_eq!(heard.get(), 0);
    #[cfg(feature = "a11y")]
    {
        let update = driver.on(ask.id(), |pane, app| {
            pane.a11y.update(app, 80.0, 60.0, 1.0, true)
        });
        let update = update.expect("the dialog is open");
        let window = &update.nodes[0].1;
        assert_eq!(window.role(), accesskit::Role::Dialog);
        assert!(window.is_modal());
    }

    system.send_to(&mut driver, ask.id(), click());
    assert_eq!(ask.state(), SurfaceState::Closed, "the dialog takes input");
    system.send_to(&mut driver, root, click());
    system.send_to(&mut driver, root, key());
    assert!(heard.get() >= 2, "the parent takes input again");
}

/// A window and what became of it.
struct Watched {
    handle: WindowHandle,
    /// Every state the window had while something watched it.
    states: Rc<RefCell<Vec<SurfaceState>>>,
    /// How often what it built was cleaned up.
    cleanups: Rc<Cell<u32>>,
}

/// Opens a window and logs what becomes of it.
fn watched(system: &mut FakeLoop, driver: &mut Driver) -> Watched {
    let states = Rc::new(RefCell::new(Vec::new()));
    let cleanups = Rc::new(Cell::new(0));
    let cleaned = Rc::clone(&cleanups);
    let mut opened = None;
    driver.app.configure(|_| {
        let handle = window::open(small("Watched"), move || {
            Owner::on_cleanup(move || cleaned.set(cleaned.get() + 1));
            pad()
        });
        let (read, log) = (handle.clone(), Rc::clone(&states));
        let effect = RenderEffect::new(move || log.borrow_mut().push(read.state()));
        opened = Some((handle, effect));
    });
    system.settle(driver);
    driver.request_redraws();
    system.settle(driver);
    let (handle, effect) = opened.expect("the configure step ran");
    driver
        .app
        .configure(|_| Owner::on_cleanup(move || drop(effect)));
    Watched {
        handle,
        states,
        cleanups,
    }
}

#[test]
fn a_refused_window_fails_once_and_cleans_up_once() {
    let width = RwSignal::new(10.0);
    let first = width.clone();
    let (mut system, mut driver) = start(RunUntil::default(), move || bar(&first));
    system.refuses_windows = true;
    let Watched {
        handle,
        states,
        cleanups,
    } = watched(&mut system, &mut driver);
    let failed = SurfaceState::Failed(SurfaceError::Refused);
    assert_eq!(*states.borrow(), [SurfaceState::Opening, failed]);
    assert_eq!(system.refused, [handle.id()]);
    assert_eq!(cleanups.get(), 1);

    let before = presents(&system.screen);
    width.set(30.0);
    system.settle(&mut driver);
    assert_eq!(presents(&system.screen), before + 1);
    assert_eq!(cleanups.get(), 1);
}

#[test]
fn a_window_nothing_can_present_to_fails() {
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    system.refuses_presenters = true;
    let Watched {
        handle,
        states,
        cleanups,
    } = watched(&mut system, &mut driver);
    let failed = SurfaceState::Failed(SurfaceError::Refused);
    assert_eq!(*states.borrow(), [SurfaceState::Opening, failed]);
    assert_eq!(cleanups.get(), 1);
    assert_eq!(system.screen_of(handle.id()).presenters.get(), 0);
    assert!(!driver.closing(), "the run goes on");
}

#[test]
fn a_window_system_with_one_window_is_asked_for_no_other() {
    let mut system = FakeLoop::with_capabilities(&[]);
    let mut driver = system.start(pad, |_| {});
    system.create(&mut driver, 120, 80, 1.0);
    let Watched {
        states, cleanups, ..
    } = watched(&mut system, &mut driver);
    let missing = SurfaceError::Unsupported(Capability::SeveralWindows);
    assert_eq!(*states.borrow(), [SurfaceState::Failed(missing)]);
    assert!(system.others.is_empty() && system.refused.is_empty());
    assert_eq!(cleanups.get(), 0, "it was never built");
}

#[test]
fn closing_windows_ends_the_run_as_the_options_say() {
    for (run_until, first_ends, last_ends) in [
        (RunUntil::FirstWindowCloses, true, true),
        (RunUntil::LastWindowCloses, false, true),
        (RunUntil::Quit, false, false),
    ] {
        let cleanups = Rc::new(Cell::new(0));
        let cleaned = Rc::clone(&cleanups);
        let (mut system, mut driver) = start(run_until, move || {
            Owner::on_cleanup(move || cleaned.set(cleaned.get() + 1));
            pad()
        });
        let other = open(&mut system, &mut driver, small("Other"), pad);
        let root = driver.root();
        driver.app.configure(|_| window::close());
        system.settle(&mut driver);
        assert_eq!(driver.closing(), first_ends, "{run_until:?}");
        assert_eq!(cleanups.get(), 0, "the first root lives as long as the app");
        if first_ends {
            continue;
        }
        assert_eq!(system.screen.presenters.get(), 0);
        system.send_to(&mut driver, root, click());
        let screen = system.screen_of(other.id());
        let before = presents(&screen);
        system.send_to(
            &mut driver,
            other.id(),
            BackendEvent::Configured {
                size: (90, 60),
                scale: 1.0,
                maximized: false,
            },
        );
        assert_eq!(presents(&screen), before + 1);

        other.close();
        system.settle(&mut driver);
        assert_eq!(driver.closing(), last_ends, "{run_until:?}");
        if !last_ends {
            driver.app.configure(|_| {
                window::open(small("Again"), pad);
            });
            system.settle(&mut driver);
            assert_eq!(system.others.len(), 2, "an app without a window opens one");
            driver.app.configure(|_| window::quit());
            system.settle(&mut driver);
            assert!(driver.closing());
        }
        assert!(driver.finish().is_ok());
        assert_eq!(cleanups.get(), 1);
    }
}

/// What a window system can do that keeps windows from showing.
const HIDING: &[Capability] = &[
    Capability::SeveralWindows,
    Capability::Toplevel,
    Capability::Hide,
];

/// Starts an app on a window system that knows `monitors`, whose first window
/// never shows.
fn start_hidden(
    run_until: RunUntil,
    monitors: Vec<Output>,
    build: impl FnOnce() -> Element<Panel> + 'static,
) -> (FakeLoop, Driver) {
    let mut system = FakeLoop::with_capabilities(HIDING);
    system.outputs = monitors;
    let options = WindowOptions {
        window: small("Hidden").visible(false),
        run_until,
        ..WindowOptions::default()
    };
    let driver = system.start_with(options, build, |_| {});
    (system, driver)
}

#[test]
fn only_windows_that_show_count_for_the_end_of_the_run() {
    for (run_until, ends) in [
        (RunUntil::FirstWindowCloses, false),
        (RunUntil::LastWindowCloses, true),
        (RunUntil::Quit, false),
    ] {
        let (mut system, mut driver) = start_hidden(run_until, Vec::new(), pad);
        system.pass(&mut driver, 1000 * MS);
        assert!(!driver.closing(), "nothing has shown yet: {run_until:?}");
        let secret = small("Hidden too").visible(false);
        let secret = open(&mut system, &mut driver, secret, pad);
        assert_eq!(secret.state(), SurfaceState::Open);
        let shown = open(&mut system, &mut driver, small("Shown"), pad);
        assert!(!driver.closing());
        shown.close();
        system.settle(&mut driver);
        assert_eq!(driver.closing(), ends, "{run_until:?}");
        let last = driver.finish();
        assert!(last.is_ok());
    }
}

#[test]
fn a_window_that_code_hides_still_counts_as_open() {
    let (mut system, mut driver) = start_hidden(RunUntil::LastWindowCloses, Vec::new(), pad);
    let shown = open(&mut system, &mut driver, small("Shown"), pad);
    shown.set_visible(false);
    system.settle(&mut driver);
    system.send_to(&mut driver, shown.id(), BackendEvent::SurfaceLost);
    system.pass(&mut driver, 1000 * MS);
    assert!(!driver.closing());
    assert_eq!(shown.state(), SurfaceState::Open);
    shown.close();
    system.settle(&mut driver);
    assert!(driver.closing());
    assert!(driver.finish().is_ok());
}

#[test]
fn a_window_that_code_shows_counts_for_the_end_of_the_run() {
    for opens_another in [true, false] {
        let (mut system, mut driver) = start_hidden(RunUntil::LastWindowCloses, Vec::new(), pad);
        driver.app.configure(|_| window::set_visible(true));
        system.settle(&mut driver);
        if opens_another {
            let brief = open(&mut system, &mut driver, small("Brief"), pad);
            brief.close();
            system.settle(&mut driver);
        }
        assert!(!driver.closing(), "the first window shows");
        driver.app.configure(|_| window::close());
        system.settle(&mut driver);
        assert!(driver.closing());
        assert!(driver.finish().is_ok());
    }
}

#[test]
fn an_app_whose_first_window_never_shows_runs_and_sleeps() {
    let ticks = Rc::new(Cell::new(0));
    let count = Rc::clone(&ticks);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    let left = monitor("left");
    let sender = Rc::new(Cell::new(None));
    let kept = Rc::clone(&sender);
    let word = RwSignal::new(0);
    let heard = word.clone();
    let (mut system, mut driver) = start_hidden(RunUntil::Quit, vec![left.clone()], move || {
        timer::after(5 * MS, move || count.set(count.get() + 1));
        kept.set(Some(channel(move |sent| heard.set(sent))));
        RenderEffect::new(move || {
            let names = window::outputs().into_iter().map(|output| output.name);
            log.borrow_mut()
                .push((word.get(), names.collect::<Vec<_>>()));
        });
        pad()
    });
    let known = vec![Some("left".to_owned())];
    assert_eq!(
        seen.take(),
        [(0, known.clone())],
        "the first build knows them"
    );
    system.pass(&mut driver, 10 * MS);
    assert_eq!(ticks.get(), 1);
    assert_eq!(system.settle(&mut driver), None, "the loop sleeps");

    let sender = sender.take().expect("the build ran");
    assert!(sender.send(7).is_ok());
    assert_eq!(system.sleep(&mut driver, None), None);
    assert_eq!(seen.take(), [(7, known)]);
    assert_eq!(system.screen.redraws.get(), 0);
    assert_eq!(system.screen.presenters.get(), 0);
    assert!(system.screen.requests.borrow().is_empty());
}

#[test]
fn commands_and_titles_reach_the_window_they_are_for() {
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    let title = RwSignal::new("One");
    let shown = title.clone();
    let monitor = OutputId::unique();
    let other = open(&mut system, &mut driver, small("Other"), move || {
        let effect = RenderEffect::new(move || window::set_title(shown.get()));
        Owner::on_cleanup(move || drop(effect));
        pad().on_press(move || {
            window::toggle_maximize();
            window::set_output(monitor);
            window::update_layer(|layer| layer.namespace("dock"));
        })
    });
    let screen = system.screen_of(other.id());
    let root = driver.root();
    let role = SurfaceRole::Layer(LayerAttributes::new());
    let window = driver.app.surface_mut(other.id());
    window.expect("it is open").set_role(&role);
    system.screen.requests.take();
    screen.requests.take();
    system.send_to(&mut driver, other.id(), click());
    title.set("Two");
    system.send_to(&mut driver, root, click());
    other.focus();
    system.settle(&mut driver);
    let asked = screen.requests.take();
    let dock = LayerAttributes::new().namespace("dock");
    for request in [
        "Command(ToggleMaximize)",
        "Title(\"Two\")",
        "Command(Focus)",
        &format!("Command(MoveTo({monitor:?}))"),
        &format!("Command({:?})", WindowCommand::SetLayer(dock)),
    ] {
        assert!(asked.iter().any(|asked| asked == request), "{asked:?}");
    }
    assert!(system.screen.requests.borrow().is_empty());
}

/// Returns the sizes that `screen` was asked to have since the last call.
fn sizes(screen: &Screen) -> Vec<String> {
    let mut requests = screen.requests.take();
    requests.retain(|text| text.contains("SetSize"));
    requests
}

#[test]
fn a_window_that_fits_its_content_is_no_larger_than_its_monitor() {
    let mut system = FakeLoop::new();
    let mut monitor = Output::new(OutputId::unique());
    monitor.size = Size::new(100.0, 90.0);
    system.outputs = vec![monitor];
    let width = RwSignal::new(60.0);
    let shown = width.clone();
    let attributes = small("Fits")
        .size(Size::new(400.0, 300.0))
        .min_size(Size::new(0.0, 200.0));
    let options = WindowOptions {
        window: attributes.fit_content(FitContent::AtStart),
        ..WindowOptions::default()
    };
    let mut driver = system.start_with(options, move || bar(&shown), |_| {});
    width.set(150.5);
    system.create(&mut driver, 400, 300, 1.0);
    let wanted = WindowCommand::SetSize(Size::new(100.0, 90.0));
    assert_eq!(sizes(&system.screen), [format!("Command({wanted:?})")]);
    width.set(20.0);
    system.settle(&mut driver);
    assert!(sizes(&system.screen).is_empty(), "it drew a frame before");
}

#[test]
fn a_window_that_fits_its_content_opens_so_and_follows_it() {
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    let width = RwSignal::new(33.2);
    let shown = width.clone();
    let attributes = small("Fits").fit_content(FitContent::Always);
    let window = open(&mut system, &mut driver, attributes, move || bar(&shown));
    let screen = system.screen_of(window.id());
    let size = |driver: &mut Driver| {
        let app = driver.app.surface_mut(window.id());
        app.expect("it is open").surface_size()
    };
    assert_eq!(size(&mut driver), (34, 10));
    assert!(sizes(&screen).is_empty(), "it opened with its size");
    width.set(50.2);
    system.settle(&mut driver);
    let wanted = WindowCommand::SetSize(Size::new(51.0, 10.0));
    assert_eq!(sizes(&screen), [format!("Command({wanted:?})")]);
}

/// Returns what `screen` was asked about staying on since the last call.
fn idle_requests(screen: &Screen) -> Vec<String> {
    let mut requests = screen.requests.take();
    requests.retain(|text| text.starts_with("InhibitIdle"));
    requests
}

/// A view that keeps the screen on while `wanted` says so.
fn awake(wanted: &RwSignal<bool>) -> Element<Panel> {
    let wanted = wanted.clone();
    let awake = Cell::new(None);
    RenderEffect::new(move || awake.set(wanted.get().then(window::inhibit_idle)));
    pad()
}

#[test]
fn each_window_keeps_the_screen_on_for_itself() {
    let (first, second) = (RwSignal::new(true), RwSignal::new(true));
    let wanted = first.clone();
    let (mut system, mut driver) = start(RunUntil::default(), move || awake(&wanted));
    let wanted = second.clone();
    let other = open(&mut system, &mut driver, small("Other"), move || {
        awake(&wanted)
    });
    let screen = system.screen_of(other.id());
    assert_eq!(idle_requests(&system.screen), ["InhibitIdle(true)"]);
    assert_eq!(idle_requests(&screen), ["InhibitIdle(true)"]);

    first.set(false);
    system.settle(&mut driver);
    assert_eq!(idle_requests(&system.screen), ["InhibitIdle(false)"]);
    assert!(idle_requests(&screen).is_empty(), "the other still asks");

    first.set(true);
    system.settle(&mut driver);
    assert_eq!(idle_requests(&system.screen), ["InhibitIdle(true)"]);
    other.close();
    system.settle(&mut driver);
    assert_eq!(idle_requests(&screen), ["InhibitIdle(false)"]);
    assert!(idle_requests(&system.screen).is_empty());
}

#[test]
fn a_hidden_window_lets_the_screen_go_off_and_asks_again_when_it_returns() {
    let wanted = RwSignal::new(true);
    let asks = wanted.clone();
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    let other = open(&mut system, &mut driver, small("Other"), move || {
        awake(&asks)
    });
    let screen = system.screen_of(other.id());
    assert_eq!(idle_requests(&screen), ["InhibitIdle(true)"]);
    let hide = |system: &mut FakeLoop, driver: &mut Driver| {
        driver.event(other.id(), BackendEvent::SurfaceLost);
        screen.open.set(false);
        system.settle(driver);
    };
    let show = |system: &mut FakeLoop, driver: &mut Driver| {
        screen.open.set(true);
        let surface = SurfaceInfo::new((80, 60), 1.0);
        system.send_to(driver, other.id(), BackendEvent::SurfaceCreated(surface));
    };
    hide(&mut system, &mut driver);
    assert_eq!(idle_requests(&screen), ["InhibitIdle(false)"]);
    show(&mut system, &mut driver);
    assert_eq!(idle_requests(&screen), ["InhibitIdle(true)"]);

    hide(&mut system, &mut driver);
    assert_eq!(idle_requests(&screen), ["InhibitIdle(false)"]);
    wanted.set(false);
    system.pass(&mut driver, 1000 * MS);
    show(&mut system, &mut driver);
    assert!(idle_requests(&screen).is_empty(), "it asks no longer");
    assert!(idle_requests(&system.screen).is_empty());
}

#[cfg(feature = "a11y")]
#[test]
fn a_screen_reader_presses_nothing_in_a_window_without_a_surface() {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    use accesskit::{Action, ActionRequest, NodeId, TreeId};
    use smudge_core::semantics::Role;

    use crate::a11y_delivery::ReaderEvent;
    use crate::backend::PlatformEvent;

    let presses = Rc::new(Cell::new(0));
    let pressed = Rc::clone(&presses);
    let (mut system, mut driver) = start(RunUntil::default(), move || {
        let button = pad().role(Role::Button).focusable().autofocus();
        button.on_press(move || pressed.set(pressed.get() + 1))
    });
    system.settle(&mut driver);
    let readers = Arc::clone(&driver.panes[0].reader_generation);
    readers.store(1, Ordering::Release);
    let tell = |driver: &mut Driver, event| {
        driver.service(PlatformEvent::A11y(Arc::clone(&readers), 1, event));
    };
    tell(&mut driver, ReaderEvent::InitialTreeRequested);
    system.settle(&mut driver);
    let button = driver.app.focused().expect("a focused button");
    let press = || {
        ReaderEvent::ActionRequested(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: NodeId(button.as_u64()),
            data: None,
        })
    };
    tell(&mut driver, press());
    assert_eq!(presses.get(), 1);
    let root = driver.root();
    driver.event(root, BackendEvent::SurfaceLost);
    tell(&mut driver, press());
    assert_eq!(presses.get(), 1);
}

#[test]
fn the_first_window_lets_the_screen_go_off_when_the_run_outlives_it() {
    let wanted = RwSignal::new(true);
    let (mut system, mut driver) = start(RunUntil::Quit, move || awake(&wanted));
    assert_eq!(idle_requests(&system.screen), ["InhibitIdle(true)"]);
    driver.app.configure(|_| window::close());
    system.settle(&mut driver);
    assert!(!driver.closing());
    assert!(
        driver.app.idle_inhibited(),
        "its code lives as long as the run"
    );
    assert_eq!(idle_requests(&system.screen), ["InhibitIdle(false)"]);
}

#[test]
fn a_link_opens_although_its_window_closes_at_once_and_tells_nobody() {
    let answers = Rc::new(Cell::new(0));
    let heard = Rc::clone(&answers);
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    let other = open(&mut system, &mut driver, small("Other"), move || {
        pad().on_press(move || {
            let heard = Rc::clone(&heard);
            window::open_url("https://example.com", move |_| heard.set(heard.get() + 1));
            window::close();
        })
    });
    let screen = system.screen_of(other.id());
    system.send_to(&mut driver, other.id(), click());
    assert_eq!(other.state(), SurfaceState::Closed);
    let opened = |text: &String| text == "OpenUrl(UrlRequest)";
    assert_eq!(
        screen
            .requests
            .borrow()
            .iter()
            .filter(|text| opened(text))
            .count(),
        1
    );
    assert!(!system.screen.requests.borrow().iter().any(opened));
    assert_eq!(answers.get(), 0);
}

#[test]
fn a_message_draws_only_the_window_that_shows_it() {
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    let width = RwSignal::new(10.0);
    let shown = width.clone();
    let other = open(&mut system, &mut driver, small("Other"), move || {
        bar(&shown)
    });
    let mut sender = None;
    driver.app.configure(|_| {
        sender = Some(channel(move |wide| width.set(wide)));
    });
    let sender = sender.expect("the configure step ran");
    let screen = system.screen_of(other.id());
    let before = (presents(&system.screen), presents(&screen));
    let sent = std::thread::spawn(move || sender.send(40.0).is_ok());
    assert_eq!(system.sleep(&mut driver, None), None);
    assert!(sent.join().expect("the thread only sends"));
    let after = (presents(&system.screen), presents(&screen));
    assert_eq!(after, (before.0, before.1 + 1));
}

#[test]
fn a_window_goes_with_the_code_that_opened_it() {
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    let opener = Owner::root();
    let mut handle = None;
    driver.app.configure(|_| {
        let below = Owner::current().map(|owner| owner.child());
        let below = below.unwrap_or(opener);
        handle = Some((below.with(|| window::open(small("Tool"), pad)), below));
    });
    system.settle(&mut driver);
    let (handle, below) = handle.expect("the configure step ran");
    let surface: SurfaceId = handle.id();
    assert_eq!(system.screen_of(surface).presenters.get(), 1);
    below.cleanup();
    system.settle(&mut driver);
    assert_eq!(handle.state(), SurfaceState::Closed);
    assert_eq!(system.screen_of(surface).presenters.get(), 0);
    assert_eq!(driver.panes.len(), 1);
}

#[cfg(feature = "_devtools")]
#[test]
fn the_devtools_open_in_the_window_that_gets_their_key() {
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    let other = open(&mut system, &mut driver, small("Other"), pad);
    let root = driver.root();
    let inspected = |driver: &Driver| -> Vec<bool> {
        let panes = driver.panes.iter();
        panes.map(|pane| pane.devtools.is_open()).collect()
    };
    system.send_to(&mut driver, other.id(), devtools_key());
    assert_eq!(inspected(&driver), [false, true]);
    system.send_to(&mut driver, other.id(), devtools_key());
    system.send_to(&mut driver, root, devtools_key());
    assert_eq!(inspected(&driver), [true, false]);
    system.send_to(&mut driver, other.id(), BackendEvent::Closed);
    assert_eq!(inspected(&driver), [true]);
}

#[test]
fn a_finger_is_held_and_let_go_in_its_own_window() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let touched = |name: &'static str| {
        let [long, up, cancelled] = [(); 3].map(|()| Rc::clone(&log));
        move || {
            pad()
                .on_long_press(move |_| long.borrow_mut().push(name))
                .on_pointer_up(move |_| up.borrow_mut().push("up"))
                .on_pointer_cancel(move || cancelled.borrow_mut().push("cancel"))
        }
    };
    let (mut system, mut driver) = start(RunUntil::default(), touched("first"));
    let other = open(&mut system, &mut driver, small("Other"), touched("other"));
    let down = || {
        BackendEvent::Input(vec![InputEvent::PointerDown {
            position: AT,
            button: PointerButton::Primary,
            pointer: Pointer::touch(PointerId(1)),
        }])
    };
    let root = driver.root();
    system.send_to(&mut driver, other.id(), down());
    assert!(
        system.settle(&mut driver).is_some(),
        "the loop wakes for the long press"
    );
    system.pass(&mut driver, 600 * MS);
    assert_eq!(log.take(), ["other"]);

    system.send_to(&mut driver, root, down());
    system.send_to(&mut driver, other.id(), BackendEvent::Closed);
    system.pass(&mut driver, 600 * MS);
    assert_eq!(log.take(), ["cancel", "first"]);
}

#[test]
fn shift_is_not_held_after_the_surface_went_away() {
    let turned = Rc::new(Cell::new(Point::default()));
    let keep = Rc::clone(&turned);
    let (mut system, mut driver) = start(RunUntil::default(), move || {
        pad().on_wheel(move |delta| {
            keep.set(delta);
            Handled::Yes
        })
    });
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let turn = || {
        let delta = Point { x: 0.0, y: 10.0 };
        BackendEvent::Input(vec![
            InputEvent::pointer_moved(AT),
            InputEvent::Wheel { delta },
        ])
    };
    let held = BackendEvent::Input(vec![InputEvent::ModifiersChanged(shift)]);
    system.send(&mut driver, held);
    system.send(&mut driver, turn());
    assert_eq!(turned.get(), Point { x: 10.0, y: 0.0 });
    system.lose(&mut driver);
    system.create(&mut driver, 120, 80, 1.0);
    system.send(&mut driver, turn());
    assert_eq!(turned.get(), Point { x: 0.0, y: 10.0 });
}

/// The attributes of a modal dialog.
fn modal() -> WindowAttributes {
    small("Ask").role(SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true }))
}

#[test]
fn a_window_closed_by_the_handler_that_opened_it_never_shows() {
    let heard = Rc::new(Cell::new(0));
    let handles = Rc::new(RefCell::new(Vec::new()));
    let (pressed, keep) = (Rc::clone(&heard), Rc::clone(&handles));
    let (mut system, mut driver) = start(RunUntil::default(), move || {
        pad().on_press(move || {
            pressed.set(pressed.get() + 1);
            if keep.borrow().is_empty() {
                let dialog = window::open(modal(), pad);
                dialog.close();
                keep.borrow_mut().push(dialog);
            }
        })
    });
    let root = driver.root();
    system.send_to(&mut driver, root, click());
    assert_eq!(handles.borrow()[0].state(), SurfaceState::Closed);
    assert!(system.others.is_empty(), "no window opened");
    system.send_to(&mut driver, root, click());
    assert_eq!(heard.get(), 2, "nothing blocks the first window");
}

#[test]
fn a_splash_that_opens_the_main_window_can_close_itself() {
    for close_first in [true, false] {
        let (mut system, mut driver) = start(RunUntil::LastWindowCloses, move || {
            pad().on_press(move || {
                if close_first {
                    window::close();
                }
                window::open(small("Main"), pad);
                if !close_first {
                    window::close();
                }
            })
        });
        let root = driver.root();
        system.send_to(&mut driver, root, click());
        assert!(!driver.closing(), "the main window is there");
        assert_eq!(system.others.len(), 1);
        let main = system.others[0].0;
        assert_eq!(driver.panes.len(), 1);
        system.send_to(&mut driver, main, BackendEvent::Closed);
        assert!(driver.closing());
    }
}

#[test]
fn a_window_that_an_effect_opens_for_a_closed_one_keeps_the_run() {
    let (mut system, mut driver) = start(RunUntil::LastWindowCloses, pad);
    let first = open(&mut system, &mut driver, small("First"), pad);
    let watched = first.clone();
    driver.app.configure(|_| {
        RenderEffect::new(move || {
            if watched.state() == SurfaceState::Closed {
                window::open(small("Next"), pad);
            }
        });
    });
    system.settle(&mut driver);
    let root = driver.root();
    system.send_to(&mut driver, root, BackendEvent::Closed);
    system.send_to(&mut driver, first.id(), BackendEvent::Closed);
    assert!(!driver.closing());
    assert_eq!(system.others.len(), 2);
}

#[test]
fn a_close_that_a_cleanup_asks_for_happens_at_once() {
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    let below = open(&mut system, &mut driver, small("Below"), pad);
    let closes = below.clone();
    let above = open(&mut system, &mut driver, small("Above"), move || {
        Owner::on_cleanup(move || closes.close());
        pad().on_press(window::close)
    });
    driver.event(above.id(), click());
    assert_eq!(above.state(), SurfaceState::Closed);
    assert_eq!(below.state(), SurfaceState::Closed);
    assert_eq!(driver.panes.len(), 1);
}

#[test]
fn every_handle_ends_with_the_run() {
    for lost in [false, true] {
        let (mut system, mut driver) = start(RunUntil::default(), pad);
        let other = open(&mut system, &mut driver, small("Other"), pad);
        let end = if lost {
            BackendEvent::ConnectionLost(BackendError::new("the display is gone", "lost").into())
        } else {
            BackendEvent::Closed
        };
        let root = driver.root();
        system.send_to(&mut driver, root, end);
        assert!(driver.closing());
        assert_eq!(driver.finish().is_err(), lost);
        let state = if lost {
            SurfaceState::Failed(SurfaceError::Disconnected)
        } else {
            SurfaceState::Closed
        };
        assert_eq!(other.state(), state);
    }
}

#[test]
fn a_window_that_breaks_fails_alone() {
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    let cleaned = Rc::new(Cell::new(0));
    let count = Rc::clone(&cleaned);
    let other = open(&mut system, &mut driver, small("Other"), move || {
        Owner::on_cleanup(move || count.set(count.get() + 1));
        pad()
    });
    let resized = || BackendEvent::Configured {
        size: (90, 60),
        scale: 1.0,
        maximized: false,
    };
    system.screen_of(other.id()).breaks.set(true);
    system.send_to(&mut driver, other.id(), resized());
    assert_eq!(other.state(), SurfaceState::Failed(SurfaceError::Lost));
    assert_eq!((cleaned.get(), driver.panes.len()), (1, 1));
    assert!(!driver.closing(), "the first window goes on");

    system.screen.breaks.set(true);
    let root = driver.root();
    system.send_to(&mut driver, root, resized());
    assert!(driver.closing());
    assert!(driver.finish().is_err());
}

#[test]
fn a_translucent_window_is_refused_before_the_system_hears_of_it() {
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    let glass = small("Glass").clear_color(Color::rgba(0, 0, 0, 100));
    let handle = open(&mut system, &mut driver, glass, pad);
    let failed = SurfaceState::Failed(SurfaceError::Refused);
    assert_eq!(handle.state(), failed);
    assert!(system.others.is_empty() && !driver.closing());
}

/// The background a window of a dark app starts from.
fn is_dark(screen: &Screen) -> bool {
    let pixels = screen.pixels.borrow();
    pixels.last().is_some_and(|pixel| pixel & 0xff < 0x80)
}

#[test]
fn the_color_scheme_follows_a_timer_after_the_first_window_closed() {
    let dark = RwSignal::new(false);
    let (mut system, mut driver) = start(RunUntil::LastWindowCloses, pad);
    let themed = small("Other").clear_color(ColorToken::WINDOW);
    let other = open(&mut system, &mut driver, themed, pad);
    let bound = dark.clone();
    driver
        .app
        .bind_color_scheme(move || bound.get().then_some(ColorScheme::Dark));
    driver.app.configure(|_| {
        timer::every(1000 * MS, move || dark.update(|dark| *dark = !*dark)).detach();
    });
    system.settle(&mut driver);
    let root = driver.root();
    system.send_to(&mut driver, root, BackendEvent::Closed);
    let screen = system.screen_of(other.id());
    let before = presents(&screen);
    assert!(!is_dark(&screen));
    system.pass(&mut driver, 1500 * MS);
    assert!(is_dark(&screen));
    assert_eq!(presents(&screen), before + 1);
    system.pass(&mut driver, 1000 * MS);
    assert!(!is_dark(&screen));
}

#[test]
fn an_app_without_a_window_still_runs_its_effects() {
    let asked = RwSignal::new(false);
    let (mut system, mut driver) = start(RunUntil::Quit, pad);
    let mut sender = None;
    driver.app.configure(|_| {
        let write = asked.clone();
        sender = Some(channel(move |on: bool| {
            if on {
                write.set(true);
            } else {
                window::quit();
            }
        }));
        RenderEffect::new(move || {
            if asked.get() {
                window::open(small("Launcher"), pad);
            }
        });
    });
    system.settle(&mut driver);
    let root = driver.root();
    system.send_to(&mut driver, root, BackendEvent::Closed);
    assert_eq!(driver.panes.len(), 0);
    let sender = sender.expect("the configure step ran");
    assert!(sender.send(true).is_ok());
    system.settle(&mut driver);
    assert_eq!(system.others.len(), 1);
    assert!(sender.send(false).is_ok());
    system.settle(&mut driver);
    assert!(driver.closing());
}

#[test]
fn a_covered_window_does_not_stop_what_the_app_does() {
    let asked = RwSignal::new(false);
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    let mut sender = None;
    driver.app.configure(|_| {
        let write = asked.clone();
        sender = Some(channel(move |on: bool| {
            if on {
                write.set(true);
            } else {
                window::quit();
            }
        }));
        RenderEffect::new(move || {
            if asked.get() {
                window::open(small("Alert"), pad);
            }
        });
    });
    system.settle(&mut driver);
    system.screen.covered.set(true);
    let sender = sender.expect("the configure step ran");
    assert!(sender.send(true).is_ok());
    system.pass(&mut driver, 1000 * MS);
    assert_eq!(system.others.len(), 1, "an effect opened a window");
    system.others[0].1.covered.set(true);
    assert_eq!(system.settle(&mut driver), None, "it sleeps again");
    assert!(sender.send(false).is_ok());
    system.settle(&mut driver);
    assert!(driver.closing(), "a worker ended the run");
}

#[test]
fn what_a_timer_writes_reaches_its_effects_behind_a_covered_window() {
    let ticks = RwSignal::new(0);
    let seen = Rc::new(Cell::new(0));
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    open(&mut system, &mut driver, small("Other"), pad);
    driver.app.configure(|_| {
        let (read, seen) = (ticks.clone(), Rc::clone(&seen));
        RenderEffect::new(move || seen.set(read.get()));
        timer::every(1000 * MS, move || ticks.update(|ticks| *ticks += 1)).detach();
    });
    system.settle(&mut driver);
    system.screen.covered.set(true);
    for tick in 1..=4 {
        let within = if tick == 1 { 1500 * MS } else { 1000 * MS };
        system.pass(&mut driver, within);
        assert_eq!(seen.get(), tick);
    }
}

type Times = Rc<RefCell<Vec<Instant>>>;

/// Returns a timer that runs every `period`, and the times at which it did.
fn timed(driver: &mut Driver, period: Duration) -> Times {
    let runs = Times::default();
    let log = Rc::clone(&runs);
    driver.app.configure(|_| {
        timer::every(period, move || log.borrow_mut().push(timer::now())).detach();
    });
    runs
}

/// Starts an app that draws something new in every frame, and returns the times
/// of the frames.
fn animated() -> (FakeLoop, Driver, Times) {
    let width = RwSignal::new(0.0);
    let shown = width.clone();
    let (system, mut driver) = start(RunUntil::default(), move || bar(&shown));
    let frames = Times::default();
    let log = Rc::clone(&frames);
    driver.app.set_tick(move |at| {
        log.borrow_mut().push(at);
        width.update(|width| *width = (*width + 1.0) % 50.0);
    });
    driver.request_redraws();
    (system, driver, frames)
}

#[test]
fn timers_go_on_while_the_animated_window_is_covered() {
    let (mut system, mut driver, frames) = animated();
    system.pass(&mut driver, 500 * MS);
    let runs = timed(&mut driver, 1000 * MS);
    system.screen.covered.set(true);
    let covered = system.clock.now();
    let drawn = frames.borrow().len();
    system.pass(&mut driver, 5500 * MS);
    let ran: Vec<_> = runs.borrow().iter().map(|at| *at - covered).collect();
    assert_eq!(ran, [1, 2, 3, 4, 5].map(|second| second * 1000 * MS));
    assert_eq!(frames.borrow().len(), drawn);

    system.screen.covered.set(false);
    system.pass(&mut driver, 100 * MS);
    assert!(frames.borrow().len() > drawn);
    assert_eq!(runs.borrow().len(), 5, "no frame runs one again");
}

#[test]
fn a_timer_that_is_always_due_does_not_spin_behind_a_covered_window() {
    let still = start(RunUntil::default(), pad);
    let (system, driver, _) = animated();
    for (mut system, mut driver) in [still, (system, driver)] {
        system.screen.covered.set(true);
        let runs = timed(&mut driver, Duration::ZERO);
        system.pass(&mut driver, 200 * MS);
        let before = runs.borrow().len();
        system.pass(&mut driver, 60 * DEFAULT_PERIOD);
        let ran = runs.borrow().len() - before;
        assert!((50..=70).contains(&ran), "ran {ran} times");
    }
}

#[test]
fn a_window_that_draws_runs_its_timers_in_its_frames() {
    for paced in [false, true] {
        let (mut system, mut driver, frames) = animated();
        if paced {
            system.screen.paced.set(true);
            driver.panes[0].pacing.frame_period = None;
        }
        let runs = timed(&mut driver, 40 * MS);
        for _ in 0..60 {
            system.screen.shows.set(false);
            system.pass(&mut driver, 16 * MS);
        }
        let (runs, frames) = (runs.borrow(), frames.borrow());
        assert!(runs.len() > 15, "ran {} times", runs.len());
        assert!(runs.iter().all(|at| frames.contains(at)), "paced {paced}");
    }
}

#[test]
fn a_due_timer_waits_100_milliseconds_for_the_frame() {
    let (mut system, mut driver, _) = animated();
    system.screen.covered.set(true);
    system.pass(&mut driver, 50 * MS);
    let asked = driver.asked.expect("it waits for a frame");
    let runs = timed(&mut driver, 10 * MS);
    system.pass(&mut driver, asked + 99 * MS - system.clock.now());
    assert_eq!(*runs.borrow(), []);
    system.pass(&mut driver, MS);
    assert_eq!(*runs.borrow(), [asked + 100 * MS]);
}

#[test]
fn a_covered_window_that_hears_something_runs_its_timers() {
    let (mut system, mut driver, _) = animated();
    let runs = timed(&mut driver, 200 * MS);
    system.screen.covered.set(true);
    for _ in 0..100 {
        system.send(&mut driver, click());
        system.pass(&mut driver, 30 * MS);
    }
    let runs = runs.borrow().len();
    assert!((14..=15).contains(&runs), "ran {runs} times");
}

#[test]
fn a_wait_for_a_frame_ends_with_the_window_that_asked() {
    let (mut system, mut driver, _) = animated();
    system.screen.covered.set(true);
    system.pass(&mut driver, 500 * MS);
    system.lose(&mut driver);
    system.pass(&mut driver, 500 * MS);
    let runs = timed(&mut driver, 10 * MS);
    let shown = system.clock.now();
    system.create(&mut driver, 120, 80, 1.0);
    system.pass(&mut driver, 90 * MS);
    assert_eq!(*runs.borrow(), [], "the new surface has its own patience");
    system.pass(&mut driver, 50 * MS);
    assert!(runs.borrow()[0] >= shown + 100 * MS);

    system.pass(&mut driver, 500 * MS);
    let other = open(&mut system, &mut driver, small("Other").visible(false), pad);
    system.pass(&mut driver, 500 * MS);
    system.send_to(&mut driver, other.id(), BackendEvent::Closed);
    runs.take();
    system.pass(&mut driver, 90 * MS);
    assert_eq!(*runs.borrow(), [], "one window waits anew");
}

/// How a window system runs the redraws that an app asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Redraws {
    /// Each at the first refresh after the request, and a little late.
    AtTheNextRefresh,
    /// At once, if the display has refreshed since the last one.
    OnceTheLastIsShown,
    /// At once.
    WhenAsked,
}

/// Limits an animation to `limit` for ten seconds on a display with `rate`
/// refreshes a second, and returns how many refreshes lie between the frames.
fn gaps(limit: f32, rate: f64, known: bool, redraws: Redraws) -> Vec<u32> {
    let mut system = FakeLoop::new();
    let mut output = Output::new(OutputId::unique());
    output.refresh_rate = known.then_some(rate as f32);
    system.outputs = vec![output];
    let options = WindowOptions::default();
    let mut driver = system
        .start_open(options, (120, 80), pad, |app| app.set_tick(|_| {}))
        .expect("a window");
    let period = Duration::from_secs_f64(rate.recip());
    if redraws == Redraws::WhenAsked {
        driver.panes[0].pacing.frame_period = Some(period);
    } else {
        driver.panes[0].pacing.frame_period = None;
        system.screen.paced.set(true);
    }
    let mut kept = None;
    driver
        .app
        .configure(|_| kept = Some(window::limit_frame_rate(limit)));
    let start = system.clock.now();
    let (mut last, mut gaps, mut chance) = (0, Vec::new(), 7_u32);
    for refresh in 1..=(rate * 10.0) as u32 {
        chance = chance.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let late = period * (chance >> 16 & 255) / 700;
        let before = system.screen.redraws.get();
        let at = start + period * refresh + late;
        system.clock.advance(at - system.clock.now());
        if redraws != Redraws::WhenAsked {
            system.screen.shows.set(false);
        }
        system.settle(&mut driver);
        if redraws == Redraws::AtTheNextRefresh {
            system.screen.shows.set(true);
        }
        let until = start + period * (refresh + 1) - Duration::from_micros(1);
        system.pass(&mut driver, until - system.clock.now());
        if system.screen.redraws.get() > before {
            gaps.push(refresh - last);
            last = refresh;
        }
    }
    gaps
}

#[test]
fn a_limited_animation_draws_evenly_at_a_rate_that_the_display_has() {
    let ways = [
        Redraws::AtTheNextRefresh,
        Redraws::OnceTheLastIsShown,
        Redraws::WhenAsked,
    ];
    let cases = [
        (60.0, 60.0, 1),
        (60.0, 59.94, 1),
        (60.0, 60.3, 1),
        (60.0, 90.0, 2),
        (60.0, 120.0, 2),
        (60.0, 144.0, 3),
        (55.0, 60.0, 2),
        (30.0, 59.94, 2),
        (90.0, 60.0, 1),
        (10.0, 90.0, 9),
    ];
    for (limit, rate, expected) in cases {
        for redraws in ways {
            let gaps = gaps(limit, rate, true, redraws);
            let case = format!("{limit} at {rate}, {redraws:?}: {gaps:?}");
            assert!(
                gaps.len() as f64 > rate * 9.7 / f64::from(expected),
                "{case}"
            );
            assert!(gaps[2..].iter().all(|gap| *gap == expected), "{case}");
        }
    }
}

#[test]
fn a_limit_holds_on_a_display_that_tells_no_rate() {
    for redraws in [Redraws::AtTheNextRefresh, Redraws::OnceTheLastIsShown] {
        for (limit, rate, expected) in [(50.0, 60.0, 500), (60.0, 60.0, 600), (30.0, 144.0, 300)] {
            let frames = gaps(limit, rate, false, redraws).len();
            let case = format!("{limit} at {rate}, {redraws:?}: {frames}");
            assert!((expected - 12..=expected + 2).contains(&frames), "{case}");
        }
    }
}

#[test]
fn timers_and_long_presses_come_in_time_under_a_limit() {
    for limit in [1.0, 10.0] {
        let held = Rc::new(Cell::new(None));
        let hold = Rc::clone(&held);
        let (mut system, mut driver) = start(RunUntil::default(), move || {
            pad().on_long_press(move |_| hold.set(Some(timer::now())))
        });
        let frames = Rc::new(Cell::new(0));
        let drawn = Rc::clone(&frames);
        let mut kept = None;
        driver.app.set_tick(move |_| drawn.set(drawn.get() + 1));
        driver
            .app
            .configure(|_| kept = Some(window::limit_frame_rate(limit)));
        driver.request_redraws();
        system.pass(&mut driver, 2000 * MS);
        frames.set(0);
        let runs = timed(&mut driver, 70 * MS);
        let start = system.clock.now();
        let down = InputEvent::PointerDown {
            position: AT,
            button: PointerButton::Primary,
            pointer: Pointer::touch(PointerId(1)),
        };
        system.send(&mut driver, BackendEvent::Input(vec![down]));
        system.pass(&mut driver, 1000 * MS);
        let mut before = start;
        for at in runs.take() {
            let late = at - before - 70 * MS;
            assert!(late <= DEFAULT_PERIOD, "a timer is late by {late:?}");
            before = at;
        }
        assert!(before > start + 900 * MS);
        let held = held.get().expect("a long press") - start;
        assert!(held <= 500 * MS + DEFAULT_PERIOD, "held after {held:?}");
        let most = limit as usize + 2;
        assert!(
            (1..=most).contains(&frames.get()),
            "{} frames",
            frames.get()
        );
    }
}

#[test]
fn a_press_shows_at_once_under_a_limit() {
    let width = RwSignal::new(10.0);
    let shown = width.clone();
    let (mut system, mut driver) = start(RunUntil::default(), move || {
        panel().child(bar(&shown).on_press(move || width.set(30.0)))
    });
    let mut kept = None;
    let frames = Rc::new(Cell::new(0));
    let drawn = Rc::clone(&frames);
    driver.app.set_tick(move |_| drawn.set(drawn.get() + 1));
    driver
        .app
        .configure(|_| kept = Some(window::limit_frame_rate(1.0)));
    driver.request_redraws();
    system.pass(&mut driver, 300 * MS);
    let presents = system.screen.presents.borrow().len();
    system.send(&mut driver, click());
    assert!(system.screen.presents.borrow().len() > presents);
    frames.set(0);
    system.pass(&mut driver, 990 * MS);
    assert_eq!(frames.get(), 0, "the limit counts from that frame");
    system.pass(&mut driver, 20 * MS);
    assert_eq!(frames.get(), 1);
}

#[test]
fn a_limited_animation_does_not_catch_up_once_its_window_shows_again() {
    let (mut system, mut driver, frames) = animated();
    let mut kept = None;
    driver
        .app
        .configure(|_| kept = Some(window::limit_frame_rate(10.0)));
    system.pass(&mut driver, 1000 * MS);
    system.screen.covered.set(true);
    system.pass(&mut driver, 5000 * MS);
    system.screen.covered.set(false);
    frames.take();
    system.pass(&mut driver, 1000 * MS);
    let frames = frames.borrow().len();
    assert!((9..=11).contains(&frames), "{frames} frames");
}

#[test]
fn a_wait_ends_with_the_limit_that_it_keeps_to() {
    for next in [None, Some(20.0)] {
        let (mut system, mut driver, frames) = animated();
        let mut kept = None;
        driver
            .app
            .configure(|_| kept = Some(window::limit_frame_rate(1.0)));
        system.pass(&mut driver, 2300 * MS);
        let drawn = frames.borrow().len();
        driver
            .app
            .configure(|_| kept = next.map(window::limit_frame_rate));
        system.settle(&mut driver);
        assert_eq!(frames.borrow().len(), drawn + 1, "then {next:?}");
        system.pass(&mut driver, 100 * MS);
        let more = frames.borrow().len() - drawn;
        assert_eq!(more, if next.is_some() { 3 } else { 6 }, "then {next:?}");
    }
}

#[test]
fn a_timer_does_not_wait_for_a_frame_that_is_far_away() {
    for (period, expected) in [(100 * MS, 9), (Duration::ZERO, 60)] {
        let (mut system, mut driver, frames) = animated();
        system.pass(&mut driver, 500 * MS);
        let runs = timed(&mut driver, period);
        let start = system.clock.now();
        driver.panes[0].pacing.next_frame = Some(start + 1000 * MS);
        let drawn = frames.borrow().len();
        system.pass(&mut driver, 990 * MS);
        assert_eq!(frames.borrow().len(), drawn, "no frame comes sooner");
        let runs = runs.take();
        assert!(
            runs.len().abs_diff(expected) < 3,
            "ran {} times",
            runs.len()
        );
        if period > Duration::ZERO {
            let ran: Vec<_> = runs.iter().map(|at| *at - start).collect();
            let wanted: Vec<_> = (1..10).map(|count| count * period).collect();
            assert_eq!(ran, wanted);
        }
        system.pass(&mut driver, 20 * MS);
        assert!(frames.borrow().len() > drawn, "the frame comes in time");
    }
}

#[test]
fn a_run_without_windows_whose_effect_opens_none_can_still_be_ended() {
    let tries = Rc::new(Cell::new(0));
    let count = Rc::clone(&tries);
    let (mut system, mut driver) = start(RunUntil::LastWindowCloses, pad);
    let mut sender = None;
    driver.app.configure(|_| {
        sender = Some(channel(|()| window::quit()));
        let handle = RefCell::new(None);
        RenderEffect::new(move || {
            count.set(count.get() + 1);
            let refused = small("Next").clear_color(Color::TRANSPARENT);
            let next = window::open(refused, pad);
            next.state();
            handle.replace(Some(next));
        });
    });
    let root = driver.root();
    driver.event(root, BackendEvent::Closed);
    assert!(!driver.closing());
    let before = tries.get();
    let next = driver.turn().expect("it tries again");
    assert!(next > driver.app.now(), "it sleeps in between");
    assert!(tries.get() - before < 100);
    let sender = sender.expect("the configure step ran");
    assert!(sender.send(()).is_ok());
    driver.turn();
    assert!(driver.closing());
    system.settle(&mut driver);
}

#[test]
fn the_measurements_cover_every_window() {
    let frames = Rc::new(Cell::new(0));
    let count = Rc::clone(&frames);
    let mut system = FakeLoop::new();
    let options = WindowOptions {
        on_frame: Some(Rc::new(move |_, _| count.set(count.get() + 1))),
        ..WindowOptions::default()
    };
    let mut driver = system.start_with(options, pad, |_| {});
    system.create(&mut driver, 120, 80, 1.0);
    let before = frames.get();
    let width = RwSignal::new(10.0);
    let shown = width.clone();
    open(&mut system, &mut driver, small("Other"), move || {
        bar(&shown)
    });
    assert_eq!(frames.get(), before + 1);
    width.set(20.0);
    system.settle(&mut driver);
    assert_eq!(frames.get(), before + 2);
}

#[cfg(feature = "_devtools")]
#[test]
fn the_devtools_of_a_blocked_window_take_no_input() {
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    let ask = open(&mut system, &mut driver, modal(), pad);
    let root = driver.root();
    system.send_to(&mut driver, root, devtools_key());
    assert!(!driver.panes[0].devtools.is_open());
    system.send_to(&mut driver, ask.id(), BackendEvent::Closed);
    system.send_to(&mut driver, root, devtools_key());
    assert!(driver.panes[0].devtools.is_open());
}

fn monitor(name: &str) -> Output {
    let mut output = Output::new(OutputId::unique());
    output.name = Some(name.to_owned());
    output
}

#[test]
fn each_window_follows_the_monitor_it_is_on() {
    type Seen = Rc<RefCell<Vec<Option<String>>>>;
    fn watch(seen: &Seen) -> Element<Panel> {
        let seen = Rc::clone(seen);
        RenderEffect::new(move || {
            let name = window::output().and_then(|output| output.name);
            seen.borrow_mut().push(name);
        });
        pad()
    }

    let mut fake = FakeLoop::new();
    let (first, second) = (Seen::default(), Seen::default());
    let (seen, other) = (Rc::clone(&first), Rc::clone(&second));
    let options = WindowOptions::default();
    let build = move || {
        let _ = window::open(small("other"), move || watch(&other));
        watch(&seen)
    };
    let opened = fake.start_open(options, (80, 60), build, |_| {});
    let mut driver = opened.expect("the window opens");
    fake.settle(&mut driver);
    first.take();
    second.take();

    let (left, right) = (monitor("left"), monitor("right"));
    let root = driver.root();
    let on = [left.id, right.id];
    driver.follow_outputs(vec![left.clone(), right.clone()], |pane| {
        Some(on[usize::from(pane.id != root)])
    });
    fake.settle(&mut driver);
    assert_eq!(first.take(), [Some("left".to_owned())]);
    assert_eq!(second.take(), [Some("right".to_owned())]);

    driver.follow_outputs(vec![left.clone()], |_| Some(left.id));
    fake.settle(&mut driver);
    assert_eq!(first.take(), [], "nothing changed for the first window");
    assert_eq!(second.take(), [Some("left".to_owned())]);
}

#[test]
fn a_map_keeps_one_window_on_each_monitor() {
    type Windows = Rc<RefCell<HashMap<OutputId, WindowHandle>>>;
    let (left, right) = (monitor("left"), monitor("right"));
    let windows = Windows::default();
    let kept = Rc::clone(&windows);
    let (mut system, mut driver) = start(RunUntil::default(), move || {
        RenderEffect::new(move || {
            let mut before = kept.take();
            for output in window::outputs() {
                let shown = before
                    .remove(&output.id)
                    .unwrap_or_else(|| window::open(small("panel").output(output.id), pad));
                kept.borrow_mut().insert(output.id, shown);
            }
            for (_, gone) in before {
                gone.close();
            }
        });
        pad()
    });
    let mut plug = |driver: &mut Driver, monitors: &[&Output]| {
        let monitors = monitors.iter().map(|one| (*one).clone()).collect();
        driver.follow_outputs(monitors, |_| None);
        system.settle(driver);
    };
    plug(&mut driver, &[&left]);
    let first = windows.borrow()[&left.id].clone();
    assert_eq!(first.state(), SurfaceState::Open);
    plug(&mut driver, &[&left, &right]);
    let second = windows.borrow()[&right.id].clone();
    assert_eq!(windows.borrow()[&left.id].id(), first.id());
    assert_eq!(first.state(), SurfaceState::Open);
    assert_eq!(second.state(), SurfaceState::Open);
    plug(&mut driver, &[&right]);
    assert_eq!(first.state(), SurfaceState::Closed);
    assert_eq!(second.state(), SurfaceState::Open);
}

#[test]
fn a_closed_first_window_is_on_no_monitor() {
    let on = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&on);
    let (mut system, mut driver) = start(RunUntil::LastWindowCloses, move || {
        RenderEffect::new(move || {
            let name = window::output().and_then(|output| output.name);
            seen.borrow_mut().push(name);
        });
        pad()
    });
    open(&mut system, &mut driver, small("other"), pad);
    let only = monitor("only");
    driver.follow_outputs(vec![only.clone()], |_| Some(only.id));
    system.settle(&mut driver);
    assert_eq!(on.take().last(), Some(&Some("only".to_owned())));
    let root = driver.root();
    system.send_to(&mut driver, root, BackendEvent::Closed);
    system.settle(&mut driver);
    assert_eq!(on.take(), [None]);
}

#[test]
fn the_build_of_a_later_window_knows_how_it_opens() {
    type Read = (Size, bool, bool, bool);
    let (mut system, mut driver) = start(RunUntil::default(), pad);
    let mut reads = |attributes| -> Option<Read> {
        let read = Rc::new(Cell::new(None));
        let seen = Rc::clone(&read);
        open(&mut system, &mut driver, attributes, move || {
            let (maximized, fullscreen) = (window::maximized(), window::fullscreen());
            seen.set(Some((
                window::size(),
                window::resizable(),
                maximized,
                fullscreen,
            )));
            pad()
        });
        read.get()
    };
    let size = Size::new(80.0, 60.0);
    let fixed = small("Fixed").resizable(false);
    assert_eq!(reads(fixed), Some((size, false, false, false)));
    let large = small("Large").maximized(true);
    assert_eq!(reads(large), Some((size, true, true, false)));
    let covers = small("Covers").fullscreen(true);
    assert_eq!(reads(covers), Some((size, true, false, true)));
    let limited = small("Limited")
        .min_size(Size::new(100.0, 10.0))
        .max_size(Size::new(200.0, 50.0));
    let within = Size::new(100.0, 50.0);
    assert_eq!(reads(limited), Some((within, true, false, false)));
}
