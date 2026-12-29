//! A frame that comes around the content of a running surface and goes again,
//! through the public API of the app.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;
use smudge_core::animation::Spring;
use smudge_core::app::App;
use smudge_core::element::{
    AnyElement, Element, IntoElement, KeepAlive, Placement, for_each, show,
};
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::input::{Drag, Handled, InputEvent, Key, KeyEvent};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Edges, Length, WritingDirection, pct, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::ColorToken;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::{Capability, WindowAttributes};
use smudge_test::Harness;

type Frame = Rc<dyn Fn(AnyElement) -> AnyElement>;

const BAR: f32 = 12.0;
const SIDE: f32 = 3.0;
const VIEW: Size = Size {
    width: 160.0,
    height: 140.0,
};
const RULES: &str = "
    bar { background: #30465a; }
    tile { background: #c04020; }
    tile:hover { background: #e0a020; }
    app tile { opacity: 0.8; }
    chrome tile { background: #208040; }
    chrome.round { border-radius: 14px 9px 20px 5px; box-shadow: 0 2px 6px 1px rgb(0 0 0 / 40%); }
    app:root row { background: #d0d0f0; }
    row { background: #a0b0c0; }
";

/// A frame with a bar on top of the content and a line around both.
fn chrome() -> Frame {
    framed(WritingDirection::LeftToRight)
}

/// Such a frame, which changes the direction that the content inherits.
fn mirrored() -> Frame {
    framed(WritingDirection::RightToLeft)
}

fn framed(direction: WritingDirection) -> Frame {
    shaped(direction, |frame| frame)
}

/// A frame whose window has round corners while `round`.
fn rounded(round: impl Fn() -> bool + Clone + 'static) -> Frame {
    shaped(WritingDirection::RightToLeft, move |frame| {
        frame.class_if("round", round.clone())
    })
}

fn shaped(
    direction: WritingDirection,
    shape: impl Fn(Element<Panel>) -> Element<Panel> + 'static,
) -> Frame {
    Rc::new(move |content| {
        shape(panel().style_name("chrome"))
            .column()
            .writing_direction(direction)
            .background(Color::rgb(20, 24, 30))
            .padding(px(SIDE))
            .child(panel().style_name("bar").height(px(BAR)))
            .child(
                panel()
                    .grow(1.0)
                    .width(pct(100.0))
                    .clip(true)
                    .child(content),
            )
            .into_any()
    })
}

/// What the content reads.
#[derive(Clone)]
struct Knobs {
    rows: RwSignal<Vec<u32>>,
    scroll: RwSignal<f32>,
    padding: RwSignal<f32>,
    open: RwSignal<bool>,
    shows: RwSignal<bool>,
    fills: RwSignal<bool>,
    builds: Rc<Cell<u32>>,
}

/// The values of [`Knobs`].
#[derive(Clone, Debug)]
struct State {
    rows: Vec<u32>,
    scroll: f32,
    padding: f32,
    open: bool,
    shows: bool,
    fills: bool,
}

impl State {
    fn new() -> State {
        State {
            rows: vec![1, 2, 3, 4, 5, 6],
            scroll: 0.0,
            padding: 4.0,
            open: false,
            shows: true,
            fills: true,
        }
    }

    fn knobs(&self) -> Knobs {
        Knobs {
            rows: RwSignal::new(self.rows.clone()),
            scroll: RwSignal::new(self.scroll),
            padding: RwSignal::new(self.padding),
            open: RwSignal::new(self.open),
            shows: RwSignal::new(self.shows),
            fills: RwSignal::new(self.fills),
            builds: Rc::default(),
        }
    }
}

fn content(knobs: &Knobs) -> Element<Panel> {
    knobs.builds.set(knobs.builds.get() + 1);
    let Knobs {
        rows,
        scroll,
        padding,
        open,
        shows,
        fills,
        ..
    } = knobs.clone();
    panel()
        .style_name("app")
        .column()
        .gap(Size::new(2.0, 2.0))
        .padding(move || px(padding.get()).into())
        .width(move || if fills.get() { pct(100.0) } else { px(90.0) })
        .height(pct(100.0))
        .child(tile("Field", 40.0).focusable().on_press(|| {}).overlay(
            open,
            Placement::Below,
            || {
                panel()
                    .width(px(50.0))
                    .height(px(26.0))
                    .background(Color::rgb(90, 20, 120))
                    .role(Role::Group)
                    .accessible_label("Menu")
                    .child(tile("Item", 20.0))
            },
        ))
        .child(show(move || shows.get(), || tile("Extra", 60.0)))
        .child(
            panel()
                .column()
                .grow(1.0)
                .clip(true)
                .scroll_offset(move || Point {
                    x: 0.0,
                    y: scroll.get(),
                })
                .child(for_each(
                    move || rows.get(),
                    |row| *row,
                    |row| {
                        panel()
                            .style_name("row")
                            .width(px(14.0 * row as f32))
                            .height(px(17.0))
                    },
                )),
        )
}

fn tile(name: &'static str, width: f32) -> Element<Panel> {
    panel()
        .style_name("tile")
        .width(px(width))
        .height(px(15.0))
        .role(Role::Button)
        .accessible_label(name)
}

fn start(knobs: &Knobs, frame: Option<Frame>, focused: bool) -> Harness {
    let knobs = knobs.clone();
    let prepare = |app: &mut App| {
        let sheet = Stylesheet::parse("frame", RULES);
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        app.add_stylesheet(sheet);
    };
    let build = move || content(&knobs);
    let mut harness = Harness::prepared(VIEW.width, VIEW.height, 1.0, prepare, build);
    harness.app().set_window_frame(frame);
    harness.frame();
    if focused {
        let field = named(&mut harness, "Field").id;
        assert!(harness.app().request_focus(field));
    }
    harness.settle();
    harness
}

fn named(harness: &mut Harness, name: &str) -> SemanticsNode {
    let nodes = harness.app().semantics_nodes();
    let mut nodes = nodes.into_iter();
    let node = nodes.find(|node| node.label.as_deref() == Some(name));
    node.expect("the named node projects")
}

fn names(harness: &mut Harness) -> Vec<(Option<String>, String)> {
    let nodes = harness.app().semantics_nodes();
    let each = nodes.into_iter();
    each.map(|node| (node.label, format!("{:?}", node.bounds)))
        .collect()
}

#[derive(Clone, Debug)]
enum Step {
    Frame,
    Rows(Vec<u32>),
    Scroll(f32),
    Padding(f32),
    Open,
    Shows,
    Fills,
    Move(f32, f32),
    Resize(f32, f32),
}

fn steps() -> impl Strategy<Value = Vec<(Step, bool)>> {
    let step = prop_oneof![
        4 => Just(Step::Frame),
        1 => proptest::sample::subsequence((1..9_u32).collect::<Vec<_>>(), 0..8)
            .prop_shuffle()
            .prop_map(Step::Rows),
        1 => (0_u8..40).prop_map(|y| Step::Scroll(f32::from(y))),
        1 => (0_u8..12).prop_map(|side| Step::Padding(f32::from(side))),
        1 => Just(Step::Open),
        1 => Just(Step::Shows),
        1 => Just(Step::Fills),
        1 => (0_u8..160, 0_u8..140).prop_map(|(x, y)| Step::Move(f32::from(x), f32::from(y))),
        1 => (80_u8..200, 80_u8..200).prop_map(|(x, y)| Step::Resize(f32::from(x), f32::from(y))),
    ];
    proptest::collection::vec((step, any::<bool>()), 1..16)
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 128,
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource("regressions"))),
        ..ProptestConfig::default()
    })]

    /// Several steps can come before one frame.
    #[test]
    fn a_frame_that_comes_later_looks_as_if_it_was_always_there(
        steps in steps(),
        starts_framed in any::<bool>(),
        round in any::<bool>(),
        focused in any::<bool>(),
    ) {
        let mirrored_or_round = || if round { rounded(|| true) } else { mirrored() };
        let mut state = State::new();
        let knobs = state.knobs();
        let mut framed = starts_framed;
        let mut harness = start(&knobs, framed.then(mirrored_or_round), focused);
        let (mut size, mut pointer) = (VIEW, None);
        for (step, frames) in steps {
            match step {
                Step::Frame => {
                    framed = !framed;
                    harness.app().set_window_frame(framed.then(mirrored_or_round));
                }
                Step::Rows(rows) => {
                    state.rows.clone_from(&rows);
                    knobs.rows.set(rows);
                }
                Step::Scroll(y) => {
                    state.scroll = y;
                    knobs.scroll.set(y);
                }
                Step::Padding(side) => {
                    state.padding = side;
                    knobs.padding.set(side);
                }
                Step::Open => {
                    state.open = !state.open;
                    knobs.open.set(state.open);
                }
                Step::Shows => {
                    state.shows = !state.shows;
                    knobs.shows.set(state.shows);
                }
                Step::Fills => {
                    state.fills = !state.fills;
                    knobs.fills.set(state.fills);
                }
                Step::Move(x, y) => {
                    pointer = Some(Point { x, y });
                    harness.move_to(Point { x, y });
                }
                Step::Resize(width, height) => {
                    size = Size { width, height };
                    harness.app().set_viewport(size, 1.0);
                }
            }
            if !frames {
                continue;
            }
            harness.frame();
            harness.assert_matches_full_repaint();
            harness.settle();
            harness.assert_matches_full_repaint();

            let fresh = state.knobs();
            let mut fresh = start(&fresh, framed.then(mirrored_or_round), focused);
            fresh.app().set_viewport(size, 1.0);
            fresh.frame();
            if let Some(at) = pointer {
                fresh.move_to(at);
            }
            fresh.settle();
            prop_assert_eq!(harness.layout_dump(), fresh.layout_dump());
            prop_assert_eq!(names(&mut harness), names(&mut fresh));
            harness.assert_matches(&fresh);
            let focus = harness.app().focused();
            let field = named(&mut harness, "Field").id;
            prop_assert_eq!(focus, focused.then_some(field));
            prop_assert_eq!(knobs.builds.get(), 1);
        }
    }
}

#[test]
fn a_moving_panel_goes_on_from_where_it_is() {
    let scene = |frames_at: Option<u32>| {
        let wide = RwSignal::new(false);
        let grows = wide.clone();
        let mut harness = Harness::new(VIEW.width, VIEW.height, 1.0, move || {
            panel().child(
                panel()
                    .width(px(40.0))
                    .height(px(30.0))
                    .background(move || {
                        let color = if grows.get() {
                            Color::rgb(250, 0, 0)
                        } else {
                            Color::rgb(0, 0, 250)
                        };
                        color.into()
                    })
                    .transition(Spring::SMOOTH),
            )
        });
        if frames_at.is_none() {
            harness.app().set_window_frame(Some(chrome()));
        }
        harness.frame();
        wide.set(true);
        harness.frame();
        for step in 0..6 {
            if frames_at == Some(step) {
                harness.app().set_window_frame(Some(chrome()));
            }
            harness.advance(Duration::from_millis(16));
        }
        harness
    };
    let always = scene(None);
    let color = always.pixel(20, 20).expect("a pixel of the panel");
    assert!(
        color != [0, 0, 250, 255] && color != [250, 0, 0, 255],
        "{color:?} moves"
    );
    for at in 0..6 {
        scene(Some(at)).assert_matches(&always);
    }
}

#[test]
fn an_open_menu_stays_beside_what_opened_it() {
    let mut state = State::new();
    state.open = true;
    let knobs = state.knobs();
    let mut harness = start(&knobs, None, true);
    let menu = named(&mut harness, "Menu");
    let place = |harness: &mut Harness| {
        let (field, menu) = (
            named(harness, "Field").bounds,
            named(harness, "Menu").bounds,
        );
        (menu.x0 - field.x0, menu.y0 - field.y0)
    };
    let before = place(&mut harness);
    for frame in [Some(chrome()), None] {
        let framed = frame.is_some();
        harness.app().set_window_frame(frame);
        harness.frame();
        let now = named(&mut harness, "Menu");
        assert_eq!(now.id, menu.id);
        assert_eq!(place(&mut harness), before);
        let down = if framed { BAR + SIDE } else { 0.0 };
        assert_eq!(now.bounds.y0, menu.bounds.y0 + down);
    }
    knobs.open.set(false);
    harness.settle();
    assert!(harness.app().semantics_node(menu.id).is_none());
}

#[test]
fn a_held_drag_goes_on_and_ends_when_the_frame_changes() {
    let steps = Rc::new(RefCell::new(Vec::new()));
    let presses = Rc::new(Cell::new(0));
    let (heard, pressed) = (Rc::clone(&steps), Rc::clone(&presses));
    let mut harness = Harness::new(VIEW.width, VIEW.height, 1.0, move || {
        panel().child(
            panel()
                .width(px(60.0))
                .height(px(60.0))
                .background(Color::rgb(0, 0, 250))
                .pressed(|style| style.background(Color::rgb(250, 0, 0)))
                .on_press(move || pressed.set(pressed.get() + 1))
                .on_drag(move |step| {
                    heard.borrow_mut().push(step);
                    Handled::Yes
                }),
        )
    });
    harness.frame();
    let mut framed = false;
    for _ in 0..4 {
        harness.button_down(Point { x: 30.0, y: 30.0 });
        harness.move_to(Point { x: 40.0, y: 34.0 });
        harness.frame();
        steps.borrow_mut().clear();

        framed = !framed;
        harness.app().set_window_frame(framed.then(chrome));
        harness.frame();
        assert!(steps.borrow().is_empty(), "nothing moved");
        harness.move_to(Point { x: 45.0, y: 38.0 });
        assert!(matches!(steps.borrow()[..], [Drag::Moved(_)]));
        harness.button_up(Point { x: 45.0, y: 38.0 });
        assert_eq!(steps.borrow().last(), Some(&Drag::Ended));
        steps.borrow_mut().clear();

        harness.move_to(Point { x: 50.0, y: 38.0 });
        harness.settle();
        assert!(steps.borrow().is_empty(), "the button is up");
        let blue = Some([0, 0, 250, 255]);
        assert_eq!(harness.pixel(30, 30), blue, "it looks pressed");
    }
    assert_eq!(
        presses.get(),
        4,
        "each release on the panel presses it once"
    );
}

#[test]
fn a_button_of_the_frame_that_goes_leaves_nothing_pressed() {
    let released = Rc::new(Cell::new(0));
    let up = Rc::clone(&released);
    let frame: Frame = Rc::new(move |content| {
        let up = Rc::clone(&up);
        panel()
            .column()
            .child(
                panel()
                    .height(px(BAR))
                    .on_pointer_down(|_| {})
                    .on_pointer_up(move |_| up.set(up.get() + 1)),
            )
            .child(content)
            .into_any()
    });
    let presses = Rc::new(Cell::new(0));
    let pressed = Rc::clone(&presses);
    let mut harness = Harness::new(VIEW.width, VIEW.height, 1.0, move || {
        panel()
            .width(px(60.0))
            .height(px(60.0))
            .on_press(move || pressed.set(pressed.get() + 1))
    });
    harness.app().set_window_frame(Some(frame));
    harness.frame();
    let at = Point { x: 5.0, y: 5.0 };
    harness.button_down(at);
    harness.app().set_window_frame(None);
    harness.frame();
    harness.button_up(at);
    assert_eq!((released.get(), presses.get()), (0, 0));
    harness.click(at);
    assert_eq!(presses.get(), 1);
}

#[test]
fn a_drag_that_only_the_frame_follows_ends_for_it_with_the_frame() {
    let steps = Rc::new(RefCell::new(Vec::new()));
    let heard = Rc::clone(&steps);
    let frame: Frame = Rc::new(move |content| {
        let heard = Rc::clone(&heard);
        let holds = panel().on_drag(move |step| {
            heard.borrow_mut().push(step);
            Handled::Yes
        });
        holds.child(content).into_any()
    });
    let presses = Rc::new(Cell::new(0));
    let pressed = Rc::clone(&presses);
    let mut harness = Harness::new(VIEW.width, VIEW.height, 1.0, move || {
        panel().on_press(move || pressed.set(pressed.get() + 1))
    });
    harness.app().set_window_frame(Some(frame));
    harness.frame();
    let at = Point { x: 50.0, y: 50.0 };
    harness.button_down(at);
    harness.move_to(Point { x: 80.0, y: 50.0 });
    assert!(!steps.borrow().is_empty(), "the frame follows the drag");
    harness.app().set_window_frame(None);
    harness.frame();
    steps.borrow_mut().clear();
    harness.move_to(Point { x: 90.0, y: 50.0 });
    harness.button_up(Point { x: 90.0, y: 50.0 });
    harness.settle();
    assert!(steps.borrow().is_empty(), "the frame is gone");
    presses.set(0);
    harness.click(at);
    assert_eq!(presses.get(), 1);
}

#[test]
fn assistive_tools_hear_where_the_window_starts() {
    let mut harness = start(&State::new().knobs(), None, false);
    let project = |harness: &mut Harness| harness.app().take_a11y_changes().reset;
    project(&mut harness);
    for frame in [Some(chrome()), None] {
        harness.app().set_window_frame(frame);
        harness.frame();
        assert!(project(&mut harness), "the root is another one");
    }
}

#[test]
fn a_key_without_a_focus_goes_through_the_app_and_then_the_frame() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let hears = |name: &'static str| {
        let log = Rc::clone(&log);
        move |event: &KeyEvent| {
            if event.pressed {
                log.borrow_mut().push(name);
            }
            Handled::No
        }
    };
    let (capture, bubble) = (hears("app captures"), hears("app"));
    let (outer_capture, outer) = (hears("frame captures"), hears("frame"));
    let enabled = RwSignal::new(true);
    let on = enabled.clone();
    let mut harness = Harness::new(VIEW.width, VIEW.height, 1.0, move || {
        panel()
            .role(Role::Group)
            .accessible_label("App")
            .disabled(move || !on.get())
            .on_key_capture(capture)
            .on_key(bubble)
    });
    let frame: Frame = Rc::new(move |content| {
        let root = panel().on_key_capture(outer_capture.clone());
        root.on_key(outer.clone()).child(content).into_any()
    });
    harness.app().set_window_frame(Some(frame));
    harness.frame();
    let through = ["frame captures", "app captures", "app", "frame"];
    harness.press_key(Key::Character("k".into()));
    assert_eq!(log.take(), through);

    harness.press_key(Key::Tab);
    harness.press_key(Key::Tab);
    assert!(named(&mut harness, "App").focused);
    enabled.set(false);
    harness.frame();
    enabled.set(true);
    harness.frame();
    assert!(harness.app().focused().is_none());
    log.borrow_mut().clear();
    harness.press_key(Key::Character("k".into()));
    assert_eq!(log.take(), through, "the root of the app had the focus");
}

