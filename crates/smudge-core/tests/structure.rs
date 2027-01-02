//! Selectors that ask where an element stands, what it holds and what it is not.

use smudge_core::element::{AnyElement, Element, IntoElement, for_each, show};
use smudge_core::geometry::Point;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 128, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn row() -> Element<Panel> {
    panel().width(px(20.0)).height(px(20.0)).style_name("row")
}

fn styled(css: &str, view: impl Fn() -> AnyElement + 'static) -> Harness {
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().child(panel().style_name("list").child(view()))
    });
    let sheet = Stylesheet::parse("structure.css", css);
    assert_eq!(sheet.diagnostics(), [], "{css}");
    harness.app().add_stylesheet(sheet);
    harness.frame();
    harness
}

/// The colors of the rows, which stand side by side.
fn rows(harness: &mut Harness, count: u32) -> Vec<[u8; 4]> {
    harness.frame();
    let middle = |index| harness.pixel(index * 20 + 10, 10).expect("on the surface");
    (0..count).map(middle).collect()
}

const ENDS: &str = "row { background: blue; }
    row:first-child { background: red; }
    row:last-child { background: green; }";

#[test]
fn the_ends_of_a_list_follow_its_rows() {
    let items = RwSignal::new(vec![1, 2, 3]);
    let shown = items.clone();
    let mut harness = styled(ENDS, move || {
        let shown = shown.clone();
        for_each(move || shown.get(), |item: &i32| *item, |_| row()).into_any()
    });
    assert_eq!(rows(&mut harness, 3), [RED, BLUE, GREEN]);
    items.set(vec![1, 2, 3, 4]);
    assert_eq!(rows(&mut harness, 4), [RED, BLUE, BLUE, GREEN], "one more");
    items.set(vec![4, 3, 2, 1]);
    assert_eq!(rows(&mut harness, 4), [RED, BLUE, BLUE, GREEN], "reversed");
    items.set(vec![3, 2]);
    assert_eq!(rows(&mut harness, 2), [RED, GREEN], "both ends went");
    items.set(vec![2]);
    assert_eq!(rows(&mut harness, 1), [GREEN], "the only row is both");
    items.set(vec![9, 2]);
    assert_eq!(rows(&mut harness, 2), [RED, GREEN], "one before");
}

#[test]
fn a_slot_without_a_name_is_no_child_of_its_own() {
    let on = RwSignal::new(false);
    let shown = on.clone();
    let mut harness = styled(ENDS, move || {
        let (first, middle) = (shown.clone(), shown.clone());
        panel()
            .child(show(move || first.get(), row))
            .child(row())
            .child(show(move || middle.get(), row))
            .child(row())
            .into_any()
    });
    assert_eq!(rows(&mut harness, 2), [RED, GREEN], "empty slots");
    on.set(true);
    assert_eq!(rows(&mut harness, 4), [RED, BLUE, BLUE, GREEN]);
    on.set(false);
    assert_eq!(rows(&mut harness, 2), [RED, GREEN]);
}

#[test]
fn a_slot_with_a_class_holds_children_of_its_own() {
    let mut harness = styled(ENDS, || {
        panel()
            .child(row())
            .child(for_each(|| vec![1, 2], |item: &i32| *item, |_| row()).class("rows"))
            .into_any()
    });
    assert_eq!(rows(&mut harness, 3), [RED, RED, GREEN]);
}

#[test]
fn a_sheet_that_arrives_later_finds_the_ends() {
    let css = RwSignal::new(String::from("row { background: blue; }"));
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(panel().child(row()).child(row()).child(row()))
    });
    let read = css.clone();
    harness
        .app()
        .bind_stylesheet(move || Stylesheet::parse("later.css", &read.get()));
    assert_eq!(rows(&mut harness, 3), [BLUE, BLUE, BLUE]);
    css.set(ENDS.into());
    assert_eq!(rows(&mut harness, 3), [RED, BLUE, GREEN]);
}

