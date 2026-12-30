//! What an app adds to a text area: lines that do not wrap, a key handler
//! with the editor, a gutter, drawings and colors.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::brush::Brush;
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Corners, Point, Rect};
use smudge_core::input::{Handled, InputEvent, Key, Modifiers};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{WritingDirection, px};
use smudge_core::theme::ColorValue;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_test::drawn::drawn_runs;
use smudge_text::{CaretRange, Gutter, GutterPress, TextArea, TextAreaExt, TextSystem, text_area};

const FIELD: Rect = Rect {
    x0: 40.0,
    y0: 40.0,
    x1: 240.0,
    y1: 140.0,
};
const LONG: &str = "a line that is far too long for the narrow field it is in, so it wraps";
const RED: Color = Color::rgb(200, 0, 0);
const GREEN: Color = Color::rgb(0, 200, 0);
const BLUE: Color = Color::rgb(0, 0, 200);

struct Field {
    harness: Harness,
    value: RwSignal<String>,
    selection: RwSignal<CaretRange>,
}

impl Field {
    /// A field of a fixed size that has the focus and the caret at the start.
    fn new(text: &str, build: impl FnOnce(Element<TextArea>) -> Element<TextArea>) -> Field {
        Field::directed(WritingDirection::LeftToRight, text, build)
    }

    fn directed(
        direction: WritingDirection,
        text: &str,
        build: impl FnOnce(Element<TextArea>) -> Element<TextArea>,
    ) -> Field {
        TextSystem::bundled_only().install();
        let value = RwSignal::new(String::from(text));
        let selection = RwSignal::new(CaretRange::at(0));
        let area = text_area(value.clone())
            .selection(selection.clone())
            .width(px(FIELD.width()))
            .height(px(FIELD.height()))
            .autofocus();
        let mut harness = Harness::new(280.0, 200.0, 1.0, move || {
            panel()
                .writing_direction(direction)
                .padding(px(FIELD.x0))
                .child(build(area))
        });
        harness.settle();
        Field {
            harness,
            value,
            selection,
        }
    }

    fn node(&mut self) -> SemanticsNode {
        let nodes = self.harness.app().semantics_nodes();
        let mut fields = nodes
            .into_iter()
            .filter(|node| node.role == Role::MultilineTextInput);
        fields.next().expect("the field is in the tree")
    }

    /// The box of the line that starts with `prefix`, in the window.
    fn line(&mut self, prefix: &str) -> Rect {
        let node = self.node();
        let mut runs = node.text_runs.iter();
        let run = runs.find(|run| run.text.starts_with(prefix));
        run.expect("a line begins with that").bounds
    }

    fn caret(&mut self) -> Option<Rect> {
        let mut bars = fills(&mut self.harness)
            .into_iter()
            .map(|(rect, _)| rect)
            .filter(|rect| (rect.width() - 1.0).abs() < 0.01);
        bars.next()
    }

    fn key(&mut self, key: Key) {
        self.harness.press_key(key);
        self.harness.settle();
    }

    fn click(&mut self, x: f32, y: f32) {
        self.harness.click(Point { x, y });
        self.harness.settle();
    }

    fn select(&mut self, range: CaretRange) {
        self.selection.set(range);
        self.harness.settle();
    }

    fn wheel(&mut self, delta: Point) {
        self.harness.move_to(Point { x: 150.0, y: 60.0 });
        self.harness.event(InputEvent::Wheel { delta });
        self.harness.settle();
    }

    fn caret_at(&self) -> usize {
        self.selection.get().caret
    }
}

fn fills(harness: &mut Harness) -> Vec<(Rect, Color)> {
    let frame = harness.app().frame();
    let items = frame.list.items().iter();
    items
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect {
                rect,
                brush: Brush::Solid(color),
                ..
            }) => Some((*rect, *color)),
            _ => None,
        })
        .collect()
}

fn fill(rect: Rect, color: Color) -> PaintOp {
    PaintOp::FillRect {
        rect,
        radius: Corners::ZERO,
        brush: color.into(),
    }
}

