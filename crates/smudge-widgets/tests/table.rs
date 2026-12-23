//! Whole-frame behavior of the table, driven through the headless harness:
//! the rows a hundred thousand row table mounts at three offsets, the
//! header that moves sideways with the body without either repainting,
//! the cells that clip their content, and what a screen reader hears.

use std::cell::Cell;
use std::rc::Rc;

use smudge_core::geometry::{Point, Size};
use smudge_core::input::InputEvent;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Align, px};
use smudge_core::text::TextScale;
use smudge_core::widget::panel;
use smudge_core::window;
use smudge_test::Harness;
use smudge_text::{LabelExt, TextSystem, label};

use smudge_widgets::{Column, table};

/// The rows of the test table.
const ROWS: u64 = 100_000;

/// Where the tests park the pointer, over the body of the table.
const POINTER: Point = Point { x: 100.0, y: 100.0 };

/// The table of `rows` in a window of 300 by 200, settled with the pointer
/// over its body. The columns are Name, 180 wide, and Size, 80 wide, so a
/// sideways scroll of 60 fits.
fn table_window(rows: RwSignal<Rc<[u64]>>, columns: usize) -> Harness {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        let rows = rows.clone();
        panel().child(
            table(
                (0..columns)
                    .map(|index| {
                        Column::new(format!("Column {index}"), 180.0, 40.0, Align::Start, false)
                    })
                    .collect::<Vec<_>>(),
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
            .height(px(200.0))
            .width(px(300.0)),
        )
    });
    harness.settle();
    harness.move_to(POINTER);
    harness
}

/// Wheels the table by `across` and `down` logical pixels.
fn wheel(harness: &mut Harness, across: f32, down: f32) {
    harness.event(InputEvent::Wheel {
        delta: Point { x: across, y: down },
    });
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

/// The first projected node with `role`.
fn first_role(harness: &mut Harness, role: Role) -> SemanticsNode {
    with_role(harness, role)
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("the window shows a {role:?}"))
}

/// The names of the mounted rows, in the order they are painted.
fn row_names(harness: &mut Harness) -> Vec<String> {
    let nodes = harness.app().semantics_nodes();
    nodes
        .iter()
        .filter(|node| node.role == Role::Row)
        .map(|row| {
            row.children
                .iter()
                .find_map(|&child| {
                    let cell = nodes.iter().find(|node| node.id == child)?;
                    Some(
                        cell.children
                            .iter()
                            .filter_map(|&grandchild| {
                                nodes
                                    .iter()
                                    .find(|node| node.id == grandchild)
                                    .and_then(|label| label.value.clone())
                            })
                            .next(),
                    )
                })
                .flatten()
                .unwrap_or_else(|| panic!("the row of {:?} has a cell", row.id))
        })
        .collect()
}

#[test]
fn a_hundred_thousand_rows_mount_a_window_of_rows() {
    // The body is 172 logical pixels tall, seven rows of 28 fill it and the
    // row that begins at the body's bottom edge makes eight; the overscan
    // adds four on each side.
    const MOUNTED_BOUND: usize = 16;
    let rows = RwSignal::new(Rc::from((0..ROWS).collect::<Vec<_>>()));
    let mut harness = table_window(rows, 2);

    let names = row_names(&mut harness);
    assert!(
        names.len() <= MOUNTED_BOUND,
        "the top mounts {} rows, at most {MOUNTED_BOUND}",
        names.len()
    );
    assert_eq!(names.first().map(String::as_str), Some("Item 0"));

    wheel(&mut harness, 0.0, 28_000.0);
    harness.settle();
    let names = row_names(&mut harness);
    assert!(
        names.len() <= MOUNTED_BOUND,
        "the middle mounts {} rows, at most {MOUNTED_BOUND}",
        names.len()
    );
    assert!(
        names.iter().any(|name| name == "Item 1000"),
        "the thousandth row is on screen"
    );

    wheel(&mut harness, 0.0, 10_000_000.0);
    harness.settle();
    let names = row_names(&mut harness);
    assert!(
        names.len() <= MOUNTED_BOUND,
        "the bottom mounts {} rows, at most {MOUNTED_BOUND}",
        names.len()
    );
    assert_eq!(
        names.last().map(String::as_str),
        Some("Item 99999"),
        "the last row is on screen"
    );
}

