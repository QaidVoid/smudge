//! What a table does as the list of a dialog: a row that opens on Enter and on
//! a double click, a column that fills the table, a header that is not there,
//! and arrow keys that select.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::Element;
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::input::{Handled, Key, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Align, pct, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;
use smudge_text::{TextSystem, label};
use smudge_widgets::{Column, TableView, table};

/// The rows that were opened, in their order.
type Opened = RwSignal<Vec<u64>>;

fn columns() -> [Column; 2] {
    [
        Column::new("Name", 80.0, 60.0, Align::Start, true).fill(),
        Column::new("Size", 80.0, 40.0, Align::Start, false),
    ]
}

/// Shows a table of 200 rows that `change` finished in a window of 300 by 220.
fn window(
    columns: [Column; 2],
    change: impl Fn(TableView<u64>) -> TableView<u64> + 'static,
) -> Harness {
    TextSystem::bundled_only().install();
    let columns = RefCell::new(Some(columns));
    let mut harness = Harness::new(300.0, 220.0, 1.0, move || {
        let columns = columns.take().expect("the window is built once");
        let view = table(
            columns,
            || Rc::from((0..200u64).collect::<Vec<_>>()),
            |row| *row,
            |row, column| label(format!("{} {row}", ["Item", "Size"][column])),
        );
        let shown: Element<Panel> = panel().width(pct(100.0)).height(pct(100.0));
        shown.child(change(view).width(pct(100.0)).height(px(200.0)))
    });
    harness.settle();
    harness
}

fn opening(opened: &Opened) -> impl Fn(TableView<u64>) -> TableView<u64> + 'static {
    let opened = opened.clone();
    move |view| {
        let opened = opened.clone();
        view.on_activate(move |row| opened.update(|all| all.push(*row)))
    }
}

fn all(harness: &mut Harness, role: Role) -> Vec<SemanticsNode> {
    let nodes = harness.app().semantics_nodes();
    nodes.into_iter().filter(|node| node.role == role).collect()
}

/// Returns a place on the text of `row`.
fn row_at(harness: &mut Harness, row: u64) -> Point {
    let bounds = bounds(harness, &format!("text:Item {row}"));
    Point {
        x: bounds.x0 + 5.0,
        y: (bounds.y0 + bounds.y1) / 2.0,
    }
}

fn bounds(harness: &mut Harness, selector: &str) -> Rect {
    let found = harness.find(selector).expect(selector);
    let nodes = harness.app().semantics_nodes();
    let node = nodes.iter().find(|node| node.id == found.node);
    node.expect(selector).bounds
}

/// Returns the first text below `node`.
fn text_of(nodes: &[SemanticsNode], node: &SemanticsNode) -> Option<String> {
    let mut below = nodes.iter().filter(|one| one.parent == Some(node.id));
    let own = node.value.clone();
    own.or_else(|| below.find_map(|below| text_of(nodes, below)))
}

/// Returns the texts of the rows that a screen reader hears as selected.
fn selected(harness: &mut Harness) -> Vec<String> {
    let nodes = harness.app().semantics_nodes();
    let rows = nodes.iter().filter(|node| node.selected == Some(true));
    rows.map(|row| text_of(&nodes, row).expect("a row has a text"))
        .collect()
}

#[test]
fn enter_opens_the_row_with_the_focus_once() {
    let opened = Opened::new(Vec::new());
    let mut harness = window(columns(), opening(&opened));
    harness.press_key(Key::Tab);
    harness.press_key(Key::ArrowDown);
    harness.settle();
    harness.press_key(Key::Enter);
    assert_eq!(opened.get(), [1]);
    assert_eq!(selected(&mut harness), ["Item 1"]);
    harness.press_key(Key::Space);
    assert_eq!(opened.get(), [1], "Space selects");
}

#[test]
fn enter_goes_on_where_nothing_opens() {
    let heard = RwSignal::new(0);
    let hears = heard.clone();
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(300.0, 220.0, 1.0, move || {
        let hears = hears.clone();
        let view = table(
            columns(),
            || Rc::from([0u64, 1]),
            |row| *row,
            |row, _| label(format!("Item {row}")),
        );
        panel()
            .on_unhandled_key(move |event| {
                if event.key == Key::Enter {
                    hears.update(|heard| *heard += 1);
                }
                Handled::Yes
            })
            .child(view.height(px(200.0)))
    });
    harness.settle();
    harness.press_key(Key::Tab);
    harness.press_key(Key::Enter);
    assert_eq!(heard.get(), 1);
}

#[test]
fn a_double_click_opens_its_row_and_two_slow_clicks_or_two_rows_do_not() {
    let opened = Opened::new(Vec::new());
    let mut harness = window(columns(), opening(&opened));
    let (second, third) = (row_at(&mut harness, 1), row_at(&mut harness, 2));
    harness.click(second);
    harness.advance(Duration::from_millis(600));
    harness.click(second);
    harness.click(third);
    assert_eq!(opened.get(), [] as [u64; 0]);
    harness.advance(Duration::from_millis(100));
    harness.click(third);
    assert_eq!(opened.get(), [2]);
    harness.click(third);
    assert_eq!(opened.get(), [2], "a third click begins anew");
    assert_eq!(selected(&mut harness), ["Item 2"]);
}

