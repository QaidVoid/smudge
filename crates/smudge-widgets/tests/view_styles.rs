//! Data views and their themeable parts under real pointer and keyboard input.

use std::rc::Rc;

use smudge_core::geometry::{Color, Point};
use smudge_core::input::Key;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Align, Direction, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::TextSystem;
use smudge_widgets::{
    Column, ScrollAxis, ScrollExt, reorderable_list, scroll, split, table, tree_view,
};

const MAGENTA: [u8; 4] = [255, 0, 255, 255];
const CYAN: [u8; 4] = [0, 255, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

fn apply(view: &mut Harness, rules: &str) {
    let sheet = Stylesheet::parse("views.css", rules);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    view.app().add_stylesheet(sheet);
    view.settle();
    view.assert_matches_full_repaint();
}

#[test]
fn each_scrollbar_takes_its_own_track_and_thumb_rules_and_moves_the_hit_area() {
    let mut view = Harness::new(200.0, 100.0, 1.0, || {
        scroll(panel().width(px(400.0)).height(px(200.0))).axis(ScrollAxis::Both)
    });
    view.settle();
    let thumb = Point { x: 196.0, y: 10.0 };
    assert_eq!(view.pixel(196, 10), Some([204, 204, 204, 255]));
    view.move_to(thumb);
    view.settle();
    assert_eq!(view.pixel(196, 10), Some([102, 102, 102, 255]));
    view.button_down(thumb);
    view.settle();
    assert_eq!(view.pixel(196, 10), Some([26, 26, 26, 255]));
    view.button_up(thumb);
    view.move_to(Point { x: 20.0, y: 20.0 });

    apply(
        &mut view,
        "
        scroll-view { background: #ff00ff; }
        scrollbar.vertical { background: #00ffff; width: 20px; padding: 0 5px; }
        scrollbar.horizontal { background: #00ff00; height: 20px; padding: 5px 0; }
        scrollbar.vertical scrollbar-thumb { background: #00ff00; }
        scrollbar.horizontal scrollbar-thumb { background: #00ffff; }
        ",
    );
    for at in 0..=20 {
        let (vertical, horizontal) = match at {
            0 => (MAGENTA, MAGENTA),
            6..=15 => (GREEN, CYAN),
            _ => (CYAN, GREEN),
        };
        assert_eq!(view.pixel(179 + at, 10), Some(vertical), "vertical at {at}");
        assert_eq!(
            view.pixel(10, 79 + at),
            Some(horizontal),
            "horizontal at {at}"
        );
    }
    assert_eq!(view.pixel(181, 81), Some(MAGENTA), "clear corner");
    view.click(Point { x: 181.0, y: 74.0 });
    view.settle();
    assert_eq!(view.pixel(190, 10), Some(CYAN));
    view.move_to(Point { x: 190.0, y: 74.0 });
    view.settle();
    assert_eq!(view.pixel(190, 74), Some([102, 102, 102, 255]));
    view.move_to(Point { x: 20.0, y: 20.0 });
    view.settle();
    assert_eq!(view.pixel(190, 74), Some(GREEN));
    view.assert_matches_full_repaint();
}

#[test]
fn a_themed_drop_indicator_marks_the_landing_without_moving_the_rows() {
    let items = RwSignal::new(vec![0, 1, 2, 3]);
    let mut view = Harness::new(260.0, 180.0, 1.0, || {
        reorderable_list(items.clone(), |n| *n, 40.0, |_| panel().height(px(40.0)))
    });
    apply(
        &mut view,
        "scroll-view drop-indicator { background: #ff00ff; height: 5px; }",
    );
    let over = Point { x: 180.0, y: 85.0 };
    view.button_down(Point { x: 180.0, y: 20.0 });
    view.move_to(over);
    view.settle();
    for y in 79..86 {
        assert_eq!(
            view.pixel(50, y) == Some(MAGENTA),
            (80..85).contains(&y),
            "row at {y}"
        );
    }
    view.button_up(over);
    view.settle();
    assert_eq!(items.get(), vec![1, 0, 2, 3]);
    assert_ne!(view.pixel(50, 80), Some(MAGENTA));
    view.assert_matches_full_repaint();
}

#[test]
fn keyboard_focus_and_motion_repaint_the_themed_split_divider() {
    let mut view = Harness::new(200.0, 100.0, 1.0, || {
        split(Direction::Row, panel(), panel())
    });
    view.settle();
    assert_eq!(view.pixel(103, 50), Some([204, 204, 204, 255]));
    view.press_key(Key::Tab);
    view.settle();
    assert_eq!(view.pixel(103, 50), Some([0, 95, 204, 255]));
    view.click(Point { x: 10.0, y: 50.0 });
    apply(
        &mut view,
        "
        split { background: #00ffff; }
        split-divider { background: #ff00ff; }
        split-divider:focus-visible { background: #00ff00; }
        ",
    );
    assert_eq!(view.pixel(99, 50), Some(CYAN));
    assert_eq!(view.pixel(100, 50), Some(MAGENTA));
    assert_eq!(view.pixel(105, 50), Some(MAGENTA));
    assert_eq!(view.pixel(106, 50), Some(CYAN));
    view.press_key(Key::Tab);
    view.settle();
    assert_eq!(view.pixel(103, 50), Some(GREEN));
    view.press_key(Key::ArrowRight);
    view.settle();
    assert_eq!(view.pixel(103, 50), Some(CYAN));
    assert_eq!(view.pixel(119, 50), Some(GREEN));
    view.assert_matches_full_repaint();
}

fn data_table() -> Harness {
    TextSystem::bundled_only().install();
    let mut view = Harness::new(200.0, 152.0, 1.0, || {
        table(
            vec![Column::new("Q", 180.0, 40.0, Align::Start, true)],
            || Rc::from([1, 2]),
            |n| *n,
            |_, _| {
                panel()
                    .width(px(4.0))
                    .height(px(4.0))
                    .background(Color::BLACK)
            },
        )
    });
    view.settle();
    view
}

#[test]
fn a_sortable_header_themes_the_title_arrow_and_resize_handle_independently() {
    let mut view = data_table();
    apply(&mut view, "table-header { background: #ff00ff; }");
    assert_eq!(view.pixel(100, 8), Some(MAGENTA));
    apply(
        &mut view,
        "
        table-header-cell { background: #00ffff; padding: 0 20px; }
        table-heading { background: #000000; column-gap: 24px; }
        table-header-cell label { color: #ff00ff; }
        table-sort-arrow { color: #00ff00; width: 18px; height: 18px; }
        table-resize-handle { background: #ff00ff; }
        ",
    );
    assert_eq!(view.pixel(19, 14), Some(CYAN));
    assert_eq!(view.pixel(100, 14), Some(CYAN));
    assert_eq!(view.pixel(177, 14), Some(MAGENTA));
    let green_arrow = |v: &Harness| {
        (5..23).any(|y| (52..78).filter(|&x| v.pixel(x, y) == Some(GREEN)).count() >= 10)
    };
    assert!(!green_arrow(&view));
    view.click(Point { x: 90.0, y: 14.0 });
    view.settle();
    assert_eq!(view.pixel(43, 14), Some([0, 0, 0, 255]), "heading gap");
    assert!(
        (5..23).any(|y| (20..36).any(|x| {
            let [r, g, b, _] = view.pixel(x, y).expect("inside the title");
            r.min(b).saturating_sub(g) > 48
        })),
        "label ink"
    );
    assert!(green_arrow(&view));
    view.button_down(Point { x: 177.0, y: 14.0 });
    view.move_to(Point { x: 187.0, y: 14.0 });
    view.button_up(Point { x: 187.0, y: 14.0 });
    view.settle();
    assert_eq!(view.pixel(177, 14), Some(CYAN));
    assert_eq!(view.pixel(187, 14), Some(MAGENTA));
    assert!(green_arrow(&view));
    view.assert_matches_full_repaint();
}

#[test]
fn table_selection_and_cell_insets_follow_the_sheet_on_mounted_rows() {
    let mut view = data_table();
    assert_eq!(view.pixel(8, 42), Some([0, 0, 0, 255]));
    view.click(Point { x: 80.0, y: 40.0 });
    view.settle();
    assert_eq!(view.pixel(80, 40), Some([204, 229, 255, 255]));
    apply(
        &mut view,
        "
        table { background: #ff00ff; }
        table-row { background: #00ffff; }
        table-row:selected { background: #00ff00; }
        ",
    );
    assert_eq!(view.pixel(80, 120), Some(MAGENTA));
    assert_eq!(view.pixel(80, 40), Some(GREEN));
    assert_eq!(view.pixel(80, 68), Some(CYAN));
    view.click(Point { x: 80.0, y: 68.0 });
    view.settle();
    assert_eq!(view.pixel(80, 40), Some(CYAN));
    assert_eq!(view.pixel(80, 68), Some(GREEN));
    apply(
        &mut view,
        "table-row:selected table-cell { background: #ff00ff; padding: 0 20px; }",
    );
    assert_eq!(view.pixel(8, 42), Some([0, 0, 0, 255]));
    assert_eq!(view.pixel(8, 70), Some(MAGENTA));
    assert_eq!(view.pixel(20, 70), Some([0, 0, 0, 255]));
}

#[test]
fn tree_item_selection_and_expansion_style_the_current_rows() {
    let mut view = Harness::new(200.0, 128.0, 1.0, || {
        tree_view(
            || Rc::from([1]),
            |n| if *n == 1 { Rc::from([2]) } else { Rc::from([]) },
            |n| *n,
            24.0,
            |_, _| panel().height(px(24.0)),
        )
    });
    view.settle();
    view.click(Point { x: 60.0, y: 12.0 });
    view.settle();
    assert_eq!(view.pixel(60, 12), Some([204, 229, 255, 255]));
    apply(
        &mut view,
        "
        tree { background: #000000; }
        tree-item { background: #00ffff; }
        tree-item:selected { background: #ff00ff; }
        tree-item:expanded { background: #00ff00; }
        ",
    );
    assert_eq!(view.pixel(60, 12), Some(MAGENTA));
    assert_eq!(view.pixel(60, 36), Some([0, 0, 0, 255]));
    view.press_key(Key::ArrowRight);
    view.settle();
    assert_eq!(view.pixel(60, 12), Some(GREEN));
    assert_eq!(view.pixel(60, 36), Some(CYAN));
    view.click(Point { x: 60.0, y: 36.0 });
    view.settle();
    assert_eq!(view.pixel(60, 12), Some(GREEN));
    assert_eq!(view.pixel(60, 36), Some(MAGENTA));
    view.assert_matches_full_repaint();
    view.press_key(Key::ArrowLeft);
    view.settle();
    view.press_key(Key::ArrowLeft);
    view.settle();
    assert_eq!(view.pixel(60, 12), Some(CYAN));
    assert_eq!(view.pixel(60, 36), Some([0, 0, 0, 255]));
    view.assert_matches_full_repaint();
}

#[test]
fn scrollbar_constraints_keep_the_rest_of_the_content_clickable() {
    for (constraints, thickness, thumb) in [
        (
            "scrollbar { min-width: 20px; min-height: 20px; }",
            20,
            2..18,
        ),
        ("scrollbar { max-width: 3px; max-height: 3px; }", 4, 2..2),
        ("scrollbar { border: 1px solid #00ffff; }", 8, 3..5),
        (
            "scrollbar-thumb { min-width: 20px; min-height: 20px; }",
            8,
            2..8,
        ),
        (
            "scrollbar-thumb { max-width: 3px; max-height: 3px; }",
            8,
            2..5,
        ),
        ("scrollbar-thumb { padding: 10px; margin: 3px; }", 8, 2..6),
        ("scrollbar-thumb { border: 1px solid #00ff00; }", 8, 2..6),
    ] {
        let presses = RwSignal::new(0);
        let mut view = Harness::new(200.0, 100.0, 1.0, || {
            let count = presses.clone();
            scroll(
                panel()
                    .width(px(400.0))
                    .height(px(200.0))
                    .on_press(move || count.update(|n| *n += 1)),
            )
            .axis(ScrollAxis::Both)
        });
        apply(
            &mut view,
            &format!(
                "
            scrollbar {{ background: #00ffff; }}
            scrollbar-thumb {{ border-radius: 0; background: #00ff00; }}
            {constraints}
        "
            ),
        );
        let (left, top) = (200 - thickness, 100 - thickness);
        view.click(Point {
            x: left as f32 - 1.0,
            y: 74.0,
        });
        view.settle();
        assert_eq!(presses.get(), 1, "beside the vertical track: {constraints}");
        view.click(Point {
            x: 160.0,
            y: top as f32 - 1.0,
        });
        view.settle();
        assert_eq!(
            presses.get(),
            2,
            "above the horizontal track: {constraints}"
        );
        for offset in 0..thickness {
            let color = if thumb.contains(&offset) { GREEN } else { CYAN };
            assert_eq!(
                view.pixel(left + offset, 10),
                Some(color),
                "vertical {offset}: {constraints}"
            );
            assert_eq!(
                view.pixel(10, top + offset),
                Some(color),
                "horizontal {offset}: {constraints}"
            );
        }
        view.assert_matches_full_repaint();
    }
}