#[test]
fn a_kept_panel_that_moves_while_the_frame_changes_stays_mounted() {
    for starts_framed in [false, true] {
        let right = RwSignal::new(false);
        let (other, left) = (right.clone(), right.clone());
        let (builds, ends) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let (built, ended) = (Rc::clone(&builds), Rc::clone(&ends));
        let mut harness = Harness::new(VIEW.width, VIEW.height, 1.0, move || {
            let store = KeepAlive::new(move |_| {
                built.set(built.get() + 1);
                let ended = Rc::clone(&ended);
                Owner::on_cleanup(move || ended.set(ended.get() + 1));
                tile("Kept", 30.0)
            });
            let again = store.clone();
            panel()
                .child(show(move || !left.get(), move || store.slot("one")))
                .child(show(move || other.get(), move || again.slot("one")))
        });
        harness.app().set_window_frame(starts_framed.then(chrome));
        harness.frame();
        let kept = named(&mut harness, "Kept").id;
        right.set(true);
        harness.app().run_waiting_work();
        harness
            .app()
            .set_window_frame((!starts_framed).then(chrome));
        harness.frame();
        let counts = (builds.get(), ends.get());
        assert_eq!(counts, (1, 0), "starts framed: {starts_framed}");
        assert_eq!(named(&mut harness, "Kept").id, kept);
    }
}