/// Paints a stripe beside each paragraph in sight.
fn striped(width: f32) -> Gutter {
    Gutter::new(
        move |_, _| width,
        |painter| {
            let area = painter.area();
            painter.paragraphs(|paragraph| {
                let y0 = painter.origin().y + paragraph.offset().y;
                painter.push(fill(Rect::new(area.x0, y0, area.x1, y0 + 2.0), RED));
            });
        },
    )
}

fn stripes(harness: &mut Harness) -> Vec<Rect> {
    let fills = fills(harness).into_iter();
    fills
        .filter(|(_, color)| *color == RED)
        .map(|(rect, _)| rect)
        .collect()
}

#[test]
fn a_line_that_does_not_wrap_scrolls_sideways_to_its_caret() {
    let mut field = Field::new(&format!("{LONG}\nb"), |area| area.wrap_lines(false));
    let line = field.line("a line");
    assert!(line.width() > FIELD.width() * 1.5, "one unbroken line");
    assert_eq!(field.line("b").y0, line.y1, "the next one lies right below");

    field.key(Key::End);
    assert_eq!(field.caret_at(), LONG.len());
    let caret = field.caret().expect("the caret is in sight");
    assert!(caret.x1 <= FIELD.x1 && caret.x0 > FIELD.x1 - 4.0);
    let scrolled = field.line("a line");
    assert!(scrolled.x0 < FIELD.x0 - 100.0);
    field.harness.assert_matches_full_repaint();

    field.click(FIELD.x1 - 30.0, line.y0 + 4.0);
    let near_end = field.caret_at();
    assert!(near_end < LONG.len() && near_end > LONG.len() - 10);

    field.key(Key::Home);
    assert_eq!(field.line("a line").x0, FIELD.x0);
}

#[test]
fn an_unbroken_line_from_the_right_edge_scrolls_to_the_left() {
    let text = "\u{5e9}\u{5dc}\u{5d5}\u{5dd} ".repeat(30);
    let direction = WritingDirection::RightToLeft;
    let mut field = Field::directed(direction, &text, |area| area.wrap_lines(false));
    let start = field.line("\u{5e9}");
    assert!((start.x1 - FIELD.x1).abs() < 0.1);
    let caret = field.caret().expect("the caret shows at the start");
    assert!(caret.x0 > FIELD.x1 - 4.0);

    field.key(Key::End);
    let caret = field.caret().expect("the caret is in sight");
    assert!(caret.x0 >= FIELD.x0 && caret.x1 < FIELD.x0 + 20.0);
    assert!(field.line("\u{5e9}").x1 > FIELD.x1 + 100.0);
    field.harness.assert_matches_full_repaint();
}

#[test]
fn a_finger_places_the_caret_and_its_handle_in_a_scrolled_line() {
    let mut field = Field::new(LONG, |area| area.wrap_lines(false));
    field.key(Key::End);
    let y = FIELD.y0 + 6.0;
    let point = Point { x: 140.0, y };
    field.harness.touch_down(1, point);
    field.harness.touch_up(1, point);
    field.harness.settle();
    let caret = field.caret().expect("the caret shows");
    assert!((caret.x0 - point.x).abs() < 8.0);
    assert!(field.caret_at() > 20);
    let mut knobs = Vec::new();
    field.harness.app().visit_nodes(|_, name, rect| {
        if name.ends_with("Knob") && !rect.is_empty() {
            knobs.push(rect);
        }
    });
    assert_eq!(knobs.len(), 1);
    let tip = (knobs[0].x0 + knobs[0].x1) / 2.0;
    assert!(
        (tip - caret.x0).abs() < 2.0,
        "the handle hangs off the caret"
    );
}

#[test]
fn wrapping_can_change_while_the_field_shows() {
    let wrap = RwSignal::new(true);
    let bound = wrap.clone();
    let mut field = Field::new(&format!("{LONG}\nb"), |area| {
        area.wrap_lines(move || bound.get())
    });
    let wrapped = field.line("b");
    wrap.set(false);
    field.harness.settle();
    assert!(field.line("b").y0 < wrapped.y0);
    field.harness.assert_matches_full_repaint();
    field.key(Key::End);
    wrap.set(true);
    field.harness.settle();
    assert_eq!(field.line("b"), wrapped);
    assert_eq!(
        field.line("a line").x0,
        FIELD.x0,
        "nothing is left scrolled"
    );
    field.harness.assert_matches_full_repaint();
}

