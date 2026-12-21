//! Scroll views that scroll sideways or both ways.

use smudge_core::element::Element;
use smudge_core::geometry::{Color, Point, Rect};
use smudge_core::input::InputEvent;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{pct, px};
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;
use smudge_widgets::{
    ScrollAxis, ScrollExt, column, row, scroll, slider, virtual_list, virtual_list_keyed,
};

/// Wheels the view under the pointer by `delta`.
fn wheel(harness: &mut Harness, x: f32, y: f32) {
    harness.event(InputEvent::Wheel {
        delta: Point { x, y },
    });
}

/// A strip of colored cells, `count` of them, each `width` wide and
/// `height` tall, so a scroll moves ink a repaint can check.
fn strip(count: usize, width: f32, height: f32) -> Element<Panel> {
    (0..count).fold(row(), |strip, index| {
        let shade = (index * 37 % 200) as u8;
        strip.child(
            panel()
                .width(px(width))
                .height(px(height))
                .shrink(0.0)
                .background(Color::rgb(shade, 255 - shade, 90)),
        )
    })
}

/// A grid of 20 by 20 cells, 30 pixels square, each a color of its own
/// row and column, 600 by 600 in all.
fn grid() -> Element<Panel> {
    (0..20).fold(column(), |grid, row_index| {
        grid.child((0..20).fold(row(), |cells, column_index| {
            cells.child(
                panel()
                    .width(px(30.0))
                    .height(px(30.0))
                    .shrink(0.0)
                    .background(Color::rgb(
                        (column_index * 12) as u8,
                        (row_index * 12) as u8,
                        150,
                    )),
            )
        }))
    })
}

/// A window with a view of `content` scrolling along `axis`, 200 by 100,
/// settled with the pointer over it, and the offset signals it scrolls
/// with.
fn view(
    axis: ScrollAxis,
    content: impl Fn() -> Element<Panel> + 'static,
) -> (Harness, RwSignal<f32>, RwSignal<f32>) {
    let (down, across) = (RwSignal::new(0.0), RwSignal::new(0.0));
    let (vertical, horizontal) = (down.clone(), across.clone());
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        panel().child(
            scroll(content())
                .axis(axis)
                .offset(vertical.clone())
                .horizontal_offset(horizontal.clone())
                .width(px(200.0))
                .height(px(100.0)),
        )
    });
    harness.settle();
    harness.move_to(Point { x: 100.0, y: 50.0 });
    (harness, down, across)
}

#[test]
fn a_sideways_wheel_scrolls_wide_content_and_clamps_at_both_ends() {
    let (mut harness, down, across) = view(ScrollAxis::Horizontal, || {
        panel()
            .width(px(1_000_000.0))
            .height(px(40.0))
            .background(Color::rgb(30, 90, 200))
    });

    wheel(&mut harness, 300.0, 0.0);
    harness.frame();
    assert_eq!(across.get(), 300.0);

    wheel(&mut harness, -1_000.0, 0.0);
    harness.frame();
    assert_eq!(across.get(), 0.0, "the start holds it");

    across.set(f32::MAX);
    harness.settle();
    assert_eq!(
        across.get(),
        999_800.0,
        "the end is the content's width past the view's"
    );
    wheel(&mut harness, 50.0, 0.0);
    harness.frame();
    assert_eq!(across.get(), 999_800.0);

    wheel(&mut harness, 0.0, 40.0);
    harness.frame();
    assert_eq!(down.get(), 0.0, "a sideways view never scrolls up and down");
}

#[test]
fn a_sideways_scroll_moves_the_content_without_repainting_a_node() {
    let (mut harness, _, across) = view(ScrollAxis::Horizontal, || strip(40, 30.0, 60.0));

    wheel(&mut harness, 45.0, 0.0);
    let report = harness.frame();

    assert_eq!(across.get(), 45.0);
    assert_eq!(
        report.nodes_painted, 0,
        "the content moves under its offset, as a vertical scroll does"
    );
    assert!(!report.damage.is_empty());
    harness.assert_matches_full_repaint();
}

#[test]
fn a_view_that_scrolls_both_ways_follows_a_diagonal_wheel() {
    let (mut harness, down, across) = view(ScrollAxis::Both, grid);

    for (x, y) in [(37.0, 53.0), (120.0, 9.0), (-15.0, 200.0), (500.0, 500.0)] {
        wheel(&mut harness, x, y);
        harness.frame();
        harness.assert_matches_full_repaint();
    }

    assert_eq!(
        (across.get(), down.get()),
        (400.0, 500.0),
        "each axis stops at its own end"
    );
}

#[test]
fn narrow_content_fills_a_sideways_view_and_a_percent_width_resolves_against_it() {
    let (mut harness, _, across) = view(ScrollAxis::Horizontal, || {
        column().child(
            panel()
                .width(pct(100.0))
                .height(px(20.0))
                .background(Color::rgb(200, 40, 40)),
        )
    });

    let mut widths = Vec::new();
    harness.app().visit_nodes(|_, type_name, rect: Rect| {
        if type_name.ends_with("Panel") && rect.height() == 20.0 {
            widths.push(rect.width());
        }
    });
    assert!(
        !widths.is_empty() && widths.iter().all(|width| *width == 200.0),
        "the full-width child spans the view: {widths:?}"
    );

    wheel(&mut harness, 80.0, 0.0);
    harness.frame();
    assert_eq!(across.get(), 0.0, "content that fits does not scroll");
}

/// The thumbs that show, as rectangles: the vertical one is four pixels
/// wide, the horizontal one four tall.
fn thumbs(harness: &mut Harness) -> (Option<Rect>, Option<Rect>) {
    let (mut vertical, mut horizontal) = (None, None);
    harness.app().visit_nodes(|_, type_name, rect: Rect| {
        if !type_name.ends_with("Panel") {
            return;
        }
        if rect.width() == 4.0 && rect.height() > 4.0 {
            vertical = Some(rect);
        } else if rect.height() == 4.0 && rect.width() > 4.0 {
            horizontal = Some(rect);
        }
    });
    (vertical, horizontal)
}

/// The middle of `rect`.
fn middle(rect: Rect) -> Point {
    Point {
        x: (rect.x0 + rect.x1) / 2.0,
        y: (rect.y0 + rect.y1) / 2.0,
    }
}

/// Drags from `from` by `by`, a frame a move, and lets go.
fn drag(harness: &mut Harness, from: Point, by: Point) {
    let to = Point {
        x: from.x + by.x,
        y: from.y + by.y,
    };
    harness.button_down(from);
    harness.frame();
    harness.move_to(to);
    harness.frame();
    harness.button_up(to);
    harness.settle();
}

/// A sideways view of a strip 600 wide, whose thumb is 67 long and travels
/// 133 along the 200 the view is wide, for 400 of offset.
fn wide_strip() -> (Harness, RwSignal<f32>) {
    let (harness, _, across) = view(ScrollAxis::Horizontal, || strip(20, 30.0, 60.0));
    (harness, across)
}

#[test]
fn dragging_the_horizontal_thumb_scrolls_by_the_content_share_of_the_drag() {
    let (mut harness, across) = wide_strip();
    let (vertical, horizontal) = thumbs(&mut harness);
    assert!(
        vertical.is_none(),
        "a sideways view shows no vertical thumb"
    );
    let thumb = horizontal.expect("the horizontal thumb shows");
    assert_eq!(
        (thumb.width(), thumb.y1),
        (67.0, 98.0),
        "along the bottom edge"
    );

    drag(&mut harness, middle(thumb), Point { x: 20.0, y: 0.0 });

    let expected = 20.0 / 133.0 * 400.0;
    assert!((across.get() - expected).abs() < 0.01, "{}", across.get());
}

#[test]
fn the_horizontal_thumb_pages_and_holds_at_both_ends() {
    let (mut harness, across) = wide_strip();
    harness.click(Point { x: 150.0, y: 96.0 });
    harness.settle();
    assert_eq!(
        across.get(),
        200.0,
        "a press after the thumb pages by the view's width"
    );
    harness.click(Point { x: 5.0, y: 96.0 });
    harness.settle();
    assert_eq!(across.get(), 0.0, "and one before it pages back");

    let thumb = thumbs(&mut harness).1.expect("the thumb shows");
    drag(&mut harness, middle(thumb), Point { x: 900.0, y: 0.0 });
    assert_eq!(
        across.get(),
        400.0,
        "a drag past the track stops at the end"
    );
}

#[test]
fn each_thumb_of_a_view_that_scrolls_both_ways_moves_its_own_axis() {
    let (mut harness, down, across) = view(ScrollAxis::Both, grid);
    let (vertical, horizontal) = thumbs(&mut harness);
    let (vertical, horizontal) = (
        vertical.expect("the vertical thumb shows"),
        horizontal.expect("the horizontal thumb shows"),
    );
    assert!(
        vertical.y1 <= 92.0 && horizontal.x1 <= 192.0,
        "neither track reaches the corner"
    );
    harness.click(Point { x: 196.0, y: 96.0 });
    harness.settle();
    assert_eq!(
        (across.get(), down.get()),
        (0.0, 0.0),
        "a press in the corner pages neither axis"
    );

    drag(&mut harness, middle(horizontal), Point { x: 30.0, y: 0.0 });
    assert!(across.get() > 0.0);
    assert_eq!(
        down.get(),
        0.0,
        "the horizontal thumb leaves the other axis"
    );

    let before = across.get();
    drag(&mut harness, middle(vertical), Point { x: 0.0, y: 20.0 });
    assert!(down.get() > 0.0);
    assert_eq!(across.get(), before, "and so does the vertical one");
}

#[test]
fn a_view_that_scrolls_both_ways_draws_both_thumbs() {
    let (mut harness, down, across) = view(ScrollAxis::Both, grid);
    down.set(120.0);
    across.set(150.0);
    harness.settle();
    insta::assert_binary_snapshot!(".png", harness.png());
}