#[test]
fn a_frame_that_removes_the_content_goes_like_any_other() {
    let shows = RwSignal::new(true);
    let wanted = shows.clone();
    let ends = Rc::new(Cell::new(0));
    let ended = Rc::clone(&ends);
    let frame: Frame = Rc::new(move |content| {
        let ended = Rc::clone(&ended);
        Owner::on_cleanup(move || ended.set(ended.get() + 1));
        let content = RefCell::new(Some(content));
        let wanted = wanted.clone();
        let place = show(
            move || wanted.get(),
            move || panel().children(content.take()),
        );
        panel()
            .background(Color::rgb(250, 0, 0))
            .child(place)
            .into_any()
    });
    for remounts in [false, true] {
        shows.set(true);
        ends.set(0);
        let mut harness = Harness::new(VIEW.width, VIEW.height, 1.0, || tile("App", 30.0));
        harness.app().set_window_frame(Some(frame.clone()));
        harness.frame();
        named(&mut harness, "App");
        shows.set(false);
        harness.frame();
        assert_eq!(harness.pixel(80, 100), Some([250, 0, 0, 255]));
        if remounts {
            shows.set(true);
            let _ = harness.app().remount(|| tile("Again", 30.0));
            harness.frame();
            named(&mut harness, "Again");
            assert_eq!(ends.get(), 1);
        }
        harness.app().set_window_frame(None);
        harness.frame();
        assert_ne!(harness.pixel(80, 100), Some([250, 0, 0, 255]));
        assert_eq!(ends.get(), 1 + u32::from(remounts));
        if remounts {
            named(&mut harness, "Again");
        }
    }
}

