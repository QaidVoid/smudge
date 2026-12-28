//! Drags that the window system runs, over the windows of the app and over others.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::app::DragOut;
use smudge_core::drag::{DragAction, DragActions, DragPayload};
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{InputEvent, Key, PointerButton};
use smudge_core::style::{Edges, Length, px};
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{Capability, SurfaceId, SurfaceState, WindowAttributes};
use smudge_test::Harness;

const RED: Color = Color::rgb(200, 30, 30);
const GREEN: Color = Color::rgb(30, 200, 30);

type Log = Rc<RefCell<Vec<String>>>;

fn say(log: &Log, line: impl Into<String>) {
    log.borrow_mut().push(line.into());
}

fn said(log: &Log) -> Vec<String> {
    log.take()
}

fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn at(left: f32, top: f32) -> Edges<Length> {
    Edges {
        left: Length::px(left),
        top: Length::px(top),
        right: Length::Auto,
        bottom: Length::Auto,
    }
}

/// A source at (10, 10) that carries a number, with a red preview.
fn source(log: &Log) -> Element<Panel> {
    let [up, ended, missed] = [(); 3].map(|()| Rc::clone(log));
    panel()
        .absolute()
        .inset(at(10.0, 10.0))
        .width(px(40.0))
        .height(px(20.0))
        .drag_source(|| 7_u32)
        .drag_preview(|| panel().width(px(30.0)).height(px(16.0)).background(RED))
        .on_press(move || say(&up, "press"))
        .on_drag_end(move |took| say(&ended, format!("end {took}")))
        .on_drag_miss(move |at| say(&missed, format!("miss {} {}", at.x, at.y)))
}

/// A source that other apps can take from.
fn open_source(log: &Log, actions: DragActions) -> Element<Panel> {
    let [built, action] = [(); 2].map(|()| Rc::clone(log));
    source(log)
        .drag_out(
            move || {
                say(&built, "payload");
                DragPayload::Text("seven".into())
            },
            actions,
        )
        .on_drag_action(move |did| say(&action, format!("{did:?}")))
}

/// A target at (100, 40) that is green while a drag is over it.
fn target(log: &Log) -> Element<Panel> {
    let log = Rc::clone(log);
    panel()
        .absolute()
        .inset(at(100.0, 40.0))
        .width(px(50.0))
        .height(px(40.0))
        .background(Color::BLACK)
        .drop_style(|style| style.background(GREEN))
        .drop_target(
            |_: &u32| true,
            move |number, at| say(&log, format!("drop {number} {} {}", at.x, at.y)),
        )
}

fn harness(log: &Log, source: Element<Panel>) -> Harness {
    let log = Rc::clone(log);
    let mut harness = Harness::new(200.0, 100.0, 1.0, move || {
        panel().child(source).child(target(&log))
    });
    let has = [
        Capability::SeveralWindows,
        Capability::Toplevel,
        Capability::DragOut,
    ];
    harness.app().set_capabilities(has);
    harness.frame();
    harness
}

fn pull(harness: &mut Harness) {
    harness.button_down(point(20.0, 15.0));
    harness.move_to(point(22.0, 15.0));
    harness.move_to(point(30.0, 15.0));
}

/// Starts a drag that the window system runs.
fn leave(harness: &mut Harness) -> DragOut {
    pull(harness);
    let app = harness.app();
    let out = app.take_drag_out().expect("the drag began");
    app.drag_out_started(out.surface);
    assert!(app.is_dragging_out());
    out
}

fn root(harness: &mut Harness) -> SurfaceId {
    harness.app().root_surface()
}

#[test]
fn a_drag_asks_to_leave_once_it_passes_the_threshold() {
    let log = Log::default();
    let actions = DragActions::COPY | DragActions::MOVE;
    let mut harness = harness(&log, open_source(&log, actions));
    harness.button_down(point(20.0, 15.0));
    harness.move_to(point(22.0, 15.0));
    assert!(harness.app().take_drag_out().is_none());
    harness.move_to(point(30.0, 15.0));
    let out = harness.app().take_drag_out().expect("it began");
    assert_eq!(out.surface, root(&mut harness));
    assert_eq!(out.payload, DragPayload::Text("seven".into()));
    assert_eq!(out.actions, actions);
    harness.move_to(point(40.0, 15.0));
    assert!(harness.app().take_drag_out().is_none(), "it asks once");
    assert_eq!(said(&log), ["payload"]);
}