/// A page 200 by 200 that scrolls up and down, with an inner view of
/// `inner` 100 tall at its top scrolling along `axis`, and 400 pixels of
/// filler below it. The pointer rests over the inner view. Returns the
/// harness, the page's offset, and the inner view's vertical and horizontal
/// offsets.
fn page_around(
    axis: ScrollAxis,
    inner: impl Fn() -> Element<Panel> + 'static,
) -> (Harness, RwSignal<f32>, RwSignal<f32>, RwSignal<f32>) {
    let (page, down, across) = (RwSignal::new(0.0), RwSignal::new(0.0), RwSignal::new(0.0));
    let (outer, vertical, horizontal) = (page.clone(), down.clone(), across.clone());
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().column().child(
            scroll(
                column()
                    .child(
                        scroll(inner())
                            .axis(axis)
                            .offset(vertical.clone())
                            .horizontal_offset(horizontal.clone())
                            .height(px(100.0)),
                    )
                    .child(panel().height(px(400.0)).background(Color::rgb(90, 90, 90))),
            )
            .offset(outer.clone())
            .height(px(200.0)),
        )
    });
    harness.settle();
    harness.move_to(Point { x: 100.0, y: 50.0 });
    (harness, page, down, across)
}

/// Sets whether Shift is held.
fn shift(harness: &mut Harness, held: bool) {
    harness.event(InputEvent::ModifiersChanged(
        smudge_core::input::Modifiers {
            shift: held,
            ..smudge_core::input::Modifiers::default()
        },
    ));
}

#[test]
fn shift_turns_the_wheel_sideways_over_a_horizontal_strip() {
    let (mut harness, page, _, across) =
        page_around(ScrollAxis::Horizontal, || strip(20, 30.0, 60.0));

    shift(&mut harness, true);
    wheel(&mut harness, 0.0, 40.0);
    harness.frame();
    assert_eq!(across.get(), 40.0, "the strip scrolls sideways");
    assert_eq!(page.get(), 0.0, "and the page stays");

    shift(&mut harness, false);
    wheel(&mut harness, 0.0, 40.0);
    harness.frame();
    assert_eq!(
        page.get(),
        40.0,
        "without Shift the strip passes it to the page"
    );
    assert_eq!(across.get(), 40.0);
}

#[test]
fn shift_still_turns_the_wheel_after_a_screen_reader_steps_a_slider() {
    let level = RwSignal::new(0.0);
    let (down, across) = (RwSignal::new(0.0), RwSignal::new(0.0));
    let (bound, vertical, horizontal) = (level.clone(), down.clone(), across.clone());
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        column()
            .child(
                scroll(grid())
                    .axis(ScrollAxis::Both)
                    .offset(vertical.clone())
                    .horizontal_offset(horizontal.clone())
                    .width(px(200.0))
                    .height(px(100.0)),
            )
            .child(slider(bound.clone(), 0.0..=1.0, 0.5).width(px(200.0)))
    });
    harness.settle();
    let id = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Slider)
        .expect("the slider shows")
        .id;
    harness.move_to(Point { x: 100.0, y: 50.0 });

    shift(&mut harness, true);
    assert!(harness.app().step_value(id, true));
    assert_eq!(level.get(), 0.5);
    wheel(&mut harness, 0.0, 40.0);
    harness.frame();
    assert_eq!((down.get(), across.get()), (0.0, 40.0));

    shift(&mut harness, false);
    assert!(harness.app().step_value(id, false));
    assert_eq!(level.get(), 0.0);
    wheel(&mut harness, 0.0, 40.0);
    harness.frame();
    assert_eq!((down.get(), across.get()), (40.0, 40.0));
}

#[test]
fn a_view_at_its_end_passes_the_wheel_on_and_one_that_moves_keeps_it() {
    let (mut harness, page, down, _) = page_around(ScrollAxis::Vertical, || {
        column().child(
            panel()
                .height(px(160.0))
                .background(Color::rgb(30, 120, 200)),
        )
    });

    wheel(&mut harness, 0.0, 50.0);
    harness.frame();
    assert_eq!(
        (down.get(), page.get()),
        (50.0, 0.0),
        "the inner view moves"
    );

    wheel(&mut harness, 0.0, 50.0);
    harness.frame();
    assert_eq!(
        (down.get(), page.get()),
        (60.0, 0.0),
        "a step that reaches the end is the inner view's whole"
    );

    wheel(&mut harness, 0.0, 30.0);
    harness.frame();
    assert_eq!(
        (down.get(), page.get()),
        (60.0, 30.0),
        "at its end it passes on"
    );

    wheel(&mut harness, 0.0, -20.0);
    harness.frame();
    assert_eq!(
        (down.get(), page.get()),
        (40.0, 30.0),
        "a step back the inner view can take is its own again"
    );
}

/// A row of `count` focusable cells, each `width` wide and 30 tall.
fn focusable_strip(count: usize, width: f32) -> Element<Panel> {
    (0..count).fold(row(), |strip, index| {
        strip.child(
            panel()
                .width(px(width))
                .height(px(30.0))
                .shrink(0.0)
                .focusable()
                .role(smudge_core::semantics::Role::Button)
                .accessible_label(format!("Cell {index}"))
                .background(Color::rgb((index * 20) as u8, 120, 160)),
        )
    })
}

/// The rectangle of the focused node, as the window shows it.
fn focused_rect(harness: &mut Harness) -> Rect {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.focused)
        .expect("a node holds the focus")
        .bounds
}

#[test]
fn tabbing_to_a_cell_past_the_right_edge_scrolls_it_into_view() {
    let (mut harness, _, across) = view(ScrollAxis::Horizontal, || focusable_strip(10, 60.0));

    for _ in 0..5 {
        harness.press_key(smudge_core::input::Key::Tab);
    }
    harness.settle();

    let cell = focused_rect(&mut harness);
    assert_eq!(across.get(), 100.0, "the fifth cell ends 100 past the view");
    assert!(cell.x0 >= 0.0 && cell.x1 <= 200.0, "{cell:?} is in view");
}

#[test]
fn focus_above_the_resized_end_releases_following_in_the_resize_frame() {
    use smudge_core::geometry::Size;
    use smudge_core::input::Key;
    use smudge_core::semantics::Role;

    for tabs in [4, 3, 1] {
        let following = RwSignal::new(true);
        let offset = RwSignal::new(0.0);
        let (follow, down) = (following.clone(), offset.clone());
        let mut harness = Harness::new(240.0, 300.0, 1.0, move || {
            scroll(column().children((0..10).map(|_| {
                panel()
                    .height(px(30.0))
                    .shrink(0.0)
                    .focusable()
                    .role(Role::Button)
            })))
            .follow_end(follow)
            .offset(down)
        });
        harness.settle();
        for _ in 0..tabs {
            harness.press_key(Key::Tab);
        }
        harness.app().set_viewport(Size::new(240.0, 100.0), 1.0);
        harness.frame();
        for settled in [false, true] {
            if settled {
                harness.settle();
            }
            let cell = focused_rect(&mut harness);
            assert_eq!((cell.y0, cell.y1), (0.0, 30.0), "{tabs} Tabs");
            assert_eq!(offset.get(), 30.0 * (tabs - 1) as f32);
            assert!(!following.get());
        }
    }
}

#[test]
fn a_focus_reveal_uses_the_resized_view_on_both_axes() {
    use smudge_core::geometry::Size;
    use smudge_core::input::Key;
    use smudge_core::style::WritingDirection::{LeftToRight, RightToLeft};

    for direction in [LeftToRight, RightToLeft] {
        for external in [false, true] {
            let (down, across) = (RwSignal::new(0.0), RwSignal::new(0.0));
            let (vertical, horizontal) = (down.clone(), across.clone());
            let mut harness = Harness::new(600.0, 300.0, 1.0, move || {
                let view = scroll(
                    column()
                        .child(panel().height(px(200.0)))
                        .child(focusable_strip(10, 60.0)),
                )
                .axis(ScrollAxis::Both);
                if external {
                    view.offset(vertical).horizontal_offset(horizontal)
                } else {
                    view
                }
            });
            harness.app().set_writing_direction(direction);
            harness.settle();
            for _ in 0..6 {
                harness.press_key(Key::Tab);
            }
            harness.app().set_viewport(Size::new(200.0, 100.0), 1.0);
            harness.frame();
            let cell = focused_rect(&mut harness);
            assert!(
                cell.x0 >= 0.0 && cell.x1 <= 200.0,
                "{direction:?}: {cell:?}"
            );
            assert_eq!(cell.y1, 100.0);
            if external {
                assert_eq!((across.get(), down.get()), (160.0, 130.0));
                across.set(900.0);
                down.set(25.0);
                harness.frame();
                assert_eq!((across.get(), down.get()), (400.0, 25.0));
            }

            harness.app().set_viewport(Size::new(600.0, 300.0), 1.0);
            harness.settle();
            assert_eq!(focused_rect(&mut harness).y0, 200.0);
            if external {
                assert_eq!((across.get(), down.get()), (0.0, 0.0));
            }
        }
    }
}

#[test]
fn tabbing_to_a_cell_past_both_edges_scrolls_both_axes() {
    let (mut harness, down, across) = view(ScrollAxis::Both, || {
        column()
            .child(panel().height(px(200.0)).width(px(10.0)))
            .child(focusable_strip(10, 60.0))
    });

    for _ in 0..6 {
        harness.press_key(smudge_core::input::Key::Tab);
    }
    harness.settle();

    let cell = focused_rect(&mut harness);
    assert_eq!(
        (across.get(), down.get()),
        (160.0, 130.0),
        "the sixth cell, at 300 to 360 across and 200 to 230 down"
    );
    assert!(cell.x1 <= 200.0 && cell.y1 <= 100.0, "{cell:?} is in view");
}