#[test]
fn a_frame_that_leaves_the_content_out_does_not_show() {
    for frame in [
        Rc::new(|content| content) as Frame,
        Rc::new(|_| panel().background(Color::rgb(250, 0, 0)).into_any()),
    ] {
        let state = State::new();
        let knobs = state.knobs();
        let mut harness = start(&knobs, None, true);
        harness.app().set_window_frame(Some(frame));
        harness.frame();
        harness.assert_matches(&start(&state.knobs(), None, true));
        assert_eq!(knobs.builds.get(), 1);
        harness.app().set_window_frame(None);
        harness.frame();
        harness.assert_matches(&start(&state.knobs(), None, true));
    }
}

#[test]
fn the_values_of_a_frame_go_with_it_and_those_of_the_content_stay() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let (app, frames) = (Rc::clone(&log), Rc::clone(&log));
    let mut harness = Harness::new(VIEW.width, VIEW.height, 1.0, move || {
        Owner::on_cleanup(move || app.borrow_mut().push("app"));
        panel()
    });
    let frame: Frame = Rc::new(move |content| {
        let frames = Rc::clone(&frames);
        Owner::on_cleanup(move || frames.borrow_mut().push("frame"));
        panel().child(content).into_any()
    });
    harness.app().set_window_frame(Some(frame.clone()));
    harness.frame();
    assert_eq!(*log.borrow(), [""; 0]);
    harness.app().set_window_frame(None);
    harness.frame();
    assert_eq!(*log.borrow(), ["frame"]);
    harness.app().set_window_frame(Some(frame));
    harness.frame();
    drop(harness);
    log.borrow_mut().sort_unstable();
    assert_eq!(*log.borrow(), ["app", "frame", "frame"]);
}

