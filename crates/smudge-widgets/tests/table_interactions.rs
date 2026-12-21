//! Whole-frame behavior of the table's interactions, driven through the
//! headless harness: the resize drag that clamps at the minimum, the sort
//! that cycles and reports its direction, the selection by pointer and by
//! key, the keyboard that moves the focus and reveals a row far down the
//! table, and the one Tab stop the rows collapse into.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use smudge_core::element::{self, show};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{Handled, InputEvent, Key, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode, SortDirection};
use smudge_core::style::{Align, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::ColorScheme;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{LabelExt, TextSystem, label, text_input};

use smudge_widgets::{Column, table};

/// The rows of the test table.
const ROWS: u64 = 100_000;

/// The signals of the table the window's build stashed, which the tests
/// read to hear what the user did to it.
#[derive(Clone)]
struct Signals {
    /// How wide every column is.
    widths: RwSignal<Vec<f32>>,
    /// Which column the user asked to sort by, and which way.
    sort: RwSignal<Option<(usize, SortDirection)>>,
    /// The keys of the selected rows.
    selection: RwSignal<HashSet<u64>>,
    /// The key of the row the focus sits on.
    focused: RwSignal<Option<u64>>,
}

/// A multiple-selection table of 100,000 rows in a window of 300 by 220,
/// settled, with its signals. The table is 200 tall, so the window keeps a
/// strip below it that a press can clear the focus with. The columns are
/// Name, 180 wide with a minimum of 80 and sortable, and Size, 80 wide
/// with a minimum of 40.
fn interactions_window() -> (Harness, Signals) {
    window_with_size_column(Column::new("Size", 80.0, 40.0, Align::Start, false))
}

fn window_with_size_column(size: Column) -> (Harness, Signals) {
    TextSystem::bundled_only().install();
    let rows: RwSignal<Rc<[u64]>> = RwSignal::new(Rc::from((0..ROWS).collect::<Vec<_>>()));
    let stash: Rc<RefCell<Option<Signals>>> = Rc::new(RefCell::new(None));
    let mut harness = Harness::new(300.0, 220.0, 1.0, {
        let rows = rows.clone();
        let stash = Rc::clone(&stash);
        move || {
            let view = table(
                [Column::new("Name", 180.0, 80.0, Align::Start, true), size],
                move || rows.get().clone(),
                |row| *row,
                |row, column_index| {
                    if column_index == 0 {
                        label(format!("Item {row}")).max_lines(Some(1))
                    } else {
                        label(format!("{row} kB"))
                    }
                },
            )
            .multiple(true)
            .width(px(300.0))
            .height(px(200.0));
            *stash.borrow_mut() = Some(Signals {
                widths: view.widths(),
                sort: view.sort(),
                selection: view.selection(),
                focused: view.focused(),
            });
            panel().width(px(300.0)).height(px(200.0)).child(view)
        }
    });
    harness.settle();
    harness.move_to(Point { x: 100.0, y: 100.0 });
    let signals = stash.borrow().clone().expect("the build stashed signals");
    (harness, signals)
}

/// A single-selection table of a hundred rows, settled, with its signals.
fn single_window() -> (Harness, Signals) {
    TextSystem::bundled_only().install();
    let rows: RwSignal<Rc<[u64]>> = RwSignal::new(Rc::from((0..100u64).collect::<Vec<_>>()));
    let stash: Rc<RefCell<Option<Signals>>> = Rc::new(RefCell::new(None));
    let mut harness = Harness::new(300.0, 220.0, 1.0, {
        let rows = rows.clone();
        let stash = Rc::clone(&stash);
        move || {
            let view = table(
                [Column::new("Name", 180.0, 80.0, Align::Start, false)],
                move || rows.get().clone(),
                |row| *row,
                |row, _| label(format!("Item {row}")).max_lines(Some(1)),
            )
            .width(px(300.0))
            .height(px(200.0));
            *stash.borrow_mut() = Some(Signals {
                widths: view.widths(),
                sort: view.sort(),
                selection: view.selection(),
                focused: view.focused(),
            });
            panel().width(px(300.0)).height(px(200.0)).child(view)
        }
    });
    harness.settle();
    harness.move_to(Point { x: 100.0, y: 100.0 });
    let signals = stash.borrow().clone().expect("the build stashed signals");
    (harness, signals)
}

/// The middle of the first cell of `node`, where these tests press rows.
fn middle(node: &SemanticsNode) -> Point {
    Point {
        x: node.bounds.x0 + 40.0,
        y: (node.bounds.y0 + node.bounds.y1) / 2.0,
    }
}

/// The bounds of the header cell of the first column.
fn first_header(harness: &mut Harness) -> Rect {
    with_role(harness, Role::ColumnHeader)[0].bounds
}

/// The projected nodes with `role`, in paint order.
fn with_role(harness: &mut Harness, role: Role) -> Vec<SemanticsNode> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.role == role)
        .collect()
}

/// The first cell's text of `row`, which names the row in these tests.
fn cell_text(nodes: &[SemanticsNode], row: &SemanticsNode) -> String {
    row.children
        .iter()
        .find_map(|&child| {
            let cell = nodes.iter().find(|node| node.id == child)?;
            cell.children.iter().find_map(|&grandchild| {
                nodes
                    .iter()
                    .find(|node| node.id == grandchild)
                    .and_then(|label| label.value.clone())
            })
        })
        .unwrap_or_else(|| panic!("the row of {:?} has a cell", row.id))
}

/// The names of the rows the table reports as selected, in the order they
/// are painted.
fn selected_names(harness: &mut Harness) -> Vec<String> {
    let nodes = harness.app().semantics_nodes();
    nodes
        .iter()
        .filter(|node| node.role == Role::Row && node.selected == Some(true))
        .map(|row| cell_text(&nodes, row))
        .collect()
}

/// The name of the row that holds the keyboard focus.
fn focused_row_name(harness: &mut Harness) -> Option<String> {
    let nodes = harness.app().semantics_nodes();
    nodes
        .iter()
        .find(|node| node.focused && node.role == Role::Row)
        .map(|row| cell_text(&nodes, row))
}

/// The names of the mounted rows, in the order they are painted.
fn row_names(harness: &mut Harness) -> Vec<String> {
    let nodes = harness.app().semantics_nodes();
    nodes
        .iter()
        .filter(|node| node.role == Role::Row)
        .map(|row| cell_text(&nodes, row))
        .collect()
}

/// Clears the focus, as a press on the strip below the table does.
fn clear_focus(harness: &mut Harness) {
    harness.click(Point { x: 290.0, y: 210.0 });
    harness.frame();
}

/// Injects `modifiers` into the window, so the next button events carry
/// them.
fn hold(harness: &mut Harness, modifiers: Modifiers) {
    harness.event(InputEvent::ModifiersChanged(modifiers));
}

/// The Shift key alone.
fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}

/// The modifiers of the platform's command key.
fn command() -> Modifiers {
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    let meta = Modifiers {
        meta: true,
        ..Modifiers::default()
    };
    if control.command() { control } else { meta }
}

/// Lets the modifiers go.
fn release_modifiers(harness: &mut Harness) {
    hold(harness, Modifiers::default());
}

type TableRows = RwSignal<Rc<[u64]>>;

fn restored_table<const N: usize>(
    columns: [Column; N],
    initial: Vec<f32>,
) -> (Harness, TableRows, RwSignal<Vec<f32>>) {
    TextSystem::bundled_only().install();
    let rows: TableRows = RwSignal::new(Rc::from([]));
    let stash = Rc::new(RefCell::new(None));
    let mut harness = Harness::new(300.0, 220.0, 1.0, {
        let rows = rows.clone();
        let stash = stash.clone();
        move || {
            let view = table(
                columns,
                move || rows.get(),
                |row| *row,
                |row, column| label(format!("{row} / {column}")),
            )
            .width(px(300.0))
            .height(px(200.0));
            let widths = view.widths();
            widths.set(initial);
            *stash.borrow_mut() = Some(widths);
            view
        }
    });
    harness.settle();
    let widths = stash.borrow_mut().take().expect("mounted table widths");
    (harness, rows, widths)
}

fn assert_column_layout(harness: &mut Harness, expected: &[f32]) {
    let headers = with_role(harness, Role::ColumnHeader);
    assert_eq!(headers.len(), expected.len());
    assert_eq!(
        headers
            .iter()
            .map(|header| header.bounds.width())
            .collect::<Vec<_>>(),
        expected
    );
    let mounted = with_role(harness, Role::Row).len();
    let cells = with_role(harness, Role::Cell);
    assert_eq!(cells.len(), mounted * expected.len());
    for cell in cells {
        let header = headers[cell.column_index.expect("projected column")].bounds;
        assert_eq!((cell.bounds.x0, cell.bounds.x1), (header.x0, header.x1));
    }
}

fn last_handle(harness: &mut Harness, rtl: bool) -> Point {
    let headers = with_role(harness, Role::ColumnHeader);
    let bounds = headers.last().expect("last column header").bounds;
    Point {
        x: if rtl {
            bounds.x0 + 2.0
        } else {
            bounds.x1 - 2.0
        },
        y: (bounds.y0 + bounds.y1) / 2.0,
    }
}