#[test]
fn a_key_handler_edits_through_the_editor_before_the_field_does() {
    let mut field = Field::new("one\ntwo", |area| {
        area.on_editor_key(|editor, event| {
            if event.pressed && event.key == Key::Tab {
                let caret = editor.caret_range().caret;
                let line = editor.paragraph_range(editor.paragraph_at(caret));
                editor.replace_ranges(&[(line.start..line.start, ">")], CaretRange::at(caret + 1));
                return Handled::Yes;
            }
            Handled::No
        })
    });
    field.select(CaretRange::at(5));
    field.key(Key::Tab);
    assert_eq!(field.value.get(), "one\n>two");
    assert_eq!(field.caret_at(), 6);
    let runs = drawn_runs(field.harness.app().frame().list);
    assert!(!runs.is_empty());
    field.harness.type_text("x");
    assert_eq!(field.value.get(), "one\n>txwo", "other keys go on");

    field.harness.event(InputEvent::ImePreedit {
        text: String::from("q"),
        cursor: None,
    });
    field.key(Key::Tab);
    assert_eq!(
        field.value.get(),
        "one\n>txwo",
        "the input method has the key"
    );
}

#[test]
fn the_caret_comes_into_sight_after_a_handler_moved_it() {
    let text = "line\n".repeat(60);
    let end = text.len();
    let mut field = Field::new(&text, |area| {
        area.on_editor_key(move |editor, event| {
            if event.pressed && event.key == Key::Function(5) {
                editor.replace_ranges(&[], CaretRange::at(end));
                return Handled::Yes;
            }
            Handled::No
        })
    });
    field.key(Key::Function(5));
    let caret = field.caret().expect("the caret is in sight");
    assert!(caret.y1 <= FIELD.y1 + 1.0);
}

#[test]
fn the_text_keeps_to_the_room_beside_the_gutter() {
    let plain = Field::new(LONG, |area| area).line("a line");
    let mut field = Field::new(LONG, |area| area.gutter(striped(50.0)));
    let line = field.line("a line");
    assert_eq!(line.x0, plain.x0 + 50.0);
    assert!(line.x1 <= FIELD.x1);
    let node = field.node();
    assert!(node.text_runs.len() > 2, "it wraps earlier");
    assert_eq!(node.value.as_deref(), Some(LONG), "the gutter has no text");
    assert_eq!(stripes(&mut field.harness).len(), 1);
    assert_eq!(field.caret().expect("a caret").x0, line.x0);
    let anchor = field
        .harness
        .app()
        .ime_area()
        .expect("an input method anchor");
    assert_eq!(anchor.x0, line.x0);

    field.click(line.x0 + 1.0, line.y0 + 2.0);
    assert_eq!(field.caret_at(), 0);
    field.click(FIELD.x1 - 2.0, line.y0 + 2.0);
    let first = node.text_runs[0].text.trim_end().len();
    assert!(field.caret_at() >= first, "the end of the first row");
}

#[test]
fn text_that_scrolls_sideways_stays_out_of_the_gutter() {
    let text = "\u{2588}".repeat(200);
    let mut field = Field::new(&text, |area| area.wrap_lines(false).gutter(striped(50.0)));
    let y = FIELD.y0 as u32 + 8;
    let (empty, inked) = (
        field.harness.pixel(60, y).expect("a pixel"),
        field.harness.pixel(150, y).expect("a pixel"),
    );
    assert_ne!(empty, inked, "the text is a solid block");
    field.key(Key::End);
    assert_eq!(field.harness.pixel(60, y), Some(empty));
    assert_eq!(field.harness.pixel(95, y), Some(inked));
    field.harness.assert_matches_full_repaint();

    field.wheel(Point { x: -400.0, y: 0.0 });
    field.harness.settle();
    assert_eq!(field.harness.pixel(60, y), Some(empty));
    field.harness.assert_matches_full_repaint();
}