#[test]
fn a_drag_held_past_the_right_edge_scrolls_sideways_until_the_end() {
    let across = RwSignal::new(0.0f32);
    let offset = across.clone();
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        column().on_press(|| {}).child(
            scroll(strip(20, 30.0, 60.0))
                .axis(ScrollAxis::Horizontal)
                .horizontal_offset(offset.clone())
                .width(px(200.0))
                .height(px(100.0)),
        )
    });
    harness.settle();

    harness.button_down(Point { x: 100.0, y: 50.0 });
    harness.move_to(Point { x: 260.0, y: 50.0 });
    for _ in 0..10 {
        harness.advance(std::time::Duration::from_millis(16));
    }
    let scrolled = across.get();
    assert!(scrolled > 0.0, "the drag past the right edge scrolled");

    for _ in 0..200 {
        harness.advance(std::time::Duration::from_millis(16));
    }
    assert_eq!(across.get(), 400.0, "and stops at the end");
    harness.button_up(Point { x: 260.0, y: 50.0 });
    harness.assert_matches_full_repaint();
}

#[test]
fn a_drag_held_past_an_inner_view_at_its_end_scrolls_the_view_around_it() {
    let (inner, outer) = (RwSignal::new(0.0f32), RwSignal::new(0.0f32));
    let (inner_offset, outer_offset) = (inner.clone(), outer.clone());
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        column().on_press(|| {}).child(
            scroll(
                row()
                    .child(
                        scroll(strip(20, 30.0, 60.0))
                            .axis(ScrollAxis::Horizontal)
                            .horizontal_offset(inner_offset.clone())
                            .width(px(150.0))
                            .shrink(0.0),
                    )
                    .child(panel().width(px(600.0)).height(px(60.0)).shrink(0.0)),
            )
            .axis(ScrollAxis::Horizontal)
            .horizontal_offset(outer_offset.clone())
            .width(px(200.0))
            .height(px(100.0)),
        )
    });
    harness.settle();

    harness.button_down(Point { x: 50.0, y: 30.0 });
    harness.move_to(Point { x: 280.0, y: 30.0 });
    for _ in 0..400 {
        harness.advance(std::time::Duration::from_millis(16));
    }
    assert_eq!(inner.get(), 450.0, "the inner view reached its end");
    assert_eq!(outer.get(), 0.0);

    // The next move finds the inner view at its end, so the view around it
    // takes the drag.
    harness.move_to(Point { x: 282.0, y: 30.0 });
    for _ in 0..10 {
        harness.advance(std::time::Duration::from_millis(16));
    }
    harness.button_up(Point { x: 282.0, y: 30.0 });
    assert!(outer.get() > 0.0, "and the view around it took over");
}

#[test]
fn a_virtual_list_given_a_sideways_axis_keeps_scrolling_up_and_down() {
    let (down, across) = (RwSignal::new(0.0f32), RwSignal::new(0.0f32));
    let (vertical, horizontal) = (down.clone(), across.clone());
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        panel().child(
            virtual_list(
                || 100,
                20.0,
                |index| {
                    panel()
                        .width(px(900.0))
                        .height(px(20.0))
                        .background(Color::rgb((index * 2) as u8, 90, 140))
                },
            )
            .axis(ScrollAxis::Both)
            .offset(vertical.clone())
            .horizontal_offset(horizontal.clone())
            .width(px(200.0))
            .height(px(100.0)),
        )
    });
    harness.settle();
    harness.move_to(Point { x: 100.0, y: 50.0 });

    wheel(&mut harness, 0.0, 60.0);
    harness.frame();
    wheel(&mut harness, 80.0, 0.0);
    harness.frame();
    assert_eq!((down.get(), across.get()), (60.0, 0.0));
}

#[test]
fn a_view_that_scrolls_both_ways_keeps_the_corner_only_while_both_thumbs_show() {
    let (mut harness, _, across) = view(ScrollAxis::Both, || strip(20, 30.0, 60.0));
    across.set(f32::MAX);
    harness.settle();
    let (vertical, horizontal) = thumbs(&mut harness);
    assert!(vertical.is_none(), "the content fits up and down");
    assert_eq!(
        horizontal.expect("the horizontal thumb shows").x1,
        200.0,
        "with one scrollbar, its thumb runs to the corner"
    );
}

#[test]
fn following_the_end_stays_on_the_vertical_axis_of_a_view_that_scrolls_both_ways() {
    let follow = RwSignal::new(true);
    let (down, across) = (RwSignal::new(0.0f32), RwSignal::new(0.0f32));
    let (pinned, vertical, horizontal) = (follow.clone(), down.clone(), across.clone());
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        panel().child(
            scroll(grid())
                .axis(ScrollAxis::Both)
                .offset(vertical.clone())
                .horizontal_offset(horizontal.clone())
                .follow_end(pinned.clone())
                .width(px(200.0))
                .height(px(100.0)),
        )
    });
    harness.settle();
    assert_eq!((down.get(), across.get()), (500.0, 0.0));

    harness.move_to(Point { x: 100.0, y: 50.0 });
    wheel(&mut harness, 120.0, 0.0);
    harness.settle();
    assert_eq!((down.get(), across.get()), (500.0, 120.0));
    assert!(follow.get(), "a sideways scroll keeps following the end");
}

#[test]
fn a_horizontal_offset_moves_nothing_in_a_view_that_scrolls_up_and_down() {
    let across = RwSignal::new(0.0f32);
    let horizontal = across.clone();
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        panel().child(
            scroll(strip(20, 30.0, 300.0))
                .horizontal_offset(horizontal.clone())
                .width(px(200.0))
                .height(px(100.0)),
        )
    });
    harness.settle();
    across.set(150.0);
    harness.settle();
    let mut lefts = Vec::new();
    harness.app().visit_nodes(|_, type_name, rect: Rect| {
        if type_name.ends_with("Panel") && rect.height() == 300.0 && rect.width() == 30.0 {
            lefts.push(rect.x0);
        }
    });
    assert_eq!(
        lefts.first(),
        Some(&0.0),
        "the first cell stays at the left"
    );
}

#[test]
fn a_padded_and_bordered_sideways_view_scrolls_its_content_box() {
    let across = RwSignal::new(0.0f32);
    let horizontal = across.clone();
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        panel().child(
            scroll(strip(20, 30.0, 60.0))
                .axis(ScrollAxis::Horizontal)
                .horizontal_offset(horizontal.clone())
                .padding(px(10.0))
                .border(2.0)
                .width(px(200.0))
                .height(px(100.0)),
        )
    });
    harness.settle();
    across.set(f32::MAX);
    harness.settle();
    assert_eq!(
        across.get(),
        424.0,
        "600 of content in the 176 the content box shows"
    );
}

#[test]
fn a_touchpad_swipe_that_mostly_goes_down_scrolls_the_page_over_a_strip() {
    let (mut harness, page, _, across) =
        page_around(ScrollAxis::Horizontal, || strip(20, 30.0, 60.0));

    wheel(&mut harness, 0.4, 6.0);
    harness.frame();
    assert_eq!((page.get(), across.get()), (6.0, 0.0));

    wheel(&mut harness, 9.0, 1.5);
    harness.frame();
    assert_eq!(
        (page.get(), across.get()),
        (6.0, 9.0),
        "a swipe that mostly goes sideways is the strip's"
    );
}

#[test]
fn a_step_down_at_the_end_follows_again_and_leaves_the_event_to_the_page() {
    let follow = RwSignal::new(false);
    let pinned = follow.clone();
    let page = RwSignal::new(0.0f32);
    let outer = page.clone();
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().column().child(
            scroll(
                column()
                    .child(
                        scroll(column().child(panel().height(px(160.0))))
                            .offset(RwSignal::new(f32::MAX))
                            .follow_end(pinned.clone())
                            .height(px(100.0)),
                    )
                    .child(panel().height(px(400.0))),
            )
            .offset(outer.clone())
            .height(px(200.0)),
        )
    });
    harness.settle();
    harness.move_to(Point { x: 100.0, y: 50.0 });

    wheel(&mut harness, 0.0, 30.0);
    harness.frame();
    assert!(follow.get(), "the step at the end engaged following");
    assert_eq!(page.get(), 30.0, "and the page took the step");
}

#[test]
fn a_drag_past_a_strip_and_below_the_page_scrolls_both() {
    let (page, across) = (RwSignal::new(0.0f32), RwSignal::new(0.0f32));
    let (outer, inner) = (page.clone(), across.clone());
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().column().on_press(|| {}).child(
            scroll(
                column()
                    .child(
                        scroll(strip(20, 30.0, 60.0))
                            .axis(ScrollAxis::Horizontal)
                            .horizontal_offset(inner.clone())
                            .height(px(60.0)),
                    )
                    .child(panel().height(px(600.0))),
            )
            .offset(outer.clone())
            .height(px(200.0)),
        )
    });
    harness.settle();

    harness.button_down(Point { x: 50.0, y: 30.0 });
    harness.move_to(Point { x: 260.0, y: 260.0 });
    for _ in 0..20 {
        harness.advance(std::time::Duration::from_millis(16));
    }
    harness.button_up(Point { x: 260.0, y: 260.0 });
    assert!(across.get() > 0.0, "the strip scrolled across");
    assert!(page.get() > 0.0, "and the page scrolled down with it");
}

#[test]
fn a_reveal_leaves_a_view_that_does_not_scroll_sideways_at_its_left() {
    use smudge_core::reactive::RenderEffect;
    use std::{cell::Cell, rc::Rc};

    let down = RwSignal::new(0.0);
    let offset = down.clone();
    let reads = Rc::new(Cell::new(0));
    let count = Rc::clone(&reads);
    let _watch = RenderEffect::new(move || {
        down.get();
        count.set(count.get() + 1);
    });
    // An app's own alignment lets the content run wider than the view.
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        panel().child(
            scroll(focusable_strip(10, 60.0))
                .offset(offset)
                .align_items(smudge_core::style::Align::Start)
                .width(px(200.0))
                .height(px(100.0)),
        )
    });
    harness.settle();
    let settled_reads = reads.get();
    for _ in 0..6 {
        harness.press_key(smudge_core::input::Key::Tab);
    }
    harness.settle();
    assert_eq!(reads.get(), settled_reads);
    let mut lefts = Vec::new();
    harness.app().visit_nodes(|_, type_name, rect: Rect| {
        if type_name.ends_with("Panel") && rect.width() == 60.0 && rect.height() == 30.0 {
            lefts.push(rect.x0);
        }
    });
    assert_eq!(
        lefts.first(),
        Some(&0.0),
        "the content stays at the view's left"
    );
}

