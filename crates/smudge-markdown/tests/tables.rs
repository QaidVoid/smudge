//! How a markdown table sizes its columns and scrolls, driven through the
//! headless harness with the bundled fonts.

use smudge_core::geometry::{Point, Rect};
use smudge_core::input::InputEvent;
use smudge_core::style::pct;
use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown};
use smudge_test::Harness;
use smudge_text::{TextSystem, current_text_style};

/// The window the view fills.
const WINDOW: (f32, f32) = (400.0, 240.0);

/// The space between the text of two neighboring cells: the padding of
/// six pixels and the border of one pixel on each cell's side.
const BETWEEN_CELLS: f32 = 14.0;

/// A harness that shows `text` in a view filling the window.
fn view_of(text: &str) -> Harness {
    TextSystem::bundled_only().install();
    let source = MarkdownSource::new();
    source.push(text);
    let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
        markdown(&source, MarkdownOptions::default())
            .width(pct(100.0))
            .height(pct(100.0))
    });
    harness.frame();
    harness.settle();
    harness
}

/// The bounds of every text the view shows, in tree order.
fn texts(harness: &mut Harness) -> Vec<Rect> {
    let mut rects = Vec::new();
    harness.app().visit_nodes(|_, name, rect| {
        if name.rsplit("::").next() == Some("RichText") {
            rects.push(rect);
        }
    });
    rects
}

/// Asserts that each text of `row` starts where the cell before it ends,
/// so every column is as wide as the text it holds.
fn assert_natural(row: &[Rect]) {
    for pair in row.windows(2) {
        assert!(
            (pair[1].x0 - pair[0].x1 - BETWEEN_CELLS).abs() <= 1.0,
            "columns at their natural width: {row:?}"
        );
    }
}

#[test]
fn a_narrow_table_keeps_its_natural_column_widths() {
    let mut harness = view_of("| Name | A much longer header |\n|---|---|\n| x | y |\n");
    let rects = texts(&mut harness);
    assert_eq!(rects.len(), 4);
    assert_natural(&rects[..2]);
    assert!(
        rects[1].x1 + BETWEEN_CELLS / 2.0 < WINDOW.0 - 100.0,
        "the table does not stretch to the view: {rects:?}"
    );
    assert_eq!(rects[2].x0, rects[0].x0);
    assert_eq!(rects[3].x0, rects[1].x0);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_wide_table_scrolls_sideways_with_every_cell_at_its_natural_width() {
    let long = "word ".repeat(80);
    let mut harness = view_of(&format!(
        "| First column | Second column | Third column | Fourth column | Notes |\n\
         |---|---|---|---|---|\n\
         | one | two | three | four | {long}|\n"
    ));
    let rects = texts(&mut harness);
    assert_eq!(rects.len(), 10);
    let line = rects[0].height();
    assert!(
        rects[..9].iter().all(|rect| rect.height() == line),
        "no cell under the cap wraps: {rects:?}"
    );
    assert_natural(&rects[..4]);
    assert!(rects[3].x1 > WINDOW.0, "the table is wider than the view");
    let notes = rects[9];
    let cap = current_text_style().size * 40.0;
    assert!(
        notes.width() <= cap - 2.0 * BETWEEN_CELLS / 2.0 && notes.height() > line,
        "a cell past the cap wraps: {notes:?}"
    );

    harness.move_to(Point {
        x: 100.0,
        y: (rects[0].y0 + rects[0].y1) / 2.0,
    });
    harness.event(InputEvent::Wheel {
        delta: Point { x: 120.0, y: 0.0 },
    });
    harness.settle();
    let moved = texts(&mut harness);
    assert_eq!(
        moved[0].x0,
        rects[0].x0 - 120.0,
        "the table scrolls sideways"
    );
    assert_eq!(moved[0].y0, rects[0].y0);
    harness.assert_matches_full_repaint();
}

#[test]
fn narrow_and_wide_tables_draw_as_designed() {
    let harness = view_of(
        "| Name | Count |\n|:---|---:|\n| apples | 3 |\n\n\
         | First column | Second column | Third column | Fourth column |\n\
         |---|---|---|---|\n| one | two | three | four |\n",
    );
    harness.assert_matches_full_repaint();
    insta::assert_binary_snapshot!(".png", harness.png());
}