#[test]
fn a_gutter_of_a_mirrored_area_is_on_the_right() {
    let direction = WritingDirection::RightToLeft;
    let mut field = Field::directed(direction, "\u{5e9}\u{5dc}\u{5d5}\u{5dd}", |area| {
        area.wrap_lines(false).gutter(striped(50.0))
    });
    let stripes = stripes(&mut field.harness);
    assert_eq!((stripes[0].x0, stripes[0].x1), (190.0, 240.0));
    assert!((field.line("\u{5e9}").x1 - 190.0).abs() < 0.1);
    let caret = field.caret().expect("a caret beside the gutter");
    assert!(caret.x1 <= 190.0 && caret.x0 > 185.0);
    field.harness.assert_matches_full_repaint();
}

#[test]
fn a_gutter_follows_scrolling_edits_and_the_signals_of_its_width() {
    let wide = RwSignal::new(false);
    let read = wide.clone();
    let mut field = Field::new(&"x\n".repeat(40), |area| {
        area.gutter(Gutter::new(
            move |_, _| if read.get() { 60.0 } else { 30.0 },
            |painter| {
                let area = painter.area();
                painter.paragraphs(|paragraph| {
                    let y0 = painter.origin().y + paragraph.offset().y;
                    painter.push(fill(Rect::new(area.x0, y0, area.x1, y0 + 2.0), RED));
                });
            },
        ))
    });
    let first = stripes(&mut field.harness);
    assert!(first.len() < 12, "only the lines in sight paint");
    field.wheel(Point { x: 0.0, y: 7.0 });
    field.harness.settle();
    assert_eq!(stripes(&mut field.harness)[0].y0, first[0].y0 - 7.0);
    field.harness.assert_matches_full_repaint();

    field.value.set(String::from("x\ny"));
    field.harness.settle();
    assert_eq!(stripes(&mut field.harness).len(), 2);
    field.harness.assert_matches_full_repaint();

    wide.set(true);
    field.harness.settle();
    assert_eq!(stripes(&mut field.harness)[0].width(), 60.0);
    assert_eq!(field.line("x").x0, FIELD.x0 + 60.0);
    field.harness.assert_matches_full_repaint();
}

/// A field whose gutter keeps its presses and answers with `answer`.
fn pressed(answer: Handled) -> (Field, Rc<RefCell<Vec<GutterPress>>>) {
    let presses = Rc::new(RefCell::new(Vec::new()));
    let kept = presses.clone();
    let field = Field::new("one\ntwo\nthree", |area| {
        area.gutter(striped(50.0).on_press(move |_, press| {
            kept.borrow_mut().push(press);
            answer
        }))
    });
    (field, presses)
}

#[test]
fn a_press_on_the_gutter_names_its_line_and_gives_the_area_the_focus() {
    let (mut field, presses) = pressed(Handled::Yes);
    field.click(5.0, 5.0);
    assert!(field.caret().is_none(), "the area lost the focus");
    let second = field.line("two");
    field.click(FIELD.x0 + 5.0, second.y0 + 3.0);
    field.click(FIELD.x0 + 5.0, FIELD.y1 - 2.0);
    let presses = presses.borrow();
    let paragraphs: Vec<_> = presses.iter().map(|press| press.paragraph).collect();
    assert_eq!(paragraphs, [Some(1), None]);
    assert_eq!(presses[0].position.x, 5.0);
    assert_eq!(field.caret_at(), 0, "the app took the press");
    assert!(field.caret().is_some(), "the area has the focus");
}

#[test]
fn a_press_that_the_app_leaves_selects_from_the_gutter() {
    let (mut field, _) = pressed(Handled::No);
    let (second, third) = (field.line("two"), field.line("three"));
    let start = Point {
        x: FIELD.x0 + 5.0,
        y: second.y0 + 3.0,
    };
    let end = Point {
        x: FIELD.x0 + 9.0,
        y: third.y0 + 3.0,
    };
    field.harness.button_down(start);
    field.harness.move_to(end);
    field.harness.button_up(end);
    field.harness.settle();
    let range = field.selection.get();
    assert_eq!((range.anchor, range.caret), (4, 8));
}

