//! Several surfaces in one app, through the public API.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use smudge_core::animation::Spring;
use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::element::{Element, Placement, for_each, show};
use smudge_core::geometry::{Color, PixelRect, Point, Rect, Size};
use smudge_core::input::{
    GesturePhase, Handled, InputEvent, Key, KeyEvent, Modifiers, Pointer, PointerButton, PointerId,
};
use smudge_core::reactive::prelude::*;
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, provide_context, use_context};
use smudge_core::semantics::Role;
use smudge_core::style::{WritingDirection, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::ColorScheme;
use smudge_core::timer::{self, Clock, VirtualClock};
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{
    self, Capability, LayerAttributes, PopupPlace, ShellLayer, SurfaceError, SurfaceId,
    SurfaceRole, SurfaceState, ToplevelKind, WindowAttributes, WindowChange, WindowCommand,
    WindowHandle, WindowState,
};
use web_time::Instant;

const RED: Color = Color::rgb(200, 30, 30);

fn config() -> AppConfig {
    AppConfig {
        viewport: Size::new(200.0, 100.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    }
}

/// The attributes of a small window.
fn small() -> WindowAttributes {
    WindowAttributes::new()
        .size(Size::new(80.0, 60.0))
        .clear_color(Color::WHITE)
}

/// A bar as wide as `width` says.
fn bar(width: &RwSignal<f32>) -> Element<Panel> {
    let width = width.clone();
    panel()
        .width(move || px(width.get()))
        .height(px(10.0))
        .background(RED)
}

fn click(app: &mut App, position: Point) {
    let button = PointerButton::Primary;
    app.handle_event(InputEvent::pointer_moved(position));
    app.handle_event(InputEvent::pointer_down(position, button));
    app.handle_event(InputEvent::pointer_up(position, button));
}

/// Frames `surface` and returns what it repainted.
fn damage(app: &mut App, surface: SurfaceId) -> Vec<PixelRect> {
    let mut lent = app.surface_mut(surface).expect("the surface is open");
    lent.frame().damage.to_vec()
}

/// Returns the surfaces that opened since the last call.
fn opened(app: &mut App) -> Vec<SurfaceId> {
    let changes = app.take_window_changes();
    changes
        .into_iter()
        .map(|change| match change {
            WindowChange::Open { surface, .. } => surface,
            other => panic!("nothing else happened, not {other:?}"),
        })
        .collect()
}

#[test]
fn a_write_in_one_surface_repaints_only_its_readers_in_the_other() {
    let width = RwSignal::new(20.0);
    let (writer, shown) = (width.clone(), width.clone());
    let mut app = App::new(config(), move || {
        panel()
            .width(px(200.0))
            .height(px(100.0))
            .on_press(move || writer.set(50.0))
    });
    let tools = app.open_surface(small(), move || panel().child(bar(&shown)));
    app.frame();
    assert_eq!(damage(&mut app, tools.id()).len(), 1);

    click(&mut app, Point { x: 5.0, y: 5.0 });
    assert_eq!(width.get(), 50.0);
    assert!(
        app.frame().damage.is_empty(),
        "nothing here reads the width"
    );
    let repainted = damage(&mut app, tools.id());
    assert!(!repainted.is_empty());
    for rect in repainted {
        assert!(rect.x + rect.width <= 80 && rect.y + rect.height <= 60);
        assert!(rect.height <= 12, "only the bar changed, not {rect:?}");
    }
    assert!(damage(&mut app, tools.id()).is_empty());
}

#[test]
fn a_surface_wakes_its_own_window_and_not_another() {
    let width = RwSignal::new(20.0);
    let shown = width.clone();
    let mut app = App::new(config(), panel);
    let tools = app.open_surface(small(), move || bar(&shown));
    let woken = Rc::new(RefCell::new(Vec::new()));
    for surface in [app.root_surface(), tools.id()] {
        let woken = Rc::clone(&woken);
        let mut lent = app.surface_mut(surface).unwrap();
        lent.set_wake_callback(move || woken.borrow_mut().push(surface));
        lent.frame();
    }
    woken.borrow_mut().clear();
    width.set(40.0);
    assert_eq!(*woken.borrow(), [tools.id()]);
}

#[test]
fn a_reader_runs_once_a_turn_whichever_surface_frames_first() {
    let width = RwSignal::new(20.0);
    let runs = Rc::new(Cell::new(0));
    let reader = |runs: &Rc<Cell<u32>>| {
        let (width, runs) = (width.clone(), Rc::clone(runs));
        move || {
            let bar = panel().height(px(10.0)).background(RED);
            panel().child(bar.width(move || {
                runs.set(runs.get() + 1);
                px(width.get())
            }))
        }
    };
    let mut app = App::new(config(), reader(&runs));
    let tools = app.open_surface(small(), reader(&runs));
    app.frame();
    damage(&mut app, tools.id());
    for (turn, root_first) in [true, false].into_iter().enumerate() {
        runs.set(0);
        width.set(30.0 + turn as f32 * 10.0);
        let mut order = [app.root_surface(), tools.id()];
        if !root_first {
            order.reverse();
        }
        for surface in order {
            assert!(!damage(&mut app, surface).is_empty());
        }
        assert_eq!(runs.get(), 2);
    }
}

#[test]
fn contexts_reach_a_surface_and_it_goes_with_its_opener() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let on = RwSignal::new(true);
    let (shown, seen) = (on.clone(), Rc::clone(&log));
    let mut app = App::new(config(), move || {
        provide_context(7_u32);
        show(
            move || shown.get(),
            move || {
                let seen = Rc::clone(&seen);
                window::open(small(), move || {
                    seen.borrow_mut()
                        .push(format!("context {:?}", use_context::<u32>()));
                    let gone = Rc::clone(&seen);
                    Owner::on_cleanup(move || gone.borrow_mut().push(String::from("cleaned")));
                    panel()
                });
                panel()
            },
        )
    });
    app.frame();
    let [surface] = opened(&mut app)[..] else {
        panic!("one surface opened");
    };
    assert_eq!(*log.borrow(), ["context Some(7)"]);
    assert_eq!(app.surfaces().count(), 2);

    on.set(false);
    app.frame();
    assert_eq!(*log.borrow(), ["context Some(7)", "cleaned"]);
    assert!(app.surface_mut(surface).is_none());
    assert_eq!(app.surfaces().collect::<Vec<_>>(), [app.root_surface()]);
    let changes = app.take_window_changes();
    assert!(matches!(changes[..], [WindowChange::Closed(gone)] if gone == surface));
    assert!(app.take_window_changes().is_empty());
    drop(app);
    assert_eq!(log.borrow().len(), 2, "the cleanup ran once");
}

#[test]
fn a_surface_whose_opener_goes_first_never_builds() {
    let built = Rc::new(Cell::new(false));
    let on = RwSignal::new(true);
    let handle: Rc<RefCell<Option<WindowHandle>>> = Rc::default();
    let (shown, kept, flag) = (on.clone(), Rc::clone(&handle), Rc::clone(&built));
    let mut app = App::new(config(), move || {
        show(
            move || shown.get(),
            move || {
                let flag = Rc::clone(&flag);
                let opened = window::open(small(), move || {
                    flag.set(true);
                    panel()
                });
                kept.replace(Some(opened));
                panel()
            },
        )
    });
    app.frame();
    on.set(false);
    app.frame();
    assert!(app.take_window_changes().is_empty());
    assert!(!built.get());
    let handle = handle.take().unwrap();
    assert_eq!(handle.state(), SurfaceState::Closed);
}

#[test]
fn focus_hover_and_a_held_press_stay_in_their_surface() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let button = |name: &'static str| {
        let (hover, down, up) = (Rc::clone(&log), Rc::clone(&log), Rc::clone(&log));
        move || {
            panel()
                .width(px(50.0))
                .height(px(50.0))
                .focusable()
                .on_hover(move |on| hover.borrow_mut().push(format!("{name} hover {on}")))
                .on_pointer_down(move |_| down.borrow_mut().push(format!("{name} down")))
                .on_pointer_up(move |_| up.borrow_mut().push(format!("{name} up")))
        }
    };
    let mut app = App::new(config(), button("a"));
    let b = app.open_surface(small(), button("b")).id();
    app.frame();
    damage(&mut app, b);
    let position = Point { x: 5.0, y: 5.0 };
    let primary = PointerButton::Primary;
    app.handle_event(InputEvent::pointer_moved(position));
    app.handle_event(InputEvent::pointer_down(position, primary));
    assert_eq!(*log.borrow(), ["a hover true", "a down"]);
    let focused = app.focused();
    assert!(focused.is_some());

    log.borrow_mut().clear();
    let mut lent = app.surface_mut(b).unwrap();
    assert_eq!(lent.focused(), None);
    lent.handle_event(InputEvent::pointer_moved(position));
    lent.handle_event(InputEvent::pointer_up(position, primary));
    assert_eq!(*log.borrow(), ["b hover true", "b up"]);
    drop(lent);
    assert_eq!(app.focused(), focused);
    log.borrow_mut().clear();
    app.handle_event(InputEvent::pointer_up(Point { x: 190.0, y: 90.0 }, primary));
    assert_eq!(log.borrow()[0], "a up", "the press stayed captured");

    app.handle_event(InputEvent::WindowFocus(false));
    app.surface_mut(b)
        .unwrap()
        .handle_event(InputEvent::WindowFocus(false));
    assert_eq!(app.focused(), focused, "a blur keeps the focused node");
}