#[test]
fn the_content_fits_into_what_the_frame_leaves() {
    let knobs = State::new().knobs();
    let mut harness = start(&knobs, None, false);
    let wide = |harness: &mut Harness| named(harness, "Field").bounds;
    let before = wide(&mut harness);
    harness.app().set_window_frame(Some(chrome()));
    harness.frame();
    let (width, height) = harness.app().surface_size();
    assert_eq!((width, height), (160, 140), "the surface keeps its size");
    let now = wide(&mut harness);
    assert_eq!((now.x0, now.y0), (before.x0 + SIDE, before.y0 + BAR + SIDE));
}

#[test]
fn the_content_fills_the_window_with_and_without_a_frame() {
    let red = Some([250, 0, 0, 255]);
    let build = || {
        panel()
            .width(px(20.0))
            .background(Color::rgb(250, 0, 0))
            .child(panel().height(px(10.0)))
    };
    let mut harness = Harness::new(VIEW.width, VIEW.height, 1.0, build);
    let (right, bottom) = (VIEW.width as u32 - 1, VIEW.height as u32 - 1);
    let nameless: Frame = Rc::new(|content| {
        let padded = panel().padding(px(SIDE)).background(Color::WHITE);
        padded.child(content).into_any()
    });
    let side = SIDE as u32;
    for frame in [nameless, chrome()] {
        harness.app().set_window_frame(Some(frame));
        harness.frame();
        harness.assert_matches_full_repaint();
        assert_eq!(harness.pixel(right - side, bottom - side), red);
        assert_ne!(harness.pixel(right, bottom), red, "the line of the frame");
        harness.app().set_window_frame(None);
        harness.frame();
        harness.assert_matches_full_repaint();
        assert_eq!(harness.pixel(right, bottom), red);
    }
}

