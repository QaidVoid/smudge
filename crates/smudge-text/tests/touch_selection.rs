//! Selecting by touch across the blocks of a selection scope.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use proptest::prelude::*;
use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::element::{Element, IntoElement, KeepAlive, for_each, show};
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::image::Image;
use smudge_core::input::{
    ClipboardAction, Handled, InputEvent, Key, Modifiers, Pointer, PointerButton, PointerId,
    TextTouch,
};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{TextAlign, px};
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_core::window::Haptic;
use smudge_test::Harness;
use smudge_text::{
    CaretRange, Editor, InlineImage, LabelExt, SelectableExt, Span, SpanStyle, TextStyle,
    TextSystem, label, rich_text, selection_scope, text_input,
};

const LONG: Duration = Duration::from_millis(500);

/// Where the texts begin, how wide they are and how far apart.
const LEFT: f32 = 40.0;
const WIDTH: f32 = 220.0;
const ROW: f32 = 40.0;

const TEXTS: [&str; 3] = [
    "hello brave new world",
    "read the guide for more",
    "and one last line",
];

/// A window with a selection scope.
struct Scene {
    harness: Harness,
    clipboard: MemoryClipboard,
}

impl Scene {
    fn new(build: impl FnOnce() -> Element<Panel> + 'static) -> Scene {
        TextSystem::bundled_only().install();
        let mut harness = Harness::new(300.0, 300.0, 1.0, move || panel().column().child(build()));
        let clipboard = MemoryClipboard::default();
        harness.app().set_clipboard(Box::new(clipboard.clone()));
        harness.settle();
        Scene { harness, clipboard }
    }

    /// The three texts as labels below each other.
    fn labels() -> Scene {
        Scene::new(|| {
            scope(|| {
                (0..3).fold(panel().column(), |column, key| {
                    column.child(row(label(TEXTS[key]).selectable(key)))
                })
            })
        })
    }

    fn down(&mut self, point: Point) {
        self.harness.touch_down(1, point);
        self.harness.settle();
    }

    fn go(&mut self, point: Point) {
        self.harness.touch_move(1, point);
        self.harness.settle();
    }

    fn up(&mut self, point: Point) {
        self.harness.touch_up(1, point);
        self.harness.settle();
    }

    fn tap(&mut self, point: Point) {
        self.down(point);
        self.up(point);
        self.harness.advance(Duration::from_millis(400));
    }

    fn long_press(&mut self, point: Point) {
        self.down(point);
        self.harness.advance(LONG);
        self.harness.settle();
    }

    /// Selects the word at `point` and lifts the finger.
    fn select(&mut self, point: Point) {
        self.long_press(point);
        self.up(point);
        self.harness.advance(Duration::from_millis(400));
    }

    fn touch(&mut self) -> TextTouch {
        self.harness.app().text_touch()
    }

    fn copied(&mut self) -> Option<String> {
        self.clipboard.set(String::new());
        self.harness
            .event(InputEvent::Clipboard(ClipboardAction::Copy));
        self.harness.settle();
        self.clipboard.get().filter(|text| !text.is_empty())
    }

    /// Where the handles touch the text, the upper one first.
    fn tips(&mut self) -> Vec<Point> {
        let mut tips = Vec::new();
        self.harness.app().visit_nodes(|_, name, rect| {
            if name.ends_with("Knob") && !rect.is_empty() {
                tips.push(Point {
                    x: (rect.x0 + rect.x1) * 0.5,
                    y: rect.y0,
                });
            }
        });
        tips.sort_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).expect("numbers"));
        tips
    }

    /// Drags the handle at `tip`, which hangs to the right or to the left, by
    /// a finger that ends at `to` with the text it drags.
    fn drag(&mut self, tip: Point, right: bool, to: Point) {
        let grip = moved(tip, if right { 10.0 } else { -10.0 }, 12.0);
        let line = tip.y - 9.0;
        let end = moved(to, grip.x - tip.x, grip.y - line);
        self.down(grip);
        for step in 1..=8 {
            let part = step as f32 / 8.0;
            self.go(moved(
                grip,
                (end.x - grip.x) * part,
                (end.y - grip.y) * part,
            ));
        }
        self.harness.advance(Duration::from_millis(400));
        self.up(end);
    }
}

fn scope<E: IntoElement>(content: impl Fn() -> E + 'static) -> Element<Panel> {
    selection_scope(
        || Rc::from([0usize, 1, 2]),
        |key| TEXTS[*key].to_owned(),
        content,
    )
}

fn row(text: impl IntoElement) -> Element<Panel> {
    panel()
        .height(px(ROW))
        .child(panel().width(px(LEFT)))
        .child(panel().width(px(WIDTH)).child(text))
}

fn moved(point: Point, x: f32, y: f32) -> Point {
    Point {
        x: point.x + x,
        y: point.y + y,
    }
}

/// The middle of the place before `byte` of the text `key`, in the window.
fn at(key: usize, byte: usize) -> Point {
    let model = Editor::new(RwSignal::new(String::new()));
    model.set_style(&TextStyle::default());
    model.set_text(TEXTS[key]);
    model.set_wrap_width(Some(WIDTH));
    model.set_caret_range(CaretRange::at(byte));
    let caret = model.cursor_geometry(0.0).expect("a caret");
    Point {
        x: LEFT + caret.x0,
        y: key as f32 * ROW + (caret.y0 + caret.y1) * 0.5,
    }
}

/// The middle of the character at `byte`.
fn on(key: usize, byte: usize) -> Point {
    moved(at(key, byte), 3.0, 0.0)
}

#[test]
fn a_long_press_selects_a_word_with_a_handle_at_each_end_and_the_menu_after_it() {
    let mut scene = Scene::labels();
    scene.long_press(on(0, 7));
    let felt = scene.harness.app().take_haptic();
    assert_eq!(felt, Some(Haptic::LongPress));
    assert_eq!(scene.touch(), TextTouch::Drags);
    assert_eq!(scene.copied().as_deref(), Some("brave"));
    scene.up(on(0, 7));
    assert_eq!(scene.touch(), TextTouch::Menu);
    let [start, end] = scene.tips()[..] else {
        panic!("two handles: {:?}", scene.tips());
    };
    assert!((start.x - at(0, 6).x).abs() < 1.0, "{start:?}");
    assert!((end.x - at(0, 11).x).abs() < 1.0, "{end:?}");
    assert!(start.y > at(0, 6).y && start.y < ROW);
}

