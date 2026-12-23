//! Behavior tests for where the library's fields say their text is, as an
//! input method adapter places things beside it.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::editor::{EditorKey, EditorPhase, FocusedEditor, RangeRect};
use smudge_core::element::{AnyElement, IntoElement};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{InputEvent, Key};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{TextAffinity, TextOffset};
use smudge_core::style::WritingDirection::{LeftToRight as Ltr, RightToLeft as Rtl};
use smudge_core::style::{FontFamily, px};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{GenericFamily, TextAlign, TextInputExt, TextSystem, text_area, text_input};

struct Field {
    harness: Harness,
    value: RwSignal<String>,
}

impl Field {
    fn new(text: &str, build: impl FnOnce(RwSignal<String>) -> AnyElement) -> Field {
        let mut system = TextSystem::bundled_only();
        let names = system
            .register_font(
                include_bytes!("../../smudge-test/assets/fonts/SmudgeHebrewTest-Regular.ttf")
                    .as_slice(),
            )
            .expect("the Hebrew fixture registers");
        system
            .prefer_family(GenericFamily::SansSerif, &names[0])
            .expect("the registered family can be selected");
        system.install();
        let value = RwSignal::new(String::from(text));
        let bound = value.clone();
        let mut harness = Harness::new(200.0, 100.0, 1.0, move || {
            panel()
                .column()
                .font_family(FontFamily::SansSerif)
                .child(build(bound))
        });
        harness.frame();
        harness.click(Point { x: 5.0, y: 5.0 });
        harness.frame();
        Field { harness, value }
    }

    fn input(text: &str) -> Field {
        Field::new(text, |value| text_input(value).height(px(20.0)).into_any())
    }

    fn key(&mut self) -> EditorKey {
        let app = self.harness.app();
        app.editor_key(app.root_surface())
            .expect("the field has the focus")
    }

    fn read<R>(&mut self, read: impl FnOnce(FocusedEditor<'_>) -> R) -> R {
        let key = self.key();
        let view = self.harness.app().focused_editor(key);
        read(view.expect("the current key names the field"))
    }

    fn caret(&mut self, at: TextOffset) -> Rect {
        self.read(|view| view.caret_rect(at))
            .expect("the place is in the text")
    }

    fn rects(&mut self, range: Range<usize>) -> Vec<RangeRect> {
        self.read(|view| rects(&view, range))
    }

    fn select(&mut self, anchor: usize, cursor: usize) {
        let key = self.key();
        let mut edit = self.read(|view| view.span().edit());
        edit.selection = (anchor, cursor);
        self.harness.event(InputEvent::ImeEdit { key, edit });
        self.harness.frame();
    }

    /// Where the field paints its caret, inside containers that have
    /// scrolled by `scrolled`.
    fn painted_caret(&mut self, scrolled: Point) -> Rect {
        let frame = self.harness.app().frame();
        let mut carets = frame.list.items().iter().filter_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect { rect, .. }) if close(rect.width(), 1.0) => {
                Some(*rect)
            }
            _ => None,
        });
        let caret = carets
            .next_back()
            .expect("the focused field paints its caret");
        caret.translated(Point {
            x: -scrolled.x,
            y: -scrolled.y,
        })
    }

    /// Where the field paints its selection, with what touches in a line as
    /// one.
    fn painted_selection(&mut self) -> Vec<Rect> {
        let frame = self.harness.app().frame();
        let mut rects: Vec<Rect> = Vec::new();
        for item in frame.list.items() {
            let DisplayItem::Op(PaintOp::FillRect { rect, .. }) = item else {
                continue;
            };
            if close(rect.width(), 1.0) {
                continue;
            }
            match rects.last_mut() {
                Some(last) if close(last.y0, rect.y0) && close(last.x1, rect.x0) => {
                    last.x1 = rect.x1;
                }
                _ => rects.push(*rect),
            }
        }
        rects
    }

    fn assert_every_place_is_found_again(&mut self) {
        let text = self.value.get();
        for (byte, _) in text.char_indices().chain([(text.len(), ' ')]) {
            let caret = self.caret(before(byte));
            let found = self.read(|view| view.offset_at(middle(caret)));
            assert_eq!(found.map(|at| at.byte), Some(byte), "in {text:?}");
        }
    }
}

fn rects(view: &FocusedEditor<'_>, range: Range<usize>) -> Vec<RangeRect> {
    let mut rects = vec![RangeRect::new(Rect::default(), Ltr)];
    view.range_rects(range, &mut rects);
    rects
}