#[test]
fn the_window_keeps_the_color_that_the_app_gives_it() {
    let build = || panel().style_name("app");
    let (width, height) = (VIEW.width, VIEW.height);
    let mut harness = Harness::with_clear_color(width, height, 1.0, ColorToken::WINDOW, build);
    let sheet = Stylesheet::parse("app", "app { --window: #fa0000; }");
    harness.app().add_stylesheet(sheet);
    let bare: Frame = Rc::new(|content| panel().child(content).into_any());
    for frame in [None, Some(bare), None] {
        harness.app().set_window_frame(frame);
        harness.frame();
        assert_eq!(harness.app().clear_color(), Color::rgb(250, 0, 0));
    }
}

#[test]
fn a_frame_stays_when_the_app_is_built_again() {
    let builds = Rc::new(Cell::new(0));
    let counted = Rc::clone(&builds);
    let count: Frame = Rc::new(move |content| {
        counted.set(counted.get() + 1);
        chrome()(content)
    });
    let state = State::new();
    let mut harness = start(&state.knobs(), Some(count), true);
    let _ = harness.app().remount(|| content(&state.knobs()));
    harness.settle();
    assert_eq!(builds.get(), 2);
    harness.assert_matches(&start(&state.knobs(), Some(chrome()), true));
    harness.app().set_window_frame(None);
    harness.frame();
    let _ = harness.app().remount(|| content(&state.knobs()));
    harness.settle();
    assert_eq!(builds.get(), 2);
    harness.assert_matches(&start(&state.knobs(), None, true));
}