#[test]
fn a_long_press_beside_the_text_selects_nothing() {
    let mut scene = Scene::labels();
    scene.long_press(moved(at(0, 21), 30.0, 0.0));
    assert_eq!(scene.harness.app().take_haptic(), None);
    assert_eq!((scene.touch(), scene.copied()), (TextTouch::Idle, None));
    assert!(scene.tips().is_empty());
}

#[test]
fn a_drag_after_a_long_press_takes_whole_words_through_the_blocks_and_back() {
    let mut scene = Scene::labels();
    scene.long_press(on(1, 6));
    assert_eq!(scene.copied().as_deref(), Some("the"));
    scene.go(on(1, 16));
    assert_eq!(scene.copied().as_deref(), Some("the guide for"));
    scene.go(moved(on(2, 5), 0.0, 25.0));
    assert_eq!(
        scene.copied().as_deref(),
        Some("the guide for more\nand one")
    );
    scene.go(on(0, 13));
    assert_eq!(scene.copied().as_deref(), Some("new world\nread the"));
    scene.go(on(0, 1));
    assert_eq!(
        scene.copied().as_deref(),
        Some("hello brave new world\nread the")
    );
    scene.up(on(0, 1));
    let tips = scene.tips();
    assert_eq!(tips.len(), 2, "{tips:?}");
    assert!((tips[0].x - at(0, 0).x).abs() < 1.0, "{tips:?}");
    assert!((tips[1].x - at(1, 8).x).abs() < 1.0, "{tips:?}");
}

#[test]
fn the_handles_change_each_end_across_the_blocks() {
    let mut scene = Scene::labels();
    scene.select(on(1, 10));
    assert_eq!(scene.copied().as_deref(), Some("guide"));
    let tips = scene.tips();
    scene.drag(tips[1], true, at(2, 6));
    assert_eq!(
        scene.copied().as_deref(),
        Some("guide for more\nand one"),
        "outwards by whole words"
    );
    let tips = scene.tips();
    scene.drag(tips[0], false, at(0, 8));
    assert_eq!(
        scene.copied().as_deref(),
        Some("brave new world\nread the guide for more\nand one")
    );
    let tips = scene.tips();
    scene.drag(tips[1], true, at(1, 7));
    assert_eq!(
        scene.copied().as_deref(),
        Some("brave new world\nread th"),
        "back by characters"
    );
    assert_eq!(scene.touch(), TextTouch::Menu);
}

#[test]
fn a_handle_never_goes_past_the_other_end() {
    let mut scene = Scene::labels();
    scene.select(on(1, 10));
    let tips = scene.tips();
    scene.drag(tips[1], true, at(1, 2));
    assert_eq!(scene.copied().as_deref(), Some("g"));
    let tips = scene.tips();
    scene.drag(tips[1], true, at(0, 3));
    assert_eq!(scene.copied().as_deref(), Some("g"));
    let tips = scene.tips();
    scene.drag(tips[0], false, at(2, 8));
    assert_eq!(scene.copied().as_deref(), Some("g"));
}

#[test]
fn a_swipe_selects_nothing_and_leaves_a_selection_there() {
    let mut scene = Scene::labels();
    scene.down(on(0, 1));
    scene.go(on(1, 8));
    scene.up(on(1, 8));
    assert_eq!(scene.copied(), None);
    scene.harness.button_down(on(0, 6));
    scene.harness.move_to(on(1, 4));
    scene.harness.button_up(on(1, 4));
    let selected = scene.copied();
    assert!(selected.is_some());
    scene.down(on(2, 1));
    assert_eq!(scene.copied(), selected);
    scene.go(on(0, 8));
    scene.up(on(0, 8));
    assert_eq!(scene.copied(), selected);
    assert_eq!(scene.touch(), TextTouch::Idle);
    assert!(scene.tips().is_empty(), "a mouse made it");
    scene.tap(on(2, 1));
    assert_eq!(scene.copied(), None);
}

#[test]
fn a_tap_on_a_button_or_a_link_ends_the_selection_and_presses() {
    let (pressed, opened) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (press, open) = (Rc::clone(&pressed), Rc::clone(&opened));
    let mut scene = Scene::new(move || {
        scope(move || {
            let (press, open) = (Rc::clone(&press), Rc::clone(&open));
            let spans: Rc<[Span]> = Rc::from([
                Span::new("read the ", SpanStyle::default()),
                Span::link("guide", move || open.set(open.get() + 1)),
                Span::new(" for more", SpanStyle::default()),
            ]);
            panel()
                .column()
                .child(row(label(TEXTS[0]).selectable(0usize)))
                .child(row(rich_text(spans).selectable(1usize)))
                .child(
                    row(label(TEXTS[2]).selectable(2usize))
                        .on_press(move || press.set(press.get() + 1)),
                )
        })
    });
    let (link, button) = (on(1, 11), on(2, 5));
    scene.select(on(2, 14));
    scene.tap(link);
    assert_eq!((scene.copied(), opened.get()), (None, 1));
    scene.select(on(0, 7));
    scene.tap(button);
    assert_eq!((scene.copied(), pressed.get()), (None, 1));

    scene.select(link);
    assert_eq!(
        (scene.copied().as_deref(), opened.get()),
        (Some("guide"), 1)
    );
    scene.tap(on(0, 1));
    scene.select(button);
    assert_eq!((scene.copied().as_deref(), pressed.get()), (Some("one"), 1));
    scene.tap(on(0, 1));
    for _ in 0..2 {
        scene.down(button);
        scene.up(button);
    }
    assert_eq!(
        (scene.copied(), pressed.get()),
        (None, 3),
        "two taps press twice"
    );
}

#[test]
fn a_double_tap_selects_a_word() {
    let mut scene = Scene::labels();
    scene.down(on(0, 7));
    scene.up(on(0, 7));
    assert_eq!(scene.copied(), None);
    scene.down(on(0, 8));
    assert_eq!(scene.copied().as_deref(), Some("brave"));
    assert_eq!(scene.harness.app().take_haptic(), None);
    scene.go(on(0, 13));
    scene.up(on(0, 13));
    assert_eq!(scene.copied().as_deref(), Some("brave new"));
}