#[test]
fn each_surface_reads_and_reports_its_own_window() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let reader = |seen: &Rc<RefCell<Vec<_>>>| {
        let seen = Rc::clone(seen);
        move || {
            RenderEffect::new(move || {
                let state = (window::current(), window::size().width, window::scale());
                seen.borrow_mut().push(state);
            });
            panel().on_press(window::start_move)
        }
    };
    let mut app = App::new(config(), reader(&seen));
    let root = app.root_surface();
    let b = app.open_surface(small(), reader(&seen)).id();
    app.frame();
    damage(&mut app, b);
    seen.borrow_mut().clear();
    let mut lent = app.surface_mut(b).unwrap();
    lent.set_window_state(WindowState::default().with_size(Size::new(90.0, 60.0)));
    lent.set_viewport(Size::new(90.0, 60.0), 2.0);
    lent.frame();
    drop(lent);
    app.frame();
    assert!(
        seen.borrow()
            .iter()
            .all(|(surface, ..)| *surface == Some(b))
    );
    assert_eq!(seen.borrow().last(), Some(&(Some(b), 90.0, 2.0)));
    assert_eq!(app.surface_size(), (200, 100));

    app.surface_mut(root).unwrap().frame();
    let at = Point { x: 0.0, y: 0.0 };
    click(&mut app.surface_mut(b).unwrap(), at);
    click(&mut app, at);
    let moves = [(b, WindowCommand::Move), (root, WindowCommand::Move)];
    assert_eq!(app.take_window_commands(), moves);
}