#[test]
fn a_keyed_list_given_a_sideways_axis_keeps_scrolling_up_and_down() {
    let (down, across) = (RwSignal::new(0.0f32), RwSignal::new(0.0f32));
    let (vertical, horizontal) = (down.clone(), across.clone());
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        let items: std::rc::Rc<[usize]> = (0..100).collect();
        panel().child(
            virtual_list_keyed(
                move || std::rc::Rc::clone(&items),
                |item| *item,
                20.0,
                |item| {
                    panel()
                        .width(px(900.0))
                        .height(px(20.0))
                        .shrink(0.0)
                        .background(Color::rgb((*item * 2) as u8, 90, 140))
                },
            )
            .axis(ScrollAxis::Both)
            .offset(vertical.clone())
            .horizontal_offset(horizontal.clone())
            .width(px(200.0))
            .height(px(100.0)),
        )
    });
    harness.settle();
    harness.move_to(Point { x: 100.0, y: 50.0 });

    wheel(&mut harness, 80.0, 0.0);
    harness.frame();
    wheel(&mut harness, 0.0, 60.0);
    harness.frame();
    assert_eq!((down.get(), across.get()), (60.0, 0.0));
}

#[test]
fn a_mostly_sideways_swipe_over_a_list_scrolls_a_sideways_page_around_it() {
    let (page, list) = (RwSignal::new(0.0f32), RwSignal::new(0.0f32));
    let (outer, inner) = (page.clone(), list.clone());
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().child(
            scroll(
                row()
                    .child(
                        scroll(column().child(panel().height(px(600.0)).width(px(150.0))))
                            .offset(inner.clone())
                            .width(px(150.0))
                            .height(px(150.0))
                            .shrink(0.0),
                    )
                    .child(panel().width(px(500.0)).height(px(150.0)).shrink(0.0)),
            )
            .axis(ScrollAxis::Horizontal)
            .horizontal_offset(outer.clone())
            .width(px(200.0))
            .height(px(150.0)),
        )
    });
    harness.settle();
    harness.move_to(Point { x: 50.0, y: 50.0 });

    wheel(&mut harness, 9.0, 1.5);
    harness.frame();
    assert_eq!((page.get(), list.get()), (9.0, 0.0));
}

#[test]
fn a_drag_out_of_a_list_past_its_side_scrolls_the_list_and_not_the_page_around_it() {
    let (page, list) = (RwSignal::new(0.0f32), RwSignal::new(0.0f32));
    let (outer, inner) = (page.clone(), list.clone());
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().column().on_press(|| {}).child(
            scroll(
                row()
                    .child(panel().width(px(100.0)).height(px(600.0)).shrink(0.0))
                    .child(
                        scroll(column().child(panel().height(px(900.0)).width(px(100.0))))
                            .offset(inner.clone())
                            .width(px(100.0))
                            .height(px(150.0))
                            .shrink(0.0),
                    ),
            )
            .offset(outer.clone())
            .height(px(150.0)),
        )
    });
    harness.settle();

    harness.button_down(Point { x: 150.0, y: 20.0 });
    harness.move_to(Point { x: 20.0, y: 190.0 });
    for _ in 0..20 {
        harness.advance(std::time::Duration::from_millis(16));
    }
    harness.button_up(Point { x: 20.0, y: 190.0 });
    assert!(list.get() > 0.0, "the list scrolled down");
    assert_eq!(page.get(), 0.0, "and the page left that axis to it");
}

#[test]
fn a_view_that_scrolls_both_ways_at_its_end_leaves_a_downward_swipe_to_the_page() {
    let (mut harness, page, down, across) = page_around(ScrollAxis::Both, grid);
    down.set(f32::MAX);
    harness.settle();

    wheel(&mut harness, 0.4, 6.0);
    harness.frame();
    assert_eq!(page.get(), 6.0, "the page scrolled");
    assert_eq!(across.get(), 0.0, "and the grid did not drift sideways");
}

#[test]
fn a_mostly_sideways_swipe_over_a_log_at_its_end_does_not_follow_it() {
    let follow = RwSignal::new(false);
    let pinned = follow.clone();
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().child(
            scroll(
                row()
                    .child(
                        scroll(column().child(panel().height(px(600.0)).width(px(150.0))))
                            .offset(RwSignal::new(f32::MAX))
                            .follow_end(pinned.clone())
                            .width(px(150.0))
                            .height(px(150.0))
                            .shrink(0.0),
                    )
                    .child(panel().width(px(500.0)).height(px(150.0)).shrink(0.0)),
            )
            .axis(ScrollAxis::Horizontal)
            .width(px(200.0))
            .height(px(150.0)),
        )
    });
    harness.settle();
    harness.move_to(Point { x: 50.0, y: 50.0 });

    wheel(&mut harness, 9.0, 1.5);
    harness.frame();
    assert!(!follow.get(), "the swipe was the page's, not a step down");
}

#[test]
fn the_vertical_track_makes_room_for_the_corner_once_the_horizontal_one_shows() {
    let width = RwSignal::new(150.0f32);
    let wide = width.clone();
    let (mut harness, down, _) = view(ScrollAxis::Both, move || {
        let wide = wide.clone();
        column().child(
            panel()
                .width(move || px(wide.get()))
                .height(px(600.0))
                .background(Color::rgb(40, 120, 90)),
        )
    });
    down.set(f32::MAX);
    harness.settle();
    let at_end = |harness: &mut Harness| thumbs(harness).0.expect("the vertical thumb").y1;
    assert_eq!(
        at_end(&mut harness),
        100.0,
        "alone, the thumb runs to the bottom"
    );

    width.set(600.0);
    harness.settle();
    down.set(f32::MAX);
    harness.settle();
    assert_eq!(
        at_end(&mut harness),
        92.0,
        "with the other bar, it stops at the corner"
    );
}

#[test]
fn a_sideways_swipe_over_a_following_log_that_scrolls_both_ways_keeps_it_following() {
    let follow = RwSignal::new(true);
    let (pinned, vertical) = (follow.clone(), RwSignal::new(0.0f32));
    let down = vertical.clone();
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        panel().child(
            scroll(grid())
                .axis(ScrollAxis::Both)
                .offset(vertical.clone())
                .follow_end(pinned.clone())
                .width(px(200.0))
                .height(px(100.0)),
        )
    });
    harness.settle();
    harness.move_to(Point { x: 100.0, y: 50.0 });

    wheel(&mut harness, 9.0, -0.5);
    harness.settle();
    assert!(follow.get(), "a mostly sideways swipe leaves it following");
    assert_eq!(down.get(), 500.0);

    follow.set(false);
    down.set(497.0);
    harness.settle();
    wheel(&mut harness, 9.0, 0.5);
    harness.settle();
    assert!(!follow.get(), "and does not pin it near the end either");
}

#[test]
fn a_drag_above_a_page_and_a_list_scrolls_the_list_first() {
    let (page, list) = (RwSignal::new(0.0f32), RwSignal::new(f32::MAX));
    let (outer, inner) = (page.clone(), list.clone());
    let mut harness = Harness::new(200.0, 300.0, 1.0, move || {
        panel().column().padding(px(50.0)).on_press(|| {}).child(
            scroll(
                column()
                    .child(panel().height(px(40.0)))
                    .child(
                        scroll(column().child(panel().height(px(400.0)).width(px(100.0))))
                            .offset(inner.clone())
                            .height(px(100.0)),
                    )
                    .child(panel().height(px(600.0))),
            )
            .offset(outer.clone())
            .height(px(200.0)),
        )
    });
    harness.settle();
    let list_end = list.get();

    harness.button_down(Point { x: 100.0, y: 120.0 });
    harness.move_to(Point { x: 100.0, y: 290.0 });
    for _ in 0..5 {
        harness.advance(std::time::Duration::from_millis(16));
    }
    assert!(page.get() > 0.0, "below both, the page scrolls down");
    assert_eq!(list.get(), list_end, "past the list's end");

    let page_then = page.get();
    harness.move_to(Point { x: 100.0, y: 10.0 });
    for _ in 0..5 {
        harness.advance(std::time::Duration::from_millis(16));
    }
    harness.button_up(Point { x: 100.0, y: 10.0 });
    assert!(
        list.get() < list_end,
        "above both, the list scrolls up first"
    );
    assert_eq!(page.get(), page_then, "and the page waits");
}

#[test]
fn a_drag_past_a_grid_at_its_right_end_scrolls_the_sideways_page_around_it() {
    let (page, across) = (RwSignal::new(0.0f32), RwSignal::new(f32::MAX));
    let (outer, inner) = (page.clone(), across.clone());
    let mut harness = Harness::new(300.0, 200.0, 1.0, move || {
        column().on_press(|| {}).child(
            scroll(
                row()
                    .child(
                        scroll(grid())
                            .axis(ScrollAxis::Both)
                            .horizontal_offset(inner.clone())
                            .width(px(150.0))
                            .height(px(100.0))
                            .shrink(0.0),
                    )
                    .child(panel().width(px(500.0)).height(px(100.0)).shrink(0.0)),
            )
            .axis(ScrollAxis::Horizontal)
            .horizontal_offset(outer.clone())
            .width(px(200.0))
            .height(px(100.0)),
        )
    });
    harness.settle();

    harness.button_down(Point { x: 50.0, y: 50.0 });
    harness.move_to(Point { x: 260.0, y: 150.0 });
    for _ in 0..10 {
        harness.advance(std::time::Duration::from_millis(16));
    }
    harness.button_up(Point { x: 260.0, y: 150.0 });
    assert!(
        page.get() > 0.0,
        "the grid at its right end left that axis to the page"
    );
}

#[test]
fn an_exact_diagonal_scrolls_a_strip_that_scrolls_only_sideways() {
    let (mut harness, _, across) = view(ScrollAxis::Horizontal, || strip(20, 30.0, 60.0));
    wheel(&mut harness, 10.0, 10.0);
    harness.frame();
    assert_eq!(across.get(), 10.0);
}