fn before(byte: usize) -> TextOffset {
    TextOffset {
        byte,
        affinity: TextAffinity::Downstream,
    }
}

fn after(byte: usize) -> TextOffset {
    TextOffset {
        byte,
        affinity: TextAffinity::Upstream,
    }
}

fn middle(rect: Rect) -> Point {
    Point {
        x: (rect.x0 + rect.x1) / 2.0,
        y: (rect.y0 + rect.y1) / 2.0,
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn assert_same_place(a: Rect, b: Rect) {
    let same = close(a.x0, b.x0) && close(a.y0, b.y0) && close(a.x1, b.x1) && close(a.y1, b.y1);
    assert!(same, "{a:?} is not {b:?}");
}

#[test]
fn a_range_has_a_rectangle_for_each_direction_its_text_runs_in() {
    let mut field = Field::input("ab שלום cd");
    let whole = field.rects(0..field.value.get().len());
    let directions: Vec<_> = whole.iter().map(|piece| piece.direction).collect();
    assert_eq!(directions, [Ltr, Rtl, Ltr]);
    let starts: Vec<_> = whole.iter().map(|piece| piece.contains_start).collect();
    let ends: Vec<_> = whole.iter().map(|piece| piece.contains_end).collect();
    assert_eq!(starts, [true, false, false]);
    assert_eq!(ends, [false, false, true]);
    assert!(close(whole[0].rect.x1, whole[1].rect.x0));
    assert!(close(whole[1].rect.x1, whole[2].rect.x0));

    let run = whole[1].rect;
    let first = field.rects(3..5);
    let [first] = first.as_slice() else {
        panic!("one letter has one rectangle");
    };
    assert_eq!(first.direction, Rtl);
    assert!(first.contains_start && first.contains_end);
    assert!(close(first.rect.x1, run.x1), "the run starts at its right");
    assert!(first.rect.x0 > run.x0);
}

#[test]
fn a_caret_between_two_directions_has_a_place_on_each_side() {
    let mut field = Field::input("ab שלום cd");
    let run = field.rects(3..11)[0].rect;
    assert!(close(field.caret(after(3)).x0, run.x0));
    assert!(close(field.caret(before(3)).x0, run.x1));
    assert!(close(field.caret(after(11)).x0, run.x0));
    assert!(close(field.caret(before(11)).x0, run.x1));
}

#[test]
fn a_wrapped_line_has_a_caret_on_each_side_of_the_wrap_and_a_rectangle_each() {
    let text = "aaaa bbbb cccc dddd";
    let mut field = Field::new(text, |value| {
        text_area(value).width(px(60.0)).height(px(90.0)).into_any()
    });
    let wrap = (1..text.len())
        .find(|&byte| field.caret(after(byte)).y0 < field.caret(before(byte)).y0)
        .expect("the text wraps");
    let (above, below) = (field.caret(after(wrap)), field.caret(before(wrap)));
    assert!(above.x0 > below.x0);
    assert!(close(below.x0, 0.0));

    let across = field.rects(wrap - 2..wrap + 2);
    let [upper, lower] = across.as_slice() else {
        panic!("each line has one rectangle, not {across:?}");
    };
    assert!(close(upper.rect.y0, above.y0) && close(lower.rect.y0, below.y0));
    assert!(upper.contains_start && !upper.contains_end);
    assert!(!lower.contains_start && lower.contains_end);
    assert!(close(upper.rect.x1, above.x0) && close(lower.rect.x0, 0.0));
}

#[test]
fn the_caret_names_its_side_of_a_wrap() {
    let mut field = Field::new("aaaa bbbb cccc dddd", |value| {
        text_area(value).width(px(60.0)).height(px(90.0)).into_any()
    });
    let caret = |field: &mut Field| {
        let caret = field.read(|view| view.caret());
        let rect = field.caret(caret);
        assert_same_place(rect, field.painted_caret(Point::default()));
        (caret, rect)
    };
    field.select(0, 0);
    field.harness.press_key(Key::End);
    let (above, upper) = caret(&mut field);
    field.select(0, 0);
    field.select(above.byte, above.byte);
    let (below, lower) = caret(&mut field);
    assert_eq!((above, below), (after(above.byte), before(above.byte)));
    assert!(upper.y0 < lower.y0 && upper.x0 > lower.x0);
}

#[test]
fn an_empty_line_in_a_range_has_a_rectangle() {
    let mut field = Field::new("a\n\nb", |value| {
        text_area(value).height(px(90.0)).into_any()
    });
    let lines = field.rects(0..4);
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(|line| line.rect.width() > 0.0));
    assert!(lines[0].contains_start && lines[2].contains_end);
    let empty = field.rects(2..3);
    assert_eq!(empty.len(), 1);
    assert!(empty[0].contains_start && empty[0].contains_end);
    assert_eq!(empty[0].rect, lines[1].rect);
}

#[test]
fn a_separator_in_a_line_has_the_area_its_selection_paints() {
    for (text, direction, ranges) in [
        ("ab\u{2028}cd", Ltr, vec![2..5, 0..5, 0..7]),
        ("אב\u{2028}גד", Ltr, vec![4..7, 7..11]),
        ("אב\u{2028}גד", Rtl, vec![4..7, 0..7, 0..11]),
    ] {
        let mut field = Field::new(text, |value| {
            text_area(value)
                .height(px(80.0))
                .writing_direction(direction)
                .into_any()
        });
        for range in ranges {
            field.select(range.start, range.end);
            let painted = field.painted_selection();
            let told: Vec<_> = field
                .rects(range.clone())
                .iter()
                .map(|piece| piece.rect)
                .collect();
            assert_eq!(told.len(), painted.len(), "{range:?} in {text:?}");
            for (told, painted) in told.iter().zip(painted) {
                assert_same_place(*told, painted);
            }
        }
    }
}

#[test]
fn a_preedit_is_no_part_of_a_range() {
    let mut field = Field::input("ab");
    field.select(1, 1);
    let plain = field.rects(0..2);
    field.harness.event(InputEvent::ImePreedit {
        text: "wide".into(),
        cursor: Some((4, 4)),
    });
    field.harness.frame();
    let caret = field.painted_caret(Point::default());
    let after = field.rects(1..2);
    assert_eq!(after.len(), 1);
    assert!(close(after[0].rect.x0, caret.x0), "after the preedit");
    assert!(after[0].contains_start && after[0].contains_end);

    let both = field.rects(0..2);
    assert_eq!(both.len(), 2);
    assert_same_place(both[1].rect, after[0].rect);
    let width: f32 = both.iter().map(|piece| piece.rect.width()).sum();
    assert!(close(width, plain[0].rect.width()));
    let flags: Vec<_> = both
        .iter()
        .map(|piece| (piece.contains_start, piece.contains_end))
        .collect();
    assert_eq!(flags, [(true, false), (false, true)]);
}

#[test]
fn a_place_is_found_again_from_its_caret() {
    Field::input("plain é日 text").assert_every_place_is_found_again();
    Field::input("").assert_every_place_is_found_again();
    Field::input("a text that is much wider than the field it is written in")
        .assert_every_place_is_found_again();
    Field::new("centered", |value| {
        text_input(value)
            .text_align(TextAlign::Center)
            .height(px(40.0))
            .into_any()
    })
    .assert_every_place_is_found_again();
    Field::new("password é", |value| {
        text_input(value).password(true).height(px(20.0)).into_any()
    })
    .assert_every_place_is_found_again();
    Field::new("one\ntwo\n\nthree\nfour\nfive\nsix", |value| {
        text_area(value).height(px(40.0)).into_any()
    })
    .assert_every_place_is_found_again();
    Field::new("שלום", |value| {
        text_input(value)
            .writing_direction(Rtl)
            .height(px(20.0))
            .into_any()
    })
    .assert_every_place_is_found_again();
}

#[test]
fn the_caret_is_where_the_field_paints_it_after_every_scroll() {
    let scrolled = RwSignal::new(Point::default());
    let offset = scrolled.clone();
    let text = "one\ntwo\nthree\nfour\nfive\nsix";
    let mut field = Field::new(text, move |value| {
        panel()
            .column()
            .height(px(100.0))
            .scroll_offset(move || offset.get())
            .child(
                panel()
                    .column()
                    .height(px(400.0))
                    .child(text_area(value).padding(px(4.0)).height(px(48.0))),
            )
            .into_any()
    });
    let on_surface = |field: &mut Field| {
        field.read(|view| {
            let cursor = view.span().selection().1;
            let caret = view.caret_rect(before(cursor)).expect("the caret is there");
            view.to_surface().map_rect(caret)
        })
    };
    let matches = |field: &mut Field| {
        let caret = on_surface(field);
        assert_same_place(caret, field.painted_caret(scrolled.get()));
        caret
    };
    field.select(0, 0);
    let top = matches(&mut field);
    field.select(text.len(), text.len());
    let bottom = matches(&mut field);
    assert!(bottom.y1 <= 52.0, "the area scrolled to its caret");
    let first = field.caret(before(0));
    assert!(first.y0 < 0.0, "the first line is above the area");

    field.harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: -20.0 },
    });
    assert!(close(field.caret(before(0)).y0, first.y0 + 20.0));
    field.harness.frame();
    matches(&mut field);

    scrolled.set(Point { x: 0.0, y: 30.0 });
    field.harness.frame();
    field.select(0, 0);
    assert!(close(matches(&mut field).y0, top.y0 - 30.0));
}

