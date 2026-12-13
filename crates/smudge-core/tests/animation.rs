//! Whole-frame behavior of springs on paint props, driven through the
//! headless harness on its virtual clock.

use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::ColorScheme;
use std::time::Duration;

use smudge_core::animation::Spring;
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Corners, Point};
use smudge_core::input::{InputEvent, PointerButton};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::px;
use smudge_core::theme::{ColorToken, ColorValue};
use smudge_core::widget::{PaintCx, Widget, panel};
use smudge_test::Harness;

/// The color the panel starts with.
const RESTING: Color = Color::rgb(200, 40, 40);

/// The color the panel takes while hovered.
const HOVERED: Color = Color::rgb(40, 40, 200);

/// The interval between frames, about one at 60 Hz.
const FRAME: Duration = Duration::from_millis(16);

/// A point inside the panel.
const INSIDE: Point = Point { x: 50.0, y: 50.0 };

/// A point outside the panel.
const OUTSIDE: Point = Point { x: 150.0, y: 150.0 };

/// A harness showing one panel, in the corner of a window-filling root,
/// that moves from [`RESTING`] to [`HOVERED`] under `spring` while hovered.
fn hover_panel(spring: Spring) -> Harness {
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().child(
            panel()
                .width(px(100.0))
                .height(px(100.0))
                .background(RESTING)
                .hover(|style| style.background(HOVERED))
                .transition(spring),
        )
    });
    harness.frame();
    harness
}

/// The panel's color, read from the middle of it.
fn shown(harness: &Harness) -> [u8; 4] {
    harness
        .pixel(INSIDE.x as u32, INSIDE.y as u32)
        .expect("the point is inside the surface")
}

/// The color `color` as the pixels show it.
fn rgba(color: Color) -> [u8; 4] {
    [color.r, color.g, color.b, color.a]
}

#[test]
fn a_hover_moves_the_background_through_colors_between_the_two() {
    let mut harness = hover_panel(Spring::SMOOTH);
    assert_eq!(shown(&harness), rgba(RESTING));
    harness.move_to(INSIDE);
    harness.frame();
    let mut between = 0;
    for _ in 0..60 {
        harness.advance(FRAME);
        let color = shown(&harness);
        if color != rgba(RESTING) && color != rgba(HOVERED) {
            between += 1;
        }
    }
    assert!(between >= 5, "only {between} frames showed a color between");
    assert_eq!(shown(&harness), rgba(HOVERED));
}

#[test]
fn a_settled_spring_leaves_nothing_to_draw() {
    let mut harness = hover_panel(Spring::SNAPPY);
    harness.move_to(INSIDE);
    harness.frame();
    assert!(
        harness.app().is_animating(),
        "the hover set the spring moving"
    );
    for _ in 0..120 {
        harness.advance(FRAME);
    }
    assert!(!harness.app().is_animating());
    assert_eq!(harness.app().next_deadline(), None);
    assert!(!harness.app().needs_frame());
    let report = harness.advance(FRAME);
    assert!(report.damage.is_empty(), "{:?}", report.damage);
    assert_eq!(report.nodes_painted, 0);
}

#[test]
fn a_hover_that_ends_halfway_turns_back_without_a_jump() {
    let mut harness = hover_panel(Spring::SMOOTH);
    harness.move_to(INSIDE);
    harness.frame();
    for _ in 0..8 {
        harness.advance(FRAME);
    }
    let before = shown(&harness);
    assert!(before[2] > RESTING.b && before[2] < HOVERED.b, "{before:?}");

    harness.move_to(OUTSIDE);
    harness.frame();
    let mut previous = before;
    let mut turned = false;
    for _ in 0..90 {
        harness.advance(FRAME);
        let color = shown(&harness);
        let step = (i16::from(color[2]) - i16::from(previous[2])).abs();
        assert!(
            step <= 24,
            "the blue channel jumped from {previous:?} to {color:?}"
        );
        if color[2] < before[2] {
            turned = true;
        }
        previous = color;
    }
    assert!(turned, "the color turned back toward the resting one");
    assert_eq!(shown(&harness), rgba(RESTING));
}