#[test]
fn a_drag_stays_inside_when_nothing_can_take_it() {
    let log = Log::default();
    let plain = source(&log);
    let mut plain = harness(&log, plain);
    pull(&mut plain);
    assert!(plain.app().take_drag_out().is_none());

    let mut harness = harness(&log, open_source(&log, DragActions::COPY));
    harness.app().set_capabilities([]);
    pull(&mut harness);
    assert!(harness.app().take_drag_out().is_none());
    assert_eq!(said(&log), Vec::<String>::new(), "nobody needs the payload");

    harness.app().set_capabilities([Capability::DragOut]);
    harness.button_up(point(30.0, 15.0));
    said(&log);
    pull(&mut harness);
    assert!(harness.app().take_drag_out().is_some());
    harness.move_to(point(110.0, 50.0));
    harness.button_up(point(110.0, 50.0));
    assert_eq!(said(&log), ["payload", "drop 7 10 10", "end true"]);
}

#[test]
fn a_finger_keeps_its_drag_in_the_window() {
    let log = Log::default();
    let mut harness = harness(&log, open_source(&log, DragActions::COPY));
    harness.touch_down(1, point(20.0, 15.0));
    harness.advance(std::time::Duration::from_secs(1));
    harness.touch_move(1, point(60.0, 15.0));
    assert!(harness.app().take_drag_out().is_none());
}

#[test]
fn the_preview_leaves_the_window_with_the_drag() {
    let log = Log::default();
    let mut harness = harness(&log, open_source(&log, DragActions::COPY));
    pull(&mut harness);
    harness.frame();
    let red = Some([200, 30, 30, 255]);
    assert_eq!(
        harness.pixel(35, 20),
        red,
        "it shows in the window at first"
    );

    let app = harness.app();
    let out = app.take_drag_out().expect("it began");
    app.drag_out_started(out.surface);
    assert_eq!(app.previews_drag(), Some(out.surface));
    harness.frame();
    assert_ne!(harness.pixel(35, 20), red);
    harness.assert_matches_full_repaint();

    let app = harness.app();
    app.set_viewport(Size::new(200.0, 100.0), 1.25);
    let preview = app.drag_preview().expect("it was laid out");
    assert_eq!(preview.area, Rect::new(0.0, 0.0, 30.0, 16.0));
    assert_eq!(preview.frame.scale, 2.0);
    let [whole] = preview.frame.damage else {
        panic!("all of it is damage");
    };
    assert_eq!((whole.width, whole.height), (60, 32));
    let drawn = format!("{:?}", preview.frame.list);
    assert!(drawn.contains("200"), "{drawn}");
    assert!(app.drag_preview().is_none(), "it comes once");
    assert_eq!(app.previews_drag(), None);
    app.set_viewport(Size::new(200.0, 100.0), 1.0);

    app.end_drag_out(None);
    harness.settle();
    assert_ne!(harness.pixel(35, 20), red);
    pull(&mut harness);
    harness.frame();
    assert_eq!(harness.pixel(35, 20), red, "a drag inside shows it again");
}

#[test]
fn a_press_is_over_once_the_window_system_has_the_drag() {
    let log = Log::default();
    let mut harness = harness(&log, open_source(&log, DragActions::COPY));
    leave(&mut harness);
    said(&log);
    harness.button_up(point(30.0, 15.0));
    assert_eq!(said(&log), Vec::<String>::new());
    assert!(harness.app().is_dragging_out());
    harness.app().end_drag_out(None);
    assert_eq!(said(&log), ["end false"]);
    harness.click(point(20.0, 15.0));
    assert_eq!(said(&log), ["press"]);
}