#[test]
fn rtl_scroll_starts_at_the_right_and_wheels_toward_the_left_without_repainting() {
    use smudge_core::style::WritingDirection::{LeftToRight, RightToLeft};

    let across = RwSignal::new(0.0);
    let offset = across.clone();
    let direction = RwSignal::new(RightToLeft);
    let watched = direction.clone();
    let mut harness = Harness::new(300.0, 200.0, 1.25, move || {
        panel().child(
            scroll(strip(20, 30.0, 60.0))
                .writing_direction(move || watched.get())
                .axis(ScrollAxis::Horizontal)
                .horizontal_offset(offset)
                .width(px(200.0))
                .height(px(100.0)),
        )
    });
    let leading_cell = |harness: &mut Harness| {
        let mut first = None;
        harness.app().visit_nodes(|_, _, rect: Rect| {
            if rect.width() == 30.0 && rect.height() == 60.0 && first.is_none() {
                first = Some(rect);
            }
        });
        first.expect("the strip has a leading cell")
    };
    harness.frame();
    assert_eq!(across.get(), 0.0);
    assert_eq!(leading_cell(&mut harness).x1, 200.0);
    harness.settle();
    harness.move_to(Point { x: 100.0, y: 50.0 });
    wheel(&mut harness, 45.0, 0.0);
    let report = harness.frame();
    assert_eq!(across.get(), 45.0);
    assert_eq!(leading_cell(&mut harness).x1, 245.0);
    assert!(!report.damage.is_empty());
    assert_eq!(report.nodes_painted, 0);
    harness.assert_matches_full_repaint();

    shift(&mut harness, true);
    wheel(&mut harness, 0.0, 35.0);
    harness.frame();
    assert_eq!(across.get(), 80.0);
    assert_eq!(leading_cell(&mut harness).x1, 280.0);
    harness.assert_matches_full_repaint();

    direction.set(LeftToRight);
    harness.frame();
    assert_eq!(across.get(), 80.0);
    assert_eq!(leading_cell(&mut harness).x0, -80.0);
    harness.assert_matches_full_repaint();
}

#[test]
fn rtl_scrollbars_start_on_the_right_and_reserve_the_bottom_left_corner() {
    let (mut harness, down, across) = view(ScrollAxis::Both, grid);
    harness
        .app()
        .set_writing_direction(smudge_core::style::WritingDirection::RightToLeft);
    harness.settle();
    let (vertical, horizontal) = thumbs(&mut harness);
    let vertical = vertical.expect("the vertical thumb shows");
    let horizontal = horizontal.expect("the horizontal thumb shows");
    assert_eq!(vertical.x0, 102.0);
    assert_eq!(horizontal.x1, 300.0);

    harness.click(Point { x: 104.0, y: 96.0 });
    harness.settle();
    assert_eq!((across.get(), down.get()), (0.0, 0.0));
    harness.click(Point { x: 145.0, y: 96.0 });
    harness.settle();
    assert_eq!((across.get(), down.get()), (200.0, 0.0));

    let thumb = thumbs(&mut harness).1.expect("the horizontal thumb shows");
    drag(&mut harness, middle(thumb), Point { x: -900.0, y: 0.0 });
    assert_eq!((across.get(), down.get()), (400.0, 0.0));
    assert_eq!(thumbs(&mut harness).1.expect("the thumb shows").x0, 108.0);

    drag(&mut harness, middle(vertical), Point { x: 0.0, y: 900.0 });
    assert_eq!((across.get(), down.get()), (400.0, 500.0));
    assert_eq!(thumbs(&mut harness).0.expect("the thumb shows").y1, 92.0);
    harness.assert_matches_full_repaint();
}

#[test]
fn rtl_focus_reveal_and_edge_drag_scroll_toward_left_overflow() {
    use smudge_core::input::Key;
    use std::time::Duration;

    let (mut harness, _, across) = view(ScrollAxis::Horizontal, || focusable_strip(10, 60.0));
    harness
        .app()
        .set_writing_direction(smudge_core::style::WritingDirection::RightToLeft);
    harness.settle();
    for _ in 0..5 {
        harness.press_key(Key::Tab);
    }
    harness.settle();
    assert_eq!(across.get(), 100.0);
    assert_eq!(focused_rect(&mut harness).x0, 100.0);

    harness.button_down(Point { x: 120.0, y: 15.0 });
    harness.move_to(Point { x: 65.0, y: 15.0 });
    harness.advance(Duration::from_millis(64));
    harness.frame();
    assert!(across.get() > 100.0);
    harness.button_up(Point { x: 65.0, y: 15.0 });
    harness.assert_matches_full_repaint();
}

#[test]
fn an_rtl_focus_reveal_along_the_bottom_keeps_vertical_following() {
    use smudge_core::input::Key;
    use smudge_core::style::WritingDirection::RightToLeft;

    let across = RwSignal::new(0.0);
    let down = RwSignal::new(0.0);
    let follow = RwSignal::new(true);
    let (horizontal, vertical, following) = (across.clone(), down.clone(), follow.clone());
    let mut harness = Harness::new(200.0, 100.0, 1.0, move || {
        scroll(
            column()
                .child(panel().height(px(200.0)).width(px(10.0)))
                .child(focusable_strip(10, 60.0)),
        )
        .axis(ScrollAxis::Both)
        .writing_direction(RightToLeft)
        .horizontal_offset(horizontal)
        .offset(vertical)
        .follow_end(following)
    });
    harness.settle();
    assert_eq!(down.get(), 130.0);
    for _ in 0..5 {
        harness.press_key(Key::Tab);
    }
    harness.settle();
    assert_eq!((across.get(), down.get()), (100.0, 130.0));
    assert!(follow.get());

    harness.press_key(Key::Tab);
    harness
        .app()
        .set_viewport(smudge_core::geometry::Size::new(200.0, 160.0), 1.0);
    harness.frame();
    assert_eq!((across.get(), down.get()), (160.0, 70.0));
    assert!(follow.get());
    harness.settle();
    assert_eq!((across.get(), down.get()), (160.0, 70.0));
    assert!(follow.get());
}

#[test]
fn a_measured_reveal_in_a_flowing_sibling_respects_reading_direction() {
    use smudge_core::element::RevealOrder;
    use smudge_core::style::WritingDirection::{LeftToRight, RightToLeft};

    for direction in [LeftToRight, RightToLeft] {
        let offset = RwSignal::new(0.0);
        let request = RwSignal::new(None);
        let (across, read) = (offset.clone(), request.clone());
        let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
            scroll(panel().width(px(100.0)).shrink(0.0))
                .axis(ScrollAxis::Horizontal)
                .horizontal_offset(across)
                .child(
                    panel()
                        .width(px(100.0))
                        .shrink(0.0)
                        .reveal_measured(move || {
                            Some((read.get()?, move |_: &Panel, _| {
                                let left = if direction == LeftToRight { 70.0 } else { 20.0 };
                                Some(Rect::new(left, 0.0, left + 10.0, 10.0))
                            }))
                        }),
                )
        });
        harness.app().set_writing_direction(direction);
        harness.settle();
        request.set(Some(RevealOrder::now()));
        harness.frame();
        for settled in [false, true] {
            if settled {
                harness.settle();
            }
            let mut marker_edge = None;
            harness.app().visit_nodes(|depth, name, rect| {
                if depth == 1 && name.ends_with("Panel") && rect.width() == 100.0 {
                    marker_edge = Some(if direction == LeftToRight {
                        rect.x0 + 80.0
                    } else {
                        rect.x0 + 20.0
                    });
                }
            });
            let edge = if direction == LeftToRight { 100.0 } else { 0.0 };
            assert_eq!(
                (offset.get(), marker_edge),
                (80.0, Some(edge)),
                "{direction:?}"
            );
        }
        harness.move_to(Point { x: 50.0, y: 50.0 });
        wheel(&mut harness, -10.0, 0.0);
        harness.settle();
        assert_eq!(offset.get(), 70.0, "{direction:?}");

        for (written, expected) in [(80.0, 80.0), (200.0, 100.0)] {
            request.set(Some(RevealOrder::now()));
            harness.settle();
            assert_eq!(offset.get(), 80.0);
            offset.set(written);
            harness.settle();
            assert_eq!(offset.get(), expected, "{direction:?}, wrote {written}");
        }
    }
}

#[test]
fn revealing_a_flowing_sibling_keeps_following_only_at_the_document_end() {
    use smudge_core::element::RevealOrder;
    use smudge_core::geometry::Size;

    let mut observed = Vec::new();
    let marker = Rect::new(0.0, 80.0, 10.0, 180.0);
    for height in [180.0, 280.0] {
        let following = RwSignal::new(true);
        let offset = RwSignal::new(0.0);
        let request = RwSignal::new(None);
        let (follow, down, read) = (following.clone(), offset.clone(), request.clone());
        let mut harness = Harness::new(100.0, 120.0, 1.0, move || {
            scroll(panel().width(px(100.0)).height(px(100.0)))
                .axis(ScrollAxis::Both)
                .offset(down)
                .follow_end(follow)
                .child(
                    panel()
                        .width(px(100.0))
                        .height(px(height))
                        .shrink(0.0)
                        .reveal_measured(move || {
                            Some((read.get()?, move |_: &Panel, _| Some(marker)))
                        }),
                )
        });
        harness.settle();
        request.set(Some(RevealOrder::now()));
        harness.app().set_viewport(Size::new(100.0, 100.0), 1.0);
        harness.frame();
        for settled in [false, true] {
            if settled {
                harness.settle();
            }
            let mut target = None;
            harness.app().visit_nodes(|depth, _, rect| {
                if depth == 1 && rect.height() == height {
                    target = Some(marker.translated(rect.origin()));
                }
            });
            let target = target.unwrap();
            assert_eq!((target.y0, target.y1), (0.0, 100.0));
            assert!(target.x0 >= 0.0 && target.x1 <= 100.0);
            observed.push((offset.get(), following.get()));
        }
    }
    assert_eq!(
        observed,
        [(60.0, true), (80.0, true), (80.0, false), (80.0, false)]
    );
}

