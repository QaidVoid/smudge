//! A table that is only read: no selection, rows of the height the app sets,
//! and where Tab enters.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{Handled, InputEvent, Key, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Align, lh, px};
use smudge_core::text::TextScale;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{TextSystem, label};
use smudge_widgets::{Column, TableView, scroll, table};

const ROWS: u64 = 1000;

struct Window {
    harness: Harness,
    selection: RwSignal<HashSet<u64>>,
    /// How often Space reached the handler around the table.
    spaces: Rc<Cell<u32>>,
}

/// A window of 300 by 260 with a table of 1,000 rows, 228 tall, so its body is
/// 200 tall, after `change`.
fn window(change: fn(TableView<u64>) -> TableView<u64>) -> Window {
    TextSystem::bundled_only().install();
    let spaces = Rc::new(Cell::new(0));
    let counted = Rc::clone(&spaces);
    let stash = Rc::new(RefCell::new(None));
    let stashed = Rc::clone(&stash);
    let rows: Rc<[u64]> = (0..ROWS).collect();
    let mut harness = Harness::new(300.0, 260.0, 1.0, move || {
        let (rows, counted) = (Rc::clone(&rows), Rc::clone(&counted));
        let view = table(
            [
                Column::new("Night", 180.0, 80.0, Align::Start, true),
                Column::new("Slept", 80.0, 40.0, Align::End, false),
            ],
            move || Rc::clone(&rows),
            |row| *row,
            |row, column| label(format!("{row}.{column}")),
        )
        .width(px(300.0))
        .height(px(228.0));
        let view = change(view);
        *stashed.borrow_mut() = Some(view.selection());
        panel()
            .on_unhandled_key(move |event| {
                if event.pressed && event.key == Key::Space {
                    counted.set(counted.get() + 1);
                    return Handled::Yes;
                }
                Handled::No
            })
            .child(view)
    });
    harness.settle();
    harness.move_to(Point { x: 100.0, y: 100.0 });
    let selection = stash.borrow_mut().take().expect("the table was built");
    Window {
        harness,
        selection,
        spaces,
    }
}

fn with_role(harness: &mut Harness, role: Role) -> Vec<SemanticsNode> {
    let nodes = harness.app().semantics_nodes().into_iter();
    nodes.filter(|node| node.role == role).collect()
}

/// The index of the row with the focus and its rectangle.
fn focused(harness: &mut Harness) -> Option<(usize, Rect)> {
    let row = with_role(harness, Role::Row)
        .into_iter()
        .find(|row| row.focused)?;
    Some((row.row_index.expect("a row has its index"), row.bounds))
}

fn click_row(harness: &mut Harness, index: usize, modifiers: Modifiers) {
    let row = with_role(harness, Role::Row)
        .into_iter()
        .find(|row| row.row_index == Some(index))
        .expect("the row is mounted");
    harness.event(InputEvent::ModifiersChanged(modifiers));
    harness.click(Point {
        x: 60.0,
        y: (row.bounds.y0 + row.bounds.y1) * 0.5,
    });
    harness.event(InputEvent::ModifiersChanged(Modifiers::default()));
    harness.settle();
}

fn wheel(harness: &mut Harness, down: f32) {
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: down },
    });
    harness.settle();
}

/// Takes the focus out of the table with a press below it.
fn leave(harness: &mut Harness) {
    harness.click(Point { x: 100.0, y: 250.0 });
    harness.settle();
    assert_eq!(focused(harness), None);
    harness.move_to(Point { x: 100.0, y: 100.0 });
}

#[test]
fn a_table_without_a_selection_marks_nothing() {
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    let mut window = window(|table| table.multiple(true).selectable(false));
    let harness = &mut window.harness;
    click_row(harness, 1, Modifiers::default());
    assert_eq!(focused(harness).map(|row| row.0), Some(1));
    click_row(harness, 4, shift);
    click_row(harness, 3, control);
    harness.press_key_with(Key::ArrowDown, shift);
    harness.settle();
    harness.press_key(Key::Space);
    harness.settle();

    assert_eq!(focused(harness).map(|row| row.0), Some(4));
    assert_eq!(window.spaces.get(), 1, "Space reaches the app");
    assert!(window.selection.read(HashSet::is_empty));
    for row in with_role(harness, Role::Row) {
        assert_eq!(row.selected, None, "row {:?}", row.row_index);
    }
}

#[test]
fn a_table_that_is_not_selectable_keeps_its_selection_signal() {
    let mut window = window(|table| {
        table.selection().set(HashSet::from([2]));
        table.selectable(false)
    });
    let harness = &mut window.harness;
    click_row(harness, 5, Modifiers::default());
    harness.press_key(Key::Space);
    harness.settle();
    assert_eq!(window.selection.read(Clone::clone), HashSet::from([2]));
    let mut rows = with_role(harness, Role::Row).into_iter();
    assert!(rows.all(|row| row.selected.is_none()));
}

#[test]
fn the_keys_and_the_counts_do_not_need_a_selection() {
    let walk = |change| {
        let mut window = window(change);
        let harness = &mut window.harness;
        harness.press_key(Key::Tab);
        harness.settle();
        let mut places = vec![focused(harness)];
        for key in [
            Key::ArrowDown,
            Key::PageDown,
            Key::PageDown,
            Key::ArrowUp,
            Key::PageUp,
            Key::End,
            Key::Home,
        ] {
            harness.press_key(key);
            harness.settle();
            let place = focused(harness).expect("a row has the focus");
            assert!(place.1.y0 >= 28.0 && place.1.y1 <= 228.0, "{place:?}");
            places.push(Some(place));
        }
        let table = with_role(harness, Role::Table).remove(0);
        let cells = with_role(harness, Role::Cell)
            .iter()
            .map(|cell| (cell.row_index, cell.column_index))
            .collect::<Vec<_>>();
        (places, table.row_count, table.column_count, cells)
    };
    assert_eq!(walk(|table| table), walk(|table| table.selectable(false)));
}