#[test]
fn what_stands_in_the_first_row_follows_when_another_becomes_first() {
    let items = RwSignal::new(vec![1, 2]);
    let shown = items.clone();
    let css = "row mark { background: blue; } row:first-child mark { background: red; }";
    let mut harness = styled(css, move || {
        let shown = shown.clone();
        let mark = || panel().style_name("mark").width(px(20.0)).height(px(20.0));
        for_each(
            move || shown.get(),
            |item: &i32| *item,
            move |_| row().child(mark()),
        )
        .into_any()
    });
    assert_eq!(rows(&mut harness, 2), [RED, BLUE]);
    items.set(vec![2]);
    assert_eq!(rows(&mut harness, 1), [RED]);
}

#[test]
fn not_leaves_out_classes_names_and_places() {
    let chosen = RwSignal::new(false);
    let on = chosen.clone();
    let mut harness = styled(
        "row { background: blue; }
         list :not(.plain, panel, :last-child) { background: red; }
         list:not(.off) row.plain { background: green; }",
        move || {
            let on = on.clone();
            panel()
                .style_name("panel")
                .child(row().class("plain"))
                .child(row().class_if("plain", move || on.get()))
                .child(row())
                .into_any()
        },
    );
    assert_eq!(rows(&mut harness, 3), [GREEN, RED, BLUE]);
    chosen.set(true);
    assert_eq!(rows(&mut harness, 3), [GREEN, GREEN, BLUE]);
}

#[test]
fn a_state_in_not_counts_while_the_element_is_without_it() {
    let off = RwSignal::new(false);
    let disabled = off.clone();
    let mut harness = styled(
        "row { background: blue; }
         row:not(:hover, :disabled) { background: red; }
         list:not(:hover) tail { background: green; }",
        move || {
            let disabled = disabled.clone();
            panel()
                .child(row().disabled(move || disabled.get()))
                .child(panel().style_name("tail").width(px(20.0)).height(px(20.0)))
                .into_any()
        },
    );
    assert_eq!(rows(&mut harness, 2), [RED, GREEN]);
    harness.move_to(Point { x: 10.0, y: 10.0 });
    let under = rows(&mut harness, 2);
    assert_eq!(under[0], BLUE);
    assert_ne!(under[1], GREEN);
    harness.move_to(Point { x: 190.0, y: 190.0 });
    assert_eq!(rows(&mut harness, 2), [RED, GREEN]);
    off.set(true);
    assert_eq!(rows(&mut harness, 1), [BLUE]);
}

#[test]
fn focus_within_follows_the_focus_through_the_elements_around_it() {
    let shown = RwSignal::new(true);
    let open = shown.clone();
    let mut harness = styled(
        "row { background: blue; } row:focus-within { background: red; }
         row:focus-within mark { background: green; }",
        move || {
            let open = open.clone();
            let field = || {
                let mark = panel().style_name("mark").width(px(4.0)).height(px(4.0));
                row().child(
                    panel()
                        .width(px(10.0))
                        .height(px(5.0))
                        .focusable()
                        .child(mark),
                )
            };
            panel()
                .child(field())
                .child(show(move || open.get(), field))
                .into_any()
        },
    );
    let mark = |harness: &Harness, index: u32| harness.pixel(index * 20 + 2, 2);
    assert_eq!(rows(&mut harness, 2), [BLUE, BLUE]);
    for (index, expected) in [(0, [RED, BLUE]), (1, [BLUE, RED])] {
        let position = Point {
            x: index as f32 * 20.0 + 7.0,
            y: 2.0,
        };
        harness.click(position);
        assert_eq!(rows(&mut harness, 2), expected);
        assert_eq!(mark(&harness, index), Some(GREEN));
        assert_ne!(mark(&harness, 1 - index), Some(GREEN));
    }
    shown.set(false);
    assert_eq!(rows(&mut harness, 1), [BLUE], "the focus went with its row");
}