#[test]
fn the_root_frames_the_same_through_a_handle() {
    let run = |through_handle: bool| {
        let width = RwSignal::new(20.0);
        let shown = width.clone();
        let mut app = App::new(config(), move || bar(&shown));
        app.open_surface(small(), panel);
        let root = app.root_surface();
        [20.0, 20.0, 60.0].map(|next| {
            width.set(next);
            let mut lent = app.surface_mut(root).unwrap();
            let output = match through_handle {
                true => lent.frame(),
                false => {
                    drop(lent);
                    app.frame()
                }
            };
            format!("{:?}", (output.damage, output.full, output.list))
        })
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn a_surface_lent_inside_another_gives_it_back() {
    let mut app = App::new(config(), panel);
    let (a, b) = (
        app.open_surface(small(), panel).id(),
        app.open_surface(small().size(Size::new(30.0, 30.0)), panel)
            .id(),
    );
    let root = app.root_surface();
    let mut first = app.surface_mut(a).unwrap();
    let mut second = first.surface_mut(b).unwrap();
    assert_eq!(second.surface_size(), (30, 30));
    assert_eq!(second.root_surface(), root);
    assert_eq!(second.surface_mut(root).unwrap().surface_size(), (200, 100));
    assert_eq!(second.id(), b);
    assert_eq!(second.surface_size(), (30, 30));
    drop(second);
    assert_eq!((first.id(), first.surface_size()), (a, (80, 60)));
    drop(first);
    assert_eq!(app.surface_size(), (200, 100));
}

#[test]
fn each_accessibility_tree_holds_its_own_nodes() {
    let named = |name: &'static str| {
        move || panel().child(panel().role(Role::Button).accessible_label(name))
    };
    let mut app = App::new(config(), named("root"));
    let b = app.open_surface(small(), named("other")).id();
    let names = |app: &mut App| {
        app.frame();
        let nodes = app.semantics_nodes().into_iter();
        nodes
            .filter_map(|node| Some((node.id, node.label.as_deref()?.to_owned())))
            .collect::<Vec<_>>()
    };
    for _ in 0..2 {
        let first = names(&mut app);
        let second = names(&mut app.surface_mut(b).unwrap());
        assert_eq!((first.len(), first[0].1.as_str()), (1, "root"));
        assert_eq!((second.len(), second[0].1.as_str()), (1, "other"));
        assert_eq!(names(&mut app), first);
        assert_eq!(names(&mut app.surface_mut(b).unwrap()), second);
    }
}

#[test]
fn closing_a_surface_stops_its_timers_and_nothing_else() {
    let clock = VirtualClock::new(Instant::now());
    let fired = Rc::new(RefCell::new(Vec::new()));
    let ticking = |name: &'static str| {
        let fired = Rc::clone(&fired);
        move || {
            timer::after(Duration::from_millis(10), move || {
                fired.borrow_mut().push(name);
            });
            panel()
        }
    };
    let mut app = App::with_clock(config(), clock.clone().into(), ticking("root"));
    let a = app.open_surface(small(), ticking("a"));
    let b = app.open_surface(small(), ticking("b"));
    app.set_surface_state(a.id(), SurfaceState::Open);
    app.set_surface_state(b.id(), SurfaceState::Open);
    assert_eq!(b.state(), SurfaceState::Open);
    app.set_surface_state(b.id(), SurfaceState::Closed);
    assert_eq!(b.state(), SurfaceState::Closed);
    assert!(app.surface_mut(b.id()).is_none());
    clock.advance(Duration::from_millis(20));
    app.run_due_timers();
    fired.borrow_mut().sort_unstable();
    assert_eq!(*fired.borrow(), ["a", "root"]);
}

#[test]
fn a_refused_surface_fails_once_and_cleans_up_once() {
    let cleaned = Rc::new(Cell::new(0));
    let count = Rc::clone(&cleaned);
    let states = Rc::new(RefCell::new(Vec::new()));
    let mut app = App::new(config(), panel);
    let kept = Rc::new(RefCell::new(None));
    let keep = Rc::clone(&kept);
    let refused = app.open_surface(small(), move || {
        let root = Owner::app_root().expect("the surface has a root");
        root.with(|| Owner::on_cleanup(move || count.set(count.get() + 1)));
        keep.replace(Some(root));
        panel()
    });
    assert!(kept.borrow().is_some());
    let (log, read) = (Rc::clone(&states), refused.clone());
    app.configure(|_| {
        RenderEffect::new(move || log.borrow_mut().push(read.state()));
    });
    let failed = SurfaceState::Failed(SurfaceError::Refused);
    app.set_surface_state(refused.id(), failed);
    app.frame();
    app.set_surface_state(refused.id(), SurfaceState::Closed);
    app.frame();
    assert_eq!(*states.borrow(), [SurfaceState::Opening, failed]);
    assert_eq!(cleaned.get(), 1);
    refused.close();
    assert!(app.take_window_commands().is_empty());
}

#[test]
fn the_root_keeps_its_tree_when_its_window_closes() {
    let cleaned = Rc::new(Cell::new(false));
    let flag = Rc::clone(&cleaned);
    let mut app = App::new(config(), move || {
        Owner::on_cleanup(move || flag.set(true));
        panel()
    });
    let root = app.root_surface();
    app.set_surface_state(root, SurfaceState::Closed);
    assert!(app.surface_mut(root).is_some());
    app.frame();
    assert!(!cleaned.get());
}

