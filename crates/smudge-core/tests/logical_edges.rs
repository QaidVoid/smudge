//! Headless integration checks for logical geometry and reactive bindings.

use smudge_core::geometry::Color;
use smudge_core::reactive::{RwSignal, Set};
use smudge_core::style::{Align, Edges, WritingDirection};

#[test]
fn a_reactive_direction_change_moves_the_clipped_top_start_corner_without_stale_paint() {
    use smudge_core::reactive::Get;
    use smudge_core::style::px;
    use smudge_core::theme::CornerValues;
    use smudge_core::widget::panel;
    use smudge_test::Harness;

    let writing = RwSignal::new(WritingDirection::LeftToRight);
    let read = writing.clone();
    let radii = CornerValues::Logical {
        start_start: 12.0.into(),
        start_end: 0.0.into(),
        end_start: 0.0.into(),
        end_end: 0.0.into(),
    };
    let mut harness = Harness::new(40.0, 32.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(32.0))
            .writing_direction(move || read.get())
            .corner_radii(radii)
            .clip(true)
            .child(panel().grow(1.0).background(Color::rgb(220, 20, 30)))
    });
    harness.frame();
    let left = harness.pixel(0, 0);
    let right = harness.pixel(39, 0);
    assert_ne!(left, right);
    writing.set(WritingDirection::RightToLeft);
    harness.frame();
    assert_eq!(harness.pixel(0, 0), right);
    assert_eq!(harness.pixel(39, 0), left);
    harness.assert_matches_full_repaint();
}

#[test]
fn switching_physical_and_logical_builders_replaces_the_whole_padding_binding() {
    use smudge_core::reactive::Get;
    use smudge_core::semantics::Role;
    use smudge_core::style::{EdgeValues, px};
    use smudge_core::widget::panel;
    use smudge_test::Harness;

    let width = RwSignal::new(5.0);
    let obsolete = width.clone();
    let current = width.clone();
    let logical = EdgeValues::Logical {
        top: 0.0,
        bottom: 0.0,
        start: 8.0,
        end: 1.0,
    };
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        panel()
            .column()
            .child(
                panel()
                    .column()
                    .align_items(Align::Start)
                    .width(px(100.0))
                    .height(px(30.0))
                    .padding_edges(move || Edges::xy(obsolete.get(), 0.0))
                    .padding_edges(logical)
                    .child(
                        panel()
                            .width(px(10.0))
                            .height(px(10.0))
                            .role(Role::Group)
                            .accessible_label("logical"),
                    ),
            )
            .child(
                panel()
                    .column()
                    .align_items(Align::Start)
                    .width(px(100.0))
                    .height(px(30.0))
                    .padding_edges(logical)
                    .padding_edges(move || Edges::xy(current.get(), 0.0))
                    .child(
                        panel()
                            .width(px(10.0))
                            .height(px(10.0))
                            .role(Role::Group)
                            .accessible_label("physical"),
                    ),
            )
    });
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.frame();
    let right = |harness: &mut Harness, label| {
        harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.label.as_deref() == Some(label))
            .expect("named child")
            .bounds
            .x1
    };
    assert_eq!(right(&mut harness, "logical"), 92.0);
    assert_eq!(right(&mut harness, "physical"), 95.0);
    width.set(12.0);
    harness.frame();
    assert_eq!(right(&mut harness, "logical"), 92.0);
    assert_eq!(right(&mut harness, "physical"), 88.0);
    harness.assert_matches_full_repaint();
}

#[test]
fn moving_a_logical_clip_corner_refreshes_hover_without_pointer_motion() {
    use std::cell::Cell;
    use std::rc::Rc;

    use smudge_core::geometry::Point;
    use smudge_core::style::px;
    use smudge_core::theme::CornerValues;
    use smudge_core::widget::panel;
    use smudge_test::Harness;

    let hovered = Rc::new(Cell::new(false));
    let state = hovered.clone();
    let mut harness = Harness::new(40.0, 32.0, 1.0, move || {
        let state = state.clone();
        panel()
            .width(px(40.0))
            .height(px(32.0))
            .corner_radii(CornerValues::Logical {
                start_start: 12.0.into(),
                start_end: 0.0.into(),
                end_start: 0.0.into(),
                end_end: 0.0.into(),
            })
            .clip(true)
            .child(panel().grow(1.0).on_hover(move |inside| state.set(inside)))
    });
    harness.frame();
    harness.move_to(Point { x: 0.5, y: 0.5 });
    assert!(!hovered.get(), "the initial top-left corner is clipped");
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.frame();
    assert!(hovered.get(), "the pointer is now over the exposed corner");
    harness
        .app()
        .set_writing_direction(WritingDirection::LeftToRight);
    harness.frame();
    assert!(!hovered.get(), "the same corner is clipped again");
}