#[test]
fn each_window_has_a_frame_of_its_own() {
    let state = State::new();
    let mut harness = start(&state.knobs(), None, false);
    harness
        .app()
        .set_capabilities([Capability::SeveralWindows, Capability::Toplevel]);
    let knobs = state.knobs();
    let attributes = WindowAttributes::new().size(VIEW);
    let other = harness
        .app()
        .open_surface(attributes, move || content(&knobs));
    let mut window = harness.surface(other.id());
    window.app().set_window_frame(Some(chrome()));
    window.frame();
    let png = window.png();
    drop(window);
    let mut framed = start(&state.knobs(), Some(chrome()), false);
    framed.frame();
    harness.frame();
    harness.assert_matches(&start(&state.knobs(), None, false));
    assert!(png == framed.png(), "the other window looks different");
}

const PAPER: Color = Color::rgb(250, 240, 200);

/// A window with this paper behind its content, in a frame that is round while the
/// signal says so. A press on its tile opens a panel over the whole window.
fn round_window(paper: Color) -> (Harness, RwSignal<bool>, RwSignal<bool>) {
    let (round, covers) = (RwSignal::new(true), RwSignal::new(false));
    let shows = covers.clone();
    let mut harness = Harness::with_clear_color(160.0, 140.0, 1.0, paper, move || {
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .child(tile("Field", 40.0))
            .overlay(
                shows.clone(),
                Placement::At(Point { x: 0.0, y: 0.0 }),
                || panel().size(VIEW).background(Color::rgb(200, 0, 0)),
            )
    });
    harness
        .app()
        .add_stylesheet(Stylesheet::parse("frame", RULES));
    let is_round = round.clone();
    let frame = rounded(move || is_round.get());
    harness.app().set_window_frame(Some(frame));
    harness.settle();
    (harness, round, covers)
}

const CORNERS: [(u32, u32); 4] = [(0, 0), (159, 0), (159, 139), (0, 139)];

fn alphas(harness: &Harness) -> [u8; 4] {
    CORNERS.map(|(x, y)| harness.pixel(x, y).expect("it is in the window")[3])
}