#[test]
fn the_look_reaches_open_surfaces_and_later_ones() {
    let color = RwSignal::new("rgb(1, 2, 3)");
    let dark = RwSignal::new(false);
    let schemes = Rc::new(RefCell::new(Vec::new()));
    let styled = |schemes: &Rc<RefCell<Vec<_>>>| {
        let schemes = Rc::clone(schemes);
        move || {
            RenderEffect::new(move || {
                schemes
                    .borrow_mut()
                    .push((window::color_scheme(), window::writing_direction()));
            });
            panel().width(px(40.0)).height(px(10.0)).class("bar")
        }
    };
    let mut app = App::new(config(), styled(&schemes));
    let early = app.open_surface(small(), styled(&schemes)).id();
    app.add_stylesheet(Stylesheet::parse("a.css", ".bar { width: 60px; }"));
    let (read, night) = (color.clone(), dark.clone());
    app.bind_stylesheet(move || {
        Stylesheet::parse("b.css", &format!(".bar {{ background: {}; }}", read.get()))
    });
    app.bind_color_scheme(move || {
        Some(if night.get() {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        })
    });
    app.set_writing_direction(WritingDirection::RightToLeft);
    dark.set(true);
    color.set("rgb(4, 5, 6)");
    smudge_core::reactive::flush();
    let late = app.open_surface(small(), styled(&schemes)).id();

    let list = |app: &mut App, surface| {
        let mut lent = app.surface_mut(surface).unwrap();
        let output = lent.frame();
        format!("{:?}", output.list)
    };
    let surfaces = [app.root_surface(), early, late];
    for (at, surface) in surfaces.into_iter().enumerate() {
        let drawn = list(&mut app, surface);
        assert!(
            drawn.contains(&format!("{:?}", Color::rgb(4, 5, 6))),
            "{at}: {drawn}"
        );
    }
    app.frame();
    let last = &schemes.borrow()[schemes.borrow().len() - 1];
    assert_eq!(*last, (ColorScheme::Dark, WritingDirection::RightToLeft));

    color.set("rgb(7, 8, 9)");
    for (at, surface) in surfaces.into_iter().enumerate() {
        let drawn = list(&mut app, surface);
        assert!(
            drawn.contains(&format!("{:?}", Color::rgb(7, 8, 9))),
            "{at}: {drawn}"
        );
    }
}

#[test]
fn a_bound_look_wakes_every_window_once() {
    let dark = RwSignal::new(false);
    let read = dark.clone();
    let mut app = App::new(config(), panel);
    let other = app.open_surface(small(), panel).id();
    app.bind_color_scheme(move || read.get().then_some(ColorScheme::Dark));
    let woken = Rc::new(RefCell::new(Vec::new()));
    let surfaces = [app.root_surface(), other];
    for surface in surfaces {
        let woken = Rc::clone(&woken);
        let mut lent = app.surface_mut(surface).unwrap();
        lent.set_wake_callback(move || woken.borrow_mut().push(surface));
        lent.frame();
    }
    for (turn, first) in surfaces.into_iter().enumerate() {
        woken.borrow_mut().clear();
        dark.set(turn == 0);
        app.surface_mut(first).unwrap().frame();
        assert_eq!(
            woken
                .borrow()
                .iter()
                .filter(|id| **id == surfaces[0])
                .count(),
            1
        );
        let others = woken.borrow().iter().filter(|id| **id == other).count();
        assert_eq!(others, usize::from(first != other));
        app.frame();
        damage(&mut app, other);
    }
}

#[test]
fn opening_outside_an_app_does_nothing() {
    let handle = window::open(small(), panel);
    assert_eq!(handle.state(), SurfaceState::Closed);
    handle.close();
    assert_eq!(window::current(), None);
}

/// Puts a finger on `surface`.
fn touch(app: &mut App, surface: SurfaceId) {
    let mut lent = app.surface_mut(surface).expect("the surface is open");
    lent.handle_event(InputEvent::PointerDown {
        position: Point { x: 5.0, y: 5.0 },
        button: PointerButton::Primary,
        pointer: Pointer::touch(PointerId(1)),
    });
}

/// A pad that logs a long press as `name` and what ends a press.
fn touched(name: &'static str, log: &Rc<RefCell<Vec<&'static str>>>) -> Element<Panel> {
    let [long, up, cancelled] = [(); 3].map(|()| Rc::clone(log));
    panel()
        .width(px(80.0))
        .height(px(60.0))
        .on_long_press(move |_| long.borrow_mut().push(name))
        .on_pointer_up(move |_| up.borrow_mut().push("up"))
        .on_pointer_cancel(move || cancelled.borrow_mut().push("cancel"))
}

#[test]
fn a_finger_that_rests_is_a_long_press_in_every_surface() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let (first, second) = (Rc::clone(&log), Rc::clone(&log));
    let clock = VirtualClock::new(Instant::now());
    let mut app = App::with_clock(config(), clock.clone().into(), move || {
        touched("root", &first)
    });
    let tools = app.open_surface(small(), move || touched("tools", &second));
    let root = app.root_surface();
    app.frame();
    damage(&mut app, tools.id());

    touch(&mut app, tools.id());
    clock.advance(Duration::from_millis(100));
    touch(&mut app, root);
    let mut last = clock.now();
    while let Some(due) = app.next_deadline() {
        assert!(
            due >= last && due > clock.now(),
            "the next deadline is ahead"
        );
        last = due;
        clock.advance(due - clock.now());
        app.run_due_timers();
    }
    assert_eq!(*log.borrow(), ["tools", "root"]);
}

#[test]
fn a_surface_that_closes_cancels_its_fingers_alone() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let (first, second) = (Rc::clone(&log), Rc::clone(&log));
    let mut app = App::new(config(), move || touched("root", &first));
    let tools = app.open_surface(small(), move || touched("tools", &second));
    let root = app.root_surface();
    app.frame();
    damage(&mut app, tools.id());

    touch(&mut app, root);
    touch(&mut app, tools.id());
    app.set_surface_state(tools.id(), SurfaceState::Closed);
    assert_eq!(*log.borrow(), ["cancel"]);
    app.handle_event(InputEvent::PointerUp {
        position: Point { x: 5.0, y: 5.0 },
        button: PointerButton::Primary,
        pointer: Pointer::touch(PointerId(1)),
    });
    assert_eq!(*log.borrow(), ["cancel", "up"]);
}

