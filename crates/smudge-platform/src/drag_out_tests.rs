//! Tests for drags that the window system runs, on one in memory.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::drag::{DragAction, DragActions, DragPayload};
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{InputEvent, Key, KeyEvent, Modifiers, PointerButton};
use smudge_core::style::{pct, px};
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{self, Capability, SurfaceId, WindowAttributes};

use super::DragNews;
use crate::backend::BackendEvent;
use crate::backend::fake::FakeLoop;
use crate::driver::Driver;

const AT: Point = Point { x: 5.0, y: 5.0 };
const FAR: Point = Point { x: 60.0, y: 70.0 };

type Log = Rc<RefCell<Vec<String>>>;

/// A window with a source above a target.
fn board(log: &Log, leaves: bool) -> Element<Panel> {
    let [ended, did] = [(); 2].map(|()| Rc::clone(log));
    let source = panel()
        .width(px(40.0))
        .height(px(20.0))
        .drag_source(|| 7_u32)
        .drag_preview(|| {
            panel()
                .width(px(12.0))
                .height(px(8.0))
                .background(Color::rgb(200, 30, 30))
        })
        .on_drag_end(move |took| ended.borrow_mut().push(format!("end {took}")))
        .on_drag_action(move |action| did.borrow_mut().push(format!("{action:?}")));
    let source = if leaves {
        source.drag_out(|| DragPayload::Text("seven".into()), DragActions::COPY)
    } else {
        source
    };
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .child(source)
        .child(target(log, "here"))
}

fn target(log: &Log, name: &'static str) -> Element<Panel> {
    let log = Rc::clone(log);
    panel().width(pct(100.0)).height(px(80.0)).drop_target(
        |_: &u32| true,
        move |number, _| log.borrow_mut().push(format!("{name} {number}")),
    )
}

/// Starts an app with such a window and a second one that only has a target.
fn start(leaves: bool) -> (FakeLoop, Driver, SurfaceId, Log) {
    let log = Log::default();
    let mut system = FakeLoop::with_capabilities(&[
        Capability::SeveralWindows,
        Capability::Toplevel,
        Capability::DragOut,
    ]);
    let (own, there) = (Rc::clone(&log), Rc::clone(&log));
    let second = Rc::new(RefCell::new(None));
    let opened = Rc::clone(&second);
    let build = move || {
        let attributes = WindowAttributes::new().size(Size::new(100.0, 100.0));
        let window = window::open(attributes, move || target(&there, "there"));
        opened.replace(Some(window.id()));
        board(&own, leaves)
    };
    let mut driver = system.start(build, |_| {});
    system.create(&mut driver, 100, 100, 1.0);
    let second = second.borrow().expect("the app opened it");
    (system, driver, second, log)
}

fn pull(system: &mut FakeLoop, driver: &mut Driver) {
    let far = Point { x: 25.0, y: 5.0 };
    for input in [
        InputEvent::pointer_moved(AT),
        InputEvent::pointer_down(AT, PointerButton::Primary),
        InputEvent::pointer_moved(far),
    ] {
        system.send(driver, BackendEvent::Input(vec![input]));
    }
}

fn hear(system: &mut FakeLoop, driver: &mut Driver, news: &[DragNews]) {
    for one in news {
        driver.hear_of_drag(*one);
        system.settle(driver);
    }
}

fn asked(system: &FakeLoop) -> Vec<String> {
    system.screen.drags.take()
}

#[test]
fn a_source_for_other_apps_starts_a_drag_of_the_window_system() {
    let (mut system, mut driver, second, log) = start(true);
    pull(&mut system, &mut driver);
    let actions = DragActions::COPY;
    assert_eq!(
        asked(&system),
        [
            format!("Text(\"seven\") {actions:?}"),
            String::from("icon 12x8 ffc81e1e at (0, 0), 1"),
        ]
    );
    let root = driver.root();
    hear(
        &mut system,
        &mut driver,
        &[
            DragNews::Over(Some((root, FAR))),
            DragNews::Over(None),
            DragNews::Over(Some((second, AT))),
            DragNews::Over(None),
            DragNews::Over(Some((root, FAR))),
            DragNews::Dropped(root, FAR),
        ],
    );
    assert_eq!(log.take(), ["here 7", "end true"]);
    pull(&mut system, &mut driver);
    hear(&mut system, &mut driver, &[DragNews::Dropped(second, AT)]);
    assert_eq!(log.take(), ["there 7", "end true"]);
    pull(&mut system, &mut driver);
    let ended = DragNews::Ended(Some(DragAction::Copy));
    hear(&mut system, &mut driver, &[ended]);
    assert_eq!(log.take(), ["Copy", "end true"]);
    let ended = |one: &String| one == "end";
    assert!(!asked(&system).iter().any(ended), "each was over already");
}

#[test]
fn a_drag_that_nothing_can_carry_out_stays_inside() {
    let refuses = |system: &FakeLoop| system.screen.declines.set(true);
    for leaves in [false, true] {
        let (mut system, mut driver, _, log) = start(leaves);
        refuses(&system);
        pull(&mut system, &mut driver);
        assert_eq!(asked(&system).len(), usize::from(leaves));
        let drop = vec![
            InputEvent::pointer_moved(FAR),
            InputEvent::pointer_up(FAR, PointerButton::Primary),
        ];
        system.send(&mut driver, BackendEvent::Input(drop));
        assert_eq!(log.take(), ["here 7", "end true"]);
    }
}

#[test]
fn escape_takes_the_drag_back_from_the_window_system() {
    let (mut system, mut driver, _, log) = start(true);
    pull(&mut system, &mut driver);
    asked(&system);
    let escape = InputEvent::Key(KeyEvent {
        key: Key::Escape,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
        text: None,
    });
    system.send(&mut driver, BackendEvent::Input(vec![escape]));
    assert_eq!(asked(&system), ["end"]);
    hear(&mut system, &mut driver, &[DragNews::Ended(None)]);
    assert_eq!(log.take(), ["end false"]);
}

#[test]
fn a_preview_shrinks_to_the_scale_of_the_screen() {
    let [clear, red] = [0, 0xFFFF_0000];
    let icon = super::DragIcon {
        pixels: vec![red, red, clear, clear, red, red, clear, red],
        size: (4, 2),
        scale: 2,
        at: (0, 0),
    };
    let (rgba, size) = icon.at_scale(1.0);
    assert_eq!(size, (2, 1));
    assert_eq!(rgba, [255, 0, 0, 255, 63, 0, 0, 63]);
    let (rgba, size) = icon.at_scale(1.5);
    assert_eq!(size, (3, 2));
    assert_eq!(rgba.len(), 3 * 2 * 4);
    assert_eq!(icon.at_scale(2.0).1, (4, 2));
}