#[test]
fn a_following_view_keeps_the_sibling_end_when_horizontal_overflow_shrinks() {
    let resized = RwSignal::new(false);
    let (wide, tall) = (resized.clone(), resized.clone());
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        scroll(panel().width(px(100.0)).height(px(100.0)))
            .axis(ScrollAxis::Both)
            .follow_end(RwSignal::new(true))
            .child(
                panel()
                    .width(move || px(if wide.get() { 100.0 } else { 200.0 }))
                    .height(move || px(if tall.get() { 400.0 } else { 200.0 }))
                    .shrink(0.0),
            )
    });
    harness.settle();
    resized.set(true);
    harness.frame();
    let mut bottom = None;
    harness.app().visit_nodes(|depth, _, rect| {
        if depth == 1 && rect.height() == 400.0 {
            bottom = Some(rect.y1);
        }
    });
    assert_eq!(bottom, Some(100.0));
}

#[test]
fn following_keeps_the_growing_sibling_at_the_bottom_with_minimum_thumbs() {
    let resized = RwSignal::new(false);
    let (wide, tall) = (resized.clone(), resized.clone());
    let offset = RwSignal::new(0.0);
    let down = offset.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        scroll(panel().width(px(100.0)).height(px(100.0)))
            .axis(ScrollAxis::Both)
            .follow_end(RwSignal::new(true))
            .offset(down)
            .child(
                panel()
                    .width(move || px(if wide.get() { 1900.0 } else { 2000.0 }))
                    .height(move || px(if tall.get() { 800.0 } else { 400.0 }))
                    .shrink(0.0),
            )
    });
    harness.settle();
    resized.set(true);
    harness.frame();
    for settled in [false, true] {
        if settled {
            harness.settle();
        }
        let mut bottom = None;
        harness.app().visit_nodes(|depth, _, rect| {
            if depth == 1 && rect.height() == 800.0 {
                bottom = Some(rect.y1);
            }
        });
        assert_eq!(bottom, Some(100.0));
        assert_eq!(offset.get(), if settled { 700.0 } else { 300.0 });
    }
}

#[test]
fn an_intermediate_shrink_preserves_the_offset_on_each_axis() {
    let size = RwSignal::new(400.0);
    let restore = RwSignal::new(true);
    let (width, height, write, transient) =
        (size.clone(), size.clone(), size.clone(), restore.clone());
    let (x, y) = (RwSignal::new(250.0), RwSignal::new(250.0));
    let (across, down) = (x.clone(), y.clone());
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        scroll(
            panel()
                .width(move || px(width.get()))
                .height(move || px(height.get()))
                .shrink(0.0)
                .on_layout(move |rect| {
                    if rect.height() == 200.0 && transient.get() {
                        write.set(400.0);
                    }
                }),
        )
        .axis(ScrollAxis::Both)
        .horizontal_offset(across)
        .offset(down)
    });
    harness.settle();
    for (restored, expected) in [(true, 250.0), (false, 100.0)] {
        restore.set(restored);
        size.set(200.0);
        harness.frame();
        for settled in [false, true] {
            if settled {
                harness.settle();
            }
            let mut origin = None;
            harness.app().visit_nodes(|_, name, rect| {
                if name.ends_with("Panel") && rect.width() == size.get() {
                    origin = Some((rect.x0, rect.y0));
                }
            });
            assert_eq!(
                (x.get(), y.get(), origin),
                (expected, expected, Some((-expected, -expected)))
            );
        }
    }
}

#[test]
fn a_focus_reveal_preserves_the_painted_limit_for_a_write_on_the_other_axis() {
    use smudge_core::element::FocusTarget;
    use smudge_core::semantics::Role;

    for sideways in [true, false] {
        let size = RwSignal::new(500.0);
        let length = size.clone();
        let (x, y) = (RwSignal::new(0.0), RwSignal::new(0.0));
        let (across, down) = (x.clone(), y.clone());
        let focus = FocusTarget::default();
        let target = focus.clone();
        let (width, height) = if sideways {
            (100.0, 400.0)
        } else {
            (400.0, 100.0)
        };
        let mut harness = Harness::new(width, height, 1.0, move || {
            let growing = move || px(length.get());
            let (content, write) = if sideways {
                (column().width(px(400.0)).height(growing), down.clone())
            } else {
                (column().width(growing).height(px(400.0)), across.clone())
            };
            scroll(
                content
                    .on_layout(move |rect| {
                        if rect.height() == 700.0 || rect.width() == 700.0 {
                            write.set(250.0);
                        }
                    })
                    .child(panel().height(px(if sideways { 280.0 } else { 300.0 })))
                    .child(
                        row()
                            .child(panel().width(px(if sideways { 300.0 } else { 280.0 })))
                            .child(
                                panel()
                                    .width(px(20.0))
                                    .height(px(30.0))
                                    .focusable()
                                    .role(Role::Button)
                                    .focus_target(&target),
                            ),
                    ),
            )
            .axis(ScrollAxis::Both)
            .horizontal_offset(across)
            .offset(down)
        });
        harness.settle();
        size.set(700.0);
        focus.request_focus(None);
        harness.frame();
        for settled in [false, true] {
            if settled {
                harness.settle();
            }
            let rect = focused_rect(&mut harness);
            let expected = if sideways {
                (220.0, 100.0, 80.0, 180.0)
            } else {
                (100.0, 230.0, 180.0, 70.0)
            };
            assert_eq!((x.get(), y.get(), rect.x0, rect.y0), expected);
        }
    }
}