#[test]
fn restored_partial_widths_align_empty_and_newly_mounted_rows() {
    let columns = [
        Column::new("Name", 100.0, 50.0, Align::Start, false),
        Column::new("Size", 80.0, 30.0, Align::Start, false),
    ];
    let (mut harness, rows, widths) = restored_table(columns, vec![120.0]);
    assert_column_layout(&mut harness, &[120.0, 80.0]);
    assert_eq!(widths.get(), [120.0]);
    rows.set(Rc::from((0..10_000).collect::<Vec<_>>()));
    harness.settle();
    assert_column_layout(&mut harness, &[120.0, 80.0]);
    let at = Point { x: 80.0, y: 80.0 };
    let before = with_role(&mut harness, Role::Row)[0].row_index.unwrap();
    harness.move_to(at);
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: 420.0 },
    });
    harness.settle();
    let after = with_role(&mut harness, Role::Row)[0].row_index.unwrap();
    assert!(after > before, "the wheel mounted new rows");
    assert_column_layout(&mut harness, &[120.0, 80.0]);

    let start = last_handle(&mut harness, false);
    let end = Point {
        x: start.x + 10.0,
        ..start
    };
    harness.button_down(start);
    harness.move_to(end);
    harness.button_up(end);
    harness.settle();
    assert_eq!(widths.get(), [120.0, 90.0]);
    assert_column_layout(&mut harness, &[120.0, 90.0]);

    widths.set(vec![]);
    harness.settle();
    assert_column_layout(&mut harness, &[100.0, 80.0]);
    assert!(widths.get().is_empty());
    widths.set(vec![140.0, 43.0, 111.0]);
    harness.settle();
    assert_column_layout(&mut harness, &[140.0, 43.0]);
    assert_eq!(widths.get(), [140.0, 43.0, 111.0]);
}