#[test]
fn a_press_without_a_pointer_selects_and_a_table_without_a_selection_opens() {
    let opened = Opened::new(Vec::new());
    let mut harness = window(columns(), opening(&opened));
    harness.press("text:Item 3").expect("a row takes a press");
    harness.settle();
    assert_eq!(selected(&mut harness), ["Item 3"]);
    assert_eq!(opened.get(), [] as [u64; 0]);

    let open = opening(&opened);
    let mut harness = window(columns(), move |view| open(view).selectable(false));
    harness.press("text:Item 3").expect("a row takes a press");
    assert_eq!(opened.get(), [3]);

    let mut harness = window(columns(), |view| view.selectable(false));
    assert!(harness.press("text:Item 3").is_err());

    let mut harness = window(columns(), |view| view.multiple(true));
    for row in ["text:Item 1", "text:Item 3", "text:Item 1", "text:Item 4"] {
        harness.press(row).expect("a row takes a press");
        harness.settle();
    }
    assert_eq!(selected(&mut harness), ["Item 3", "Item 4"]);
}

#[test]
fn the_keys_select_as_they_move_and_only_without_multiple() {
    let mut harness = window(columns(), |view| view);
    harness.press_key(Key::Tab);
    for (key, row) in [
        (Key::ArrowDown, "Item 1"),
        (Key::ArrowDown, "Item 2"),
        (Key::ArrowUp, "Item 1"),
        (Key::End, "Item 199"),
        (Key::Home, "Item 0"),
    ] {
        harness.press_key(key);
        harness.settle();
        assert_eq!(selected(&mut harness), [row]);
    }

    let mut harness = window(columns(), |view| view.multiple(true));
    harness.press_key(Key::Tab);
    harness.press_key(Key::ArrowDown);
    harness.settle();
    assert_eq!(selected(&mut harness), [] as [&str; 0]);
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::ArrowDown, shift);
    harness.settle();
    assert_eq!(selected(&mut harness), ["Item 1", "Item 2"]);
}

#[test]
fn a_column_fills_what_the_others_leave_until_a_drag_sets_it() {
    let widths = Rc::new(RefCell::new(None));
    let kept = Rc::clone(&widths);
    let mut harness = window(columns(), move |view| {
        kept.replace(Some(view.widths()));
        view
    });
    let headers = |harness: &mut Harness| {
        let headers = all(harness, Role::ColumnHeader);
        [headers[0].bounds, headers[1].bounds]
    };
    let [name, size] = headers(&mut harness);
    assert_eq!((name.x0, name.width()), (0.0, 220.0));
    assert_eq!((size.width(), size.x1), (80.0, 300.0));
    let cells = all(&mut harness, Role::Cell);
    assert_eq!((cells[0].bounds.x0, cells[0].bounds.x1), (0.0, 220.0));
    assert_eq!((cells[1].bounds.x0, cells[1].bounds.x1), (220.0, 300.0));

    harness.app().set_viewport(Size::new(400.0, 220.0), 1.0);
    harness.settle();
    assert_eq!(headers(&mut harness)[0].width(), 320.0);
    harness.app().set_viewport(Size::new(100.0, 220.0), 1.0);
    harness.settle();
    assert_eq!(
        headers(&mut harness)[0].width(),
        60.0,
        "never below its minimum"
    );
    harness.app().set_viewport(Size::new(300.0, 220.0), 1.0);
    harness.settle();

    let border = "table-header-cell { border-width: 0 10px 0 0; }";
    let sheet = Stylesheet::parse("border.css", border);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    harness.app().add_stylesheet(sheet);
    harness.settle();
    let edge = Point { x: 218.0, y: 14.0 };
    harness.button_down(edge);
    harness.move_to(Point { x: 188.0, ..edge });
    harness.button_up(Point { x: 188.0, ..edge });
    harness.settle();
    let [name, size] = headers(&mut harness);
    assert_eq!((name.width(), size.x0, size.x1), (190.0, 190.0, 270.0));
    let widths = widths.borrow().clone().expect("the table was built");
    assert_eq!(widths.get(), [190.0, 80.0]);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_header_that_does_not_show_takes_no_room_and_still_names_the_columns() {
    let mut shown = window(columns(), |view| view);
    let mut hidden = window(columns(), |view| view.header(false));
    let first = |harness: &mut Harness| all(harness, Role::Cell)[0].bounds.y0;
    assert_eq!((first(&mut shown), first(&mut hidden)), (28.0, 0.0));
    let nodes = hidden.app().semantics_nodes();
    let headers = nodes.iter().filter(|node| node.role == Role::ColumnHeader);
    let titles: Vec<_> = headers.filter_map(|node| text_of(&nodes, node)).collect();
    assert_eq!(titles, ["Name", "Size"]);
    hidden.press_key(Key::Tab);
    hidden.press_key(Key::ArrowDown);
    hidden.settle();
    assert_eq!(selected(&mut hidden), ["Item 1"]);
}