#[test]
fn the_rows_have_the_height_the_app_sets() {
    let mut window = window(|table| table.row_height(50.0));
    let harness = &mut window.harness;
    for (times, height) in [(1.0, 50.0), (2.0, 100.0), (0.5, 50.0)] {
        let scale = TextScale::sampled(TextScale::SAMPLED.map(|size| times * size));
        harness.app().set_text_scale(scale);
        harness.settle();
        let header = with_role(harness, Role::ColumnHeader)[0].bounds;
        assert_eq!(header.height(), if times == 2.0 { 56.0 } else { 28.0 });
        let rows = with_role(harness, Role::Row);
        assert!(rows.len() <= 14, "{} rows are mounted", rows.len());
        for (at, row) in rows.iter().enumerate() {
            let top = header.y1 + at as f32 * height;
            assert_eq!([row.bounds.y0, row.bounds.y1], [top, top + height]);
        }
    }
    harness.press_key(Key::Tab);
    harness.press_key(Key::PageDown);
    harness.settle();
    assert_eq!(focused(harness).map(|row| row.0), Some(4), "a page is four");
}

#[test]
fn a_row_height_that_is_no_height_changes_nothing() {
    for height in [0.0, -4.0, f32::NAN, f32::INFINITY] {
        TextSystem::bundled_only().install();
        let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
            let columns = [Column::new("Night", 180.0, 80.0, Align::Start, false)];
            let rows = || (0..9).collect::<Rc<[u64]>>();
            panel().child(
                table(columns, rows, |row| *row, |row, _| label(row.to_string()))
                    .row_height(height)
                    .height(px(200.0)),
            )
        });
        harness.settle();
        let row = with_role(&mut harness, Role::Row)[0].bounds;
        assert_eq!(row.height(), 28.0, "{height}");
    }
}

#[test]
fn tab_enters_at_the_first_row_that_shows() {
    let changes: [fn(TableView<u64>) -> TableView<u64>; 2] =
        [|table| table, |table| table.selectable(false)];
    for change in changes {
        let mut window = window(change);
        let harness = &mut window.harness;
        wheel(harness, 28.0 * 40.0);
        harness.press_key(Key::Tab);
        harness.settle();
        let (row, place) = focused(harness).expect("a row has the focus");
        assert_eq!((row, place.y0), (40, 28.0));
    }
}

#[test]
fn tab_comes_back_to_the_row_that_had_the_focus() {
    let mut window = window(|table| table.selectable(false));
    let harness = &mut window.harness;
    click_row(harness, 3, Modifiers::default());
    leave(harness);
    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(focused(harness).map(|row| row.0), Some(3));

    leave(harness);
    wheel(harness, 28.0 * 200.0);
    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(focused(harness).map(|row| row.0), Some(200), "far away");
}

#[test]
fn tab_reaches_a_table_below_the_edge_of_the_page() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(320.0, 640.0, 1.0, || {
        let rows: Rc<[u64]> = (0..ROWS).collect();
        let nights = table(
            [Column::new("Night", 180.0, 80.0, Align::Start, false)],
            move || Rc::clone(&rows),
            |row| *row,
            |row, _| label(row.to_string()),
        )
        .selectable(false)
        .height(px(240.0));
        scroll(
            panel()
                .column()
                .child(label("Sleep").focusable())
                .child(panel().height(lh(30.0)).shrink(0.0))
                .child(nights),
        )
        .height(px(640.0))
    });
    let twice = TextScale::sampled(TextScale::SAMPLED.map(|size| 2.0 * size));
    harness.app().set_text_scale(twice);
    harness.settle();
    let place = with_role(&mut harness, Role::Table)[0].bounds;
    assert!(
        place.y0 > 640.0,
        "the table starts out of view at {place:?}"
    );

    harness.press_key(Key::Tab);
    harness.press_key(Key::Tab);
    harness.settle();
    let (row, place) = focused(&mut harness).expect("a row has the focus");
    assert_eq!(row, 0);
    assert!(place.y0 >= 0.0 && place.y1 <= 640.0, "{place:?}");
    harness.assert_matches_full_repaint();
}

#[test]
fn only_a_header_that_sorts_offers_a_press() {
    let mut window = window(|table| table);
    let harness = &mut window.harness;
    let headers = with_role(harness, Role::ColumnHeader);
    let pressable = headers.iter().map(|header| header.pressable);
    assert_eq!(pressable.collect::<Vec<_>>(), [true, false]);

    let edge = Point {
        x: headers[1].bounds.x1 - 2.0,
        y: 14.0,
    };
    harness.button_down(edge);
    harness.move_to(Point { x: 278.0, ..edge });
    harness.button_up(Point { x: 278.0, ..edge });
    harness.settle();
    let resized = with_role(harness, Role::ColumnHeader)[1].bounds;
    assert_eq!(resized.width(), 100.0);
}

#[test]
fn a_table_has_the_name_the_app_gives_it() {
    let mut unnamed = window(|table| table);
    assert_eq!(with_role(&mut unnamed.harness, Role::Table)[0].label, None);
    let mut named = window(|table| table.accessible_label("Nights"));
    let table = with_role(&mut named.harness, Role::Table).remove(0);
    assert_eq!(table.label.as_deref(), Some("Nights"));
}
