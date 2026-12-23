//! Selecting text by touch in a list that scrolls and drops the rows out of
//! sight.

use std::rc::Rc;
use std::time::Duration;

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{ClipboardAction, InputEvent, TextTouch};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{SelectableExt, TextSystem, label, selection_scope};
use smudge_widgets::{ListScroll, scroll, virtual_list_keyed_with_scroll};

const ROW: f32 = 24.0;
const HEIGHT: f32 = 240.0;
const ROWS: u32 = 200;
const LONG: Duration = Duration::from_millis(500);
const TICK: Duration = Duration::from_millis(16);

fn text(key: u32) -> String {
    format!("line {key} of the transcript")
}

struct List {
    harness: Harness,
    clipboard: MemoryClipboard,
    offset: ListScroll,
}

impl List {
    /// A list of rows that a scope goes over.
    fn new() -> List {
        TextSystem::bundled_only().install();
        let offset = ListScroll::new();
        let scrolled = offset.clone();
        let mut harness = Harness::new(300.0, HEIGHT, 1.0, move || {
            let keys: Rc<[u32]> = (0..ROWS).collect();
            selection_scope(
                move || Rc::clone(&keys),
                |key| text(*key),
                move || {
                    virtual_list_keyed_with_scroll(
                        || (0..ROWS).collect::<Rc<[u32]>>(),
                        |key| *key,
                        ROW,
                        |key| {
                            panel()
                                .height(px(ROW))
                                .child(label(text(*key)).selectable(*key))
                        },
                        None,
                        &scrolled,
                    )
                    .height(px(HEIGHT))
                },
            )
        });
        let clipboard = MemoryClipboard::default();
        harness.app().set_clipboard(Box::new(clipboard.clone()));
        harness.settle();
        List {
            harness,
            clipboard,
            offset,
        }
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

    fn long_press(&mut self, point: Point) {
        self.down(point);
        self.harness.advance(LONG);
        self.harness.settle();
    }

    fn wait(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.harness.advance(TICK);
            self.harness.settle();
        }
    }

    fn copied(&mut self) -> Option<String> {
        self.clipboard.set(String::new());
        self.harness
            .event(InputEvent::Clipboard(ClipboardAction::Copy));
        self.harness.settle();
        self.clipboard.get().filter(|text| !text.is_empty())
    }

    fn handles(&mut self) -> Vec<Rect> {
        let mut boxes = Vec::new();
        self.harness.app().visit_nodes(|_, name, rect| {
            if name.ends_with("Knob") && !rect.is_empty() {
                boxes.push(rect);
            }
        });
        boxes.sort_by(|a, b| a.y0.total_cmp(&b.y0));
        boxes
    }
}

/// A point in the word "line" of the visible row `row`.
fn row(row: f32) -> Point {
    Point {
        x: 10.0,
        y: (row + 0.4) * ROW,
    }
}

fn grip(handle: Rect, right: bool) -> Point {
    Point {
        x: (handle.x0 + handle.x1) * 0.5 + if right { 10.0 } else { -10.0 },
        y: handle.y0 + 12.0,
    }
}

#[test]
fn a_swipe_that_begins_on_text_scrolls_and_selects_nothing() {
    let mut list = List::new();
    list.down(row(6.0));
    list.go(row(4.0));
    list.go(row(2.0));
    list.harness.advance(LONG);
    list.up(row(2.0));
    assert!(list.offset.offset() > ROW, "{}", list.offset.offset());
    assert_eq!(list.copied(), None);
    assert_eq!(list.harness.app().text_touch(), TextTouch::Idle);
}