#[test]
fn a_surface_that_loses_the_focus_cancels_its_fingers_alone() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let (first, second) = (Rc::clone(&log), Rc::clone(&log));
    let mut app = App::new(config(), move || touched("root", &first));
    let tools = app.open_surface(small(), move || touched("tools", &second));
    let root = app.root_surface();
    app.frame();
    damage(&mut app, tools.id());

    touch(&mut app, root);
    touch(&mut app, tools.id());
    let mut lent = app.surface_mut(tools.id()).expect("the surface is open");
    lent.handle_event(InputEvent::WindowFocus(false));
    drop(lent);
    assert_eq!(*log.borrow(), ["cancel"]);
}

#[test]
fn a_modal_dialog_keeps_input_from_the_surface_that_opened_it() {
    let presses = Rc::new(Cell::new(0));
    let counted = Rc::clone(&presses);
    let keys = Rc::new(Cell::new(0));
    let typed = Rc::clone(&keys);
    let mut app = App::new(config(), move || {
        panel()
            .width(px(50.0))
            .height(px(50.0))
            .focusable()
            .hover(|style| style.background(Color::BLACK))
            .on_press(move || counted.set(counted.get() + 1))
            .on_key(move |_| {
                typed.set(typed.get() + 1);
                Handled::Yes
            })
    });
    let at = Point { x: 5.0, y: 5.0 };
    let button = PointerButton::Primary;
    let press = |app: &mut App| {
        app.handle_event(InputEvent::pointer_moved(at));
        app.handle_event(InputEvent::pointer_down(at, button));
        app.handle_event(InputEvent::pointer_up(at, button));
        app.handle_event(InputEvent::Key(KeyEvent {
            key: Key::Enter,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
            text: None,
        }));
    };
    app.frame();
    press(&mut app);
    let before = (presses.get(), keys.get());
    assert!(before.0 > 0 && before.1 > 0);
    app.handle_event(InputEvent::pointer_down(at, button));

    let modal = SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true });
    let dialog = app.open_surface(WindowAttributes::new().role(modal), panel);
    assert!(app.is_inert());
    app.handle_event(InputEvent::pointer_up(at, button));
    press(&mut app);
    assert_eq!((presses.get(), keys.get()), before);
    assert!(!app.surface_mut(dialog.id()).expect("it is open").is_inert());

    app.set_surface_state(dialog.id(), SurfaceState::Closed);
    assert!(!app.is_inert());
    press(&mut app);
    assert!(presses.get() > before.0 && keys.get() > before.1);
}

#[test]
fn a_window_system_with_one_window_fails_the_open_at_once() {
    let mut app = App::new(config(), panel);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    let built = Rc::new(Cell::new(false));
    let mut watch = None;
    app.configure(|_| {
        watch = Some(RenderEffect::new(move || {
            log.borrow_mut()
                .push(window::supports(Capability::SeveralWindows));
        }));
    });
    app.set_capabilities([Capability::DialogParent]);
    app.frame();
    assert_eq!(*seen.borrow(), [true, false]);
    let build = Rc::clone(&built);
    let mut handle = None;
    app.configure(|_| {
        assert!(window::supports(Capability::DialogParent));
        handle = Some(window::open(WindowAttributes::new(), move || {
            build.set(true);
            panel()
        }));
    });
    let handle = handle.expect("the configure step ran");
    let missing = SurfaceError::Unsupported(Capability::SeveralWindows);
    assert_eq!(handle.state(), SurfaceState::Failed(missing));
    assert!(app.take_window_changes().is_empty());
    assert!(
        !built.get(),
        "nothing is built for a window that cannot open"
    );
}

#[test]
fn a_modal_dialog_takes_the_fingers_off_the_surface_that_opened_it() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let pad = Rc::clone(&log);
    let mut app = App::new(config(), move || touched("long", &pad));
    let root = app.root_surface();
    app.frame();
    touch(&mut app, root);
    let modal = SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true });
    app.open_surface(WindowAttributes::new().role(modal), panel);
    assert_eq!(*log.borrow(), ["cancel"]);
    touch(&mut app, root);
    assert_eq!(app.next_deadline(), None, "no finger rests on it");
}

#[test]
fn a_modal_dialog_ends_the_pinch_over_the_surface_that_opened_it() {
    let phases = Rc::new(RefCell::new(Vec::new()));
    let heard = Rc::clone(&phases);
    let mut app = App::new(config(), move || {
        panel().on_gesture(move |step| heard.borrow_mut().push(step.phase))
    });
    app.frame();
    let pinch = |phase| InputEvent::Pinch { phase, scale: 1.5 };
    app.handle_event(InputEvent::PointerMoved {
        position: Point { x: 5.0, y: 5.0 },
        pointer: Pointer::MOUSE,
    });
    app.handle_event(pinch(GesturePhase::Started));
    app.handle_event(pinch(GesturePhase::Changed));
    let modal = SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true });
    app.open_surface(small().role(modal), panel);
    app.handle_event(pinch(GesturePhase::Changed));
    app.handle_event(pinch(GesturePhase::Ended));
    assert_eq!(
        *phases.borrow(),
        [
            GesturePhase::Started,
            GesturePhase::Changed,
            GesturePhase::Cancelled
        ]
    );
}

/// A row that `step` replaces on every write, and that fades out.
fn replaced_row(step: &RwSignal<u32>, built: &Rc<Cell<u32>>) -> Element<Panel> {
    let (step, built) = (step.clone(), Rc::clone(built));
    panel().child(for_each(
        move || vec![step.get()],
        |step| *step,
        move |_| {
            built.set(built.get() + 1);
            panel()
                .width(px(10.0))
                .height(px(10.0))
                .exit(Spring::SMOOTH)
        },
    ))
}

#[test]
fn a_surface_without_frames_keeps_no_rows_that_left() {
    let step = RwSignal::new(0);
    let built = Rc::new(Cell::new(0));
    let mut app = App::new(config(), panel);
    let hidden = app.open_surface(small(), || replaced_row(&step, &built));
    let nodes = |app: &mut App| {
        let mut nodes = 0;
        let mut other = app.surface_mut(hidden.id()).expect("it is open");
        other.frame();
        other.visit_nodes(|_, _, _| nodes += 1);
        nodes
    };
    nodes(&mut app);
    for next in 1..=2000 {
        step.set(next);
        app.frame();
    }
    let kept = nodes(&mut app);
    assert!(kept < 150, "{kept} nodes are left");
}