#[test]
fn restoration_during_a_resize_fills_only_the_missing_prefix() {
    use smudge_core::style::WritingDirection;

    let columns = [
        Column::new("Name", 100.0, 50.0, Align::Start, false),
        Column::new("Size", 80.0, 30.0, Align::Start, false),
        Column::new("Date", 60.0, 8.0, Align::Start, false),
    ];
    let (mut harness, rows, widths) = restored_table(columns, vec![105.0, 40.0, 20.0, 999.0]);
    rows.set(Rc::from([0, 1, 2]));
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.settle();
    assert_column_layout(&mut harness, &[105.0, 40.0, 20.0]);
    let start = last_handle(&mut harness, true);
    harness.button_down(start);
    widths.set(vec![110.0]);
    harness.settle();
    let end = Point {
        x: start.x - 10.0,
        ..start
    };
    harness.move_to(end);
    harness.button_up(end);
    harness.settle();

    assert_eq!(widths.get(), [110.0, 80.0, 30.0]);
    assert_column_layout(&mut harness, &[110.0, 80.0, 30.0]);
    widths.set(vec![115.0, 70.0, 0.0, 999.0]);
    harness.settle();
    assert_column_layout(&mut harness, &[115.0, 70.0, 16.0]);
    let start = last_handle(&mut harness, true);
    harness.button_down(start);
    let end = Point {
        x: start.x - 10.0,
        ..start
    };
    harness.move_to(end);
    harness.button_up(end);
    harness.settle();

    assert_eq!(widths.get(), [115.0, 70.0, 10.0, 999.0]);
    assert_column_layout(&mut harness, &[115.0, 70.0, 16.0]);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_drag_on_the_header_edge_resizes_the_column_and_clamps_at_the_minimum() {
    let (mut harness, signals) = interactions_window();
    let header = first_header(&mut harness);
    let edge = Point {
        x: header.x1 - 2.0,
        y: (header.y0 + header.y1) / 2.0,
    };

    harness.button_down(edge);
    harness.move_to(Point {
        x: edge.x + 120.0,
        y: edge.y,
    });
    harness.button_up(Point {
        x: edge.x + 120.0,
        y: edge.y,
    });
    harness.frame();

    assert_eq!(
        signals.widths.read(|all| all[0]),
        300.0,
        "the first column took the drag"
    );
    let headers = with_role(&mut harness, Role::ColumnHeader);
    assert!(
        (headers[0].bounds.x1 - headers[0].bounds.x0 - 300.0).abs() < 0.5,
        "the header cell lays out at the new width"
    );
    assert_eq!(
        headers[1].bounds.x0, headers[0].bounds.x1,
        "the second column starts where the first ends"
    );

    // Narrowing stops at the minimum, and the drag over the header sorts
    // nothing.
    let header = first_header(&mut harness);
    let edge = Point {
        x: header.x1 - 2.0,
        y: (header.y0 + header.y1) / 2.0,
    };
    harness.button_down(edge);
    harness.move_to(Point {
        x: edge.x - 220.0,
        y: edge.y,
    });
    harness.button_up(Point {
        x: edge.x - 220.0,
        y: edge.y,
    });
    harness.frame();

    assert_eq!(
        signals.widths.read(|all| all[0]),
        80.0,
        "the first column stops at its minimum"
    );
    assert!(
        with_role(&mut harness, Role::ColumnHeader)
            .iter()
            .all(|header| header.sort_direction.is_none()),
        "a resize drag sorts nothing"
    );
}

#[test]
fn a_press_on_a_sortable_header_cycles_the_sort_and_reports_it() {
    let (mut harness, signals) = interactions_window();
    let header = first_header(&mut harness);
    let at = Point {
        x: (header.x0 + header.x1) / 2.0,
        y: (header.y0 + header.y1) / 2.0,
    };

    harness.click(at);
    harness.frame();
    assert_eq!(
        signals.sort.read(|sorted| *sorted),
        Some((0, SortDirection::Ascending)),
        "the first press sorts ascending"
    );
    let headers = with_role(&mut harness, Role::ColumnHeader);
    assert_eq!(headers[0].sort_direction, Some(SortDirection::Ascending));
    assert_eq!(headers[1].sort_direction, None);

    harness.click(at);
    harness.frame();
    assert_eq!(
        signals.sort.read(|sorted| *sorted),
        Some((0, SortDirection::Descending)),
        "the second press sorts descending"
    );

    harness.click(at);
    harness.frame();
    assert_eq!(
        signals.sort.read(|sorted| *sorted),
        None,
        "the third press clears the sort"
    );
    let headers = with_role(&mut harness, Role::ColumnHeader);
    assert_eq!(headers[0].sort_direction, None);

    // A press on a column that cannot sort does nothing.
    let headers = with_role(&mut harness, Role::ColumnHeader);
    let second = middle(&headers[1]);
    harness.click(second);
    harness.frame();
    assert!(
        with_role(&mut harness, Role::ColumnHeader)
            .iter()
            .all(|header| header.sort_direction.is_none()),
        "the second column never sorts"
    );
}

#[test]
fn an_unused_header_strip_does_not_intercept_the_parents_press() {
    TextSystem::bundled_only().install();
    let clicks = Rc::new(Cell::new(0));
    let sort = Rc::new(RefCell::new(None));
    let mut harness = Harness::new(300.0, 220.0, 1.0, {
        let clicks = clicks.clone();
        let sort = sort.clone();
        move || {
            let view = table(
                [Column::new("Name", 180.0, 80.0, Align::Start, true)],
                || Rc::from([1u64]),
                |row| *row,
                |row, _| label(format!("Item {row}")),
            )
            .width(px(300.0))
            .height(px(200.0));
            *sort.borrow_mut() = Some(view.sort());
            panel()
                .on_press(move || clicks.set(clicks.get() + 1))
                .child(view)
        }
    });
    harness.settle();
    let sort = sort.borrow_mut().take().expect("mounted sort signal");

    harness.click(Point { x: 240.0, y: 14.0 });
    harness.settle();
    assert_eq!(clicks.get(), 1);
    assert_eq!(sort.get(), None);

    harness.click(Point { x: 40.0, y: 14.0 });
    harness.settle();
    assert_eq!(clicks.get(), 1);
    assert_eq!(sort.get(), Some((0, SortDirection::Ascending)));
}

#[test]
fn a_focus_preserving_toolbar_press_keeps_a_pending_table_move() {
    TextSystem::bundled_only().install();
    let recorded = Rc::new(RefCell::new(Vec::new()));
    let mut harness = Harness::new(300.0, 220.0, 1.0, {
        let recorded = recorded.clone();
        move || {
            let view = table(
                [Column::new("Name", 180.0, 80.0, Align::Start, false)],
                || Rc::from([1u64, 2, 3]),
                |row| *row,
                |row, _| label(format!("Item {row}")),
            )
            .height(px(200.0))
            .width(px(300.0));
            let focused = view.focused();
            panel()
                .column()
                .child(
                    panel()
                        .height(px(20.0))
                        .width(px(100.0))
                        .keeps_focus()
                        .on_press(move || recorded.borrow_mut().push(focused.get())),
                )
                .child(view)
        }
    });
    harness.settle();
    click_item(&mut harness, 1, Modifiers::default());

    harness.press_key(Key::ArrowDown);
    harness.click(Point { x: 10.0, y: 10.0 });
    assert_eq!(&*recorded.borrow(), &[Some(2)]);
    harness.settle();
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 2"));
}

#[test]
fn a_disabled_focus_gesture_observer_does_not_hide_enabled_ancestors() {
    let received = Rc::new(Cell::new(0));
    let disabled_received = Rc::new(Cell::new(0));
    let mut harness = Harness::new(150.0, 100.0, 1.0, {
        let received = received.clone();
        let disabled_received = disabled_received.clone();
        move || {
            panel()
                .on_pointer_focus_gesture(move || received.set(received.get() + 1))
                .child(
                    panel()
                        .disabled(true)
                        .on_pointer_focus_gesture(move || {
                            disabled_received.set(disabled_received.get() + 1);
                        })
                        .child(
                            panel()
                                .width(px(50.0))
                                .height(px(40.0))
                                .role(Role::Button)
                                .focusable(),
                        ),
                )
        }
    });
    harness.settle();
    let point = center(&with_role(&mut harness, Role::Button)[0]);
    harness.click(point);
    harness.settle();
    assert!(with_role(&mut harness, Role::Button)[0].focused);
    harness.click(point);
    harness.click(Point { x: 120.0, y: 80.0 });
    assert_eq!(received.get(), 2);
    assert_eq!(disabled_received.get(), 0);
}

#[test]
fn releasing_a_nonsortable_header_does_not_cancel_a_later_keyboard_move() {
    let (mut harness, signals) = single_window();
    let header_point = Point { x: 40.0, y: 14.0 };
    harness.move_to(header_point);
    harness.button_down(header_point);
    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 0"));

    harness.press_key(Key::ArrowDown);
    harness.button_up(header_point);
    assert_eq!(signals.focused.get(), Some(1));
    harness.settle();
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 1"));
    assert_eq!(signals.sort.get(), None);
}

#[test]
fn primary_down_on_the_first_header_or_grip_supersedes_an_older_keyboard_move() {
    for x in [40.0, 177.0] {
        let (mut harness, signals) = single_window();
        click_item(&mut harness, 0, Modifiers::default());
        harness.press_key(Key::ArrowDown);
        let point = Point { x, y: 14.0 };
        harness.move_to(point);
        harness.button_down(point);
        harness.settle();
        assert_eq!(focused_row_name(&mut harness), None);
        assert_eq!(signals.focused.get(), None);
        harness.button_up(point);
    }
}

#[test]
fn a_press_on_the_queued_row_keeps_its_public_focus_continuously() {
    let ReorderedTable {
        mut harness,
        focused,
        ..
    } = reorderable_table(&[1, 2, 3], true);
    click_item(&mut harness, 1, Modifiers::default());
    let point = item_point(&mut harness, 2);
    harness.press_key(Key::ArrowDown);
    harness.click(point);
    assert_eq!(focused.get(), Some(2));
    harness.settle();
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 2"));
}

#[test]
fn a_removed_row_is_not_republished_when_a_cell_cancels_navigation() {
    let (mut harness, signals, rows) = table_with_focusable_cells(true);
    rows.set(Rc::from((1..100).collect::<Vec<_>>()));
    signals.focused.set(None);
    harness.settle();
    let point = cell_point(&mut harness, 1);
    harness.click(point);
    harness.settle();

    harness.press_key(Key::End);
    harness.click(point);
    harness.settle();
    assert!(with_role(&mut harness, Role::Button)[1].focused);
    assert_eq!(signals.focused.get(), None);
}

#[test]
fn page_up_keeps_the_current_row_visible_at_a_new_beginning() {
    let ReorderedTable {
        mut harness,
        rows,
        selection,
        ..
    } = reorderable_table(&(0..100).collect::<Vec<_>>(), true);
    click_item(&mut harness, 0, Modifiers::default());
    harness.press_key(Key::End);
    harness.settle();
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 99"));

    let mut order = (0..100).collect::<Vec<_>>();
    order.swap(0, 99);
    rows.set(Rc::from(order));
    harness.press_key(Key::PageUp);
    harness.settle();
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 99"));
    assert_eq!(selection.get(), HashSet::from([0]));
    harness.press_key(Key::Space);
    harness.settle();
    assert_eq!(selection.get(), HashSet::from([0, 99]));
}

#[test]
fn a_press_selects_and_the_modifiers_extend_the_selection() {
    let (mut harness, signals) = interactions_window();

    let rows = with_role(&mut harness, Role::Row);
    harness.click(middle(&rows[0]));
    harness.frame();
    assert_eq!(
        signals.selection.read(|set| set.clone()),
        HashSet::from([0u64]),
        "a press selects its row"
    );

    hold(&mut harness, command());
    let rows = with_role(&mut harness, Role::Row);
    harness.click(middle(&rows[2]));
    release_modifiers(&mut harness);
    harness.frame();
    assert_eq!(
        signals.selection.read(|set| set.clone()),
        HashSet::from([0u64, 2]),
        "the command key adds the pressed row"
    );

    for (expected, reason) in [
        (
            HashSet::from([0u64]),
            "the command key drops a selected row",
        ),
        (
            HashSet::from([0u64, 2]),
            "another command press adds it back",
        ),
    ] {
        hold(&mut harness, command());
        let rows = with_role(&mut harness, Role::Row);
        harness.click(middle(&rows[2]));
        release_modifiers(&mut harness);
        harness.frame();
        assert_eq!(
            signals.selection.read(|set| set.clone()),
            expected,
            "{reason}"
        );
    }

    hold(&mut harness, shift());
    let rows = with_role(&mut harness, Role::Row);
    harness.click(middle(&rows[5]));
    release_modifiers(&mut harness);
    harness.frame();
    let selected = signals.selection.read(|set| set.clone());
    assert_eq!(
        selected,
        HashSet::from([0u64, 2, 3, 4, 5]),
        "Shift extends from the anchor through the pressed row"
    );
    assert_eq!(
        selected_names(&mut harness).len(),
        5,
        "the projection hears every row"
    );
}

#[test]
fn a_press_replaces_the_selection_when_the_view_holds_one_row() {
    let (mut harness, signals) = single_window();

    let rows = with_role(&mut harness, Role::Row);
    harness.click(middle(&rows[0]));
    harness.frame();
    assert_eq!(
        signals.selection.read(|set| set.clone()),
        HashSet::from([0u64]),
        "the first press selects"
    );

    hold(&mut harness, command());
    let rows = with_role(&mut harness, Role::Row);
    harness.click(middle(&rows[2]));
    release_modifiers(&mut harness);
    harness.frame();
    assert_eq!(
        signals.selection.read(|set| set.clone()),
        HashSet::from([2u64]),
        "a single view replaces the selection whatever the command key holds"
    );
}

#[test]
fn the_keyboard_moves_the_focus_and_extends_the_selection() {
    let (mut harness, signals) = interactions_window();
    let rows = with_role(&mut harness, Role::Row);
    harness.click(middle(&rows[0]));
    harness.frame();
    assert_eq!(
        focused_row_name(&mut harness).as_deref(),
        Some("Item 0"),
        "a press focuses its row"
    );

    harness.press_key(Key::ArrowDown);
    harness.settle();
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 1"));

    harness.press_key_with(Key::ArrowDown, shift());
    harness.settle();
    assert_eq!(
        signals.selection.read(|set| set.len()),
        3,
        "Shift extends the selection through the row the focus moved to"
    );
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 2"));

    harness.press_key(Key::Space);
    harness.settle();
    assert_eq!(
        signals.selection.read(|set| set.len()),
        2,
        "Space toggles the focused row, which the extension held"
    );

    harness.press_key(Key::Home);
    harness.settle();
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 0"));

    harness.press_key(Key::PageDown);
    harness.settle();
    let page = focused_row_name(&mut harness)
        .and_then(|name| name.trim_start_matches("Item ").parse::<usize>().ok())
        .expect("the focus sits on a numbered row");
    assert!(
        page > 3,
        "a page is more than the rows the shift reached, {page}"
    );
    assert!(page < 50, "a page is the viewport, not the whole table");
}

struct ReorderedTable {
    harness: Harness,
    rows: TableRows,
    selection: RwSignal<HashSet<u64>>,
    focused: RwSignal<Option<u64>>,
    constructions: Rc<RefCell<HashMap<u64, usize>>>,
    key_reads: Rc<Cell<usize>>,
}

fn reorderable_table(items: &[u64], multiple: bool) -> ReorderedTable {
    TextSystem::bundled_only().install();
    let rows = TableRows::new(Rc::from(items));
    let constructions = Rc::new(RefCell::new(HashMap::new()));
    let key_reads = Rc::new(Cell::new(0));
    let stash = Rc::new(RefCell::new(None));
    let mut harness = Harness::new(300.0, 220.0, 1.0, {
        let rows = rows.clone();
        let constructions = constructions.clone();
        let key_reads = key_reads.clone();
        let stash = stash.clone();
        move || {
            let view = table(
                [Column::new("Name", 180.0, 80.0, Align::Start, true)],
                move || rows.get(),
                move |item| {
                    key_reads.set(key_reads.get() + 1);
                    *item
                },
                move |item, _| {
                    *constructions.borrow_mut().entry(*item).or_default() += 1;
                    label(format!("Item {item}"))
                },
            )
            .multiple(multiple)
            .width(px(300.0))
            .height(px(200.0));
            *stash.borrow_mut() = Some((view.selection(), view.focused()));
            view
        }
    });
    harness.settle();
    let (selection, focused) = stash.borrow_mut().take().expect("mounted table");
    ReorderedTable {
        harness,
        rows,
        selection,
        focused,
        constructions,
        key_reads,
    }
}

fn item_point(harness: &mut Harness, item: u64) -> Point {
    let nodes = harness.app().semantics_nodes();
    let name = format!("Item {item}");
    let node = nodes
        .iter()
        .find(|node| node.role == Role::Row && cell_text(&nodes, node) == name)
        .expect("requested row is mounted");
    middle(node)
}

fn click_item(harness: &mut Harness, item: u64, modifiers: Modifiers) {
    let point = item_point(harness, item);
    hold(harness, modifiers);
    harness.click(point);
    release_modifiers(harness);
    harness.settle();
}

#[test]
fn down_and_shift_down_follow_the_sorted_order_of_retained_rows() {
    let ReorderedTable {
        mut harness,
        rows,
        selection,
        focused,
        constructions,
        ..
    } = reorderable_table(&[1, 2, 3], true);
    click_item(&mut harness, 1, Modifiers::default());
    rows.set(Rc::from([2, 1, 3]));
    harness.settle();
    assert_eq!(row_names(&mut harness), ["Item 2", "Item 1", "Item 3"]);
    assert_eq!(
        *constructions.borrow(),
        HashMap::from([(1, 1), (2, 1), (3, 1)])
    );

    harness.press_key(Key::ArrowDown);
    harness.settle();
    assert_eq!(focused.get(), Some(3));
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 3"));

    click_item(&mut harness, 1, Modifiers::default());
    harness.press_key_with(Key::ArrowDown, shift());
    harness.settle();
    assert_eq!(focused.get(), Some(3));
    assert_eq!(selection.get(), HashSet::from([1, 3]));
    assert_eq!(selected_names(&mut harness), ["Item 1", "Item 3"]);
    assert_eq!(
        *constructions.borrow(),
        HashMap::from([(1, 1), (2, 1), (3, 1)])
    );
}

#[test]
fn shift_press_uses_both_current_endpoints_in_the_sorted_table() {
    let ReorderedTable {
        mut harness,
        rows,
        selection,
        constructions,
        ..
    } = reorderable_table(&[1, 2, 3], true);
    click_item(&mut harness, 1, Modifiers::default());
    rows.set(Rc::from([2, 3, 1]));
    harness.settle();
    click_item(&mut harness, 3, shift());
    assert_eq!(selection.get(), HashSet::from([1, 3]));
    assert_eq!(selected_names(&mut harness), ["Item 3", "Item 1"]);
    assert_eq!(
        *constructions.borrow(),
        HashMap::from([(1, 1), (2, 1), (3, 1)])
    );
}

#[test]
fn keyboard_shift_extension_reanchors_when_its_original_row_is_removed() {
    let ReorderedTable {
        mut harness,
        rows,
        selection,
        focused,
        ..
    } = reorderable_table(&[1, 2, 3, 4, 5, 6], true);
    click_item(&mut harness, 1, Modifiers::default());
    rows.set(Rc::from([2, 3, 4, 5, 6]));
    selection.set(HashSet::from([5]));
    focused.set(Some(2));
    harness.settle();
    harness.press_key_with(Key::ArrowDown, shift());
    harness.settle();
    assert_eq!(focused.get(), Some(3));
    assert_eq!(selection.get(), HashSet::from([3, 5]));
    harness.press_key_with(Key::End, shift());
    harness.settle();
    assert_eq!(focused.get(), Some(6));
    assert_eq!(selection.get(), HashSet::from([3, 4, 5, 6]));
    assert_eq!(
        selected_names(&mut harness),
        ["Item 3", "Item 4", "Item 5", "Item 6"]
    );
}

#[test]
fn pointer_shift_extension_reanchors_when_its_original_row_is_removed() {
    let ReorderedTable {
        mut harness,
        rows,
        selection,
        ..
    } = reorderable_table(&[1, 2, 3, 4, 5, 6], true);
    click_item(&mut harness, 1, Modifiers::default());
    rows.set(Rc::from([2, 3, 4, 5, 6]));
    selection.set(HashSet::from([5]));
    harness.settle();
    click_item(&mut harness, 3, shift());
    assert_eq!(selection.get(), HashSet::from([3, 5]));
    click_item(&mut harness, 6, shift());
    assert_eq!(selection.get(), HashSet::from([3, 4, 5, 6]));
    assert_eq!(
        selected_names(&mut harness),
        ["Item 3", "Item 4", "Item 5", "Item 6"]
    );
}

#[test]
fn a_keyboard_move_reveals_its_key_when_the_sort_is_still_waiting_to_paint() {
    let ReorderedTable {
        mut harness,
        rows,
        selection,
        ..
    } = reorderable_table(&(0..100).collect::<Vec<_>>(), true);
    click_item(&mut harness, 0, Modifiers::default());
    let mut order = (0..100).collect::<Vec<_>>();
    order.swap(0, 50);
    order.swap(45, 90);
    rows.set(Rc::from(order));

    harness.press_key_with(Key::ArrowDown, shift());
    harness.settle();
    assert_eq!(selection.get(), HashSet::from([0, 51]));
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 51"));

    harness.press_key(Key::Space);
    harness.settle();
    assert_eq!(selection.get(), HashSet::from([0]));
}

#[test]
fn down_at_the_current_last_row_does_not_fall_back_to_mounted_order() {
    for paint_first in [false, true] {
        let ReorderedTable {
            mut harness,
            rows,
            selection,
            ..
        } = reorderable_table(&[1, 2, 3], true);
        click_item(&mut harness, 2, Modifiers::default());
        rows.set(Rc::from([1, 3, 2]));
        if paint_first {
            harness.settle();
        }
        harness.press_key(Key::ArrowDown);
        harness.settle();
        assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 2"));
        assert_eq!(selection.get(), HashSet::from([2]));

        harness.press_key_with(Key::ArrowUp, shift());
        harness.settle();
        assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 3"));
        assert_eq!(selection.get(), HashSet::from([2, 3]));
    }
}

#[test]
fn up_at_the_current_first_row_does_not_wrap_or_extend_the_selection() {
    for paint_first in [false, true] {
        let ReorderedTable {
            mut harness,
            rows,
            selection,
            ..
        } = reorderable_table(&[1, 2, 3], true);
        click_item(&mut harness, 2, Modifiers::default());
        rows.set(Rc::from([2, 1, 3]));
        if paint_first {
            harness.settle();
        }
        harness.press_key_with(Key::ArrowUp, shift());
        harness.settle();
        assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 2"));
        assert_eq!(selection.get(), HashSet::from([2]));

        harness.press_key_with(Key::ArrowDown, shift());
        harness.settle();
        assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 1"));
        assert_eq!(selection.get(), HashSet::from([1, 2]));
    }
}

#[test]
fn a_keyboard_edge_no_op_keeps_the_moved_last_row_in_focus() {
    let ReorderedTable {
        mut harness,
        rows,
        selection,
        ..
    } = reorderable_table(&(0..100).collect::<Vec<_>>(), true);
    click_item(&mut harness, 3, Modifiers::default());
    let mut order = (0..100).collect::<Vec<_>>();
    order.swap(3, 99);
    rows.set(Rc::from(order));
    harness.press_key_with(Key::ArrowDown, shift());
    harness.settle();
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 3"));
    assert_eq!(selection.get(), HashSet::from([3]));
    harness.press_key(Key::Space);
    harness.settle();
    assert!(selection.get().is_empty());
}

#[test]
fn absolute_key_moves_reach_current_edges_when_the_source_row_was_removed() {
    let actual = [Key::Home, Key::End].map(|action| {
        let ReorderedTable {
            mut harness,
            rows,
            selection,
            ..
        } = reorderable_table(&[1, 2, 3], true);
        click_item(&mut harness, 2, Modifiers::default());
        rows.set(Rc::from([3, 1]));
        selection.set(HashSet::new());
        harness.press_key_with(action, shift());
        harness.settle();
        (focused_row_name(&mut harness), selection.get())
    });
    assert_eq!(
        actual,
        [
            (Some("Item 3".to_owned()), HashSet::from([3])),
            (Some("Item 1".to_owned()), HashSet::from([1])),
        ]
    );
}

#[test]
fn an_unrelated_key_does_not_read_the_pending_table_order() {
    let ReorderedTable {
        mut harness,
        rows,
        key_reads,
        ..
    } = reorderable_table(&[1, 2, 3], true);
    click_item(&mut harness, 1, Modifiers::default());
    rows.set(Rc::from([2, 1, 3]));
    let before = key_reads.get();
    harness.press_key(Key::Escape);
    assert_eq!(key_reads.get(), before);
    harness.settle();
    assert_eq!(row_names(&mut harness), ["Item 2", "Item 1", "Item 3"]);
}

#[test]
fn a_relative_move_cannot_navigate_from_a_withdrawn_source_row() {
    let ReorderedTable {
        mut harness,
        rows,
        focused,
        selection,
        ..
    } = reorderable_table(&[1, 2, 3], true);
    click_item(&mut harness, 2, Modifiers::default());
    rows.set(Rc::from([3, 1]));
    harness.press_key(Key::ArrowDown);
    assert_eq!(focused.get(), Some(2));
    harness.settle();
    assert_eq!(selection.get(), HashSet::from([2]));
}

#[test]
fn queued_keyboard_moves_start_at_the_pending_keyboard_destination() {
    for space_before_paint in [false, true] {
        let ReorderedTable {
            mut harness,
            selection,
            focused,
            ..
        } = reorderable_table(&(0..100).collect::<Vec<_>>(), true);
        click_item(&mut harness, 0, Modifiers::default());
        harness.press_key(Key::End);
        harness.press_key(Key::ArrowUp);
        if space_before_paint {
            harness.press_key(Key::Space);
        }
        harness.settle();
        assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 98"));
        assert_eq!(focused.get(), Some(98));

        if !space_before_paint {
            harness.press_key(Key::Space);
            harness.settle();
        }
        assert_eq!(selection.get(), HashSet::from([0, 98]));
    }
}

#[test]
fn a_press_on_a_withdrawn_mounted_row_does_not_restore_its_focus_key() {
    let ReorderedTable {
        mut harness,
        rows,
        focused,
        ..
    } = reorderable_table(&[1, 2, 3], true);
    click_item(&mut harness, 1, Modifiers::default());
    let withdrawn = item_point(&mut harness, 1);
    harness.press_key(Key::End);
    assert_eq!(focused.get(), Some(3));

    rows.set(Rc::from([2, 3]));
    harness.click(withdrawn);
    let published = focused.get();
    harness.settle();
    assert_eq!(published, None);
    assert_eq!(focused.get(), None);
    assert_eq!(focused_row_name(&mut harness), None);
}

#[test]
fn a_press_on_a_different_withdrawn_row_does_not_publish_its_key() {
    let results = [false, true].map(|queue_keyboard| {
        let ReorderedTable {
            mut harness,
            rows,
            focused,
            ..
        } = reorderable_table(&[1, 2, 3], true);
        click_item(&mut harness, 1, Modifiers::default());
        let withdrawn = item_point(&mut harness, 2);
        if queue_keyboard {
            harness.press_key(Key::End);
            assert_eq!(focused.get(), Some(3));
        }

        rows.set(Rc::from([1, 3]));
        harness.click(withdrawn);
        let published = focused.get();
        harness.settle();
        (published, focused.get(), focused_row_name(&mut harness))
    });
    assert_eq!(results, [(Some(1), Some(1), None), (None, None, None)]);
}

#[test]
fn a_removed_pending_row_does_not_swallow_queued_shift_moves() {
    let ReorderedTable {
        mut harness,
        rows,
        focused,
        selection,
        ..
    } = reorderable_table(&[1, 2, 3, 4], true);
    click_item(&mut harness, 1, Modifiers::default());
    harness.press_key(Key::ArrowDown);
    assert_eq!(focused.get(), Some(2));
    rows.set(Rc::from([1, 3, 4]));
    selection.set(HashSet::new());

    harness.press_key_with(Key::ArrowDown, shift());
    let first = (focused.get(), selection.get());
    harness.press_key_with(Key::ArrowDown, shift());
    harness.settle();
    assert_eq!(first, (Some(3), HashSet::from([3])));
    assert_eq!(focused.get(), Some(4));
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 4"));
    assert_eq!(selection.get(), HashSet::from([3, 4]));
}

#[test]
fn space_uses_live_focus_when_the_pending_row_disappears() {
    let ReorderedTable {
        mut harness,
        rows,
        focused,
        selection,
        ..
    } = reorderable_table(&[1, 2, 3], true);
    click_item(&mut harness, 1, Modifiers::default());
    harness.press_key(Key::ArrowDown);
    assert_eq!(focused.get(), Some(2));
    rows.set(Rc::from([1, 3]));

    harness.press_key(Key::Space);
    harness.settle();
    assert!(selection.get().is_empty());
    assert_eq!(focused.get(), Some(1));
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 1"));
}

#[test]
fn a_press_on_the_same_row_supersedes_queued_navigation() {
    let actual = [
        (Key::Space, Modifiers::default()),
        (Key::ArrowDown, shift()),
    ]
    .map(|(key, modifiers)| {
        let ReorderedTable {
            mut harness,
            rows,
            selection,
            focused,
            ..
        } = reorderable_table(&[1, 2, 3], true);
        click_item(&mut harness, 1, Modifiers::default());
        rows.set(Rc::from([1, 3, 2]));
        harness.settle();
        let point = item_point(&mut harness, 1);
        harness.press_key(Key::ArrowDown);
        harness.click(point);
        harness.press_key_with(key, modifiers);
        harness.settle();
        (
            focused_row_name(&mut harness),
            focused.get(),
            selection.get(),
        )
    });
    assert_eq!(
        actual,
        [
            (Some("Item 1".to_owned()), Some(1), HashSet::new()),
            (Some("Item 3".to_owned()), Some(3), HashSet::from([1, 3])),
        ]
    );
}

#[test]
fn a_press_on_another_mounted_row_drops_an_old_offscreen_reveal() {
    let ReorderedTable {
        mut harness,
        focused,
        selection,
        ..
    } = reorderable_table(&(0..100).collect::<Vec<_>>(), true);
    click_item(&mut harness, 0, Modifiers::default());
    let point = item_point(&mut harness, 2);
    harness.press_key(Key::End);
    harness.click(point);
    harness.settle();
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 2"));
    assert_eq!(focused.get(), Some(2));
    assert_eq!(selection.get(), HashSet::from([2]));
}

fn table_with_focusable_cells(claims_press: bool) -> (Harness, Signals, TableRows) {
    TextSystem::bundled_only().install();
    let stash = Rc::new(RefCell::new(None));
    let rows = TableRows::new(Rc::from((0..100).collect::<Vec<_>>()));
    let mut harness = Harness::new(300.0, 220.0, 1.0, {
        let stash = stash.clone();
        let rows = rows.clone();
        move || {
            let view = table(
                [
                    Column::new("Cell", 180.0, 80.0, Align::Start, false),
                    Column::new("Other", 80.0, 40.0, Align::Start, false),
                ],
                move || rows.get(),
                |item| *item,
                move |item, column| {
                    if column == 1 {
                        return label("Other");
                    }
                    let cell = label(format!("Cell {item}")).role(Role::Button).focusable();
                    if claims_press {
                        cell.on_button_down(|_| Handled::Yes)
                    } else {
                        cell
                    }
                },
            )
            .multiple(true)
            .width(px(300.0))
            .height(px(200.0));
            *stash.borrow_mut() = Some(Signals {
                widths: view.widths(),
                sort: view.sort(),
                selection: view.selection(),
                focused: view.focused(),
            });
            view
        }
    });
    let signals = stash.borrow_mut().take().expect("mounted table signals");
    harness.settle();
    signals.focused.set(Some(0));
    harness.settle();
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Cell 0"));
    (harness, signals, rows)
}

fn cell_point(harness: &mut Harness, index: usize) -> Point {
    let button = with_role(harness, Role::Button)[index].bounds;
    Point {
        x: (button.x0 + button.x1) / 2.0,
        y: (button.y0 + button.y1) / 2.0,
    }
}

#[test]
fn queued_keys_bubbled_from_a_cell_use_the_current_pending_row() {
    let (mut harness, signals, rows) = table_with_focusable_cells(true);
    let point = cell_point(&mut harness, 2);
    harness.click(point);
    harness.settle();
    assert!(with_role(&mut harness, Role::Button)[2].focused);
    let mut order = (0..100).collect::<Vec<_>>();
    order.swap(1, 2);
    rows.set(Rc::from(order));

    harness.press_key(Key::End);
    harness.press_key_with(Key::ArrowUp, shift());
    harness.press_key(Key::Space);
    harness.settle();
    assert_eq!(signals.focused.get(), Some(98));
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Cell 98"));
    assert_eq!(signals.selection.get(), HashSet::from([99]));
}

type FocusHistory = Rc<RefCell<Vec<Option<u64>>>>;

fn table_with_preserving_controls() -> (Harness, Signals, FocusHistory) {
    TextSystem::bundled_only().install();
    let stash = Rc::new(RefCell::new(None));
    let recorded = Rc::new(RefCell::new(Vec::new()));
    let mut harness = Harness::new(300.0, 250.0, 1.0, {
        let stash = stash.clone();
        let recorded = recorded.clone();
        move || {
            let cell_stash: Rc<RefCell<Option<RwSignal<Option<u64>>>>> =
                Rc::new(RefCell::new(None));
            let cell_focus = cell_stash.clone();
            let view = table(
                [
                    Column::new("Cell", 180.0, 80.0, Align::Start, false),
                    Column::new("Plain", 80.0, 40.0, Align::Start, false),
                ],
                || Rc::from([1u64, 2, 3]),
                |item| *item,
                move |item, column| {
                    if column == 1 {
                        return panel().child(label("Plain"));
                    }
                    let cell_focus = cell_focus.clone();
                    let recorded = recorded.clone();
                    panel()
                        .row()
                        .child(
                            label(format!("Cell {item}"))
                                .role(Role::TextInput)
                                .focusable()
                                .on_button_down(|_| Handled::Yes),
                        )
                        .child(
                            label(format!("Action {item}"))
                                .role(Role::Button)
                                .keeps_focus()
                                .on_button_down(|_| Handled::Yes)
                                .on_press(move || {
                                    let focus = cell_focus.borrow();
                                    recorded.borrow_mut().push(
                                        focus.as_ref().expect("mounted table focus signal").get(),
                                    );
                                }),
                        )
                },
            )
            .multiple(true)
            .height(px(200.0))
            .width(px(300.0));
            *cell_stash.borrow_mut() = Some(view.focused());
            *stash.borrow_mut() = Some(Signals {
                widths: view.widths(),
                sort: view.sort(),
                selection: view.selection(),
                focused: view.focused(),
            });
            panel().column().child(view).child(
                label("Outside")
                    .width(px(100.0))
                    .height(px(24.0))
                    .role(Role::TextInput)
                    .focusable(),
            )
        }
    });
    harness.settle();
    let signals = stash.borrow_mut().take().expect("mounted table signals");
    (harness, signals, recorded)
}

fn center(node: &SemanticsNode) -> Point {
    let bounds = node.bounds;
    Point {
        x: (bounds.x0 + bounds.x1) / 2.0,
        y: (bounds.y0 + bounds.y1) / 2.0,
    }
}

#[test]
fn a_focus_preserving_cell_action_keeps_queued_table_navigation() {
    let actual = [false, true].map(|from_cell| {
        let (mut harness, signals, recorded) = table_with_preserving_controls();
        let first = with_role(&mut harness, Role::Row)[0].bounds;
        let point = if from_cell {
            center(&with_role(&mut harness, Role::TextInput)[0])
        } else {
            Point {
                x: 230.0,
                y: first.y0 + 10.0,
            }
        };
        harness.click(point);
        harness.settle();
        if from_cell {
            assert!(with_role(&mut harness, Role::TextInput)[0].focused);
        } else {
            assert!(with_role(&mut harness, Role::Row)[0].focused);
        }
        harness.press_key(Key::ArrowDown);
        let action = center(&with_role(&mut harness, Role::Button)[0]);
        harness.click(action);
        let seen = recorded.borrow().clone();
        harness.settle();
        (
            seen,
            signals.focused.get(),
            with_role(&mut harness, Role::Row)[1].focused,
        )
    });
    assert_eq!(
        actual,
        [
            (vec![Some(2)], Some(2), true),
            (vec![Some(2)], Some(2), true)
        ]
    );
}

#[test]
fn a_press_outside_the_table_can_move_focus_away_from_the_queued_cell() {
    let (mut harness, signals, _) = table_with_preserving_controls();
    let inputs = with_role(&mut harness, Role::TextInput);
    harness.click(center(&inputs[0]));
    harness.settle();
    assert!(with_role(&mut harness, Role::TextInput)[0].focused);
    harness.press_key(Key::End);
    assert_eq!(signals.focused.get(), Some(3));
    harness.click(center(inputs.last().expect("outside input")));
    harness.settle();
    assert_eq!(signals.focused.get(), None);
    assert!(
        with_role(&mut harness, Role::TextInput)
            .last()
            .expect("outside input")
            .focused
    );
}

#[test]
fn the_unused_header_space_keeps_the_tables_hover_style() {
    let (mut harness, _) = single_window();
    harness.app().add_stylesheet(Stylesheet::parse(
        "hover.css",
        "table-header { background: transparent; } table:hover { background: #123456; }",
    ));
    harness.move_to(Point { x: 290.0, y: 215.0 });
    harness.settle();
    assert_ne!(harness.pixel(240, 14), Some([0x12, 0x34, 0x56, 0xff]));
    harness.move_to(Point { x: 240.0, y: 14.0 });
    harness.settle();
    assert_eq!(harness.pixel(240, 14), Some([0x12, 0x34, 0x56, 0xff]));
}

#[test]
fn a_focusable_cell_press_does_not_restore_the_pending_row_focus() {
    let (mut harness, signals, _) = table_with_focusable_cells(false);
    let point = cell_point(&mut harness, 0);
    harness.press_key(Key::End);
    harness.click(point);
    harness.settle();
    assert!(with_role(&mut harness, Role::Button)[0].focused);
    assert_eq!(signals.focused.get(), None);
}

#[test]
fn a_focusable_cell_press_supersedes_pending_focus_on_the_active_row() {
    let (mut harness, signals, _) = table_with_focusable_cells(false);
    let point = cell_point(&mut harness, 0);
    harness.press_key(Key::ArrowDown);
    harness.press_key(Key::ArrowUp);
    harness.click(point);
    harness.settle();
    assert!(with_role(&mut harness, Role::Button)[0].focused);
    assert_eq!(signals.focused.get(), None);
}

#[test]
fn a_cell_that_claims_its_press_supersedes_the_pending_keyboard_destination() {
    for press_space in [true, false] {
        let (mut harness, signals, _) = table_with_focusable_cells(true);
        let point = cell_point(&mut harness, 2);
        harness.press_key(Key::End);
        harness.click(point);
        if press_space {
            harness.press_key(Key::Space);
        }
        harness.settle();
        let expected = if press_space {
            HashSet::from([2])
        } else {
            HashSet::new()
        };
        assert_eq!(signals.selection.get(), expected);
        assert!(with_role(&mut harness, Role::Button)[2].focused);
        assert_eq!(signals.focused.get(), None);
    }
}

#[test]
fn a_second_press_before_paint_does_not_leave_an_internal_focus_echo() {
    let (mut harness, signals, _) = table_with_focusable_cells(true);
    let button = cell_point(&mut harness, 1);
    let plain = Point {
        x: 235.0,
        y: button.y,
    };
    harness.press_key(Key::ArrowDown);
    harness.click(plain);
    assert_eq!(signals.focused.get(), Some(1));
    harness.click(button);
    assert_eq!(signals.focused.get(), None);

    harness.settle();
    assert!(with_role(&mut harness, Role::Button)[1].focused);
    assert_eq!(signals.focused.get(), None);
}

#[test]
fn an_empty_table_does_not_replay_a_previously_queued_keyboard_reveal() {
    let ReorderedTable {
        mut harness,
        rows,
        focused,
        ..
    } = reorderable_table(&(0..100).collect::<Vec<_>>(), true);
    click_item(&mut harness, 0, Modifiers::default());
    harness.press_key(Key::End);
    rows.set(Rc::from([]));
    harness.settle();
    assert!(row_names(&mut harness).is_empty());

    focused.set(None);
    rows.set(Rc::from((0..100).collect::<Vec<_>>()));
    harness.settle();
    let shown = row_names(&mut harness);
    assert_eq!(shown.first().map(String::as_str), Some("Item 0"));
    assert!(!shown.iter().any(|name| name == "Item 99"));
}

#[test]
fn space_anchors_the_current_position_of_a_moved_row() {
    let ReorderedTable {
        mut harness,
        rows,
        selection,
        focused,
        ..
    } = reorderable_table(&[1, 2, 3, 4], true);
    click_item(&mut harness, 4, Modifiers::default());
    rows.set(Rc::from([2, 1, 3, 4]));
    focused.set(Some(1));
    harness.settle();
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 1"));
    harness.press_key(Key::Space);
    harness.settle();
    assert_eq!(selection.get(), HashSet::from([1, 4]));
    click_item(&mut harness, 4, shift());
    assert_eq!(selection.get(), HashSet::from([1, 3, 4]));
    assert_eq!(selected_names(&mut harness), ["Item 1", "Item 3", "Item 4"]);
}

#[test]
fn navigation_and_selection_controls_survive_a_sort() {
    let ReorderedTable {
        mut harness,
        rows,
        selection,
        focused,
        ..
    } = reorderable_table(&(0..20).collect::<Vec<_>>(), true);
    let mut ordered: Vec<_> = (0..20).collect();
    ordered.swap(0, 1);
    ordered.swap(7, 8);
    rows.set(Rc::from(ordered));
    harness.settle();
    click_item(&mut harness, 0, Modifiers::default());
    harness.press_key(Key::PageDown);
    harness.settle();
    assert_eq!(focused.get(), Some(8));
    harness.press_key(Key::PageUp);
    harness.settle();
    assert_eq!(focused.get(), Some(0));

    click_item(&mut harness, 2, command());
    assert_eq!(selection.get(), HashSet::from([0, 2]));
    harness.press_key(Key::Space);
    harness.settle();
    assert_eq!(selection.get(), HashSet::from([0]));

    harness.press_key(Key::End);
    harness.settle();
    assert_eq!(focused.get(), Some(19));
    harness.press_key(Key::Home);
    harness.settle();
    assert_eq!(focused.get(), Some(1));
    assert_eq!(selection.get(), HashSet::from([0]));
}

#[test]
fn keyboard_selection_stays_single_in_the_reordered_table() {
    let ReorderedTable {
        mut harness,
        rows,
        selection,
        focused,
        ..
    } = reorderable_table(&[1, 2, 3], false);
    click_item(&mut harness, 1, Modifiers::default());
    rows.set(Rc::from([2, 1, 3]));
    harness.settle();
    harness.press_key_with(Key::ArrowDown, shift());
    harness.settle();
    assert_eq!(focused.get(), Some(3));
    assert_eq!(selection.get(), HashSet::from([1]));
    harness.press_key(Key::Space);
    harness.settle();
    assert_eq!(selection.get(), HashSet::from([3]));
    harness.press_key(Key::Space);
    harness.settle();
    assert!(selection.get().is_empty());
}

#[test]
fn the_end_key_reveals_a_row_far_down_the_table() {
    let (mut harness, signals) = interactions_window();
    let rows = with_role(&mut harness, Role::Row);
    harness.click(middle(&rows[0]));
    harness.frame();

    harness.press_key(Key::End);
    harness.settle();

    assert_eq!(
        focused_row_name(&mut harness).as_deref(),
        Some("Item 99999"),
        "the last row holds the focus"
    );
    assert_eq!(
        signals.focused.read(|held| *held),
        Some(99_999u64),
        "the view writes the focused key"
    );
    let names = row_names(&mut harness);
    assert!(
        names.len() <= 16,
        "the end mounts a window of rows, {}",
        names.len()
    );
    assert_eq!(
        names.last().map(String::as_str),
        Some("Item 99999"),
        "the window ends at the last row"
    );

    harness.press_key(Key::Home);
    harness.settle();
    assert_eq!(
        focused_row_name(&mut harness).as_deref(),
        Some("Item 0"),
        "Home comes back to the first row"
    );
}

#[test]
fn the_rows_take_one_tab_stop() {
    let (mut harness, _signals) = interactions_window();

    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(
        focused_row_name(&mut harness).as_deref(),
        Some("Item 0"),
        "Tab enters the table on its first row"
    );

    // With a selection, Tab re-enters at the selected row, not at the
    // first, and never on a second row of the table.
    let rows = with_role(&mut harness, Role::Row);
    harness.click(middle(&rows[5]));
    harness.frame();
    clear_focus(&mut harness);
    assert_eq!(focused_row_name(&mut harness), None, "the focus cleared");
    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(
        focused_row_name(&mut harness).as_deref(),
        Some("Item 5"),
        "Tab re-enters at the selected row"
    );
}

#[test]
fn a_sorted_table_with_a_selected_row_in_the_light_theme() {
    let (mut harness, _signals) = interactions_window();
    let header = first_header(&mut harness);
    harness.click(Point {
        x: (header.x0 + header.x1) / 2.0,
        y: (header.y0 + header.y1) / 2.0,
    });
    harness.frame();
    let rows = with_role(&mut harness, Role::Row);
    harness.click(middle(&rows[1]));
    harness.frame();
    harness.app().set_color_scheme(Some(ColorScheme::Light));
    harness.settle();
    harness.frame();
    insta::assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn table_constraints_keep_header_and_body_aligned_across_a_resize() {
    let (mut view, state) = interactions_window();
    let sheet = Stylesheet::parse(
        "columns.css",
        "
        table-header-cell { min-width: 200px; padding: 0 20px; }
        table-cell { max-width: 90px; padding: 0 12px; }
        table-header { padding: 0 4px; }
        table-row { min-height: 42px; gap: 10px; justify-content: end; }
        scroll-view { padding: 0 8px; justify-content: end; }
        ",
    );
    assert!(sheet.diagnostics().is_empty());
    view.app().add_stylesheet(sheet);
    view.settle();
    for width in [180.0, 190.0] {
        state.widths.update(|all| all[0] = width);
        view.settle();
        let header = with_role(&mut view, Role::ColumnHeader);
        let body = with_role(&mut view, Role::Cell);
        assert_eq!(header[1].bounds.x0, width);
        assert_eq!(body[1].bounds.x0, width);
        let rows = with_role(&mut view, Role::Row);
        assert_eq!(rows[1].bounds.y0 - rows[0].bounds.y0, 28.0);
        view.assert_matches_full_repaint();
    }
    state.widths.update(|all| all[1] = 180.0);
    view.settle();
    view.event(InputEvent::Wheel {
        delta: Point { x: 45.0, y: 0.0 },
    });
    view.settle();
    for role in [Role::ColumnHeader, Role::Cell] {
        assert_eq!(with_role(&mut view, role)[1].bounds.x0, 145.0);
    }
    view.assert_matches_full_repaint();
}

#[test]
fn a_themed_resize_handle_leaves_the_rest_of_the_header_clickable() {
    let (mut view, state) = interactions_window();
    let sheet = Stylesheet::parse(
        "handle.css",
        "table > scroll-view { padding-left: 8px; }
         table-header-cell { border-width: 2px; }
         table-resize-handle { min-width: 36px; margin: 2px; background: #ff00ff; }",
    );
    assert!(sheet.diagnostics().is_empty());
    view.app().add_stylesheet(sheet);
    view.settle();
    view.click(Point { x: 160.0, y: 14.0 });
    view.settle();
    assert_eq!(state.sort.get(), Some((0, SortDirection::Ascending)));
    assert_eq!(view.pixel(174, 14), Some([255, 0, 255, 255]));
    assert_ne!(view.pixel(173, 14), Some([255, 0, 255, 255]));
    view.button_down(Point { x: 175.0, y: 14.0 });
    view.move_to(Point { x: 185.0, y: 14.0 });
    view.button_up(Point { x: 185.0, y: 14.0 });
    view.settle();
    assert_eq!(state.widths.get()[0], 190.0);
    assert_eq!(with_role(&mut view, Role::Cell)[1].bounds.x0, 190.0);
    assert_eq!(state.sort.get(), Some((0, SortDirection::Ascending)));
    view.assert_matches_full_repaint();
}

#[test]
fn a_column_narrowed_to_zero_keeps_its_sort_and_resize_targets() {
    use smudge_core::style::WritingDirection;

    for rtl in [false, true] {
        for minimum in [0.0, 3.0] {
            let (mut view, state) =
                window_with_size_column(Column::new("Size", 80.0, minimum, Align::Start, true));
            if rtl {
                view.app()
                    .set_writing_direction(WritingDirection::RightToLeft);
                view.settle();
            }
            let along = |dx: f32| if rtl { -dx } else { dx };
            let edge = |view: &mut Harness| {
                let header = with_role(view, Role::ColumnHeader)[1].bounds;
                let end = if rtl { header.x0 } else { header.x1 };
                Point {
                    x: end - along(2.0),
                    y: 14.0,
                }
            };
            let start = edge(&mut view);
            let closed = Point {
                x: start.x - along(100.0),
                ..start
            };
            view.button_down(start);
            view.move_to(closed);
            view.button_up(closed);
            view.settle();
            assert_eq!(state.widths.get(), [180.0, minimum]);
            let header = with_role(&mut view, Role::ColumnHeader)[1].bounds;
            let cell = with_role(&mut view, Role::Cell)[1].bounds;
            let inside = if rtl {
                header.x1 - 5.0
            } else {
                header.x0 + 5.0
            };
            view.click(Point { x: inside, y: 14.0 });
            view.settle();
            assert_eq!(state.sort.get(), Some((1, SortDirection::Ascending)));
            assert_eq!(header.width(), 16.0);
            assert_eq!((cell.x0, cell.x1), (header.x0, header.x1));
            let grip = edge(&mut view);
            view.button_down(grip);
            view.frame();
            assert_eq!(state.widths.get(), [180.0, minimum]);
            assert_eq!(edge(&mut view), grip);
            let wider = Point {
                x: grip.x + along(40.0),
                ..grip
            };
            view.move_to(wider);
            view.button_up(wider);
            view.settle();
            assert_eq!(state.widths.get(), [180.0, minimum + 40.0]);
            assert_eq!(state.sort.get(), Some((1, SortDirection::Ascending)));
            assert_eq!(
                with_role(&mut view, Role::Cell)[1].bounds.width(),
                minimum + 40.0
            );
            view.assert_matches_full_repaint();
        }
    }
}

/// Where the text fields above [`table_beside_an_input`] sit.
const INPUT: Point = Point { x: 75.0, y: 20.0 };
const OTHER_INPUT: Point = Point { x: 225.0, y: 20.0 };

struct TableBesideInput {
    harness: Harness,
    typed: RwSignal<String>,
    typed_other: RwSignal<String>,
    /// Shows a panel that traps the focus and holds the only button.
    dialog: RwSignal<bool>,
    rows: TableRows,
    focused: RwSignal<Option<u64>>,
    builds: Rc<Cell<usize>>,
}

/// An unsettled table of `count` rows, seven of them in view, under two text
/// fields, the first of which starts with the focus.
fn table_beside_an_input(count: u64) -> TableBesideInput {
    TextSystem::bundled_only().install();
    let typed = RwSignal::new(String::new());
    let rows = TableRows::new((0..count).collect());
    let builds = Rc::new(Cell::new(0));
    let view = table(
        [Column::new("Name", 180.0, 80.0, Align::Start, false)],
        {
            let rows = rows.clone();
            move || rows.get()
        },
        |row| *row,
        {
            let builds = Rc::clone(&builds);
            move |row, _| {
                builds.set(builds.get() + 1);
                label(format!("Item {row}"))
            }
        },
    )
    .width(px(300.0))
    .height(px(224.0));
    let focused = view.focused();
    let typed_other = RwSignal::new(String::new());
    let dialog = RwSignal::new(false);
    let input =
        |text: &RwSignal<String>| text_input(text.clone()).height(px(40.0)).width(px(150.0));
    let inputs = [input(&typed).autofocus(), input(&typed_other)];
    let shown = dialog.clone();
    let mut harness = Harness::new(300.0, 264.0, 1.0, move || {
        panel()
            .column()
            .child(panel().row().children(inputs))
            .child(view)
            .child(show(
                move || shown.get(),
                || {
                    panel().absolute().trap_focus().child(
                        panel()
                            .role(Role::Button)
                            .width(px(10.0))
                            .height(px(10.0))
                            .autofocus(),
                    )
                },
            ))
    });
    harness.move_to(Point { x: 100.0, y: 150.0 });
    TableBesideInput {
        harness,
        typed,
        typed_other,
        dialog,
        rows,
        focused,
        builds,
    }
}

fn wheel(harness: &mut Harness, down: f32) {
    harness.move_to(Point { x: 100.0, y: 150.0 });
    harness.event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: down },
    });
    harness.settle();
}