#[test]
fn a_long_press_takes_the_finger_from_the_list_and_scrolls_it_at_the_edge() {
    let mut list = List::new();
    list.long_press(row(4.0));
    list.go(row(6.0));
    assert_eq!(list.offset.offset(), 0.0, "the drag selects");
    let edge = Point {
        x: 10.0,
        y: HEIGHT - 2.0,
    };
    list.go(edge);
    list.wait(300);
    let offset = list.offset.offset();
    assert!(offset > HEIGHT * 2.0, "{offset}");
    list.up(edge);
    list.wait(10);
    assert_eq!(list.offset.offset(), offset, "the lift ends the scroll");
    let copied = list.copied().expect("a selection");
    let lines: Vec<_> = copied.lines().collect();
    assert_eq!(lines[0], text(4), "{copied}");
    assert_eq!(lines[10], text(14));
    let last = ((offset + HEIGHT) / ROW) as usize;
    assert!(
        (last - 2..=last).contains(&(lines.len() + 3)),
        "{last} {}",
        lines.len()
    );
    assert_eq!(list.handles().len(), 1, "the first end is out of sight");
    let (shown, _, first) = list.harness.app().touch_selection_place().expect("rows");
    assert!(first.y > -ROW && first.y < 1.0, "{first:?}");
    assert!((0.0..1.0).contains(&shown.y0), "{shown:?}");
    assert!(shown.y1 > HEIGHT - 2.0 * ROW, "{shown:?}");

    list.offset.seek(0.0);
    list.harness.settle();
    assert_eq!(list.handles().len(), 1, "the first end is back");
    assert_eq!(list.harness.app().text_touch(), TextTouch::Menu);
}

#[test]
fn a_handle_keeps_its_drag_after_its_row_is_gone() {
    let mut list = List::new();
    list.long_press(row(4.0));
    list.up(row(4.0));
    let last = list.handles()[1];
    let grip = grip(last, true);
    list.down(grip);
    let edge = Point {
        x: grip.x,
        y: HEIGHT - 2.0,
    };
    list.go(edge);
    list.wait(300);
    let offset = list.offset.offset();
    assert!(offset > HEIGHT * 2.0, "{offset}");
    assert_eq!(list.harness.app().text_touch(), TextTouch::Drags);
    let away = Point {
        x: 200.0,
        y: HEIGHT * 0.5,
    };
    list.go(away);
    list.wait(20);
    list.up(away);
    assert_eq!(list.harness.app().text_touch(), TextTouch::Menu);
    let copied = list.copied().expect("a selection");
    let offset = list.offset.offset();
    let under = ((offset + HEIGHT * 0.5) / ROW) as usize;
    let lines: Vec<_> = copied.lines().collect();
    assert_eq!(lines[0], text(4));
    assert!(
        (under - 2..=under).contains(&(lines.len() + 3)),
        "{under} {}",
        lines.len()
    );
    assert_eq!(list.handles().len(), 1);
}

#[test]
fn a_lift_after_a_scroll_at_the_edge_keeps_the_last_line() {
    for ticks in 20..60 {
        let mut list = List::new();
        list.long_press(row(4.0));
        let edge = Point {
            x: 10.0,
            y: HEIGHT - 12.0,
        };
        list.go(edge);
        list.wait(ticks);
        let selected = list.copied();
        list.up(edge);
        assert_eq!(list.copied(), selected, "after {ticks} frames");
    }
}

#[test]
fn a_long_press_beside_a_text_leaves_the_finger_to_the_view() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(300.0, HEIGHT, 1.0, || {
        let keys: Rc<[u32]> = (0..ROWS).collect();
        selection_scope(
            move || Rc::clone(&keys),
            |key| text(*key),
            || {
                let rows = (0..ROWS).fold(panel().column(), |rows, key| {
                    rows.child(label(text(key)).height(px(ROW)).selectable(key))
                });
                scroll(rows).height(px(HEIGHT))
            },
        )
    });
    harness.settle();
    let top = |harness: &mut Harness| {
        let mut top = None;
        harness.app().visit_nodes(|_, name, rect| {
            if name.ends_with("Label") {
                top.get_or_insert(rect.y0);
            }
        });
        top.expect("a label")
    };
    let beside = Point { x: 280.0, y: 100.0 };
    let before = top(&mut harness);
    harness.touch_down(1, beside);
    harness.settle();
    harness.advance(LONG);
    harness.settle();
    for up in [30.0, 60.0] {
        harness.touch_move(
            1,
            Point {
                y: beside.y - up,
                ..beside
            },
        );
        harness.settle();
    }
    assert!(top(&mut harness) < before - 30.0);
    assert_eq!(harness.app().text_touch(), TextTouch::Idle);
}