#[test]
fn a_drag_goes_through_the_windows_of_the_app_as_one() {
    let log = Log::default();
    let mut harness = harness(&log, open_source(&log, DragActions::COPY));
    let own = root(&mut harness);
    let there = Rc::clone(&log);
    let attributes = WindowAttributes::new().size(Size::new(200.0, 100.0));
    let app = harness.app();
    let other = app.open_surface(attributes, move || panel().child(target(&there)));
    let other = other.id();
    app.surface_mut(other).expect("it is open").frame();
    leave(&mut harness);
    said(&log);

    let green = Some([30, 200, 30, 255]);
    let inside = point(110.0, 50.0);
    harness.app().drag_over(Some((own, inside)));
    harness.frame();
    assert_eq!(harness.pixel(140, 70), green);
    harness.app().drag_over(Some((other, inside)));
    harness.frame();
    assert_ne!(harness.pixel(140, 70), green, "it left this window");
    harness.surface(other).frame();
    assert_eq!(harness.surface(other).pixel(140, 70), green);
    harness.app().drag_over(None);
    harness.surface(other).frame();
    assert_ne!(harness.surface(other).pixel(140, 70), green);
    assert_eq!(said(&log), Vec::<String>::new());

    harness.app().drag_over(Some((other, inside)));
    harness.app().drop_carried(other, inside);
    assert_eq!(said(&log), ["drop 7 10 10", "end true"]);
    harness.surface(other).frame();
    assert_ne!(harness.surface(other).pixel(140, 70), green);
    harness.app().end_drag_out(Some(DragAction::Copy));
    assert_eq!(said(&log), Vec::<String>::new(), "it ended already");
}

#[test]
fn a_drop_beside_every_target_misses_in_the_window_of_the_source() {
    let log = Log::default();
    let mut harness = harness(&log, open_source(&log, DragActions::COPY));
    let own = root(&mut harness);
    let attributes = WindowAttributes::new().size(Size::new(200.0, 100.0));
    let other = harness.app().open_surface(attributes, panel).id();
    leave(&mut harness);
    said(&log);
    harness.app().drop_carried(own, point(60.0, 80.0));
    assert_eq!(said(&log), ["miss 60 80", "end false"]);
    leave(&mut harness);
    said(&log);
    harness.app().drop_carried(other, point(60.0, 80.0));
    assert_eq!(said(&log), ["end false"]);
}

#[test]
fn escape_ends_a_drag_out_once() {
    let log = Log::default();
    let mut harness = harness(&log, open_source(&log, DragActions::MOVE));
    leave(&mut harness);
    said(&log);
    harness.press_key(Key::Escape);
    assert!(!harness.app().is_dragging_out());
    harness.app().end_drag_out(Some(DragAction::Move));
    assert_eq!(said(&log), ["end false"]);
}

#[test]
fn the_source_hears_what_another_app_did() {
    let log = Log::default();
    let mut harness = harness(&log, open_source(&log, DragActions::MOVE));
    leave(&mut harness);
    said(&log);
    harness.app().end_drag_out(Some(DragAction::Move));
    assert_eq!(said(&log), ["Move", "end true"]);
    leave(&mut harness);
    said(&log);
    harness.app().end_drag_out(None);
    assert_eq!(said(&log), ["end false"]);
}

#[test]
fn a_later_drag_ends_one_that_nobody_finished() {
    let log = Log::default();
    let mut harness = harness(&log, open_source(&log, DragActions::MOVE));
    leave(&mut harness);
    said(&log);
    leave(&mut harness);
    assert_eq!(said(&log), ["payload", "end false"]);
    assert!(harness.app().is_dragging_out());
}

#[test]
fn a_drag_outlives_the_window_of_its_source() {
    let log = Log::default();
    let empty = panel();
    let mut harness = harness(&log, empty);
    let own = root(&mut harness);
    let there = Rc::clone(&log);
    let attributes = WindowAttributes::new().size(Size::new(200.0, 100.0));
    let app = harness.app();
    let other = app.open_surface(attributes, move || {
        panel().child(open_source(&there, DragActions::COPY))
    });
    harness.surface(other.id()).frame();
    let down = InputEvent::pointer_down(point(20.0, 15.0), PointerButton::Primary);
    for event in [down, InputEvent::pointer_moved(point(30.0, 15.0))] {
        harness.surface(other.id()).event(event);
    }
    let app = harness.app();
    let out = app.take_drag_out().expect("it began");
    assert_eq!(out.surface, other.id());
    app.drag_out_started(out.surface);
    said(&log);
    app.set_surface_state(other.id(), SurfaceState::Closed);
    app.drag_over(Some((own, point(110.0, 50.0))));
    app.drop_carried(own, point(110.0, 50.0));
    assert_eq!(
        said(&log),
        ["drop 7 10 10"],
        "nobody is left to hear the end"
    );
    assert!(!app.is_dragging_out());
}