#[test]
fn the_caret_is_where_an_aligned_field_paints_it() {
    let aligned = [
        (Ltr, TextAlign::Start),
        (Ltr, TextAlign::Center),
        (Ltr, TextAlign::End),
        (Rtl, TextAlign::Start),
        (Rtl, TextAlign::Center),
        (Rtl, TextAlign::End),
    ];
    let wide = "שלום abc ".repeat(8);
    for (direction, align) in aligned {
        for text in ["", "abc", "שלום", "שלום abc", wide.trim_end()] {
            let mut field = Field::new(text, |value| {
                text_input(value)
                    .writing_direction(direction)
                    .text_align(align)
                    .height(px(30.0))
                    .into_any()
            });
            for byte in [0, text.len()] {
                field.select(byte, byte);
                let caret = field.read(|view| {
                    let caret = view.caret_rect(before(byte)).expect("the caret is there");
                    view.to_surface().map_rect(caret)
                });
                assert_same_place(caret, field.painted_caret(Point::default()));
            }
        }
    }
}

#[test]
fn a_change_shows_the_old_and_the_new_geometry_with_the_old_and_the_new_text() {
    let (outer, inner) = (
        RwSignal::new(Point { x: 0.0, y: 6.0 }),
        RwSignal::new(Point { x: 3.0, y: 9.0 }),
    );
    let mut field = Field::new("before", move |value| {
        panel()
            .column()
            .height(px(100.0))
            .scroll_offset(move || outer.get())
            .child(
                panel()
                    .column()
                    .height(px(300.0))
                    .scroll_offset(move || inner.get())
                    .child(
                        panel()
                            .column()
                            .height(px(600.0))
                            .child(text_input(value).padding(px(8.0)).height(px(40.0))),
                    ),
            )
            .into_any()
    });
    let end = field.value.get().len();
    field.select(end, end);
    let show = |view: &FocusedEditor<'_>| {
        let len = view.span().len();
        let caret = view.caret_rect(after(len)).expect("the caret is there");
        (view.text(0..len), view.to_surface().map_rect(caret))
    };
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    field.harness.app().set_editor_observer(move |event| {
        log.borrow_mut().push((event.phase, show(&event.editor)));
    });

    let old = field.read(|view| show(&view));
    field.value.set("and after".into());
    field.harness.frame();
    let new = field.read(|view| show(&view));
    assert_eq!(
        (old.0.as_deref(), new.0.as_deref()),
        (Some("before"), Some("and after"))
    );
    assert!(new.1.x0 > old.1.x0);
    assert_eq!(
        *seen.borrow(),
        [(EditorPhase::Will, old), (EditorPhase::Did, new.clone())]
    );
    assert_same_place(new.1, field.painted_caret(Point { x: 3.0, y: 15.0 }));

    let found = field.read(|view| {
        let point = view.to_surface().inverse_point(middle(new.1));
        view.offset_at(point.expect("a translation has an inverse"))
    });
    assert_eq!(found.map(|at| at.byte), Some("and after".len()));
}