#[test]
fn a_press_that_is_left_goes_to_the_start_of_a_scrolled_row() {
    let hebrew = "\u{5e9}\u{5dc}\u{5d5}\u{5dd} ".repeat(30);
    let (ltr, rtl) = (WritingDirection::LeftToRight, WritingDirection::RightToLeft);
    for (direction, text, x) in [(ltr, LONG, 45.0), (rtl, hebrew.as_str(), 235.0)] {
        let mut field = Field::directed(direction, text, |area| {
            area.wrap_lines(false).gutter(striped(50.0))
        });
        field.key(Key::End);
        assert_eq!(field.caret_at(), text.len());
        field.click(x, FIELD.y0 + 4.0);
        assert_eq!(field.caret_at(), 0, "{direction:?}");
    }
}

#[test]
fn a_finger_presses_the_gutter_when_it_is_lifted() {
    let (mut field, presses) = pressed(Handled::Yes);
    let point = Point {
        x: FIELD.x0 + 5.0,
        y: field.line("two").y0 + 3.0,
    };
    field.harness.touch_down(1, point);
    field.harness.settle();
    assert!(presses.borrow().is_empty(), "it could still scroll");
    field.harness.touch_up(1, point);
    field.harness.settle();
    assert_eq!(presses.borrow().len(), 1);
    assert_eq!(presses.borrow()[0].paragraph, Some(1));
    assert_eq!(field.caret_at(), 0);

    let (mut field, _) = pressed(Handled::No);
    field.harness.touch_down(1, point);
    field.harness.touch_up(1, point);
    field.harness.settle();
    assert_eq!(field.caret_at(), 4, "a tap that is left places the caret");
}

#[test]
fn a_later_gutter_replaces_the_earlier_one() {
    let mut field = Field::new("one", |area| {
        area.gutter(striped(50.0)).gutter(striped(20.0))
    });
    let stripes = stripes(&mut field.harness);
    assert_eq!(stripes.len(), 1);
    assert_eq!(stripes[0].width(), 20.0);
}

#[test]
fn drawings_lie_behind_the_selection_and_over_the_text() {
    let mut field = Field::new("one two", |area| {
        area.paint_behind(|painter| painter.push(fill(painter.area(), GREEN)))
            .paint_over(|painter| {
                let origin = painter.origin();
                painter.paragraphs(|paragraph| {
                    paragraph.range_rects(4..7, |rect| {
                        painter.push(fill(rect.translated(origin), BLUE));
                    });
                });
            })
    });
    field.select(CaretRange::new(0, 7));
    let line = field.line("one");
    let frame = field.harness.app().frame();
    let mut order = Vec::new();
    for item in frame.list.items() {
        match item {
            DisplayItem::Op(PaintOp::FillRect {
                rect,
                brush: Brush::Solid(color),
                ..
            }) => order.push(match *color {
                GREEN => {
                    assert_eq!(*rect, FIELD);
                    "behind"
                }
                BLUE => {
                    assert!(rect.x0 > line.x0 + 10.0 && (rect.y0 - line.y0).abs() < 1.0);
                    "over"
                }
                _ if rect.width() > 2.0 => "selection",
                _ => "caret",
            }),
            DisplayItem::Op(PaintOp::Glyphs { .. }) => order.push("text"),
            _ => {}
        }
    }
    order.dedup();
    let drawn: Vec<_> = order.into_iter().filter(|kind| *kind != "caret").collect();
    assert_eq!(drawn, ["behind", "selection", "text", "over"]);
}

#[test]
fn a_drawing_gets_the_paragraphs_in_sight_with_their_places() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let kept = seen.clone();
    let mut field = Field::new("ab\n\u{e9}\nlast", |area| {
        area.paint_behind(move |painter| {
            let mut seen = kept.borrow_mut();
            seen.clear();
            painter.paragraphs(|paragraph| {
                assert!(paragraph.baseline() > 0.0);
                assert!(paragraph.baseline() < paragraph.size().height);
                seen.push((paragraph.index(), paragraph.byte_range()));
            });
        })
    });
    assert_eq!(*seen.borrow(), [(0, 0..2), (1, 3..5), (2, 6..10)]);

    field.value.set("line\n".repeat(500));
    field.harness.settle();
    field.select(CaretRange::at(1000));
    let seen = seen.borrow();
    assert!(seen.len() < 12);
    assert!(seen.iter().any(|(index, _)| *index == 200));
}