#[test]
fn a_row_still_fades_out_where_every_surface_draws() {
    let step = RwSignal::new(0);
    let built = Rc::new(Cell::new(0));
    let mut app = App::new(config(), || replaced_row(&step, &built));
    let others: Vec<_> = (0..40)
        .map(|_| {
            let bar = || replaced_row(&step, &built);
            app.open_surface(small(), bar).id()
        })
        .collect();
    let all = |app: &mut App| {
        app.frame();
        for &other in &others {
            app.surface_mut(other).expect("it is open").frame();
        }
    };
    all(&mut app);
    for next in 1..=6 {
        step.set(next);
        all(&mut app);
    }
    let mut rows = 0;
    app.visit_nodes(|depth, _, _| rows += u32::from(depth > 0));
    assert!(rows >= 7, "{rows} rows show, and none may vanish at once");
}

#[test]
fn a_frame_pays_for_few_of_the_surfaces_without_frames() {
    let step = RwSignal::new(0);
    let built = Rc::new(Cell::new(0));
    let mut app = App::new(config(), panel);
    for _ in 0..64 {
        app.open_surface(small(), || replaced_row(&step, &built));
    }
    app.frame();
    let mut most = 0;
    for next in 1..=200 {
        built.set(0);
        step.set(next);
        app.frame();
        most = most.max(built.get());
    }
    assert!(most <= 128, "one frame built {most} rows");
}

#[test]
fn a_surface_that_closes_while_it_is_lent_goes_when_the_loan_ends() {
    let clock = VirtualClock::new(Instant::now());
    let events = Rc::new(RefCell::new(Vec::new()));
    let (cleaned, fired) = (Rc::clone(&events), Rc::clone(&events));
    let mut app = App::with_clock(config(), clock.clone().into(), panel);
    let outer = app.open_surface(small(), panel);
    let inner = app.open_surface(small(), move || {
        Owner::on_cleanup(move || cleaned.borrow_mut().push("cleaned"));
        timer::after(Duration::from_millis(10), move || {
            fired.borrow_mut().push("fired");
        });
        panel()
    });

    let mut first = app.surface_mut(outer.id()).expect("it is open");
    let mut second = first.surface_mut(inner.id()).expect("it is open");
    second.set_surface_state(outer.id(), SurfaceState::Closed);
    second.set_surface_state(inner.id(), SurfaceState::Closed);
    assert_eq!(second.id(), inner.id());
    drop(second);
    assert_eq!(first.id(), outer.id());
    assert!(first.surface_mut(inner.id()).is_none());
    drop(first);

    assert_eq!(outer.state(), SurfaceState::Closed);
    assert_eq!(inner.state(), SurfaceState::Closed);
    assert!(app.surfaces().eq([app.root_surface()]));
    assert_eq!(*events.borrow(), ["cleaned"]);
    clock.advance(Duration::from_millis(20));
    app.run_due_timers();
    assert_eq!(*events.borrow(), ["cleaned"]);
}

#[test]
fn only_one_surface_has_the_input_focus() {
    let read = Rc::new(RefCell::new(Vec::new()));
    let watch = |name: &'static str| {
        let read = Rc::clone(&read);
        move || {
            RenderEffect::new(move || read.borrow_mut().push((name, window::focused())));
            panel()
        }
    };
    let mut app = App::new(config(), watch("root"));
    let other = app.open_surface(small(), watch("other"));
    app.handle_event(InputEvent::WindowFocus(true));
    app.frame();
    read.borrow_mut().clear();
    app.surface_mut(other.id())
        .expect("it is open")
        .handle_event(InputEvent::WindowFocus(true));
    app.frame();
    read.borrow_mut().sort_unstable();
    assert_eq!(*read.borrow(), [("other", true), ("root", false)]);
    app.handle_event(InputEvent::WindowFocus(false));
    app.frame();
    assert_eq!(read.borrow().len(), 2, "the late loss changes nothing");
}

#[test]
fn no_surface_is_built_for_a_window_that_cannot_open() {
    let mut app = App::new(config(), panel);
    app.set_capabilities([]);
    let built = Cell::new(false);
    let handle = app.open_surface(small(), || {
        built.set(true);
        panel()
    });
    let missing = SurfaceError::Unsupported(Capability::SeveralWindows);
    assert_eq!(handle.state(), SurfaceState::Failed(missing));
    assert!(!built.get());
    assert!(app.take_window_changes().is_empty());
}

#[test]
fn a_window_opens_only_where_its_role_and_its_wishes_are_known() {
    let mut app = App::new(config(), panel);
    let strip = || small().layer(LayerAttributes::new());
    let shell = [Capability::SeveralWindows, Capability::LayerShell];
    let desktop = [Capability::SeveralWindows, Capability::Toplevel];
    let hiding = [
        Capability::SeveralWindows,
        Capability::Toplevel,
        Capability::Hide,
    ];
    for (attributes, has, lacks) in [
        (strip(), &desktop[..], Some(Capability::LayerShell)),
        (strip(), &shell, None),
        (small(), &shell, Some(Capability::Toplevel)),
        (small(), &desktop, None),
        (small().visible(false), &desktop, Some(Capability::Hide)),
        (small().visible(false), &hiding, None),
    ] {
        app.set_capabilities(has.iter().copied());
        let expected = match lacks {
            Some(lacks) => SurfaceState::Failed(SurfaceError::Unsupported(lacks)),
            None => SurfaceState::Opening,
        };
        let outside = app.open_surface(attributes.clone(), panel);
        assert_eq!(outside.state(), expected, "{attributes:?}");
        let mut inside = None;
        app.configure(|_| inside = Some(window::open(attributes.clone(), panel)));
        let inside = inside.map(|handle| handle.state());
        assert_eq!(inside, Some(expected), "{attributes:?}");
        let asked = app.take_window_changes().len();
        assert_eq!(asked, if lacks.is_some() { 0 } else { 2 });
    }
}