#[test]
fn a_mouse_and_the_keyboard_hide_the_handles() {
    let mut scene = Scene::labels();
    scene.select(on(0, 7));
    scene.harness.press_key_with(
        Key::ArrowRight,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    scene.harness.settle();
    assert_eq!(scene.copied().as_deref(), Some("brave "));
    assert!(scene.tips().is_empty());
    assert_eq!(scene.touch(), TextTouch::Idle);

    scene.select(on(0, 7));
    assert_eq!(scene.tips().len(), 2);
    scene.harness.click(on(1, 3));
    scene.harness.settle();
    assert!(scene.tips().is_empty());
    assert_eq!(scene.copied(), None);
}

#[test]
fn a_finger_leaves_the_selection_of_a_mouse_until_it_taps() {
    let mut scene = Scene::labels();
    scene.harness.button_down(on(0, 0));
    scene.harness.move_to(on(1, 3));
    scene.harness.button_up(on(1, 3));
    scene.harness.settle();
    let selected = scene.copied();
    assert!(selected.is_some());
    scene.down(on(0, 7));
    scene.go(moved(on(0, 7), 60.0, 0.0));
    assert_eq!(scene.copied(), selected);
    scene.up(moved(on(0, 7), 60.0, 0.0));
    assert_eq!((scene.copied(), scene.tips().len()), (selected, 0));
    scene.harness.advance(LONG);
    scene.tap(on(0, 7));
    assert_eq!(scene.copied(), None);
}

#[test]
fn a_finger_that_rests_on_a_touchpad_selects_nothing() {
    let mut scene = Scene::labels();
    let mut finger = Pointer::touch(PointerId(1));
    finger.on_touchpad = true;
    scene.harness.event(InputEvent::PointerDown {
        position: on(0, 7),
        button: PointerButton::Primary,
        pointer: finger,
    });
    scene.harness.settle();
    scene.harness.advance(LONG);
    scene.harness.settle();
    scene.harness.event(InputEvent::PointerUp {
        position: on(0, 7),
        button: PointerButton::Primary,
        pointer: finger,
    });
    scene.harness.settle();
    assert_eq!((scene.copied(), scene.touch()), (None, TextTouch::Idle));
}

#[test]
fn the_selection_ends_when_the_focus_leaves_the_scope() {
    let mut scene = Scene::new(|| {
        panel()
            .column()
            .child(scope(|| row(label(TEXTS[0]).selectable(0usize))))
            .child(text_input(RwSignal::new(String::new())).height(px(ROW)))
    });
    scene.select(on(0, 7));
    assert_eq!(scene.touch(), TextTouch::Menu);
    scene.tap(Point {
        x: 200.0,
        y: ROW + 20.0,
    });
    assert!(scene.tips().is_empty());
    let selected = |scene: &mut Scene| {
        let nodes = scene.harness.app().semantics_nodes();
        let label = nodes
            .iter()
            .find(|node| node.value.as_deref() == Some(TEXTS[0]));
        label.is_some_and(|label| label.text_selection.is_some())
    };
    assert!(!selected(&mut scene));
    scene.select(on(0, 7));
    assert_eq!(scene.copied().as_deref(), Some("brave"));

    scene.harness.button_down(on(0, 0));
    scene.harness.move_to(on(0, 7));
    scene.harness.button_up(on(0, 7));
    scene.harness.settle();
    scene.tap(Point {
        x: 200.0,
        y: ROW + 20.0,
    });
    assert!(selected(&mut scene), "the one of a mouse stays");
}

#[test]
fn a_field_in_a_scope_keeps_its_own_menu() {
    let mut scene = Scene::new(|| {
        scope(|| {
            panel()
                .column()
                .child(row(label(TEXTS[0]).selectable(0usize)))
                .child(text_input(RwSignal::new(TEXTS[1].to_owned())).height(px(ROW)))
        })
    });
    scene.select(Point {
        x: 20.0,
        y: ROW + 20.0,
    });
    assert_eq!(scene.touch(), TextTouch::Menu);
    assert!(scene.harness.app().touch_selection().is_none());
    assert_eq!(scene.copied().as_deref(), Some("read"));
}

#[test]
fn the_handles_wait_while_another_window_has_the_focus() {
    let mut scene = Scene::labels();
    scene.select(on(0, 7));
    scene.harness.event(InputEvent::WindowFocus(false));
    scene.harness.settle();
    assert!(scene.tips().is_empty());
    assert_eq!(scene.touch(), TextTouch::Idle);
    scene.harness.event(InputEvent::WindowFocus(true));
    scene.harness.settle();
    assert_eq!(scene.tips().len(), 2);
    assert_eq!(scene.touch(), TextTouch::Menu);
}

#[test]
fn everything_can_be_selected_from_a_menu_and_a_tap_ends_it() {
    let mut scene = Scene::labels();
    scene.select(on(1, 6));
    let selection = scene.harness.app().touch_selection().expect("a scope");
    let (place, ..) = scene.harness.app().touch_selection_place().expect("a word");
    assert!(
        place.contains(on(1, 6)) && place.height() < ROW,
        "{place:?}"
    );
    assert!(!selection.is_whole());
    selection.select_all();
    scene.harness.settle();
    assert!(selection.is_whole());
    assert_eq!(scene.copied(), Some(TEXTS.join("\n")));
    assert_eq!((scene.touch(), scene.tips().len()), (TextTouch::Menu, 2));
    let (place, ..) = scene.harness.app().touch_selection_place().expect("texts");
    assert!(place.y1 > 2.0 * ROW, "{place:?}");
    scene.tap(on(0, 1));
    assert_eq!((scene.touch(), scene.copied()), (TextTouch::Idle, None));
}

/// A scope over the texts whose keys the signal holds, or over all of them
/// while it shows only those.
fn changing(all: bool) -> (Scene, RwSignal<Rc<[usize]>>) {
    let keys = RwSignal::new(Rc::<[usize]>::from([0, 1, 2]));
    let (order, shown) = (keys.clone(), keys.clone());
    let scene = Scene::new(move || {
        selection_scope(
            move || {
                if all {
                    Rc::from([0, 1, 2])
                } else {
                    order.get()
                }
            },
            |key| TEXTS[*key].to_owned(),
            move || {
                let shown = shown.clone();
                panel().column().child(
                    for_each(
                        move || shown.get().to_vec(),
                        |key| *key,
                        |key: usize| row(label(TEXTS[key]).selectable(key)),
                    )
                    .column(),
                )
            },
        )
    });
    (scene, keys)
}

#[test]
fn a_drag_ends_when_the_text_with_its_end_goes_and_the_rest_stays_selected() {
    let (mut scene, keys) = changing(false);
    scene.select(on(0, 7));
    let tip = scene.tips()[1];
    scene.down(moved(tip, 10.0, 12.0));
    scene.go(moved(on(2, 5), 10.0, 21.0));
    let selected = scene.copied().expect("a selection");
    assert!(selected.contains("\nand"), "{selected}");
    keys.set(Rc::from([0, 1]));
    scene.harness.settle();
    let left = Some("brave new world\nread the guide for more");
    assert_eq!(scene.copied().as_deref(), left);
    assert_eq!(scene.touch(), TextTouch::Idle);
    scene.go(on(0, 12));
    scene.up(on(0, 12));
    assert_eq!(scene.copied().as_deref(), left);
}

#[test]
fn a_drag_ends_when_the_text_with_the_other_end_goes() {
    let (mut scene, keys) = changing(false);
    scene.select(on(0, 7));
    let tip = scene.tips()[1];
    scene.down(moved(tip, 10.0, 12.0));
    scene.go(moved(on(2, 5), 10.0, 21.0));
    keys.set(Rc::from([1, 2]));
    scene.harness.settle();
    assert_eq!(scene.touch(), TextTouch::Idle);
    assert!(
        scene
            .copied()
            .is_some_and(|text| text.starts_with(TEXTS[1]))
    );
}

#[test]
fn a_drag_goes_on_when_a_list_drops_the_text_that_it_began_on() {
    for handle in [false, true] {
        let (mut scene, shown) = changing(true);
        scene.long_press(on(0, 7));
        if handle {
            scene.up(on(0, 7));
            let tip = scene.tips()[1];
            scene.down(moved(tip, 10.0, 12.0));
        }
        scene.go(moved(on(2, 5), 10.0, 21.0));
        shown.set(Rc::from([1, 2]));
        scene.harness.settle();
        assert_eq!(scene.touch(), TextTouch::Drags);
        let upper = scene.copied().expect("a selection");
        scene.go(Point {
            x: LEFT + WIDTH,
            y: ROW * 2.0 - 2.0,
        });
        let lower = scene.copied().expect("a selection");
        assert!(lower.len() > upper.len(), "{upper} {lower}");
        assert_eq!(scene.touch(), TextTouch::Drags);
        assert!(lower.starts_with("brave new world\n"), "{lower}");
        scene.up(Point {
            x: LEFT + WIDTH,
            y: ROW * 2.0 - 2.0,
        });
        assert_eq!((scene.touch(), scene.tips().len()), (TextTouch::Menu, 1));
    }
}

#[test]
fn a_drag_ends_quietly_when_the_text_under_it_goes() {
    for handle in [false, true] {
        let (mut scene, keys) = changing(false);
        scene.long_press(on(2, 5));
        if handle {
            scene.up(on(2, 5));
            let tip = scene.tips()[1];
            scene.down(moved(tip, 10.0, 12.0));
        }
        assert_eq!(scene.touch(), TextTouch::Drags);
        keys.set(Rc::from([0, 1]));
        scene.harness.settle();
        assert_eq!((scene.touch(), scene.copied()), (TextTouch::Idle, None));
        assert!(scene.tips().is_empty());
        scene.go(on(0, 3));
        scene.up(on(0, 3));
        assert_eq!((scene.touch(), scene.copied()), (TextTouch::Idle, None));
        scene.select(on(0, 7));
        assert_eq!(scene.copied().as_deref(), Some("brave"));
    }
}

#[test]
fn text_that_an_app_adds_leaves_a_drag_alone() {
    let keys = RwSignal::new(Rc::<[usize]>::from([0, 1]));
    let order = keys.clone();
    let mut scene = Scene::new(move || {
        selection_scope(
            move || order.get(),
            |key| TEXTS[*key].to_owned(),
            || {
                (0..3).fold(panel().column(), |column, key| {
                    column.child(row(label(TEXTS[key]).selectable(key)))
                })
            },
        )
    });
    scene.long_press(on(0, 7));
    keys.set(Rc::from([0, 1, 2]));
    scene.harness.settle();
    assert_eq!(scene.touch(), TextTouch::Drags);
    scene.go(moved(on(2, 1), 0.0, 25.0));
    assert_eq!(
        scene.copied().as_deref(),
        Some("brave new world\nread the guide for more\nand")
    );
}

#[test]
fn the_handles_hang_under_text_with_a_padding_and_another_alignment() {
    let mut scene = Scene::new(|| {
        scope(|| {
            row(label(TEXTS[2])
                .selectable(2usize)
                .width(px(WIDTH))
                .padding(px(6.0))
                .text_align(TextAlign::End))
        })
    });
    let shift = LEFT + WIDTH - 6.0 - at(2, 17).x;
    let word = moved(at(0, 0), shift + (at(2, 5).x - LEFT), 6.0);
    scene.select(word);
    assert_eq!(scene.copied().as_deref(), Some("one"));
    let tips = scene.tips();
    let expected = [4, 7].map(|byte| at(2, byte).x + shift);
    for (tip, x) in tips.iter().zip(expected) {
        assert!((tip.x - x).abs() < 1.5, "{tips:?} {expected:?}");
    }
    assert_eq!(tips.len(), 2);
}

#[test]
fn a_nearer_context_menu_and_a_nearer_long_press_win() {
    let heard = Rc::new(Cell::new((0, 0)));
    let hears = Rc::clone(&heard);
    let mut scene = Scene::new(move || {
        scope(move || {
            let (menu, press) = (Rc::clone(&hears), Rc::clone(&hears));
            panel()
                .column()
                .child(
                    row(label(TEXTS[0]).selectable(0usize)).on_context_menu(move |_| {
                        menu.set((menu.get().0 + 1, menu.get().1));
                    }),
                )
                .child(
                    row(label(TEXTS[1]).selectable(1usize)).on_long_press(move |_| {
                        press.set((press.get().0, press.get().1 + 1));
                    }),
                )
        })
    });
    scene.select(on(0, 7));
    scene.select(on(1, 7));
    assert_eq!((scene.copied(), heard.get()), (None, (1, 1)));
}

#[test]
fn a_long_press_of_the_app_on_the_scope_replaces_the_one_that_selects() {
    let heard = Rc::new(Cell::new(0));
    let hears = Rc::clone(&heard);
    let mut scene = Scene::new(move || {
        let hears = Rc::clone(&hears);
        scope(|| row(label(TEXTS[0]).selectable(0usize)))
            .on_long_press(move |_| hears.set(hears.get() + 1))
    });
    scene.select(on(0, 7));
    assert_eq!((heard.get(), scene.copied()), (1, None));
}

#[test]
fn a_scope_leaves_the_long_press_beside_its_texts_to_the_nodes_around_it() {
    let heard = Rc::new(Cell::new(0));
    let hears = Rc::clone(&heard);
    let mut scene = Scene::new(move || {
        panel()
            .column()
            .child(scope(|| {
                panel()
                    .column()
                    .child(row(label(TEXTS[0]).selectable(0usize)))
                    .child(panel().height(px(ROW)))
            }))
            .on_long_press(move |_| hears.set(hears.get() + 1))
    });
    scene.select(Point {
        x: 60.0,
        y: ROW * 1.5,
    });
    assert_eq!((heard.get(), scene.copied()), (1, None));
    scene.select(on(0, 7));
    assert_eq!((heard.get(), scene.copied().as_deref()), (1, Some("brave")));
}

/// Hebrew between English, a text cut after one line, and one with an image.
const MIXED: [&str; 3] = [
    "abc \u{5d9}\u{5dc}\u{5d3} \u{5e9}\u{5dc}\u{5d5}\u{5dd} d \u{1f44d}\u{1f3fd} on",
    "a text that is far too long for one line of this label",
    "before picture after",
];

fn mixed() -> Scene {
    Scene::new(|| {
        selection_scope(
            || Rc::from([0usize, 1, 2]),
            |key| MIXED[*key].to_owned(),
            || {
                let pixel = Image::from_premultiplied_rgba(1, 1, vec![255; 4]).expect("a pixel");
                let size = Size {
                    width: 30.0,
                    height: 14.0,
                };
                let image = InlineImage::new(pixel, size);
                let spans: Rc<[Span]> = Rc::from([
                    Span::new("before ", SpanStyle::default()),
                    Span::image("picture", image),
                    Span::new(" after", SpanStyle::default()),
                ]);
                panel()
                    .column()
                    .child(row(label(MIXED[0]).selectable(0usize)))
                    .child(row(label(MIXED[1]).max_lines(Some(1)).selectable(1usize)))
                    .child(row(rich_text(spans).selectable(2usize)))
            },
        )
    })
}

/// The first and the last selected place, as a text and a byte of it.
fn ends(scene: &mut Scene) -> Option<[(usize, usize); 2]> {
    let nodes = scene.harness.app().semantics_nodes();
    let parts: Vec<_> = nodes
        .iter()
        .filter_map(|node| {
            let value = node.value.clone()?;
            let key = MIXED.iter().position(|text| *text == value)?;
            let part = node.text_selection?;
            let (a, b) = (part.anchor.byte, part.focus.byte);
            Some((key, a.min(b), a.max(b)))
        })
        .collect();
    let (first, last) = (parts.first()?, parts.last()?);
    Some([(first.0, first.1), (last.0, last.2)])
}

/// Three texts whose second one has a link over all of it.
fn linked(opened: &Rc<Cell<u32>>) -> Scene {
    let opened = Rc::clone(opened);
    Scene::new(move || {
        scope(move || {
            let open = Rc::clone(&opened);
            let spans: Rc<[Span]> =
                Rc::from([Span::link(TEXTS[1], move || open.set(open.get() + 1))]);
            panel()
                .column()
                .child(row(label(TEXTS[0]).selectable(0usize)))
                .child(row(rich_text(spans).selectable(1usize)))
                .child(row(label(TEXTS[2]).selectable(2usize)))
        })
    })
}

#[test]
fn a_swipe_along_a_link_does_not_open_it() {
    let opened = Rc::new(Cell::new(0));
    let mut scene = linked(&opened);
    scene.down(on(1, 1));
    scene.go(on(1, 9));
    scene.go(on(1, 11));
    scene.up(on(1, 11));
    assert_eq!((opened.get(), scene.copied()), (0, None));
    scene.tap(on(1, 1));
    assert_eq!(opened.get(), 1);
}

#[test]
fn a_drag_source_around_a_text_keeps_its_drag() {
    let (built, dropped) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (build, drops) = (Rc::clone(&built), Rc::clone(&dropped));
    let mut scene = Scene::new(move || {
        scope(move || {
            let (build, drops) = (Rc::clone(&build), Rc::clone(&drops));
            panel()
                .column()
                .child(
                    row(label(TEXTS[0]).selectable(0usize)).drag_source(move || {
                        build.set(build.get() + 1);
                        7u32
                    }),
                )
                .child(row(label(TEXTS[1]).selectable(1usize)))
                .child(
                    row(label(TEXTS[2]).selectable(2usize))
                        .drop_target(|_: &u32| true, move |_: u32, _| drops.set(drops.get() + 1)),
                )
        })
    });
    scene.long_press(on(0, 7));
    scene.go(on(1, 7));
    scene.go(on(2, 7));
    assert_eq!(scene.touch(), TextTouch::Idle);
    scene.up(on(2, 7));
    assert_eq!((built.get(), dropped.get(), scene.copied()), (1, 1, None));
    scene.select(on(1, 6));
    assert_eq!(scene.copied().as_deref(), Some("the"));
}

#[test]
fn a_long_press_on_a_link_picks_up_the_row_around_it_and_opens_nothing() {
    for (scrolls, menu) in [(false, false), (true, false), (false, true)] {
        let opened = Rc::new(Cell::new(0));
        let (built, dropped) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let (open, build, drops) = (Rc::clone(&opened), Rc::clone(&built), Rc::clone(&dropped));
        let mut scene = Scene::new(move || {
            let page = scope(move || {
                let (open, build, drops) = (Rc::clone(&open), Rc::clone(&build), Rc::clone(&drops));
                let spans: Rc<[Span]> =
                    Rc::from([Span::link(TEXTS[0], move || open.set(open.get() + 1))]);
                let source = row(rich_text(spans).selectable(0usize)).drag_source(move || {
                    build.set(build.get() + 1);
                    7u32
                });
                panel()
                    .column()
                    .child(if menu {
                        source.on_context_menu(|_| {})
                    } else {
                        source
                    })
                    .child(row(label(TEXTS[1]).selectable(1usize)).drop_target(
                        |_: &u32| true,
                        move |_: u32, _| {
                            drops.set(drops.get() + 1);
                        },
                    ))
            });
            if scrolls {
                panel()
                    .child(page.height(px(900.0)).shrink(0.0))
                    .height(px(200.0))
                    .on_pan(|| Rect::new(0.0, 0.0, 0.0, 700.0), |_| {})
            } else {
                page
            }
        });
        scene.long_press(on(0, 7));
        scene.up(on(0, 7));
        assert_eq!((opened.get(), built.get()), (0, 0), "{scrolls} {menu}");
        scene.harness.advance(LONG);
        scene.long_press(on(0, 7));
        scene.go(on(1, 3));
        scene.go(on(1, 7));
        scene.up(on(1, 7));
        assert_eq!(
            (opened.get(), built.get(), dropped.get()),
            (0, 1, 1),
            "{scrolls} {menu}"
        );
        assert_eq!(scene.copied(), None);
        scene.harness.advance(LONG);
        scene.tap(on(0, 7));
        assert_eq!(opened.get(), 1, "a tap still opens it");
    }
}

#[test]
fn a_scope_that_can_be_dragged_keeps_its_drag() {
    let (built, dropped) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (build, drops) = (Rc::clone(&built), Rc::clone(&dropped));
    let mut scene = Scene::new(move || {
        panel()
            .column()
            .child(
                scope(|| row(label(TEXTS[0]).selectable(0usize))).drag_source(move || {
                    build.set(build.get() + 1);
                    7u32
                }),
            )
            .child(row(label(TEXTS[1])).drop_target(
                |_: &u32| true,
                move |_: u32, _| {
                    drops.set(drops.get() + 1);
                },
            ))
    });
    scene.long_press(on(0, 7));
    assert_eq!(scene.touch(), TextTouch::Idle);
    scene.go(on(1, 3));
    scene.go(on(1, 7));
    scene.up(on(1, 7));
    assert_eq!((built.get(), dropped.get(), scene.copied()), (1, 1, None));
}

#[test]
fn a_drag_ends_when_its_text_moves_out_of_the_scope() {
    let inside = RwSignal::new(true);
    let (here, there) = (inside.clone(), inside.clone());
    let mut scene = Scene::new(move || {
        let rows = Rc::new(RefCell::new(None));
        let kept = Rc::clone(&rows);
        panel()
            .column()
            .child(scope(move || {
                let store = KeepAlive::new(|_: &str| row(label(TEXTS[0]).selectable(0usize)));
                *rows.borrow_mut() = Some(store.clone());
                let here = here.clone();
                panel()
                    .column()
                    .child(show(move || here.get(), move || store.slot("row")))
                    .child(row(label(TEXTS[1]).selectable(1usize)))
            }))
            .child(show(
                move || !there.get(),
                move || {
                    kept.borrow()
                        .as_ref()
                        .expect("the scope came first")
                        .slot("row")
                },
            ))
    });
    scene.long_press(on(0, 7));
    assert_eq!(scene.touch(), TextTouch::Drags);
    inside.set(false);
    scene.harness.settle();
    assert_eq!(scene.touch(), TextTouch::Idle);
    scene.go(on(1, 7));
    scene.up(on(1, 7));
    assert_eq!(scene.touch(), TextTouch::Idle);
    assert_eq!(scene.copied().as_deref(), Some("brave"));
}

#[test]
fn a_finger_that_rolls_as_it_lifts_leaves_the_end_where_it_rested() {
    let mut scene = Scene::labels();
    scene.select(on(1, 6));
    let grip = moved(scene.tips()[1], 10.0, 12.0);
    scene.down(grip);
    let there = moved(grip, at(1, 14).x - at(1, 8).x, 0.0);
    scene.go(there);
    let rested = scene.copied();
    assert_eq!(rested.as_deref(), Some("the guide"));
    scene.harness.advance(Duration::from_millis(300));
    scene.go(moved(there, -7.0, 0.0));
    assert_ne!(scene.copied(), rested, "the roll changes it");
    scene.up(moved(there, -7.0, 0.0));
    assert_eq!(scene.copied(), rested);
}

#[test]
fn a_touch_that_is_taken_away_opens_no_menu() {
    for handle in [false, true] {
        let mut scene = Scene::labels();
        scene.long_press(on(0, 7));
        if handle {
            scene.up(on(0, 7));
            let tip = scene.tips()[1];
            scene.down(moved(tip, 10.0, 12.0));
        }
        assert_eq!(scene.touch(), TextTouch::Drags);
        scene.harness.touch_cancel(1);
        scene.harness.settle();
        assert_eq!(scene.touch(), TextTouch::Idle);
        assert_eq!(scene.copied().as_deref(), Some("brave"));
        assert_eq!(scene.tips().len(), 2, "the selection keeps its handles");
    }
}

#[test]
fn a_drag_ends_with_the_finger_on_a_block_that_hangs_over_its_scope() {
    let opened = Rc::new(Cell::new(0));
    let open = Rc::clone(&opened);
    let mut scene = Scene::new(move || {
        let open = Rc::clone(&open);
        scope(move || {
            let open = Rc::clone(&open);
            let spans: Rc<[Span]> =
                Rc::from([Span::link(TEXTS[1], move || open.set(open.get() + 1))]);
            panel()
                .column()
                .child(row(label(TEXTS[0]).selectable(0usize)))
                .child(row(rich_text(spans).selectable(1usize)))
        })
        .height(px(ROW * 0.5))
    });
    scene.long_press(on(1, 6));
    assert_eq!(scene.touch(), TextTouch::Drags);
    scene.go(on(1, 10));
    scene.up(on(1, 10));
    assert_eq!(scene.touch(), TextTouch::Menu);
    assert_eq!(scene.copied().as_deref(), Some("the guide"));
    scene.harness.advance(LONG);
    scene.down(on(1, 1));
    scene.go(on(1, 9));
    scene.up(on(1, 9));
    assert_eq!(opened.get(), 0, "a swipe opens no link there");
}

#[test]
fn a_drag_of_words_ends_when_the_text_it_reached_goes() {
    let (mut scene, keys) = changing(false);
    scene.long_press(on(0, 7));
    scene.go(moved(on(2, 5), 0.0, 25.0));
    keys.set(Rc::from([0, 1]));
    scene.harness.settle();
    let left = Some("brave new world\nread the guide for more");
    assert_eq!(
        (scene.touch(), scene.copied().as_deref()),
        (TextTouch::Idle, left)
    );
    scene.go(on(0, 1));
    scene.up(on(0, 1));
    assert_eq!(scene.copied().as_deref(), left);
}

#[test]
fn a_tap_ends_a_selection_of_text_that_is_gone_for_now() {
    let text = RwSignal::new(TEXTS[0]);
    let (shown, read) = (text.clone(), text.clone());
    let mut scene = Scene::new(move || {
        selection_scope(
            || Rc::from([0usize]),
            move |_| read.read(|text| (*text).to_owned()),
            move || {
                let shown = shown.clone();
                row(label(move || shown.get().to_owned()).selectable(0usize))
            },
        )
    });
    scene.select(on(0, 18));
    text.set("hello");
    scene.harness.settle();
    scene.tap(on(0, 1));
    text.set(TEXTS[0]);
    scene.harness.settle();
    assert_eq!(scene.copied(), None);
    assert!(scene.tips().is_empty());
}

#[test]
fn a_selection_inside_a_scope_takes_the_handles_of_the_one_around_it() {
    for field in [false, true] {
        let mut scene = Scene::new(move || {
            scope(move || {
                let inner = if field {
                    text_input(RwSignal::new(TEXTS[1].to_owned()))
                        .height(px(ROW))
                        .into_any()
                } else {
                    selection_scope(
                        || Rc::from([1u8]),
                        |_| TEXTS[1].to_owned(),
                        || row(label(TEXTS[1]).selectable(1u8)),
                    )
                    .into_any()
                };
                panel()
                    .column()
                    .child(row(label(TEXTS[0]).selectable(0usize)))
                    .child(inner)
            })
        });
        scene.select(on(0, 7));
        let there = if field {
            Point {
                x: 20.0,
                y: ROW * 1.5,
            }
        } else {
            on(1, 1)
        };
        scene.select(there);
        assert_eq!(scene.copied().as_deref(), Some("read"));
        let tips = scene.tips();
        assert_eq!(tips.len(), 2, "{tips:?}");
        assert!(tips.iter().all(|tip| tip.y > ROW), "{tips:?}");
        scene.select(on(0, 7));
        assert_eq!(scene.copied().as_deref(), Some("brave"));
        assert!(scene.tips().iter().all(|tip| tip.y < ROW));
    }
}

#[test]
fn an_end_in_an_empty_text_has_a_handle() {
    let texts = [TEXTS[0], ""];
    let mut scene = Scene::new(move || {
        selection_scope(
            || Rc::from([0usize, 1]),
            move |key| texts[*key].to_owned(),
            move || {
                (0..2).fold(panel().column(), |column, key| {
                    column.child(row(label(texts[key]).width(px(WIDTH)).selectable(key)))
                })
            },
        )
    });
    scene.select(on(0, 7));
    let selection = scene.harness.app().touch_selection().expect("a scope");
    selection.select_all();
    scene.harness.settle();
    let tips = scene.tips();
    let [first, last] = tips[..] else {
        panic!("two handles: {tips:?}");
    };
    assert!(first.y < ROW && last.y > ROW, "{tips:?}");
}

/// A widget that edits text and keeps it from input methods.
struct Typed;

impl Widget for Typed {
    fn text_editable(&self) -> bool {
        true
    }

    fn text_touch(&self) -> TextTouch {
        TextTouch::Menu
    }

    fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
}

#[test]
fn an_editor_that_no_input_method_reads_keeps_its_own_menu() {
    let mut scene = Scene::new(|| {
        scope(|| {
            panel()
                .column()
                .child(row(label(TEXTS[0]).selectable(0usize)))
                .child(
                    Element::new(Typed)
                        .focusable()
                        .width(px(WIDTH))
                        .height(px(ROW)),
                )
        })
    });
    scene.tap(Point {
        x: 60.0,
        y: ROW * 1.5,
    });
    assert!(scene.harness.app().touch_selection().is_none());
    assert_eq!(scene.touch(), TextTouch::Menu);
}

#[test]
fn the_handles_of_hebrew_hang_away_from_the_selected_text() {
    let mut scene = mixed();
    scene.select(Point {
        x: LEFT + 40.0,
        y: 9.0,
    });
    let [first, last] = ends(&mut scene).expect("a selection");
    assert!(
        first.1 >= 4 && last.1 <= 19,
        "a Hebrew word: {first:?} {last:?}"
    );
    let tips = scene.tips();
    let [left, right] = tips[..] else {
        panic!("two handles: {tips:?}");
    };
    let drawn = |tip: Point, side: f32| {
        let at = moved(tip, side * 10.0, 10.0);
        scene.harness.pixel(at.x as u32, at.y as u32)
    };
    let empty = scene.harness.pixel(280, 280);
    assert_eq!((drawn(left, 1.0), drawn(right, -1.0)), (empty, empty));
    assert!(drawn(left, -1.0) != empty && drawn(right, 1.0) != empty);
}

#[test]
fn a_finger_beside_a_short_line_reaches_it_past_a_longer_one() {
    let texts = ["one", "a line that is a good deal longer"];
    let mut scene = Scene::new(move || {
        selection_scope(
            || Rc::from([0usize, 1]),
            move |key| texts[*key].to_owned(),
            move || {
                (0..2).fold(panel().column(), |column, key| {
                    column.child(row(label(texts[key]).selectable(key)))
                })
            },
        )
    });
    scene.long_press(on(1, 1));
    scene.go(Point {
        x: LEFT + 100.0,
        y: 26.0,
    });
    assert_eq!(scene.copied().as_deref(), Some("one\na"));
}

/// A scope in a node that claims every drag, and how often it did.
fn claimed() -> (Scene, Rc<Cell<u32>>) {
    let claims = Rc::new(Cell::new(0));
    let claim = Rc::clone(&claims);
    let scene = Scene::new(move || {
        panel()
            .column()
            .child(scope(|| {
                row(label(TEXTS[0]).width(px(WIDTH)).selectable(0usize))
            }))
            .on_drag_claim(move || {
                claim.set(claim.get() + 1);
                Handled::Yes
            })
    });
    (scene, claims)
}

#[test]
fn a_node_around_the_scope_claims_only_a_drag_that_selects_nothing() {
    let (mut scene, claims) = claimed();
    scene.long_press(on(0, 7));
    scene.go(on(0, 13));
    scene.up(on(0, 13));
    assert_eq!((claims.get(), scene.touch()), (0, TextTouch::Menu));
    scene.harness.advance(LONG);
    let blank = moved(at(0, 21), 30.0, 0.0);
    for _ in 0..2 {
        scene.down(blank);
        scene.up(blank);
    }
    scene.harness.advance(LONG);
    scene.down(blank);
    scene.up(blank);
    scene.down(blank);
    scene.go(moved(blank, -30.0, 0.0));
    scene.up(moved(blank, -30.0, 0.0));
    assert_eq!(claims.get(), 1, "a second tap beside the text");
}

#[test]
fn a_roll_does_not_go_back_to_a_text_that_is_gone() {
    let keys = RwSignal::new(Rc::<[usize]>::from([0, 1, 2]));
    let order = keys.clone();
    let mut scene = Scene::new(move || {
        selection_scope(
            move || order.get(),
            |key| TEXTS[*key].to_owned(),
            || {
                (0..3).fold(panel().column(), |column, key| {
                    column.child(label(TEXTS[key]).selectable(key))
                })
            },
        )
    });
    scene.select(Point { x: 10.0, y: 9.0 });
    let tip = scene.tips()[1];
    let mut finger = moved(tip, 10.0, 12.0);
    scene.down(finger);
    finger.y += 45.0;
    scene.go(finger);
    let lines = |scene: &mut Scene| scene.copied().map_or(0, |text| text.lines().count());
    assert_eq!(lines(&mut scene), 3);
    while lines(&mut scene) == 3 {
        scene.harness.advance(Duration::from_millis(300));
        finger.y -= 2.0;
        scene.go(finger);
    }
    keys.set(Rc::from([0, 1]));
    scene.harness.settle();
    scene.up(finger);
    assert_eq!(lines(&mut scene), 2);
    assert_eq!(scene.touch(), TextTouch::Menu);
}

#[test]
fn the_handles_stay_when_the_rows_are_built_again() {
    let turn = RwSignal::new(0u32);
    let turns = turn.clone();
    let mut scene = Scene::new(move || {
        scope(move || {
            let turns = turns.clone();
            for_each(
                move || (0..3).map(|key| (turns.get(), key)).collect::<Vec<_>>(),
                |row| *row,
                |(_, key): (u32, usize)| row(label(TEXTS[key]).selectable(key)),
            )
            .column()
        })
    });
    scene.select(on(0, 7));
    let tips = scene.tips();
    turn.set(1);
    scene.harness.settle();
    assert_eq!((scene.tips(), tips.len()), (tips, 2));
}

#[test]
fn the_place_of_a_cut_text_ends_where_it_shows() {
    let mut scene = Scene::new(|| {
        selection_scope(
            || Rc::from([0usize]),
            |_| MIXED[1].to_owned(),
            || {
                row(label(MIXED[1])
                    .max_lines(Some(1))
                    .height(px(ROW))
                    .selectable(0usize))
            },
        )
    });
    scene.select(Point {
        x: LEFT + 22.0,
        y: 9.0,
    });
    let selection = scene.harness.app().touch_selection().expect("a scope");
    selection.select_all();
    scene.harness.settle();
    let (place, ..) = scene.harness.app().touch_selection_place().expect("a text");
    assert!(place.y0 >= 0.0 && place.y1 < 24.0, "one line: {place:?}");
    assert!(
        place.x1 > LEFT + 100.0 && place.x1 <= LEFT + WIDTH,
        "{place:?}"
    );
}

#[test]
fn an_end_goes_to_one_place_for_a_finger_that_rests() {
    let mut scene = mixed();
    scene.select(Point {
        x: LEFT + 30.0,
        y: 9.0,
    });
    let tip = scene.tips()[0];
    scene.down(moved(tip, -10.0, 12.0));
    for x in [130.0, 0.0] {
        scene.go(Point { x, y: 0.0 });
    }
    assert_eq!(ends(&mut scene), Some([(0, 11), (0, 19)]), "all of its run");
    scene.up(Point { x: 0.0, y: 0.0 });

    let mut scene = mixed();
    scene.select(Point { x: LEFT, y: 9.0 });
    let tip = scene.tips()[1];
    scene.down(moved(tip, 10.0, 12.0));
    scene.go(Point { x: 252.0, y: 72.0 });
    scene.go(Point { x: 277.0, y: 63.0 });
    scene.go(Point { x: 145.0, y: 80.0 });
    let first = ends(&mut scene);
    scene.go(Point { x: 145.0, y: 80.0 });
    assert_eq!(ends(&mut scene), first, "it was past the end of the line");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn a_dragged_handle_leaves_the_other_end_where_it_is(
        word in (0usize..3, 0.0f32..140.0),
        last in any::<bool>(),
        path in proptest::collection::vec((0.0f32..300.0, 0.0f32..130.0), 1..12),
    ) {
        let mut scene = mixed();
        scene.select(Point { x: LEFT + word.1, y: word.0 as f32 * ROW + 9.0 });
        let tips = scene.tips();
        prop_assume!(tips.len() == 2);
        let before = ends(&mut scene).expect("a selection");
        let tip = tips[usize::from(last)];
        scene.down(moved(tip, if last { 10.0 } else { -10.0 }, 12.0));
        prop_assume!(scene.touch() == TextTouch::Drags);
        let mut kept = [true, true];
        for (x, y) in path {
            scene.go(Point { x, y });
            let still = ends(&mut scene);
            scene.go(Point { x, y });
            prop_assert_eq!(ends(&mut scene), still, "a finger that rests changes nothing");
            let now = ends(&mut scene);
            prop_assert!(now.is_some(), "it never becomes empty");
            prop_assert!(scene.copied().is_some());
            let now = now.expect("a selection");
            for end in 0..2 {
                kept[end] &= now[end] == before[end];
            }
            prop_assert!(kept[0] || kept[1], "{now:?} {before:?}");
            prop_assert!(now[0] < now[1]);
        }
    }

    #[test]
    fn a_long_press_that_drags_keeps_its_word(
        word in (0usize..3, 0.0f32..140.0),
        path in proptest::collection::vec((0.0f32..300.0, 0.0f32..130.0), 1..12),
    ) {
        let mut scene = mixed();
        scene.long_press(Point { x: LEFT + word.1, y: word.0 as f32 * ROW + 9.0 });
        let before = ends(&mut scene);
        prop_assume!(before.is_some());
        let before = before.expect("a word");
        for (x, y) in path {
            scene.go(Point { x, y });
            let still = ends(&mut scene);
            scene.go(Point { x, y });
            prop_assert_eq!(ends(&mut scene), still, "a finger that rests changes nothing");
            let now = ends(&mut scene).expect("a selection");
            prop_assert!(now[0] <= before[0] && now[1] >= before[1], "{now:?} {before:?}");
        }
    }
}