#[test]
fn a_table_row_that_reenters_the_window_leaves_the_focus_in_an_input() {
    let TableBesideInput {
        mut harness,
        typed,
        focused,
        ..
    } = table_beside_an_input(1_000);
    harness.settle();
    click_item(&mut harness, 2, Modifiers::default());
    assert_eq!(focused.get(), Some(2));
    harness.click(INPUT);
    harness.settle();
    for _ in 0..2 {
        wheel(&mut harness, 14_000.0);
        assert!(!row_names(&mut harness).contains(&"Item 2".to_owned()));
        wheel(&mut harness, -28_000.0);
        assert!(row_names(&mut harness).contains(&"Item 2".to_owned()));
        assert_eq!(focused_row_name(&mut harness), None);
        harness.type_text("a");
        harness.settle();
    }
    assert_eq!(typed.get(), "aa");

    harness.press_key(Key::Tab);
    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(
        focused_row_name(&mut harness).as_deref(),
        Some("Item 2"),
        "Tab still enters at the selected row"
    );
}

#[test]
fn a_queued_move_to_a_removed_row_leaves_the_focus_alone() {
    let ReorderedTable {
        mut harness, rows, ..
    } = reorderable_table(&[1, 2, 3], true);
    click_item(&mut harness, 1, Modifiers::default());
    harness.press_key(Key::End);
    rows.set(Rc::from([1, 2]));
    harness.settle();
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 1"));
    rows.set(Rc::from([1, 2, 3]));
    harness.settle();
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 1"));
}