#[test]
fn reduced_motion_shows_the_hovered_color_in_the_first_frame() {
    let mut harness = hover_panel(Spring::SMOOTH);
    harness.app().set_reduced_motion(true);
    harness.move_to(INSIDE);
    harness.frame();
    assert_eq!(shown(&harness), rgba(HOVERED));
    assert!(!harness.app().is_animating());
}

#[test]
fn moving_frames_repaint_without_layout_and_match_a_full_repaint() {
    let mut harness = hover_panel(Spring::BOUNCY);
    harness.move_to(INSIDE);
    harness.frame();
    for _ in 0..30 {
        let report = harness.advance(FRAME);
        assert!(!report.layout_ran, "a moving color ran the layout engine");
        assert!(!report.full);
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_fill_that_appears_on_hover_fades_in() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(
            panel()
                .width(px(100.0))
                .height(px(100.0))
                .hover(|style| style.background(HOVERED))
                .transition(Spring::SMOOTH),
        )
    });
    harness.frame();
    let empty = shown(&harness);
    harness.move_to(INSIDE);
    harness.frame();
    let mut between = 0;
    for _ in 0..60 {
        harness.advance(FRAME);
        let color = shown(&harness);
        if color != empty && color != rgba(HOVERED) {
            between += 1;
        }
    }
    assert!(
        between >= 5,
        "only {between} frames showed the fill fading in"
    );
    assert_eq!(shown(&harness), rgba(HOVERED));
}

#[test]
fn a_moving_node_that_a_binding_repaints_still_updates_its_projection() {
    let fill = RwSignal::new(RESTING);
    let read = fill.clone();
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        let read = read.clone();
        panel().child(
            panel()
                .width(px(100.0))
                .height(px(100.0))
                .role(Role::Button)
                .background(move || ColorValue::from(read.get()))
                .hover(|style| style.border_color(HOVERED))
                .transition(Spring::SMOOTH),
        )
    });
    harness.frame();
    harness.move_to(INSIDE);
    harness.frame();
    harness.advance(FRAME);
    assert!(harness.app().is_animating());
    harness.app().take_a11y_changes();

    fill.set(HOVERED);
    harness.advance(FRAME);
    let changes = harness.app().take_a11y_changes();
    let button = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Button)
        .expect("the button is projected");
    assert!(
        changes.changed.contains(&button.id),
        "the repaint the binding asked for reached the projection: {changes:?}"
    );
}

#[test]
fn a_transition_authored_by_the_hover_patch_uses_the_existing_painted_color() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(
            panel()
                .width(px(100.0))
                .height(px(100.0))
                .background(RESTING)
                .hover(|patch| patch.background(HOVERED).transition(Spring::SMOOTH)),
        )
    });
    harness.frame();
    assert_eq!(shown(&harness), rgba(RESTING));
    harness.move_to(INSIDE);
    harness.frame();
    assert_eq!(shown(&harness), rgba(RESTING));
    for _ in 0..10 {
        harness.advance(FRAME);
    }
    let then = shown(&harness);
    assert_ne!(then, rgba(RESTING));
    assert_ne!(then, rgba(HOVERED));
    for _ in 0..110 {
        harness.advance(FRAME);
    }
    assert_eq!(shown(&harness), rgba(HOVERED));
    harness.move_to(OUTSIDE);
    harness.frame();
    assert_eq!(shown(&harness), rgba(RESTING));
}

#[test]
fn a_hover_transition_seeds_an_opless_parent_from_its_first_painted_group() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(
            panel()
                .width(px(100.0))
                .height(px(100.0))
                .hover(|patch| patch.opacity(0.5).transition(Spring::SMOOTH))
                .child(
                    panel()
                        .width(px(100.0))
                        .height(px(100.0))
                        .background(RESTING),
                ),
        )
    });
    harness.frame();
    assert_eq!(shown(&harness), rgba(RESTING));
    harness.move_to(INSIDE);
    harness.frame();
    assert_eq!(
        shown(&harness),
        rgba(RESTING),
        "the already-painted group starts from full opacity"
    );
    for _ in 0..12 {
        harness.advance(FRAME);
    }
    let intermediate = shown(&harness);
    assert_ne!(intermediate, rgba(RESTING));
    for _ in 0..110 {
        harness.advance(FRAME);
    }
    assert_ne!(intermediate, shown(&harness));
}