#[test]
fn physical_clip_keeps_the_established_hover_feedback_behavior() {
    use smudge_core::geometry::Point;
    use smudge_core::reactive::Get;
    use smudge_core::style::px;
    use smudge_core::widget::panel;
    use smudge_test::Harness;
    use std::cell::Cell;
    use std::rc::Rc;

    let hovering = RwSignal::new(false);
    let record = hovering.clone();
    let changes = Rc::new(Cell::new(0));
    let count = changes.clone();
    let mut harness = Harness::new(40.0, 32.0, 1.0, move || {
        let (read, write, count) = (hovering.clone(), hovering.clone(), count.clone());
        panel()
            .width(px(40.0))
            .height(px(32.0))
            .clip(true)
            .corner_radius(move || if read.get() { 12.0.into() } else { 0.0.into() })
            .child(panel().grow(1.0).on_hover(move |inside| {
                count.set(count.get() + 1);
                write.set(inside);
            }))
    });
    harness.frame();
    harness.move_to(Point { x: 0.5, y: 0.5 });
    for _ in 0..3 {
        harness.frame();
    }
    assert_eq!(
        changes.get(),
        1,
        "paint must not generate a hover feedback loop"
    );
    assert!(record.get());
}

#[test]
fn a_late_hover_style_change_wakes_a_followup_frame() {
    use smudge_core::geometry::Point;
    use smudge_core::style::px;
    use smudge_core::theme::CornerValues;
    use smudge_core::widget::panel;
    use smudge_test::Harness;
    use std::cell::Cell;
    use std::rc::Rc;

    let red = Color::rgb(210, 20, 30);
    let green = Color::rgb(40, 160, 70);
    let mut harness = Harness::new(40.0, 32.0, 1.0, move || {
        panel()
            .width(px(40.0))
            .height(px(32.0))
            .clip(true)
            .corner_radii(CornerValues::Logical {
                start_start: 12.0.into(),
                start_end: 0.0.into(),
                end_start: 0.0.into(),
                end_end: 0.0.into(),
            })
            .child(
                panel()
                    .grow(1.0)
                    .on_press(|| {})
                    .background(red)
                    .hover(move |patch| patch.background(green)),
            )
    });
    let wakes = Rc::new(Cell::new(0));
    let callback = wakes.clone();
    harness
        .app()
        .set_wake_callback(move || callback.set(callback.get() + 1));
    harness.frame();
    harness.move_to(Point { x: 0.5, y: 0.5 });
    harness.frame();
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    wakes.set(0);
    harness.frame();
    assert!(
        wakes.get() > 0,
        "a pure hover style patch requests its repaint"
    );
    harness.frame();
    assert_eq!(harness.pixel(0, 0), harness.pixel(10, 10));
    let pixel = harness.pixel(0, 0).expect("the corner is visible");
    assert!(pixel[1] > pixel[0]);
}

#[test]
fn a_logical_clip_retests_the_pointer_when_its_direction_driven_spring_lands() {
    use std::{cell::Cell, rc::Rc, time::Duration};

    use smudge_core::animation::Spring;
    use smudge_core::geometry::Point;
    use smudge_core::style::px;
    use smudge_core::theme::CornerValues;
    use smudge_core::widget::panel;
    use smudge_test::Harness;

    let hovered = Rc::new(Cell::new(false));
    let state = hovered.clone();
    let mut harness = Harness::new(40.0, 32.0, 1.0, move || {
        let state = state.clone();
        panel()
            .width(px(40.0))
            .height(px(32.0))
            .clip(true)
            .corner_radii(CornerValues::Logical {
                start_start: 12.0.into(),
                start_end: (-1.0).into(),
                end_start: 0.0.into(),
                end_end: 0.0.into(),
            })
            .transition(Spring::SMOOTH)
            .child(panel().grow(1.0).on_hover(move |inside| state.set(inside)))
    });
    harness.frame();
    harness.move_to(Point { x: 0.5, y: 0.5 });
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.frame();
    assert!(
        !hovered.get(),
        "the old rounded corner still clips during the spring"
    );
    for _ in 0..100 {
        harness.advance(Duration::from_millis(16));
    }
    assert!(
        hovered.get(),
        "the spring finished without another pointer event"
    );
}