#[test]
fn leaving_the_table_cancels_a_queued_keyboard_move() {
    let TableBesideInput {
        mut harness,
        typed,
        focused,
        ..
    } = table_beside_an_input(1_000);
    harness.settle();
    for by_tab in [true, false] {
        click_item(&mut harness, 0, Modifiers::default());
        harness.press_key(Key::End);
        assert_eq!(focused.get(), Some(999));
        if by_tab {
            harness.press_key(Key::Tab);
        } else {
            harness.click(INPUT);
        }
        harness.settle();
        assert_eq!(focused_row_name(&mut harness), None);
        assert_eq!(focused.get(), None);
        assert!(row_names(&mut harness).contains(&"Item 0".to_owned()));
        harness.type_text("a");
        harness.settle();
    }
    assert_eq!(typed.get(), "aa");

    click_item(&mut harness, 0, Modifiers::default());
    harness.press_key(Key::End);
    harness.settle();
    assert_eq!(focused_row_name(&mut harness).as_deref(), Some("Item 999"));
}

/// Asserts that the row of `item` holds the focus inside the table's body.
fn assert_focused_in_view(harness: &mut Harness, item: u64) {
    let nodes = harness.app().semantics_nodes();
    let row = nodes
        .iter()
        .find(|node| node.role == Role::Row && node.focused)
        .unwrap_or_else(|| panic!("the row of {item} takes the focus"));
    assert_eq!(cell_text(&nodes, row), format!("Item {item}"));
    assert!(
        row.bounds.y0 >= 68.0 && row.bounds.y1 <= 264.0,
        "the row is in view, not at {:?}",
        row.bounds
    );
}