#[test]
fn a_sideways_scroll_moves_the_header_and_the_body_together() {
    let rows = RwSignal::new(Rc::from((0..ROWS).collect::<Vec<_>>()));
    let mut harness = table_window(rows, 2);

    let headers = with_role(&mut harness, Role::ColumnHeader);
    let cells = with_role(&mut harness, Role::Cell);
    let header_start = headers[0].bounds.x0;
    let cell_start = cells[0].bounds.x0;
    assert!((header_start - cell_start).abs() < 0.5, "they line up");

    wheel(&mut harness, 60.0, 0.0);
    let report = harness.frame();

    let headers = with_role(&mut harness, Role::ColumnHeader);
    let cells = with_role(&mut harness, Role::Cell);
    assert!(
        (headers[0].bounds.x0 - (header_start - 60.0)).abs() < 0.5,
        "the header moved left by the scroll"
    );
    assert!(
        (cells[0].bounds.x0 - (cell_start - 60.0)).abs() < 0.5,
        "the body moved left by the scroll"
    );
    assert_eq!(
        report.nodes_painted, 0,
        "neither's content repaints; both move under their offsets"
    );
    assert!(!report.damage.is_empty());
    harness.assert_matches_full_repaint();

    // The header never leaves the top of the table, whatever the body does.
    wheel(&mut harness, 0.0, 2_800.0);
    harness.settle();
    let headers = with_role(&mut harness, Role::ColumnHeader);
    assert!(
        (headers[0].bounds.y0 - 0.0).abs() < 0.5,
        "the header stays at the top"
    );
    let nodes = harness.app().semantics_nodes();
    let first_visible = nodes
        .iter()
        .find(|node| node.role == Role::Row && node.bounds.y0 >= 28.0 - 0.5)
        .and_then(|row| {
            let cell = row
                .children
                .first()
                .and_then(|&child| nodes.iter().find(|node| node.id == child))?;
            cell.children.iter().find_map(|&grandchild| {
                nodes
                    .iter()
                    .find(|node| node.id == grandchild)
                    .and_then(|label| label.value.clone())
            })
        });
    assert_eq!(
        first_visible.as_deref(),
        Some("Item 100"),
        "the body scrolled under it"
    );
}

#[test]
fn a_wide_cell_clips_to_its_column() {
    TextSystem::bundled_only().install();
    let long: Rc<[u64]> = Rc::from([0]);
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        let long = long.clone();
        panel().child(
            table(
                [
                    Column::new("Name", 120.0, 40.0, Align::Start, false),
                    Column::new(
                        "A header whose title is far wider than its column",
                        120.0,
                        40.0,
                        Align::Start,
                        false,
                    ),
                ],
                move || long.clone(),
                |row| *row,
                |row, column_index| {
                    let text = if column_index == 0 {
                        format!("A cell whose text runs far past the column it sits in, row {row}")
                    } else {
                        format!("{row}")
                    };
                    label(text).max_lines(Some(1))
                },
            )
            .height(px(200.0))
            .width(px(300.0)),
        )
    });
    harness.settle();

    let cells = with_role(&mut harness, Role::Cell);
    let headers = with_role(&mut harness, Role::ColumnHeader);
    for cell in &cells {
        assert!(
            cell.bounds.x1 - cell.bounds.x0 <= 120.5,
            "the cell lays out at its column's width"
        );
        assert!(
            cell.bounds.y1 - cell.bounds.y0 <= 28.5,
            "the cell keeps one line's height"
        );
    }
    for header in &headers {
        assert!(
            header.bounds.x1 - header.bounds.x0 <= 120.5,
            "the header cell lays out at its column's width"
        );
    }

    // And the table under it stays as tall as the header and the body say,
    // whatever the text inside it runs to.
    let table = first_role(&mut harness, Role::Table);
    assert!((table.bounds.y1 - table.bounds.y0 - 200.0).abs() < 0.5);
}