#[test]
fn writing_direction_and_bound_radii_can_change_in_the_same_frame() {
    use std::{cell::Cell, rc::Rc};

    use smudge_core::geometry::Point;
    use smudge_core::reactive::Get;
    use smudge_core::style::px;
    use smudge_core::theme::CornerValues;
    use smudge_core::widget::panel;
    use smudge_test::Harness;

    let radii = RwSignal::new(CornerValues::Logical {
        start_start: 12.0.into(),
        start_end: 12.0.into(),
        end_start: 12.0.into(),
        end_end: 12.0.into(),
    });
    let hovered = Rc::new(Cell::new(false));
    let state = hovered.clone();
    let source = radii.clone();
    let mut harness = Harness::new(40.0, 32.0, 1.0, move || {
        let (read, state) = (source.clone(), state.clone());
        panel()
            .width(px(40.0))
            .height(px(32.0))
            .clip(true)
            .corner_radii(move || read.get())
            .child(panel().grow(1.0).on_hover(move |inside| state.set(inside)))
    });
    harness.frame();
    harness.move_to(Point { x: 0.5, y: 0.5 });
    assert!(!hovered.get());
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    radii.set(CornerValues::Logical {
        start_start: 12.0.into(),
        start_end: 0.0.into(),
        end_start: 0.0.into(),
        end_end: 0.0.into(),
    });
    harness.frame();
    assert!(
        hovered.get(),
        "the combined update exposed the top-left corner"
    );
}

#[test]
fn a_late_hover_layout_patch_does_not_leak_into_the_current_display_list() {
    use smudge_core::geometry::Point;
    use smudge_core::reactive::Get;
    use smudge_core::style::{Length, px};
    use smudge_core::theme::CornerValues;
    use smudge_core::widget::panel;
    use smudge_test::Harness;

    let origin = Edges {
        left: px(0.0),
        top: px(0.0),
        right: Length::Auto,
        bottom: Length::Auto,
    };
    let direction = RwSignal::new(WritingDirection::LeftToRight);
    let reading = direction.clone();
    let mut harness = Harness::new(80.0, 64.0, 1.0, move || {
        let reading = reading.clone();
        panel()
            .child(
                panel()
                    .absolute()
                    .inset(origin)
                    .width(px(80.0))
                    .height(px(64.0))
                    .background(Color::rgb(200, 20, 35))
                    .on_press(|| {})
                    .hover(|patch| patch.hidden(true)),
            )
            .child(
                panel()
                    .absolute()
                    .inset(origin)
                    .disabled(true)
                    .writing_direction(move || reading.get())
                    .width(px(30.0))
                    .height(px(24.0))
                    .corner_radii(CornerValues::Logical {
                        start_start: 0.0.into(),
                        start_end: 12.0.into(),
                        end_start: 0.0.into(),
                        end_end: 0.0.into(),
                    })
                    .clip(true)
                    .child(
                        panel()
                            .grow(1.0)
                            .background(Color::rgb(20, 150, 35))
                            .on_press(|| {}),
                    ),
            )
    });
    harness.frame();
    harness.move_to(Point { x: 0.5, y: 0.5 });
    harness.frame();
    direction.set(WritingDirection::RightToLeft);
    harness.frame();
    harness.assert_matches_full_repaint();
    harness.frame();
    harness.assert_matches_full_repaint();
}

#[test]
fn a_mirrored_logical_border_retests_the_rounded_inner_clip() {
    use std::{cell::Cell, rc::Rc};

    use smudge_core::geometry::Point;
    use smudge_core::style::{EdgeValues, px};
    use smudge_core::widget::panel;
    use smudge_test::Harness;

    let hovered = Rc::new(Cell::new(false));
    let state = hovered.clone();
    let enters = Rc::new(Cell::new(0));
    let observe = enters.clone();
    let mut harness = Harness::new(40.0, 32.0, 1.0, move || {
        let (state, observe) = (state.clone(), observe.clone());
        panel()
            .width(px(40.0))
            .height(px(32.0))
            .clip(true)
            .corner_radius(12.0)
            .border_edges(EdgeValues::Logical {
                top: 0.0,
                bottom: 0.0,
                start: 10.0,
                end: 0.0,
            })
            .child(
                panel()
                    .grow(1.0)
                    .hover(|patch| patch.padding_xy(8.0))
                    .on_hover(move |inside| {
                        if inside {
                            observe.set(observe.get() + 1);
                        }
                        state.set(inside);
                    }),
            )
    });
    harness.frame();
    harness.move_to(Point { x: 1.0, y: 1.0 });
    assert!(!hovered.get());
    harness
        .app()
        .set_writing_direction(WritingDirection::RightToLeft);
    harness.frame();
    assert!(
        !hovered.get(),
        "the new inner radius still clips the stationary pointer"
    );
    assert_eq!(enters.get(), 0, "must not deliver a transient false enter");
}