#[test]
fn a_focus_request_reveals_a_distant_row_once() {
    for (count, before_layout) in [
        (1_000, true),
        (1_000, false),
        (100_000, true),
        (100_000, false),
    ] {
        let TableBesideInput {
            mut harness,
            typed,
            focused,
            builds,
            ..
        } = table_beside_an_input(count);
        let last = count - 1;
        if !before_layout {
            harness.settle();
            builds.set(0);
        }
        focused.set(Some(last));
        let frames = harness.settle();
        assert!(frames <= 3, "{frames} frames to settle");
        assert_focused_in_view(&mut harness, last);
        assert_eq!(focused.get(), Some(last));
        assert!(
            builds.get() <= 32,
            "no row in between mounts, {} were built",
            builds.get()
        );

        harness.press_key(Key::ArrowUp);
        harness.settle();
        assert_focused_in_view(&mut harness, last - 1);

        wheel(&mut harness, -28.0 * count as f32);
        assert!(row_names(&mut harness).contains(&"Item 0".to_owned()));
        harness.click(INPUT);
        harness.settle();
        harness.type_text("a");
        harness.settle();
        assert_eq!(typed.get(), "a");
        assert!(row_names(&mut harness).contains(&"Item 0".to_owned()));

        focused.set(focused.get());
        harness.settle();
        assert_focused_in_view(&mut harness, last - 1);
    }
}