#[test]
fn a_change_of_the_layer_starts_from_the_last_one() {
    let change = || {
        window::update_layer(|layer| layer.layer(ShellLayer::Overlay));
        window::update_layer(|layer| layer.namespace("dock"));
        window::update_layer(|layer| layer);
    };
    let panel_at = |namespace: &str| LayerAttributes::new().namespace(namespace);
    let changed = [
        panel_at("strip").layer(ShellLayer::Overlay),
        panel_at("dock").layer(ShellLayer::Overlay),
    ];
    let taken = |app: &mut App| {
        let commands = app.take_window_commands();
        let layer = |(surface, command)| match command {
            WindowCommand::SetLayer(layer) => (surface, layer),
            other => panic!("{other:?}"),
        };
        commands.into_iter().map(layer).collect::<Vec<_>>()
    };

    let mut app = App::new(config(), panel);
    app.set_capabilities([Capability::SeveralWindows, Capability::LayerShell]);
    app.configure(|_| change());
    assert_eq!(taken(&mut app), [], "an ordinary window has no layer");

    let strip = small().layer(panel_at("strip"));
    app.set_role(&strip.role);
    app.configure(|_| change());
    let root = app.root_surface();
    assert_eq!(taken(&mut app), changed.clone().map(|layer| (root, layer)));

    let other = app.open_surface(strip, move || {
        change();
        panel()
    });
    assert_eq!(taken(&mut app), changed.map(|layer| (other.id(), layer)));
}

#[test]
fn escape_closes_a_popup_with_a_grab_unless_something_in_it_takes_the_key() {
    let mut app = App::new(config(), panel);
    app.set_capabilities([Capability::SeveralWindows, Capability::Popup]);
    let place = PopupPlace::new(Rect::new(8.0, 4.0, 48.0, 24.0));
    let popup = |place| small().role(SurfaceRole::Popup(place));
    let takes = RwSignal::new(false);
    let open = RwSignal::new(false);
    let (key, inner) = (takes.clone(), open.clone());
    let tooltip = app.open_surface(popup(place), panel);
    let menu = app.open_surface(popup(place.grab(true)), move || {
        let below = panel().overlay(inner, Placement::Below, panel);
        let item = panel()
            .focusable()
            .autofocus()
            .on_key(move |_| if key.get() { Handled::Yes } else { Handled::No });
        panel().child(below).child(item)
    });
    let mut closed_by = |surface: SurfaceId, key: Key, pressed: bool, repeat: bool| {
        let mut lent = app.surface_mut(surface).expect("the surface is open");
        lent.frame();
        lent.handle_event(InputEvent::Key(KeyEvent {
            key,
            pressed,
            repeat,
            modifiers: Modifiers::default(),
            text: None,
        }));
        drop(lent);
        app.take_window_commands()
    };
    assert_eq!(closed_by(tooltip.id(), Key::Escape, true, false), []);
    assert_eq!(closed_by(menu.id(), Key::Enter, true, false), []);
    assert_eq!(closed_by(menu.id(), Key::Escape, false, false), []);
    assert_eq!(closed_by(menu.id(), Key::Escape, true, true), []);
    takes.set(true);
    assert_eq!(closed_by(menu.id(), Key::Escape, true, false), []);
    takes.set(false);
    open.set(true);
    assert_eq!(closed_by(menu.id(), Key::Escape, true, false), []);
    assert!(!open.get(), "what is open in it closes first");
    assert_eq!(
        closed_by(menu.id(), Key::Escape, true, false),
        [(menu.id(), WindowCommand::Close)]
    );
}

#[test]
fn a_request_that_ends_before_it_is_built_never_is() {
    let built = Rc::new(Cell::new(0));
    let handles = Rc::new(RefCell::new(Vec::new()));
    let (count, keep) = (Rc::clone(&built), Rc::clone(&handles));
    let mut app = App::new(config(), move || {
        panel().width(px(50.0)).height(px(50.0)).on_press(move || {
            let count = Rc::clone(&count);
            let handle = window::open(small(), move || {
                count.set(count.get() + 1);
                panel()
            });
            handle.close();
            keep.borrow_mut().push(handle);
        })
    });
    app.frame();
    click(&mut app, Point { x: 5.0, y: 5.0 });
    for (surface, command) in app.take_window_commands() {
        assert_eq!(command, WindowCommand::Close);
        app.set_surface_state(surface, SurfaceState::Closed);
    }
    assert!(app.take_window_changes().is_empty());
    assert_eq!(built.get(), 0);
    assert_eq!(handles.borrow()[0].state(), SurfaceState::Closed);

    let mounted = app.open_surface(small(), panel);
    app.set_surface_state(mounted.id(), SurfaceState::Closed);
    assert!(
        app.take_window_changes().is_empty(),
        "nobody opens a window for a surface that is gone"
    );
}