#[test]
fn a_password_has_places_and_no_text_masked_and_revealed() {
    let masked = RwSignal::new(true);
    let toggle = masked.clone();
    let mut field = Field::new("é日x", move |value| {
        text_input(value)
            .password(move || toggle.get())
            .height(px(20.0))
            .into_any()
    });
    for shown in [false, true] {
        masked.set(!shown);
        field.harness.frame();
        let end = field.value.get().len();
        assert_eq!(field.read(|view| view.text(0..end)), None);
        let xs = [0, 2, 5, 6].map(|byte| field.caret(before(byte)).x0);
        assert!(xs.is_sorted_by(|a, b| a < b), "{xs:?}");
        let cover = field.rects(0..end);
        assert_eq!(cover.len(), 1);
        assert!(close(cover[0].rect.x0, xs[0]) && close(cover[0].rect.x1, xs[3]));
    }
}

#[test]
fn a_part_of_what_a_bullet_stands_for_has_the_whole_bullet() {
    let mut field = Field::new("ae\u{301}b", |value| {
        text_input(value).password(true).height(px(20.0)).into_any()
    });
    let bullet = field.rects(1..4);
    assert_eq!(bullet.len(), 1);
    assert_eq!(field.rects(1..2), bullet);
    assert_eq!(field.rects(2..4), bullet);
}

