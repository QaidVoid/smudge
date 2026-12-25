//! Whole-frame behavior of the split, driven through the headless harness.

use smudge_core::geometry::{Point, Size};
use smudge_core::input::{Key, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{Direction, WritingDirection, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorScheme, ColorToken};
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_widgets::{ScrollExt, SplitExt, column, scroll, split};

/// The window the splits sit in.
const WINDOW: Size = Size {
    width: 400.0,
    height: 200.0,
};

/// The rectangles of the direct children of the outermost split, as left,
/// top, right and bottom: the first pane, the divider and the second pane.
fn parts(harness: &Harness) -> Vec<[f32; 4]> {
    let dump = harness.layout_dump();
    let mut lines = dump.lines();
    let Some(split) = lines
        .by_ref()
        .find(|line| line.trim_start().starts_with("Split ["))
    else {
        panic!("the layout holds a split");
    };
    let depth = split.len() - split.trim_start().len();
    lines
        .take_while(|line| line.len() - line.trim_start().len() > depth)
        .filter(|line| line.len() - line.trim_start().len() == depth + 2)
        .map(rect)
        .collect()
}

/// The rectangle a line of the layout dump shows, as left, top, right and
/// bottom.
fn rect(line: &str) -> [f32; 4] {
    let start = line.find('[').expect("a rectangle") + 1;
    let values: Vec<f32> = line[start..line.len() - 1]
        .split(", ")
        .map(|value| value.parse().expect("numbers"))
        .collect();
    [values[0], values[1], values[2], values[3]]
}

/// Builds a row split with `ratio` and the given minimums, filling the
/// window, and settles it.
fn row_split(ratio: RwSignal<f32>, min_first: f32, min_second: f32) -> Harness {
    let mut harness = Harness::new(WINDOW.width, WINDOW.height, 1.0, move || {
        split(Direction::Row, panel(), panel())
            .ratio(ratio.clone())
            .min_first(min_first)
            .min_second(min_second)
    });
    harness.frame();
    harness.settle();
    harness
}

/// The middle of the divider, from its rectangle.
fn divider_middle(harness: &Harness) -> Point {
    let divider = parts(harness)[1];
    Point {
        x: (divider[0] + divider[2]) / 2.0,
        y: (divider[1] + divider[3]) / 2.0,
    }
}

#[test]
fn dragging_the_divider_moves_it_and_writes_the_ratio() {
    let ratio = RwSignal::new(0.5);
    let mut harness = row_split(ratio.clone(), 0.0, 0.0);
    assert_eq!(parts(&harness)[0][2], 200.0, "the first pane takes half");

    let start = divider_middle(&harness);
    harness.button_down(start);
    harness.move_to(Point {
        x: start.x + 100.0,
        y: start.y,
    });
    harness.button_up(Point {
        x: start.x + 100.0,
        y: start.y,
    });
    harness.frame();

    assert_eq!(ratio.get(), 0.75, "the first pane took three quarters");
    let parts = parts(&harness);
    assert_eq!(
        parts[0][2], 300.0,
        "the first pane ends where the drag ended"
    );
    assert_eq!(parts[1][0], 300.0, "the divider follows it");
    assert_eq!(parts[2][2], 400.0, "the second pane fills the rest");
    harness.assert_matches_full_repaint();
}

#[test]
fn the_minimums_hold_past_a_drag_and_a_smaller_window() {
    let ratio = RwSignal::new(0.5);
    let mut harness = row_split(ratio.clone(), 100.0, 120.0);

    let start = divider_middle(&harness);
    harness.button_down(start);
    harness.move_to(Point {
        x: 395.0,
        y: start.y,
    });
    harness.frame();
    assert_eq!(
        400.0 - parts(&harness)[2][0],
        120.0,
        "the second pane kept its minimum"
    );
    harness.move_to(Point { x: 5.0, y: start.y });
    harness.button_up(Point { x: 5.0, y: start.y });
    harness.frame();
    assert_eq!(
        parts(&harness)[0][2],
        100.0,
        "the first pane kept its minimum"
    );
    assert_eq!(ratio.get(), 0.25, "the ratio asks for no less");

    // A quarter of the smaller window is less than the first minimum.
    harness.app().set_viewport(
        Size {
            width: 250.0,
            height: 200.0,
        },
        1.0,
    );
    harness.frame();
    let parts_now = parts(&harness);
    assert_eq!(parts_now[2][2], 250.0, "the split took the smaller window");
    assert_eq!(
        parts_now[0][2] - parts_now[0][0],
        100.0,
        "the first pane kept its minimum in layout"
    );
}

#[test]
fn nested_splits_keep_their_own_ratios() {
    let outer = RwSignal::new(0.5);
    let inner = RwSignal::new(0.5);
    let (bound_outer, bound_inner) = (outer.clone(), inner.clone());
    let mut harness = Harness::new(WINDOW.width, WINDOW.height, 1.0, move || {
        split(
            Direction::Row,
            panel(),
            split(Direction::Column, panel(), panel()).ratio(bound_inner.clone()),
        )
        .ratio(bound_outer.clone())
    });
    harness.frame();
    harness.settle();

    // The inner split's divider is horizontal, across the right half.
    harness.button_down(Point { x: 300.0, y: 100.0 });
    harness.move_to(Point { x: 300.0, y: 150.0 });
    harness.button_up(Point { x: 300.0, y: 150.0 });
    harness.frame();

    assert_eq!(outer.get(), 0.5, "the outer split did not move");
    assert!(
        inner.get() > 0.7,
        "the inner split moved, ratio {}",
        inner.get()
    );
}

#[test]
fn the_arrow_keys_home_and_end_move_a_focused_divider() {
    let ratio = RwSignal::new(0.5);
    let mut harness = row_split(ratio.clone(), 40.0, 60.0);

    harness.press_key(Key::Tab);
    harness.frame();
    harness.press_key(Key::ArrowRight);
    harness.frame();
    assert_eq!(parts(&harness)[0][2], 216.0, "one step is 16 pixels");
    harness.press_key(Key::ArrowLeft);
    harness.press_key(Key::ArrowLeft);
    harness.frame();
    assert_eq!(parts(&harness)[0][2], 184.0);
    harness.press_key(Key::Home);
    harness.frame();
    assert_eq!(
        parts(&harness)[0][2],
        40.0,
        "Home goes to the first minimum"
    );
    harness.press_key(Key::End);
    harness.frame();
    assert_eq!(
        400.0 - parts(&harness)[2][0],
        60.0,
        "End goes to the second minimum"
    );
}

#[test]
fn a_double_click_on_the_divider_resets_the_ratio() {
    let ratio = RwSignal::new(0.4);
    let mut harness = row_split(ratio.clone(), 0.0, 0.0);

    ratio.set(0.7);
    harness.frame();
    let middle = divider_middle(&harness);
    harness.click(middle);
    harness.click(middle);
    harness.frame();

    assert_eq!(ratio.get(), 0.4, "the ratio the split was built with");
    assert_eq!(parts(&harness)[0][2], 160.0);
}

#[test]
fn a_drag_damages_only_the_split() {
    let ratio = RwSignal::new(0.5);
    let mut harness = Harness::new(WINDOW.width, WINDOW.height, 1.0, {
        let ratio = ratio.clone();
        move || {
            panel().column().child(
                split(Direction::Row, panel(), panel())
                    .ratio(ratio.clone())
                    .height(px(100.0)),
            )
        }
    });
    harness.frame();
    harness.settle();

    let start = divider_middle(&harness);
    harness.button_down(start);
    harness.move_to(Point {
        x: start.x + 40.0,
        y: start.y,
    });
    let report = harness.frame();
    harness.button_up(Point {
        x: start.x + 40.0,
        y: start.y,
    });

    assert!(!report.damage.is_empty(), "the drag repainted");
    for rect in &report.damage {
        assert!(
            rect.y + rect.height <= 100,
            "the damage {rect:?} reaches below the split"
        );
    }
    harness.assert_matches_full_repaint();
}

#[test]
fn a_drag_on_a_padded_split_follows_the_pointer() {
    let ratio = RwSignal::new(0.5);
    let mut harness = Harness::new(WINDOW.width, WINDOW.height, 1.0, {
        let ratio = ratio.clone();
        move || {
            split(Direction::Row, panel(), panel())
                .ratio(ratio.clone())
                .padding(px(20.0))
        }
    });
    harness.frame();
    harness.settle();

    let start = divider_middle(&harness);
    harness.button_down(start);
    harness.move_to(Point {
        x: start.x + 1.0,
        y: start.y,
    });
    harness.button_up(Point {
        x: start.x + 1.0,
        y: start.y,
    });
    harness.frame();

    let moved = divider_middle(&harness).x - start.x;
    assert!(
        (moved - 1.0).abs() < 0.01,
        "the divider moved with the pointer, by {moved}"
    );
}

#[test]
fn a_quick_second_grab_after_a_drag_drags_again() {
    let ratio = RwSignal::new(0.5);
    let mut harness = row_split(ratio.clone(), 0.0, 0.0);

    let start = divider_middle(&harness);
    harness.button_down(start);
    harness.move_to(Point {
        x: start.x + 100.0,
        y: start.y,
    });
    harness.button_up(Point {
        x: start.x + 100.0,
        y: start.y,
    });
    harness.frame();
    let again = divider_middle(&harness);
    harness.button_down(again);
    harness.move_to(Point {
        x: again.x + 50.0,
        y: again.y,
    });
    harness.button_up(Point {
        x: again.x + 50.0,
        y: again.y,
    });
    harness.frame();

    assert_eq!(
        ratio.get(),
        0.875,
        "the second press dragged instead of resetting"
    );
}

#[test]
fn the_divider_is_a_focusable_splitter_named_resize() {
    let mut harness = row_split(RwSignal::new(0.5), 0.0, 0.0);
    let nodes = harness.app().semantics_nodes();
    let divider = nodes
        .iter()
        .find(|node| node.role == Role::Splitter)
        .expect("the divider reaches the accessibility tree");
    assert_eq!(divider.label.as_deref(), Some("Resize"));
    assert!(divider.focusable, "the keyboard reaches it");
}

#[test]
fn divider_focus_keeps_the_accent_and_a_visible_edge_even_on_a_matching_border() {
    let mut missing = Vec::new();
    for direction in [Direction::Row, Direction::Column] {
        let horizontal = direction == Direction::Row;
        let axis = usize::from(!horizontal);
        for (scheme, more, edge) in [
            (ColorScheme::Light, false, 0),
            (ColorScheme::Light, true, 255),
            (ColorScheme::Dark, false, 255),
            (ColorScheme::Dark, true, 0),
        ] {
            let ratio = RwSignal::new(0.5);
            let mut h = Harness::with_clear_color(200.0, 200.0, 1.0, ColorToken::SURFACE, || {
                split(direction, panel(), panel()).ratio(ratio.clone())
            });
            h.app().set_color_scheme(Some(scheme));
            h.app().set_system_contrast(more);
            h.settle();
            let border = h.app().root_theme().color(ColorToken::BORDER);
            let fill = [border.r, border.g, border.b, 255];
            let rail = [edge, edge, edge, 255];
            let strip = |view: &Harness| {
                std::array::from_fn::<_, 6, _>(|i| {
                    let n = 100 + i as u32;
                    let pixel = if horizontal {
                        view.pixel(n, 50)
                    } else {
                        view.pixel(50, n)
                    };
                    pixel.expect("the divider is in the middle of the viewport")
                })
            };
            assert_eq!(strip(&h), [fill; 6]);
            let before = parts(&h);
            assert_eq!(before[1][axis], 100.0);
            assert_eq!(before[1][axis + 2], 106.0);
            h.app().set_system_accent(Some(border));
            h.frame();
            assert_eq!(strip(&h), [fill; 6]);
            h.press_key(Key::Tab);
            assert!(!h.frame().layout_ran);
            assert_eq!(parts(&h), before);
            let focused = strip(&h);
            if focused != [rail, fill, fill, fill, fill, rail] {
                missing.push((direction, scheme, more, focused));
            }
            h.assert_matches_full_repaint();
            h.press_key(if horizontal {
                Key::ArrowRight
            } else {
                Key::ArrowDown
            });
            h.frame();
            assert_eq!(parts(&h)[1][axis], 116.0);
            let point = |at| {
                if horizontal {
                    Point { x: at, y: 50.0 }
                } else {
                    Point { x: 50.0, y: at }
                }
            };
            let grab = if more { 121.5 } else { 116.5 };
            h.button_down(point(grab));
            h.move_to(point(grab + 8.0));
            h.button_up(point(grab + 8.0));
            h.frame();
            assert_eq!(parts(&h)[1][axis], 124.0);
            assert_eq!(ratio.get(), 0.62);
            h.app().set_viewport(Size::new(150.0, 150.0), 1.0);
            h.frame();
            let resized = parts(&h);
            assert_eq!(resized[1][axis], 93.0);
            assert_eq!(resized[1][axis + 2], 99.0);
            h.assert_matches_full_repaint();
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn authored_divider_edges_paint_inside_the_fixed_width() {
    let mut h = row_split(RwSignal::new(0.5), 0.0, 0.0);
    let original = parts(&h);
    h.app().add_stylesheet(Stylesheet::parse(
        "split.css",
        "split-divider { border-color: blue; }
         split-divider:focus-visible { border-color: red; }",
    ));
    assert!(!h.frame().layout_ran);
    assert_eq!(h.pixel(200, 50), Some([0, 0, 255, 255]));
    h.press_key(Key::Tab);
    assert!(!h.frame().layout_ran);
    assert_eq!(h.pixel(200, 50), Some([255, 0, 0, 255]));
    assert_eq!(h.pixel(205, 50), Some([255, 0, 0, 255]));
    assert_eq!(h.pixel(203, 50), Some([0, 95, 204, 255]));
    assert_eq!(parts(&h), original);
    h.assert_matches_full_repaint();
}

#[test]
fn a_key_with_a_modifier_passes_the_divider_by() {
    let ratio = RwSignal::new(0.5);
    let mut harness = row_split(ratio.clone(), 0.0, 0.0);

    harness.press_key(Key::Tab);
    harness.frame();
    harness.press_key_with(
        Key::ArrowRight,
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
    );
    harness.frame();

    assert_eq!(ratio.get(), 0.5, "the shortcut was left to the app");
}

#[test]
fn a_reset_keeps_to_the_minimums() {
    let ratio = RwSignal::new(0.1);
    let mut harness = row_split(ratio.clone(), 100.0, 0.0);

    let middle = divider_middle(&harness);
    harness.click(middle);
    harness.click(middle);
    harness.frame();

    assert_eq!(
        ratio.get(),
        0.25,
        "the reset asks for no less than the minimum"
    );
}

/// The rectangle of the first node named `name` in the layout, as left,
/// top, right and bottom.
fn rect_of(harness: &Harness, name: &str) -> [f32; 4] {
    let dump = harness.layout_dump();
    let line = dump
        .lines()
        .find(|line| line.trim_start().starts_with(&format!("{name} [")))
        .unwrap_or_else(|| panic!("the layout holds a {name}"));
    rect(line)
}

#[test]
fn content_taller_than_its_pane_ends_at_the_pane() {
    let mut harness = Harness::new(WINDOW.width, WINDOW.height, 1.0, || {
        let header = panel().height(px(20.0));
        let log = scroll(panel().height(px(1000.0))).grow(1.0);
        split(Direction::Row, column().child(header).child(log), panel())
    });
    harness.frame();
    harness.settle();

    let first = parts(&harness)[0];
    let log = rect_of(&harness, "ScrollView");
    assert_eq!(
        log[3], first[3],
        "the scroll view ends at the bottom of the pane and scrolls the rest"
    );
}

#[test]
fn dragging_a_padded_rtl_split_from_an_off_center_grab_moves_the_divider() {
    let ratio = RwSignal::new(0.25);
    let bound = ratio.clone();
    let mut harness = Harness::new(WINDOW.width, WINDOW.height, 1.0, move || {
        split(Direction::Row, panel(), panel())
            .writing_direction(WritingDirection::RightToLeft)
            .ratio(bound)
            .padding(px(20.0))
    });
    harness.frame();
    harness.settle();
    let [first, divider, second] = parts(&harness).try_into().unwrap();
    assert_eq!(first[2], 380.0);
    assert_eq!(second[0], 20.0);
    let start = Point {
        x: divider[0] + 1.0,
        y: 40.0,
    };
    let target = Point {
        x: start.x + 8.0,
        ..start
    };
    harness.button_down(start);
    harness.move_to(target);
    harness.button_up(target);
    harness.frame();

    assert_eq!(parts(&harness)[1][0], divider[0] + 8.0);
    assert!((ratio.get() - 82.0 / 360.0).abs() < 0.001);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_direction_flip_releases_the_drag_until_the_divider_is_grabbed_again() {
    let ratio = RwSignal::new(0.25);
    let mut harness = row_split(ratio.clone(), 0.0, 0.0);
    let start = divider_middle(&harness);
    harness.button_down(start);
    harness.move_to(Point {
        x: start.x + 8.0,
        ..start
    });
    harness.frame();
    let before_flip = ratio.get();
    assert!(before_flip > 0.25);

    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.frame();
    let new_divider = divider_middle(&harness);
    let target = Point {
        x: new_divider.x + 8.0,
        ..new_divider
    };
    harness.move_to(target);
    harness.button_up(target);
    harness.frame();
    assert_eq!(ratio.get(), before_flip);
    assert_eq!(divider_middle(&harness), new_divider);

    harness.button_down(new_divider);
    harness.move_to(target);
    harness.button_up(target);
    harness.frame();
    assert!(ratio.get() < before_flip);
    assert_eq!(divider_middle(&harness), target);
}

#[test]
fn rtl_right_key_moves_the_divider_right_and_shrinks_the_first_pane() {
    let ratio = RwSignal::new(0.25);
    let mut harness = row_split(ratio.clone(), 0.0, 0.0);
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.settle();
    let before = divider_middle(&harness);
    harness.press_key(Key::Tab);
    harness.press_key(Key::ArrowRight);
    harness.settle();
    assert!(divider_middle(&harness).x > before.x);
    assert!(ratio.get() < 0.25);
    harness.press_key(Key::ArrowLeft);
    harness.settle();
    assert_eq!(divider_middle(&harness), before);
}

/// Builds a row split of two named panes whose collapse follows `first`
/// and `second`, filling the window, and settles it.
fn collapsing_split(first: RwSignal<bool>, second: RwSignal<bool>) -> Harness {
    let mut harness = Harness::new(WINDOW.width, WINDOW.height, 1.0, move || {
        let first = first.clone();
        let second = second.clone();
        split(Direction::Row, panel(), panel())
            .ratio(RwSignal::new(0.25))
            .min_second(120.0)
            .collapse_first(move || first.get())
            .collapse_second(move || second.get())
    });
    harness.frame();
    harness.settle();
    harness
}

#[test]
fn a_collapsed_second_pane_gives_the_first_the_whole_split() {
    let second = RwSignal::new(false);
    let mut harness = collapsing_split(RwSignal::new(false), second.clone());
    assert_eq!(parts(&harness)[0][2], 100.0, "a quarter at first");

    second.set(true);
    harness.frame();
    assert_eq!(
        parts(&harness),
        vec![[0.0, 0.0, 400.0, 200.0]],
        "the first pane alone fills the split, past the divider's place"
    );
    assert_eq!(
        harness
            .app()
            .semantics_nodes()
            .iter()
            .filter(|node| node.role == Role::Splitter)
            .count(),
        0,
        "the divider left with the pane"
    );

    second.set(false);
    harness.frame();
    assert_eq!(
        parts(&harness)[0][2],
        100.0,
        "showing the pane again puts the divider back at the ratio"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_collapsed_first_pane_gives_the_second_the_whole_split() {
    let first = RwSignal::new(true);
    let mut harness = collapsing_split(first.clone(), RwSignal::new(false));
    assert_eq!(
        parts(&harness),
        vec![[0.0, 0.0, 400.0, 200.0]],
        "the second pane alone fills the split"
    );

    first.set(false);
    harness.frame();
    assert_eq!(parts(&harness)[0][2], 100.0);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_collapsed_pane_keeps_its_content_and_scroll_position() {
    let collapsed = RwSignal::new(false);
    let offset = RwSignal::new(0.0_f32);
    let mut harness = Harness::new(WINDOW.width, WINDOW.height, 1.0, {
        let collapsed = collapsed.clone();
        let offset = offset.clone();
        move || {
            let collapsed = collapsed.clone();
            split(
                Direction::Row,
                panel(),
                scroll(column().child(panel().height(px(1000.0)))).offset(offset.clone()),
            )
            .collapse_second(move || collapsed.get())
        }
    });
    harness.frame();
    harness.settle();
    offset.set(300.0);
    harness.frame();
    assert_eq!(offset.get(), 300.0);

    collapsed.set(true);
    harness.frame();
    collapsed.set(false);
    harness.frame();
    harness.settle();
    assert_eq!(
        offset.get(),
        300.0,
        "the scroll view was not built again, so it kept its place"
    );
}

#[test]
fn a_themed_divider_tracks_the_pointer_inside_padded_panes_on_both_axes() {
    for (direction, rules, thickness) in [
        (Direction::Row, "split-divider { min-width: 20px; }", 20.0),
        (Direction::Column, "split-divider { max-height: 3px; }", 3.0),
        (
            Direction::Row,
            "split-divider { padding: 10px; border-width: 5px; }",
            30.0,
        ),
        (Direction::Column, "split-divider { margin: 4px; }", 6.0),
        (Direction::Row, "split { gap: 8px; }", 6.0),
    ] {
        let ratio = RwSignal::new(0.25);
        let mut harness = Harness::new(WINDOW.width, WINDOW.height, 1.0, || {
            split(direction, panel(), panel())
                .writing_direction(WritingDirection::RightToLeft)
                .ratio(ratio.clone())
                .padding(px(20.0))
        });
        let sheet = Stylesheet::parse("split.css", rules);
        assert!(sheet.diagnostics().is_empty());
        harness.app().add_stylesheet(sheet);
        harness.settle();
        let axis = usize::from(direction == Direction::Column);
        let before = parts(&harness)[1];
        let start = Point {
            x: before[0] + 1.0,
            y: before[1] + 1.0,
        };
        let target = match direction {
            Direction::Row => Point {
                x: start.x + 8.0,
                ..start
            },
            Direction::Column => Point {
                y: start.y + 8.0,
                ..start
            },
        };
        harness.button_down(start);
        harness.move_to(target);
        harness.button_up(target);
        harness.settle();
        let after = parts(&harness)[1];
        assert_eq!(after[axis] - before[axis], 8.0, "{rules}");
        assert_eq!(after[axis + 2] - after[axis], thickness, "{rules}");
        let expected = if direction == Direction::Row {
            82.0 / 360.0
        } else {
            48.0 / 160.0
        };
        assert!((ratio.get() - expected).abs() < 0.001, "{rules}");
        harness.assert_matches_full_repaint();
    }
}