#[test]
fn a_blocked_surface_takes_no_accessibility_action() {
    let presses = Rc::new(Cell::new(0));
    let keys = Rc::new(Cell::new(0));
    let (counted, typed) = (Rc::clone(&presses), Rc::clone(&keys));
    let mut app = App::new(config(), move || {
        panel()
            .width(px(50.0))
            .height(px(50.0))
            .role(Role::Button)
            .focusable()
            .on_press(move || counted.set(counted.get() + 1))
            .on_key(move |_| {
                typed.set(typed.get() + 1);
                Handled::Yes
            })
    });
    app.frame();
    let node = app.semantics_nodes()[0].id;
    let modal = SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true });
    let dialog = app.open_surface(small().role(modal), panel);
    assert!(!app.press(node));
    assert!(!app.request_focus(node));
    assert!(!app.request_focus_stop(node, 0));
    assert!(!app.step_value(node, true));
    assert_eq!((presses.get(), keys.get()), (0, 0));
    assert_eq!(app.focused(), None);

    app.set_surface_state(dialog.id(), SurfaceState::Closed);
    assert!(app.press(node) && app.step_value(node, true));
    assert_eq!(presses.get(), 1);
    assert!(keys.get() > 0);
}

#[test]
fn an_effect_that_opens_a_window_opens_one() {
    let opened = Rc::new(Cell::new(0));
    let count = Rc::clone(&opened);
    let mut app = App::new(config(), panel);
    app.configure(|_| {
        RenderEffect::new(move || {
            count.set(count.get() + 1);
            window::open(small(), panel);
        });
    });
    app.set_capabilities([Capability::SeveralWindows, Capability::Toplevel]);
    app.frame();
    app.set_capabilities([
        Capability::SeveralWindows,
        Capability::Toplevel,
        Capability::DialogParent,
    ]);
    app.frame();
    assert_eq!(opened.get(), 1);
    assert_eq!(app.take_window_changes().len(), 1);
}

#[test]
fn an_unchanged_set_of_capabilities_wakes_nothing() {
    let runs = Rc::new(Cell::new(0));
    let count = Rc::clone(&runs);
    let mut app = App::new(config(), panel);
    app.configure(|_| {
        RenderEffect::new(move || {
            count.set(count.get() + 1);
            window::supports(Capability::SeveralWindows)
        });
    });
    app.set_capabilities([Capability::SeveralWindows, Capability::Toplevel]);
    app.frame();
    assert_eq!(runs.get(), 1);
}

#[test]
fn the_end_of_the_app_closes_every_handle() {
    let mut app = App::new(config(), panel);
    let shown = app.open_surface(small(), panel);
    app.set_surface_state(shown.id(), SurfaceState::Open);
    let mut waiting = None;
    app.configure(|_| waiting = Some(window::open(small(), panel)));
    drop(app);
    assert_eq!(shown.state(), SurfaceState::Closed);
    let waiting = waiting.expect("the configure step ran");
    assert_eq!(waiting.state(), SurfaceState::Closed);
}

#[test]
fn waiting_work_runs_without_a_frame() {
    let dark = RwSignal::new(false);
    let mut app = App::new(config(), panel);
    let other = app.open_surface(small(), panel);
    let bound = dark.clone();
    app.bind_color_scheme(move || bound.get().then_some(ColorScheme::Dark));
    let flag = dark.clone();
    let mut sender = None;
    app.configure(|_| {
        sender = Some(smudge_core::channel::channel(move |on: bool| flag.set(on)));
        let wide = dark.clone();
        RenderEffect::new(move || {
            if wide.get() {
                window::open(small(), panel);
            }
        });
    });
    app.frame();
    damage(&mut app, other.id());
    opened(&mut app);
    assert!(!app.has_waiting_work());

    let sent = sender.expect("the configure step ran").send(true);
    assert!(sent.is_ok() && app.has_waiting_work());
    app.run_waiting_work();
    assert!(!app.has_waiting_work());
    assert_eq!(app.take_window_changes().len(), 1);
    let mut other = app.surface_mut(other.id()).expect("it is open");
    assert!(other.needs_frame());
    other.frame();
    assert_eq!(
        other
            .root_theme()
            .color(smudge_core::theme::ColorToken::WINDOW),
        app_window_color(ColorScheme::Dark)
    );
}

/// Returns the window color of an app that asks for `scheme`.
fn app_window_color(scheme: ColorScheme) -> Color {
    let mut app = App::new(config(), panel);
    app.set_color_scheme(Some(scheme));
    app.frame();
    app.root_theme()
        .color(smudge_core::theme::ColorToken::WINDOW)
}

#[test]
fn a_frame_goes_around_ordinary_windows_that_want_one() {
    let mut app = App::new(config(), panel);
    app.set_capabilities([
        Capability::SeveralWindows,
        Capability::Toplevel,
        Capability::DialogParent,
        Capability::LayerShell,
        Capability::Popup,
    ]);
    let framed = Rc::new(Cell::new(0));
    let count = Rc::clone(&framed);
    app.set_client_frame(
        Rc::new(move |content| {
            count.set(count.get() + 1);
            content
        }),
        false,
    );
    let popup = PopupPlace::new(Rect::from_origin_size(
        Point { x: 0.0, y: 0.0 },
        Size::new(10.0, 10.0),
    ));
    let dialog = SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true });
    for (attributes, wanted) in [
        (small(), 1),
        (small().decorations(false), 1),
        (small().layer(LayerAttributes::new()), 1),
        (small().role(SurfaceRole::Popup(popup)), 1),
        (small().role(dialog), 2),
    ] {
        let window = app.open_surface(attributes, panel);
        assert!(!window.state().is_over(), "it opens");
        assert_eq!(framed.get(), wanted);
    }
}

#[test]
fn the_frame_of_the_first_window_stays_when_the_app_is_built_again() {
    for first in [false, true] {
        let framed = Rc::new(Cell::new(0));
        let count = Rc::clone(&framed);
        let frame = Rc::new(move |content| {
            count.set(count.get() + 1);
            content
        });
        let prepare = |app: &mut App| app.set_client_frame(frame, first);
        let mut app = App::prepared(config(), Clock::system(), prepare, panel);
        assert_eq!(framed.get(), u32::from(first));
        let _ = app.remount(panel);
        assert_eq!(framed.get(), 2 * u32::from(first));
    }
}