#[test]
fn the_projection_reports_counts_and_indexes() {
    let rows = RwSignal::new(Rc::from((0..ROWS).collect::<Vec<_>>()));
    let mut harness = table_window(rows, 2);

    let table = first_role(&mut harness, Role::Table);
    assert_eq!(table.row_count, Some(100_000));
    assert_eq!(table.column_count, Some(2));

    let headers = with_role(&mut harness, Role::ColumnHeader);
    assert_eq!(headers.len(), 2, "both headers are mounted");
    for (index, header) in headers.iter().enumerate() {
        assert_eq!(header.column_index, Some(index), "header {index}");
    }

    let rows = with_role(&mut harness, Role::Row);
    assert!(
        rows.iter().all(|row| row.row_index.is_some()),
        "every mounted row reports its index"
    );
    let first_row_index = rows[0].row_index.unwrap();
    let cells = with_role(&mut harness, Role::Cell);
    assert_eq!(cells.len(), rows.len() * 2, "two cells per mounted row");
    for (at, cell) in cells.iter().enumerate() {
        assert_eq!(
            cell.row_index,
            Some(first_row_index + at / 2),
            "the cell names its row"
        );
        assert_eq!(cell.column_index, Some(at % 2), "the cell names its column");
    }
}

#[test]
fn rtl_table_header_and_body_scroll_toward_the_same_columns() {
    let rows = RwSignal::new(Rc::from([0, 1, 2]));
    let mut harness = table_window(rows, 3);
    harness
        .app()
        .set_writing_direction(smudge_core::style::WritingDirection::RightToLeft);
    harness.settle();
    harness.move_to(POINTER);
    let start = |harness: &mut Harness, role| first_role(harness, role).bounds.x0;
    assert_eq!(start(&mut harness, Role::ColumnHeader), 120.0);
    assert_eq!(start(&mut harness, Role::Cell), 120.0);
    wheel(&mut harness, 45.0, 0.0);
    let report = harness.frame();
    assert_eq!(start(&mut harness, Role::ColumnHeader), 165.0);
    assert_eq!(start(&mut harness, Role::Cell), 165.0);
    assert_eq!(report.nodes_painted, 0);
    harness.assert_matches_full_repaint();
}

#[test]
fn dragging_the_rtl_inline_end_left_widens_the_correct_column() {
    use smudge_core::input::PointerButton;
    use smudge_core::style::WritingDirection;

    let rows = RwSignal::new(Rc::from([0, 1, 2]));
    let mut harness = table_window(rows, 2);
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.settle();
    let before = first_role(&mut harness, Role::ColumnHeader).bounds;
    let edge = Point {
        x: before.x0 + 2.0,
        y: (before.y0 + before.y1) / 2.0,
    };
    let outward = Point {
        x: edge.x - 24.0,
        y: edge.y,
    };
    harness.move_to(edge);
    harness.event(InputEvent::pointer_down(edge, PointerButton::Primary));
    harness.move_to(outward);
    harness.frame();
    let intermediate = first_role(&mut harness, Role::ColumnHeader).bounds;
    assert_eq!(intermediate.width(), before.width() + 24.0);
    let farther = Point {
        x: outward.x - 10.0,
        ..outward
    };
    harness.move_to(farther);
    harness.event(InputEvent::pointer_up(farther, PointerButton::Primary));
    harness.settle();
    let after = first_role(&mut harness, Role::ColumnHeader).bounds;
    assert_eq!(
        after.width(),
        before.width() + 34.0,
        "the drag keeps the same origin across layout frames"
    );
    assert_eq!(after.x1, before.x1, "the column keeps its inline start");
    harness.assert_matches_full_repaint();
}