#[test]
fn variant_transition_uses_the_last_frame_not_intermediate_pointer_state() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(
            panel()
                .width(px(100.0))
                .height(px(100.0))
                .background(RESTING)
                .hover(|patch| patch.background(HOVERED))
                .pressed(|patch| {
                    patch
                        .background(Color::rgb(40, 200, 40))
                        .transition(Spring::SMOOTH)
                }),
        )
    });
    harness.frame();
    assert_eq!(shown(&harness), rgba(RESTING));
    harness.event(InputEvent::PointerDown {
        position: INSIDE,
        button: PointerButton::Primary,
    });
    harness.frame();
    assert_eq!(shown(&harness), rgba(RESTING));
    for _ in 0..120 {
        harness.advance(FRAME);
    }
    assert_eq!(shown(&harness), rgba(Color::rgb(40, 200, 40)));
}

#[test]
fn variant_transition_remembers_the_painted_value_of_a_removed_theme_token() {
    let token = ColorToken("test-previous-fill");
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().child(
            panel()
                .width(px(100.0))
                .height(px(100.0))
                .background(token)
                .hover(|patch| patch.background(HOVERED).transition(Spring::SMOOTH)),
        )
    });
    harness.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.color(token, RESTING);
    }));
    harness.frame();
    assert_eq!(shown(&harness), rgba(RESTING));
    harness.app().set_color_scheme(Some(ColorScheme::Light));
    harness.move_to(INSIDE);
    harness.frame();
    assert_eq!(shown(&harness), rgba(RESTING));
}

#[test]
fn variant_transition_requests_system_preference_without_prior_interaction() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().hover(|patch| patch.opacity(0.5).transition(Spring::SMOOTH))
    });
    harness.frame();
    assert!(harness.app().wants_system_reduced_motion());
    harness.app().set_system_reduced_motion(true);
    harness.move_to(INSIDE);
    harness.frame();
    assert!(!harness.app().is_animating());
}

struct InheritedColorChip;

impl Widget for InheritedColorChip {
    fn uses_parent_text_color(&self) -> bool {
        true
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let color = cx
            .parent_text_color
            .expect("the fixture supplies an explicit parent color")
            .resolve(cx.theme);
        out.push(PaintOp::FillRect {
            rect: cx.rect,
            radius: Corners::ZERO,
            color,
        });
    }
}

#[test]
fn variant_transition_remembers_a_new_theme_color_painted_only_by_a_child() {
    let token = ColorToken("test-inherited-fill");
    let pressed = Color::rgb(40, 200, 40);
    let mut harness = Harness::new(200.0, 200.0, 1.0, move || {
        panel().child(
            panel()
                .width(px(100.0))
                .height(px(100.0))
                .text_color(token)
                .hover(move |patch| patch.text_color(pressed).transition(Spring::SMOOTH))
                .child(
                    Element::new(InheritedColorChip)
                        .width(px(100.0))
                        .height(px(100.0)),
                ),
        )
    });
    harness.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.color(token, RESTING);
    }));
    harness.frame();
    assert_eq!(shown(&harness), rgba(RESTING));
    harness.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.color(token, HOVERED);
    }));
    harness.frame();
    assert_eq!(shown(&harness), rgba(HOVERED));
    harness.move_to(INSIDE);
    harness.frame();
    assert_eq!(
        shown(&harness),
        rgba(HOVERED),
        "start from the updated theme color"
    );
    harness.advance(FRAME);
    assert_eq!(
        shown(&harness)[0],
        HOVERED.r,
        "do not jump towards the old theme color once the spring moves"
    );
    for _ in 0..120 {
        harness.advance(FRAME);
    }
    assert_eq!(shown(&harness), rgba(pressed));
}