#[test]
fn colors_are_asked_for_the_paragraphs_in_sight_and_win_over_highlights() {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let kept = asked.clone();
    let mut field = Field::new(&"word\n".repeat(400), |area| {
        area.highlights(|text| vec![(0..text.len(), ColorValue::from(GREEN))])
            .paragraph_highlights(move |_, index, colors| {
                kept.borrow_mut().push(index);
                if index == 1 {
                    colors.push((0..usize::MAX, BLUE.into()));
                }
            })
    });
    let colors: Vec<_> = drawn_runs(field.harness.app().frame().list)
        .iter()
        .map(|run| run.color())
        .collect();
    assert_eq!(colors[..3], [GREEN, BLUE, GREEN]);
    assert!(asked.borrow().iter().all(|index| *index < 12));
}

#[test]
fn a_change_is_reported_once_before_the_frame_that_shows_it() {
    let reports = Rc::new(RefCell::new(Vec::new()));
    let kept = reports.clone();
    let mut field = Field::new("a\nb\nc", |area| {
        area.on_paragraphs_changed(move |editor, change| {
            assert!(change.first + change.inserted <= editor.paragraph_count());
            kept.borrow_mut()
                .push((change.first, change.removed, change.inserted));
        })
    });
    assert_eq!(reports.take(), [(0, 0, 3)], "all of them are new at first");
    field.key(Key::ArrowRight);
    assert_eq!(reports.take(), [], "the caret changes no text");
    field.select(CaretRange::at(2));
    field.key(Key::Enter);
    field.harness.type_text("x");
    field.harness.settle();
    let (first, removed, inserted) = reports.take()[0];
    assert!(first <= 1 && first + removed >= 2);
    assert_eq!(inserted, removed + 1);
}

#[test]
fn the_page_and_home_keys_keep_to_the_text_box() {
    let mut field = Field::new("    word\nb", |area| area.gutter(striped(30.0)));
    field.select(CaretRange::at(6));
    field.key(Key::Home);
    assert_eq!(field.caret_at(), 0, "Home goes to the start of the line");
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    field.harness.press_key_with(Key::End, shift);
    field.harness.settle();
    let range = field.selection.get();
    assert_eq!((range.anchor, range.caret), (0, 8));
}

#[test]
fn a_finger_that_moves_over_the_gutter_scrolls_the_area() {
    let presses = Rc::new(RefCell::new(0));
    let kept = presses.clone();
    let mut field = Field::new(&"line\n".repeat(60), |area| {
        area.gutter(striped(50.0).on_press(move |_, _| {
            *kept.borrow_mut() += 1;
            Handled::Yes
        }))
    });
    let before = field.line("line").y0;
    let at = |y| Point {
        x: FIELD.x0 + 10.0,
        y,
    };
    field.harness.touch_down(1, at(130.0));
    for y in [120.0, 105.0, 90.0, 75.0] {
        field.harness.advance(std::time::Duration::from_millis(16));
        field.harness.touch_move(1, at(y));
    }
    field.harness.touch_up(1, at(75.0));
    field.harness.settle();
    assert!(field.line("line").y0 < before - 30.0);
    assert_eq!(*presses.borrow(), 0);
    assert_eq!(field.caret_at(), 0);
}

#[test]
fn a_finger_that_rests_on_the_gutter_selects_as_beside_it() {
    use smudge_core::input::TextTouch;

    let rest = |answer| {
        let (mut field, presses) = pressed(answer);
        let line = field.line("two");
        let at = |y: f32| Point {
            x: FIELD.x0 + 5.0,
            y: y + 3.0,
        };
        field.harness.touch_down(1, at(line.y0));
        field.harness.advance(std::time::Duration::from_millis(600));
        field.harness.settle();
        let third = field.line("three").y0;
        for y in [line.y0 + 6.0, line.y0 + 12.0, third] {
            field.harness.advance(std::time::Duration::from_millis(16));
            field.harness.touch_move(1, at(y));
        }
        field.harness.touch_up(1, at(third));
        field.harness.settle();
        assert_eq!(presses.borrow().len(), 1);
        assert_ne!(field.harness.app().text_touch(), TextTouch::Drags);
        let range = field.selection.get().range();
        (range.start, range.end)
    };
    assert_eq!(rest(Handled::Yes), (0, 0));
    assert_eq!(rest(Handled::No).0, 4, "the drag goes on from there");
}