#[test]
fn nothing_shows_in_the_round_corners_of_a_framed_window() {
    let (mut harness, _, covers) = round_window(PAPER);
    assert_eq!(alphas(&harness), [0; 4]);
    assert_eq!(harness.pixel(80, 2).expect("inside")[3], 255);
    harness.assert_matches_full_repaint();
    covers.set(true);
    harness.settle();
    harness.assert_matches_full_repaint();
    assert_eq!(harness.pixel(80, 70), Some([200, 0, 0, 255]));
    assert_eq!(
        alphas(&harness),
        [0; 4],
        "what covers the window ends there too"
    );
}

#[test]
fn a_framed_window_tells_its_corners_and_its_shadow_instead_of_drawing_it() {
    let (mut harness, round, _) = round_window(PAPER);
    let told = harness.app().frame_shape();
    let shape = told.borrow().clone().expect("the frame has a shape");
    assert!(shape.opaque);
    let corners = shape.corners;
    assert_eq!((corners.top_left, corners.bottom_right), (14.0, 20.0));
    let [shadow] = &shape.shadows[..] else {
        panic!("one shadow: {shape:?}");
    };
    assert_eq!(
        (shadow.offset.y, shadow.blur, shadow.spread),
        (2.0, 6.0, 1.0)
    );
    let draws = |harness: &Harness| {
        let mut items = harness.list().items().iter();
        items.any(|item| matches!(item, DisplayItem::Op(PaintOp::Shadow { .. })))
    };
    assert!(!draws(&harness));

    round.set(false);
    harness.settle();
    assert!(told.borrow().is_none());
    assert_eq!(alphas(&harness), [255; 4]);
    harness.assert_matches_full_repaint();
    round.set(true);
    harness.settle();
    assert_eq!(alphas(&harness), [0; 4]);

    harness.app().set_window_frame(None);
    harness.settle();
    assert!(told.borrow().is_none(), "the shape goes with the frame");
    assert_eq!(alphas(&harness), [255; 4]);
}

#[test]
fn the_shape_stays_the_same_one_while_only_the_content_changes() {
    let (mut harness, _, _) = round_window(PAPER);
    let told = harness.app().frame_shape();
    let before = told.borrow().clone().expect("the frame has a shape");
    let tile = named(&mut harness, "Field").bounds;
    let middle = Point {
        x: (tile.x0 + tile.x1) / 2.0,
        y: (tile.y0 + tile.y1) / 2.0,
    };
    harness.event(InputEvent::pointer_moved(middle));
    let report = harness.frame();
    let after = told.borrow().clone().expect("the frame has a shape");
    assert!(Rc::ptr_eq(&before, &after));
    let area: u64 = report.damage.iter().map(|rect| rect.area()).sum();
    assert!(
        (1..160 * 140 / 4).contains(&area),
        "{area} pixels are drawn again"
    );
    harness.app().set_viewport(Size::new(210.0, 170.0), 1.0);
    harness.frame();
    let after = told.borrow().clone().expect("the frame has a shape");
    assert!(
        Rc::ptr_eq(&before, &after),
        "another size is the same shape"
    );
}

#[test]
fn a_round_window_with_see_through_paper_says_so() {
    let (mut harness, _, _) = round_window(Color::rgba(0, 0, 0, 90));
    let told = harness.app().frame_shape();
    assert!(!told.borrow().as_ref().expect("a shape").opaque);
}

#[test]
fn a_frame_hears_the_pointer_beside_its_window_and_the_content_does_not() {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let mut harness = Harness::new(100.0, 80.0, 1.0, || panel());
    let log = heard.clone();
    harness.app().set_window_frame(Some(Rc::new(move |content| {
        let log = log.clone();
        panel()
            .child(content)
            .child(
                panel()
                    .absolute()
                    .inset(Edges {
                        left: px(-10.0),
                        top: px(0.0),
                        right: Length::Auto,
                        bottom: Length::Auto,
                    })
                    .width(px(12.0))
                    .height(px(80.0))
                    .on_pointer_down(move |at| log.borrow_mut().push(at.x)),
            )
            .into_any()
    })));
    harness.settle();
    for x in [-9.0, -11.0, 1.0] {
        harness.click(Point { x, y: 40.0 });
    }
    assert_eq!(heard.borrow().len(), 2);
}