#[test]
fn the_newest_focus_request_wins_and_follows_a_sort() {
    for before_layout in [true, false] {
        let TableBesideInput {
            mut harness,
            rows,
            focused,
            ..
        } = table_beside_an_input(1_000);
        if !before_layout {
            harness.settle();
        }
        focused.set(Some(500));
        focused.set(Some(999));
        rows.set((0..1_000).rev().collect());
        harness.settle();
        assert_focused_in_view(&mut harness, 999);
        assert!(row_names(&mut harness).contains(&"Item 998".to_owned()));

        focused.set(Some(500));
        click_item(&mut harness, 997, Modifiers::default());
        assert_focused_in_view(&mut harness, 997);
        assert_eq!(focused.get(), Some(997));

        harness.press_key(Key::End);
        focused.set(Some(500));
        harness.settle();
        assert_focused_in_view(&mut harness, 500);
    }
}

#[test]
fn a_canceled_focus_request_never_reaches_a_later_row() {
    type Cancel = fn(&RwSignal<Option<u64>>, &TableRows);
    let cancels: [Cancel; 4] = [
        |focused, _| focused.set(None),
        |focused, _| focused.set(Some(5_000)),
        |_, rows| rows.set((0..999).collect()),
        |_, rows| rows.set(Rc::from([])),
    ];
    for before_layout in [true, false] {
        for cancel in cancels {
            let TableBesideInput {
                mut harness,
                typed,
                rows,
                focused,
                ..
            } = table_beside_an_input(1_000);
            if !before_layout {
                harness.settle();
            }
            focused.set(Some(999));
            if before_layout {
                harness.frame();
            }
            cancel(&focused, &rows);
            harness.settle();
            rows.set((0..6_000).collect());
            harness.settle();
            assert!(row_names(&mut harness).contains(&"Item 0".to_owned()));
            wheel(&mut harness, 28.0 * 990.0);
            assert!(row_names(&mut harness).contains(&"Item 999".to_owned()));
            assert_eq!(focused_row_name(&mut harness), None);
            wheel(&mut harness, 28.0 * 4_000.0);
            assert!(row_names(&mut harness).contains(&"Item 5000".to_owned()));
            assert_eq!(focused_row_name(&mut harness), None);
            harness.type_text("a");
            assert_eq!(typed.get(), "a");
        }
    }
}