#[test]
fn a_reveal_preserves_the_other_axis_across_a_temporary_shrink() {
    use smudge_core::element::{FocusTarget, RevealOrder};
    use smudge_core::semantics::Role;
    use smudge_core::style::WritingDirection::{LeftToRight, RightToLeft};

    for direction in [LeftToRight, RightToLeft] {
        for sideways in [true, false] {
            for (marker, retained) in [(280.0, 250.0), (230.0, 230.0)] {
                for measured in [false, true] {
                    let size = RwSignal::new(400.0);
                    let (read, restore) = (size.clone(), size.clone());
                    let x = RwSignal::new(if sideways { 0.0 } else { 250.0 });
                    let y = RwSignal::new(if sideways { 250.0 } else { 0.0 });
                    let (across, down) = (x.clone(), y.clone());
                    let focus = FocusTarget::default();
                    let target = focus.clone();
                    let request = RwSignal::new(None);
                    let order = request.clone();
                    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
                        let length = move || px(read.get());
                        let content = if sideways {
                            column().width(px(400.0)).height(length)
                        } else {
                            column().width(length).height(px(400.0))
                        };
                        let control = panel()
                            .width(px(20.0))
                            .height(px(20.0))
                            .role(Role::Button)
                            .focusable()
                            .focus_target(&target)
                            .reveal_measured(move || {
                                Some((order.get()?, |_: &Panel, _| {
                                    Some(Rect::new(0.0, 0.0, 20.0, 20.0))
                                }))
                            });
                        let (left, top) = if sideways {
                            (300.0, marker)
                        } else {
                            (marker, 300.0)
                        };
                        scroll(
                            content
                                .on_layout(move |rect| {
                                    if rect.width() == 330.0 || rect.height() == 330.0 {
                                        restore.set(400.0);
                                    }
                                })
                                .child(panel().height(px(top)))
                                .child(row().child(panel().width(px(left))).child(control)),
                        )
                        .axis(ScrollAxis::Both)
                        .horizontal_offset(across)
                        .offset(down)
                    });
                    harness.app().set_writing_direction(direction);
                    harness.settle();
                    size.set(330.0);
                    if measured {
                        request.set(Some(RevealOrder::now()));
                    } else {
                        focus.request_focus(None);
                    }
                    harness.frame();
                    for settled in [false, true] {
                        if settled {
                            harness.settle();
                        }
                        let rect = harness
                            .app()
                            .semantics_nodes()
                            .into_iter()
                            .find(|node| node.role == Role::Button)
                            .unwrap()
                            .bounds;
                        let leading = if direction == LeftToRight {
                            rect.x0
                        } else {
                            100.0 - rect.x1
                        };
                        let expected = if sideways {
                            (220.0, retained, 80.0, marker - retained)
                        } else {
                            (retained, 220.0, marker - retained, 80.0)
                        };
                        assert_eq!(
                            (x.get(), y.get(), leading, rect.y0),
                            expected,
                            "{direction:?}, sideways {sideways}, marker {marker}, measured {measured}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn first_paint_clamps_remembered_offsets_with_or_without_a_reveal() {
    for (reveal, initial) in [500.0, 1e12, f32::MAX]
        .into_iter()
        .flat_map(|initial| [(true, initial), (false, initial)])
    {
        let x = RwSignal::new(initial);
        let y = RwSignal::new(initial);
        let (across, down) = (x.clone(), y.clone());
        let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
            let content = panel().width(px(200.0)).height(px(200.0)).shrink(0.0);
            let content = if reveal {
                content.reveal(|| Some(Rect::new(199.0, 199.0, 200.0, 200.0)))
            } else {
                content
            };
            scroll(content)
                .axis(ScrollAxis::Both)
                .horizontal_offset(across)
                .offset(down)
        });
        harness.frame();
        for settled in [false, true] {
            if settled {
                harness.settle();
            }
            let mut corner = None;
            harness.app().visit_nodes(|_, name, rect| {
                if name.ends_with("Panel") && rect.width() == 200.0 {
                    corner = Some((rect.x1, rect.y1));
                }
            });
            assert_eq!(
                (x.get(), y.get(), corner),
                (100.0, 100.0, Some((100.0, 100.0)))
            );
        }
    }
}

#[test]
fn a_first_reveal_shows_its_target_from_any_remembered_offset() {
    use smudge_core::semantics::Role;
    use smudge_core::style::WritingDirection::{LeftToRight, RightToLeft};

    for direction in [LeftToRight, RightToLeft] {
        for focus in [false, true] {
            for initial in [0.0, 500.0, 1e12, f32::MAX] {
                for start in [0.0, 60.0, 100.0, 150.0, 190.0] {
                    let (x, y) = (RwSignal::new(initial), RwSignal::new(initial));
                    let (across, down) = (x.clone(), y.clone());
                    let mut view = Harness::new(100.0, 100.0, 1.0, move || {
                        let marker = panel()
                            .width(px(10.0))
                            .height(px(10.0))
                            .shrink(0.0)
                            .role(Role::Button);
                        let marker = if focus {
                            marker.focusable().autofocus()
                        } else {
                            marker.reveal(|| Some(Rect::new(0.0, 0.0, 10.0, 10.0)))
                        };
                        scroll(
                            column()
                                .width(px(200.0))
                                .height(px(200.0))
                                .shrink(0.0)
                                .child(panel().height(px(start)).shrink(0.0))
                                .child(
                                    row()
                                        .child(panel().width(px(start)).shrink(0.0))
                                        .child(marker),
                                ),
                        )
                        .axis(ScrollAxis::Both)
                        .horizontal_offset(across)
                        .offset(down)
                    });
                    view.app().set_writing_direction(direction);
                    let expected = if initial == 0.0 {
                        (start - 90.0f32).max(0.0)
                    } else {
                        start.min(100.0)
                    };
                    view.frame();
                    for settled in [false, true] {
                        if settled {
                            view.settle();
                        }
                        let rect = view
                            .app()
                            .semantics_nodes()
                            .into_iter()
                            .find(|node| node.role == Role::Button)
                            .unwrap()
                            .bounds;
                        let leading = if direction == LeftToRight {
                            rect.x0
                        } else {
                            100.0 - rect.x1
                        };
                        assert_eq!(
                            (x.get(), y.get(), leading, rect.y0),
                            (expected, expected, start - expected, start - expected),
                            "{direction:?}, focus {focus}, initial {initial}, start {start}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn first_paint_after_a_focus_move_uses_the_final_range() {
    use smudge_core::element::FocusTarget;
    use smudge_core::semantics::Role;

    for sideways in [false, true] {
        for marker_end in [400.0, 150.0] {
            let size = RwSignal::new(200.0);
            let (length, restore) = (size.clone(), size.clone());
            let offset = RwSignal::new(0.0);
            let write = offset.clone();
            let focus = FocusTarget::default();
            let target = focus.clone();
            let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
                let edge = move || px(length.get());
                let control = panel()
                    .width(px(20.0))
                    .height(px(20.0))
                    .shrink(0.0)
                    .focusable()
                    .role(Role::Button)
                    .focus_target(&target);
                let (content, spacer) = if sideways {
                    (
                        panel().row().width(edge),
                        panel().width(px(marker_end - 20.0)),
                    )
                } else {
                    (
                        panel().column().height(edge),
                        panel().height(px(marker_end - 20.0)),
                    )
                };
                let content = content
                    .shrink(0.0)
                    .on_layout(move |rect| {
                        if rect.width() == 400.0 || rect.height() == 400.0 {
                            restore.set(200.0);
                        }
                    })
                    .child(if marker_end == 400.0 {
                        panel().grow(1.0)
                    } else {
                        spacer
                    })
                    .child(control);
                if sideways {
                    scroll(content)
                        .axis(ScrollAxis::Horizontal)
                        .horizontal_offset(write)
                } else {
                    scroll(content).offset(write)
                }
            });
            harness.settle();
            size.set(400.0);
            focus.request_focus(None);
            harness.frame();
            for settled in [false, true] {
                if settled {
                    harness.settle();
                }
                let rect = focused_rect(&mut harness);
                let end = if sideways { rect.x1 } else { rect.y1 };
                assert_eq!((offset.get(), end), (marker_end.min(200.0) - 100.0, 100.0));
            }
        }
    }
}

#[test]
fn first_paint_keeps_a_direct_follow_pin_through_growth() {
    let height = RwSignal::new(200.0);
    let pin = RwSignal::new(true);
    let offset = RwSignal::new(0.0);
    let (read, follow, down) = (height.clone(), pin.clone(), offset.clone());
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        scroll(panel().height(move || px(read.get())).shrink(0.0))
            .follow(follow)
            .offset(down)
    });
    for (resize, bottom) in [
        (Some(200.0), 100.0),
        (Some(400.0), 100.0),
        (None, 370.0),
        (Some(300.0), 270.0),
    ] {
        if let Some(size) = resize {
            height.set(size);
        } else {
            pin.set(false);
            offset.set(30.0);
        }
        harness.frame();
        for settled in [false, true] {
            if settled {
                harness.settle();
            }
            let mut edge = None;
            harness.app().visit_nodes(|_, name, rect| {
                if name.ends_with("Panel") && rect.height() == height.get() {
                    edge = Some(rect.y1);
                }
            });
            assert_eq!(edge, Some(bottom));
        }
    }
}

#[test]
fn initial_offsets_are_sanitized_for_geometry_before_signal_writeback() {
    use smudge_core::semantics::Role;
    use std::cell::OnceCell;
    use std::rc::Rc;

    for axis in [
        ScrollAxis::Vertical,
        ScrollAxis::Horizontal,
        ScrollAxis::Both,
    ] {
        let vertical = axis != ScrollAxis::Horizontal;
        let horizontal = axis != ScrollAxis::Vertical;
        for initial in [-10.0_f32, f32::NAN, f32::INFINITY, 250.0] {
            let (x, y) = (RwSignal::new(initial), RwSignal::new(initial));
            let (across, down) = (x.clone(), y.clone());
            let seen = Rc::new(OnceCell::new());
            let first = Rc::clone(&seen);
            let mut view = Harness::new(100.0, 100.0, 1.0, move || {
                let (read_x, read_y) = (across.clone(), down.clone());
                scroll(
                    panel()
                        .role(Role::Button)
                        .width(px(200.0))
                        .height(px(200.0))
                        .shrink(0.0),
                )
                .axis(axis)
                .horizontal_offset(across)
                .offset(down)
                .on_layout(move |_| {
                    first.get_or_init(|| (read_x.get().to_bits(), read_y.get().to_bits()));
                })
            });
            let signals = |value: f32| {
                (
                    if horizontal { value } else { initial }.to_bits(),
                    if vertical { value } else { 0.0 }.to_bits(),
                )
            };
            view.frame();
            assert_eq!(seen.get(), Some(&signals(initial)), "{axis:?}, {initial}");
            let end = if initial == 250.0 { 100.0 } else { 0.0 };
            let painted = if initial == 250.0 { end } else { initial };
            for expected in [painted, end] {
                assert_eq!((x.get().to_bits(), y.get().to_bits()), signals(expected));
                let rect = view
                    .app()
                    .semantics_nodes()
                    .into_iter()
                    .find(|n| n.role == Role::Button)
                    .unwrap()
                    .bounds;
                assert_eq!(
                    (rect.x0, rect.y0),
                    (
                        if horizontal { -end } else { 0.0 },
                        if vertical { -end } else { 0.0 }
                    )
                );
                view.settle();
            }
        }
    }
}

fn panel_origin(view: &mut Harness, height: f32) -> (f32, f32) {
    let mut origin = None;
    view.app().visit_nodes(|_, name, rect| {
        if name.ends_with("Panel") && rect.height() == height {
            origin = Some((rect.x0, rect.y0));
        }
    });
    origin.expect("the scroll content has the requested height")
}

#[test]
fn a_direct_pin_accepts_offset_writes_while_the_painted_range_is_pending() {
    for (initial, write, sideways) in [
        (75.0, None, false),
        (75.0, Some(75.0), false),
        (0.0, Some(0.0), false),
        (75.0, Some(35.0), true),
        (75.0, None, true),
    ] {
        let height = RwSignal::new(800.0);
        let offset = RwSignal::new(initial);
        let horizontal = RwSignal::new(0.0);
        let pin = RwSignal::new(true);
        let (read, down, across, follow) = (
            height.clone(),
            offset.clone(),
            horizontal.clone(),
            pin.clone(),
        );
        let mut view = Harness::new(100.0, 100.0, 1.0, move || {
            scroll(
                panel()
                    .width(px(400.0))
                    .height(move || px(read.get()))
                    .shrink(0.0),
            )
            .axis(if sideways {
                ScrollAxis::Both
            } else {
                ScrollAxis::Vertical
            })
            .offset(down)
            .horizontal_offset(across)
            .follow(follow)
        });
        view.settle();
        height.set(1200.0);
        view.frame();
        assert_eq!(panel_origin(&mut view, 1200.0), (0.0, -1100.0));
        if sideways {
            horizontal.set(50.0);
        }
        if let Some(value) = write {
            offset.set(value);
        }
        let expected = (if sideways { -50.0 } else { 0.0 }, -write.unwrap_or(1100.0));
        view.frame();
        assert_eq!(panel_origin(&mut view, 1200.0), expected);
        view.settle();
        assert_eq!(panel_origin(&mut view, 1200.0), expected);
        pin.set(false);
        view.frame();
        assert_eq!(panel_origin(&mut view, 1200.0), expected);
        offset.set(90.0);
        offset.set(initial);
        view.frame();
        assert_eq!(panel_origin(&mut view, 1200.0), (expected.0, -initial));
        view.settle();
        assert_eq!(panel_origin(&mut view, 1200.0), (expected.0, -initial));
    }
}

#[test]
fn a_direct_pin_restores_the_unsupported_axis_on_a_diagonal_reveal() {
    use smudge_core::element::FocusTarget;
    use smudge_core::style::Align;

    for focus in [false, true] {
        let request = RwSignal::new(None);
        let read = request.clone();
        let target = FocusTarget::default();
        let control = target.clone();
        let mut view = Harness::new(100.0, 100.0, 1.0, move || {
            scroll(
                panel()
                    .width(px(400.0))
                    .height(px(600.0))
                    .shrink(0.0)
                    .reveal(move || read.get())
                    .row()
                    .align_items(Align::Start)
                    .child(panel().width(px(390.0)))
                    .child(
                        panel()
                            .width(px(10.0))
                            .height(px(10.0))
                            .focusable()
                            .focus_target(&control),
                    ),
            )
            .align_items(Align::Start)
            .offset(RwSignal::new(0.0))
            .follow(RwSignal::new(true))
        });
        view.settle();
        if focus {
            target.request_focus(None);
        } else {
            request.set(Some(Rect::new(390.0, 0.0, 400.0, 10.0)));
        }
        view.frame();
        for settled in [false, true] {
            if settled {
                view.settle();
            }
            assert_eq!(
                panel_origin(&mut view, 600.0),
                (0.0, 0.0),
                "focus {focus}, settled {settled}"
            );
        }
    }
}

#[test]
fn a_horizontal_pin_keeps_growing_content_at_the_top() {
    use smudge_core::style::Align;
    for sibling in [true, false] {
        for bare in [false, true] {
            let height = RwSignal::new(100.0);
            let offset = RwSignal::new(0.0);
            let (read, down) = (height.clone(), offset.clone());
            let mut view = Harness::new(100.0, 100.0, 1.0, move || {
                let growing = panel()
                    .width(px(200.0))
                    .height(move || px(read.get()))
                    .shrink(0.0);
                let view = if sibling {
                    scroll(panel().width(px(200.0)).height(px(100.0)).shrink(0.0)).child(growing)
                } else {
                    scroll(growing)
                }
                .axis(ScrollAxis::Horizontal)
                .align_items(Align::Start)
                .offset(down);
                let pin = RwSignal::new(true);
                if bare {
                    view.follow(pin)
                } else {
                    view.follow_end(pin)
                }
            });
            view.settle();
            height.set(300.0);
            view.frame();
            assert_eq!((panel_origin(&mut view, 300.0).1, offset.get()), (0.0, 0.0));
            view.settle();
            assert_eq!((panel_origin(&mut view, 300.0).1, offset.get()), (0.0, 0.0));
        }
    }
}

/// A directly pinned view with 300 pixels of range on both axes, settled at
/// its bottom with the pointer inside. Its thumbs travel 68 pixels.
struct Pinned {
    view: Harness,
    offset: RwSignal<f32>,
    target: RwSignal<Option<Rect>>,
    pin: RwSignal<bool>,
    /// The width of an absolute child, which lays out without moving the range.
    aside: RwSignal<f32>,
}

fn pinned_view(initial: f32) -> Pinned {
    let offset = RwSignal::new(initial);
    let target = RwSignal::new(None);
    let pin = RwSignal::new(true);
    let aside = RwSignal::new(1.0);
    let (down, read, follow, width) = (offset.clone(), target.clone(), pin.clone(), aside.clone());
    let mut view = Harness::new(100.0, 100.0, 1.0, move || {
        scroll(
            panel()
                .width(px(400.0))
                .height(px(400.0))
                .shrink(0.0)
                .on_press(|| {})
                .reveal(move || read.get()),
        )
        .axis(ScrollAxis::Both)
        .offset(down)
        .follow(follow)
        .child(
            panel()
                .absolute()
                .width(move || px(width.get()))
                .height(px(1.0)),
        )
    });
    view.settle();
    view.move_to(Point { x: 50.0, y: 50.0 });
    Pinned {
        view,
        offset,
        target,
        pin,
        aside,
    }
}

/// The vertical position on screen and the top of the vertical thumb.
fn vertical_position(view: &mut Harness) -> (f32, f32) {
    let top = panel_origin(view, 400.0).1;
    let thumb = thumbs(view).0.expect("the vertical thumb shows");
    (-top, thumb.y0)
}

#[test]
fn controls_start_from_the_position_a_direct_pin_shows() {
    let reveal = Rect::new(390.0, 350.0, 400.0, 360.0);
    for initial in [0.0, 75.0] {
        for sideways in [false, true] {
            let settled = || {
                let Pinned {
                    mut view,
                    offset,
                    target,
                    ..
                } = pinned_view(initial);
                if sideways {
                    target.set(Some(reveal));
                    view.settle();
                    assert_eq!(panel_origin(&mut view, 400.0).0, -300.0);
                }
                assert_eq!(vertical_position(&mut view), (300.0, 68.0));
                assert_eq!(offset.get(), initial, "the pin leaves the signal alone");
                (view, offset)
            };

            let (mut view, offset) = settled();
            wheel(&mut view, 0.0, -30.0);
            view.settle();
            assert_eq!(vertical_position(&mut view), (270.0, 61.0));
            assert_eq!(offset.get(), 270.0);

            let (mut view, offset) = settled();
            wheel(&mut view, 0.0, -30.0);
            wheel(&mut view, 0.0, -30.0);
            view.settle();
            assert_eq!(offset.get(), 240.0, "steps before a frame add up");
            assert_eq!(vertical_position(&mut view).0, 240.0);

            let (mut view, offset) = settled();
            view.click(Point { x: 98.0, y: 10.0 });
            view.settle();
            assert_eq!(offset.get(), 200.0, "a press on the track pages");
            assert_eq!(vertical_position(&mut view).0, 200.0);

            let (mut view, offset) = settled();
            drag(
                &mut view,
                Point { x: 98.0, y: 80.0 },
                Point { x: 0.0, y: -34.0 },
            );
            assert_eq!(offset.get(), 150.0, "the thumb follows the pointer");
            assert_eq!(vertical_position(&mut view), (150.0, 34.0));

            let (mut view, offset) = settled();
            view.button_down(Point { x: 50.0, y: 50.0 });
            view.move_to(Point { x: 50.0, y: -10.0 });
            view.advance(std::time::Duration::from_millis(16));
            view.button_up(Point { x: 50.0, y: -10.0 });
            view.settle();
            assert!((250.0..300.0).contains(&offset.get()));
            assert_eq!(vertical_position(&mut view).0, offset.get());
        }
    }
}

#[test]
fn a_newer_offset_write_supersedes_a_direct_pin_until_the_next_layout() {
    let Pinned {
        mut view,
        offset,
        pin,
        aside,
        ..
    } = pinned_view(75.0);
    offset.set(75.0);
    wheel(&mut view, 0.0, 10.0);
    view.settle();
    assert_eq!(offset.get(), 85.0, "a step adds to the pending write");
    assert_eq!(vertical_position(&mut view), (85.0, 19.0));

    aside.set(2.0);
    view.settle();
    assert_eq!(offset.get(), 85.0);
    assert_eq!(vertical_position(&mut view), (300.0, 68.0));

    pin.set(false);
    aside.set(3.0);
    view.settle();
    assert_eq!(vertical_position(&mut view), (300.0, 68.0));
    wheel(&mut view, 0.0, -30.0);
    view.settle();
    assert_eq!(offset.get(), 270.0);
    assert_eq!(vertical_position(&mut view), (270.0, 61.0));
    aside.set(4.0);
    view.settle();
    assert_eq!(vertical_position(&mut view), (270.0, 61.0));
}

#[test]
fn a_released_direct_pin_keeps_its_position_through_range_changes() {
    for (hide, pinned) in [(true, false), (false, false), (true, true), (false, true)] {
        let height = RwSignal::new(400.0);
        let hidden = RwSignal::new(false);
        let pin = RwSignal::new(true);
        let offset = RwSignal::new(75.0);
        let (read, restore, hides) = (height.clone(), height.clone(), hidden.clone());
        let (follow, down) = (pin.clone(), offset.clone());
        let mut view = Harness::new(100.0, 100.0, 1.0, move || {
            panel().child(
                scroll(
                    panel()
                        .height(move || px(read.get()))
                        .shrink(0.0)
                        .on_layout(move |rect| {
                            if rect.height() == 200.0 {
                                restore.set(400.0);
                            }
                        }),
                )
                .width(px(100.0))
                .height(px(100.0))
                .hidden(move || hides.get())
                .offset(down)
                .follow(follow),
            )
        });
        view.settle();
        assert_eq!(vertical_position(&mut view), (300.0, 75.0));
        pin.set(pinned);
        if hide {
            hidden.set(true);
            view.settle();
            hidden.set(false);
        } else {
            height.set(200.0);
        }
        view.frame();
        assert_eq!(panel_origin(&mut view, 400.0).1, -300.0);
        view.settle();
        assert_eq!(vertical_position(&mut view), (300.0, 75.0));
        assert_eq!(offset.get(), 75.0);

        pin.set(false);
        height.set(250.0);
        view.settle();
        assert_eq!(panel_origin(&mut view, 250.0).1, -150.0);
        height.set(400.0);
        view.settle();
        assert_eq!(
            vertical_position(&mut view),
            (150.0, 38.0),
            "a painted clamp is the new position"
        );
        offset.set(75.0);
        view.settle();
        assert_eq!(vertical_position(&mut view), (75.0, 19.0));
    }
}

#[test]
fn revealing_the_bound_offset_from_a_direct_pin_moves_the_thumb() {
    let Pinned {
        mut view,
        offset,
        target,
        ..
    } = pinned_view(0.0);
    target.set(Some(Rect::new(0.0, 0.0, 10.0, 10.0)));
    assert!(!view.frame().layout_ran);
    assert_eq!(offset.get(), 0.0);
    assert_eq!(vertical_position(&mut view), (0.0, 0.0));
}

#[test]
fn releasing_follow_after_growth_keeps_the_thumb_with_the_content() {
    let height = RwSignal::new(400.0);
    let following = RwSignal::new(true);
    let (read, pin) = (height.clone(), following.clone());
    let mut view = Harness::new(100.0, 100.0, 1.0, move || {
        scroll(panel().height(move || px(read.get())).shrink(0.0)).follow_end(pin)
    });
    view.settle();
    height.set(600.0);
    view.frame();
    assert_eq!(panel_origin(&mut view, 600.0).1, -500.0);
    following.set(false);
    view.frame();
    for settled in [false, true] {
        if settled {
            view.settle();
        }
        let thumb = thumbs(&mut view).0.expect("the vertical thumb shows");
        assert_eq!((panel_origin(&mut view, 600.0).1, thumb.y0), (-300.0, 46.0));
    }
}