#[test]
fn what_is_no_place_in_the_text_has_no_geometry() {
    let mut field = Field::input("aéb");
    field.read(|view| {
        assert_eq!(view.caret_rect(before(2)), None);
        assert_eq!(view.caret_rect(before(9)), None);
        for range in [1..1, 1..2, 0..9, Range { start: 3, end: 1 }] {
            assert_eq!(rects(&view, range), []);
        }
        let x = f32::NAN;
        assert_eq!(view.offset_at(Point { x, y: 0.0 }), None);
        let far = view.offset_at(Point { x: 1e9, y: -1e9 });
        assert_eq!(far.map(|at| at.byte), Some(4));
    });
}

/// Where the handles touch the text, from left to right.
fn tips(harness: &mut Harness) -> Vec<Point> {
    let mut tips = Vec::new();
    harness.app().visit_nodes(|_, name, rect| {
        if name.ends_with("Knob") && !rect.is_empty() {
            tips.push(Point {
                x: middle(rect).x,
                y: rect.y0,
            });
        }
    });
    tips.sort_by(|a, b| a.x.total_cmp(&b.x));
    tips
}

/// A handle hangs from a whole pixel, and a caret in right-to-left text
/// stands one pixel before its place.
fn hangs_from(tip: Point, caret: Rect) {
    let (x, y) = (tip.x - caret.x0, tip.y - caret.y1);
    assert!(x.abs() <= 1.5 && y.abs() <= 1.0, "{tip:?} is not {caret:?}");
}

#[test]
fn the_handles_of_a_finger_hang_from_the_carets_an_input_method_is_told() {
    for text in ["aaaa bbbb cccc dddd", "abc שלום עולם def"] {
        let mut field = Field::new(text, |value| {
            text_area(value).width(px(60.0)).height(px(90.0)).into_any()
        });
        let mut wrapped = false;
        for (byte, _) in text.char_indices() {
            for at in [before(byte), after(byte)] {
                let (caret, visible) = (field.caret(at), field.read(|view| view.visible()));
                let origin = field.read(|view| view.to_surface().map_point(Point::default()));
                let mut point = middle(caret);
                point.x = point.x.clamp(visible.x0 + 1.0, visible.x1 - 1.0);
                let point =
                    middle(Rect::new(point.x, point.y, point.x, point.y).translated(origin));
                field.harness.advance(Duration::from_secs(1));
                field.harness.touch_down(1, point);
                field.harness.touch_up(1, point);
                field.harness.settle();
                let (told, stands) =
                    field.read(|view| (view.caret(), view.caret_rect(view.caret())));
                let stands = stands.expect("the caret has a place");
                wrapped |= told.affinity == TextAffinity::Upstream;
                assert!(!visible.intersect(stands).is_empty());
                let tips = tips(&mut field.harness);
                let [tip] = tips.as_slice() else {
                    panic!("a tap at {point:?} leaves one handle, not {tips:?}");
                };
                hangs_from(*tip, stands.translated(origin));
            }
        }
        assert!(wrapped, "a tap at the end of a line stays on it");
    }
}

#[test]
fn the_handles_of_a_selection_hang_from_the_ends_of_its_rectangles() {
    let mut field = Field::input("ab brave cd");
    let origin = field.read(|view| view.to_surface().map_point(Point::default()));
    let word = middle(field.caret(before(5)).translated(origin));
    field.harness.touch_down(1, word);
    field.harness.advance(Duration::from_millis(500));
    field.harness.settle();
    field.harness.touch_up(1, word);
    field.harness.settle();
    assert_eq!(field.read(|view| view.span().selection()), (3, 8));
    let tips = tips(&mut field.harness);
    let [first, last] = tips.as_slice() else {
        panic!("a selection has two handles, not {tips:?}");
    };
    hangs_from(*first, field.caret(before(3)).translated(origin));
    hangs_from(*last, field.caret(after(8)).translated(origin));
}