#[test]
fn a_focus_request_follows_a_mounted_row_out_of_the_window() {
    let TableBesideInput {
        mut harness,
        rows,
        focused,
        ..
    } = table_beside_an_input(1_000);
    harness.settle();
    rows.set((0..1_000).filter(|row| *row != 3).chain([3]).collect());
    focused.set(Some(3));
    harness.settle();
    assert_focused_in_view(&mut harness, 3);
    harness.press_key(Key::ArrowUp);
    harness.settle();
    assert_focused_in_view(&mut harness, 999);
}

#[test]
fn a_later_move_between_outside_controls_ends_a_focus_request() {
    for before_layout in [true, false] {
        for by_tab in [true, false] {
            let TableBesideInput {
                mut harness,
                typed,
                typed_other,
                focused,
                ..
            } = table_beside_an_input(1_000);
            if before_layout {
                focused.set(Some(999));
                harness.frame();
                harness.click(INPUT);
            } else {
                harness.settle();
                harness.click(INPUT);
                harness.settle();
                focused.set(Some(999));
            }
            if by_tab {
                harness.press_key(Key::Tab);
            } else {
                harness.click(OTHER_INPUT);
            }
            harness.settle();
            harness.type_text("a");
            assert_eq!(typed_other.get(), "a");
            assert_eq!(typed.get(), "");
            assert!(row_names(&mut harness).contains(&"Item 0".to_owned()));
            wheel(&mut harness, 28_000.0);
            assert!(row_names(&mut harness).contains(&"Item 999".to_owned()));
            assert_eq!(focused_row_name(&mut harness), None);

            harness.click(INPUT);
            focused.set(Some(500));
            harness.settle();
            assert_focused_in_view(&mut harness, 500);
        }
    }
}

#[test]
fn a_change_after_a_flush_still_ends_a_focus_request() {
    for clear in [true, false] {
        let TableBesideInput {
            mut harness,
            typed,
            focused,
            ..
        } = table_beside_an_input(1_000);
        harness.settle();
        focused.set(Some(3));
        smudge_core::reactive::flush();
        if clear {
            focused.set(None);
        } else {
            harness.click(INPUT);
        }
        harness.settle();
        assert_eq!(focused_row_name(&mut harness), None);
        harness.click(INPUT);
        harness.type_text("a");
        assert_eq!(typed.get(), "a");
    }
}

#[test]
fn a_focus_request_stays_behind_an_open_dialog() {
    let TableBesideInput {
        mut harness,
        dialog,
        focused,
        ..
    } = table_beside_an_input(1_000);
    harness.settle();
    harness.click(INPUT);
    dialog.set(true);
    harness.settle();
    for item in [3, 999] {
        focused.set(Some(item));
        harness.settle();
        assert_eq!(focused_row_name(&mut harness), None);
        assert!(with_role(&mut harness, Role::Button)[0].focused);
    }
    dialog.set(false);
    harness.settle();
    wheel(&mut harness, -28_000.0);
    wheel(&mut harness, 28_000.0);
    assert_eq!(focused_row_name(&mut harness), None);

    dialog.set(true);
    harness.settle();
    focused.set(Some(3));
    dialog.set(false);
    harness.settle();
    assert_focused_in_view(&mut harness, 3);
}

#[test]
fn the_later_of_a_focus_write_and_a_clear_in_one_handler_wins() {
    TextSystem::bundled_only().install();
    for (item, clear_last) in [(3, true), (999, true), (3, false), (999, false)] {
        let view = table(
            [Column::new("Name", 180.0, 80.0, Align::Start, false)],
            || (0..1_000_u64).collect(),
            |row| *row,
            |row, _| label(format!("Item {row}")),
        )
        .width(px(300.0))
        .height(px(224.0));
        let focused = view.focused();
        let mut harness = Harness::new(300.0, 264.0, 1.0, move || {
            let button = panel().width(px(300.0)).height(px(40.0)).focusable();
            panel()
                .column()
                .child(button.on_press(move || {
                    if clear_last {
                        focused.set(Some(item));
                        element::clear_focus();
                    } else {
                        element::clear_focus();
                        focused.set(Some(item));
                    }
                }))
                .child(view)
        });
        harness.settle();
        harness.click(INPUT);
        harness.settle();
        if clear_last {
            assert_eq!(harness.app().focused(), None);
            assert!(row_names(&mut harness).contains(&"Item 0".to_owned()));
        } else {
            assert_focused_in_view(&mut harness, item);
        }
    }
}