#[test]
fn wheel_before_a_frame_does_not_change_a_captured_resize_delta() {
    use smudge_core::input::PointerButton;

    let rows = RwSignal::new(Rc::from([0, 1, 2]));
    let mut harness = table_window(rows, 3);
    let before = first_role(&mut harness, Role::ColumnHeader).bounds;
    let edge = Point {
        x: before.x1 - 2.0,
        y: (before.y0 + before.y1) / 2.0,
    };
    harness.move_to(edge);
    harness.event(InputEvent::pointer_down(edge, PointerButton::Primary));
    harness.move_to(Point { y: 100.0, ..edge });
    wheel(&mut harness, 45.0, 0.0);
    let moved = Point {
        x: edge.x + 8.0,
        y: 100.0,
    };
    harness.move_to(moved);
    harness.event(InputEvent::pointer_up(moved, PointerButton::Primary));
    harness.settle();
    let after = first_role(&mut harness, Role::ColumnHeader).bounds;
    assert_eq!(after.x0, before.x0 - 45.0, "the wheel scrolled the header");
    assert_eq!(
        after.width(),
        before.width() + 8.0,
        "only pointer travel sets the width"
    );
}

#[test]
fn a_resized_column_keeps_its_bounds_when_cell_padding_no_longer_fits() {
    use smudge_core::style::WritingDirection;
    use smudge_core::stylesheet::Stylesheet;

    for rtl in [false, true] {
        let rows = RwSignal::new(Rc::from([0, 1, 2]));
        let mut view = table_window(rows, 2);
        if rtl {
            view.app()
                .set_writing_direction(WritingDirection::RightToLeft);
        }
        let sheet = Stylesheet::parse(
            "cells.css",
            "table-row:selected table-cell { padding: 16px 24px; background: #00ffff; }
             table-header table-header-cell { padding: 0 30px; background: #ff00ff; }
             table-header-cell > table-resize-handle { background: #00ff00; }",
        );
        assert!(sheet.diagnostics().is_empty());
        view.app().add_stylesheet(sheet);
        view.settle();
        let x = |offset: f32| if rtl { 300.0 - offset } else { offset };
        let drag = |view: &mut Harness, from, to| {
            view.button_down(Point {
                x: x(from),
                y: 14.0,
            });
            view.move_to(Point { x: x(to), y: 14.0 });
            view.button_up(Point { x: x(to), y: 14.0 });
            view.settle();
        };
        view.click(Point {
            x: x(16.0),
            y: 42.0,
        });
        view.settle();
        drag(&mut view, 178.0, 38.0);
        for width in [40.0, 80.0] {
            let headers = with_role(&mut view, Role::ColumnHeader);
            let cells = with_role(&mut view, Role::Cell);
            assert_eq!(headers[0].bounds.width(), width);
            assert_eq!(cells[0].bounds.width(), width);
            assert_eq!(cells[0].bounds.height(), 28.0);
            assert_eq!(cells[1].bounds.x0, headers[1].bounds.x0);
            assert_eq!(
                view.pixel(x(width - 2.0) as u32, 14),
                Some([0, 255, 0, 255])
            );
            assert_eq!(view.pixel(x(4.0) as u32, 14), Some([255, 0, 255, 255]));
            assert_eq!(view.pixel(x(4.0) as u32, 42), Some([0, 255, 255, 255]));
            assert_ne!(view.pixel(x(4.0) as u32, 57), Some([0, 255, 255, 255]));
            view.assert_matches_full_repaint();
            if width == 40.0 {
                drag(&mut view, 38.0, 78.0);
            }
        }
    }
}

#[test]
fn a_prebuilt_table_mounts_its_rows_and_follows_their_edits() {
    let rows: RwSignal<Rc<[u64]>> = RwSignal::new(Rc::from([7, 3, 11]));
    let captured = Rc::new(());
    let retained = Rc::downgrade(&captured);
    let builds = Rc::new(Cell::new(0));
    let build = |rows: RwSignal<Rc<[u64]>>, captured: Rc<()>, builds: Rc<Cell<u32>>| {
        TextSystem::bundled_only().install();
        table(
            [Column::new("Name", 180.0, 40.0, Align::Start, false)],
            move || rows.get(),
            |row| *row,
            move |row, _| {
                let _ = &captured;
                builds.set(builds.get() + 1);
                label(format!("Item {row}"))
            },
        )
        .height(px(200.0))
        .width(px(300.0))
    };

    let unmounted = build(rows.clone(), Rc::clone(&captured), Rc::clone(&builds));
    drop(unmounted);
    assert_eq!(Rc::strong_count(&captured), 1);

    let view = build(rows.clone(), captured, Rc::clone(&builds));
    let mut prebuilt = Harness::new(300.0, 200.0, 1.0, move || panel().child(view));
    let ordinary_rows = rows.clone();
    let mut ordinary = Harness::new(300.0, 200.0, 1.0, move || {
        panel().child(build(ordinary_rows, Rc::new(()), Rc::new(Cell::new(0))))
    });
    prebuilt.settle();
    ordinary.settle();
    assert_eq!(row_names(&mut prebuilt), ["Item 7", "Item 3", "Item 11"]);
    prebuilt.assert_matches(&ordinary);
    assert_eq!(builds.get(), 3);

    rows.set(Rc::from([3, 5]));
    assert!(prebuilt.woken(), "an edit alone wakes the app");
    prebuilt.settle();
    ordinary.settle();
    assert_eq!(row_names(&mut prebuilt), ["Item 3", "Item 5"]);
    prebuilt.assert_matches(&ordinary);
    assert_eq!(builds.get(), 4, "only the new row is built");

    rows.set((0..100_000).collect());
    prebuilt.settle();
    builds.set(0);
    prebuilt.move_to(POINTER);
    wheel(&mut prebuilt, 0.0, 28_000.0);
    prebuilt.settle();
    assert!(row_names(&mut prebuilt).contains(&"Item 1000".to_owned()));
    assert!(
        builds.get() <= 16,
        "a scroll builds only the rows it brings in, not {}",
        builds.get()
    );

    drop(prebuilt);
    assert!(
        retained.upgrade().is_none(),
        "the mounted view holds the cells"
    );
    builds.set(0);
    rows.set(Rc::from([1]));
    ordinary.settle();
    assert_eq!(builds.get(), 0);
}

#[test]
fn a_prebuilt_table_reads_its_rows_inside_the_app_that_mounts_it() {
    TextSystem::bundled_only().install();
    let captured = Rc::new(());
    let retained = Rc::downgrade(&captured);
    let view = table(
        [Column::new("Name", 180.0, 40.0, Align::Start, false)],
        move || {
            let _ = &captured;
            (0..window::scale() as u64).collect()
        },
        |row| *row,
        |row, _| label(format!("Item {row}")),
    )
    .height(px(200.0))
    .width(px(300.0));
    let mut harness = Harness::new(300.0, 200.0, 2.0, move || view);
    harness.settle();
    assert_eq!(row_names(&mut harness), ["Item 0", "Item 1"]);
    harness.app().set_viewport(Size::new(300.0, 200.0), 3.0);
    harness.settle();
    assert_eq!(row_names(&mut harness).len(), 3);

    drop(harness);
    assert!(retained.upgrade().is_none());
}

#[test]
fn the_rows_and_the_header_grow_with_the_text_the_person_wants() {
    let rows: Rc<[u64]> = (0..ROWS).collect();
    let mut harness = table_window(RwSignal::new(rows), 2);
    for (times, height) in [(2.0, 56.0), (0.5, 28.0), (1.0, 28.0)] {
        let scale = TextScale::sampled(TextScale::SAMPLED.map(|size| times * size));
        harness.app().set_text_scale(scale);
        harness.settle();
        let header = first_role(&mut harness, Role::ColumnHeader).bounds;
        let rows = with_role(&mut harness, Role::Row);
        assert_eq!(header.height(), height, "{times}");
        for (at, row) in rows.iter().enumerate() {
            let top = header.y1 + at as f32 * height;
            assert_eq!([row.bounds.y0, row.bounds.y1], [top, top + height]);
        }
        let cell = first_role(&mut harness, Role::Cell).bounds;
        assert_eq!(cell.height(), height, "{times}");
        let text = first_role(&mut harness, Role::Label).bounds;
        assert!(text.height() <= height, "{text:?} is cut off");
    }
}
