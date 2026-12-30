//! The thumb of a switch on its way along the track.

use std::time::Duration;

use smudge_core::brush::{Gradient, GradientShape};
use smudge_core::element::IntoElement;
use smudge_core::geometry::{Point, Rect};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Align, WritingDirection, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::TextSystem;
use smudge_widgets::switch;

/// About one frame at 60 Hz.
const FRAME: Duration = Duration::from_millis(16);

struct Scene {
    window: Harness,
}

/// A window of 300 by 200 with `build`'s element at its top left.
fn scene<E: IntoElement + 'static>(css: &str, build: impl Fn() -> E + 'static) -> Scene {
    TextSystem::bundled_only().install();
    let mut window = Harness::new(300.0, 200.0, 1.0, move || {
        panel().align_items(Align::Start).child(build())
    });
    let sheet = Stylesheet::parse("app.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    window.app().add_stylesheet(sheet);
    window.frame();
    Scene { window }
}

impl Scene {
    fn ops(&self) -> impl Iterator<Item = &PaintOp> {
        self.window
            .list()
            .items()
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Op(op) => Some(op),
                _ => None,
            })
    }

    /// Whether nothing asks for another frame, now or later.
    fn idle(&mut self) -> bool {
        self.window.settle();
        !self.window.app().is_animating() && self.window.app().next_deadline().is_none()
    }

    /// Runs frames until nothing moves, and returns how many.
    fn play(&mut self) -> u32 {
        let mut frames = 0;
        while self.window.app().is_animating() {
            assert!(frames < 200, "the motion never ends");
            self.window.advance(FRAME);
            frames += 1;
        }
        frames
    }
}

/// The left side of the thumb when a switch is off and on.
const OFF: f32 = 6.0;
const ON: f32 = 20.0;

const SLIDE: &str = "switch-thumb { transition: spring(smooth); box-shadow: 0 1px 2px black; }";

fn thumb(scene: &Scene) -> f32 {
    let mut left = None;
    for op in scene.ops() {
        if let PaintOp::FillRect { rect, .. } | PaintOp::Shadow { rect, .. } = op
            && (rect.width() - 14.0).abs() < 1e-3
        {
            assert!(
                left.is_none_or(|left| left == rect.x0),
                "the shadow follows"
            );
            left = Some(rect.x0);
        }
    }
    left.expect("the thumb paints")
}

fn switch_scene(css: &str, on: &RwSignal<bool>, direction: WritingDirection) -> Scene {
    let on = on.clone();
    let mut scene = scene(css, move || {
        switch("Snap", on.clone()).writing_direction(direction)
    });
    scene.window.settle();
    scene
}

#[test]
fn a_thumb_slides_when_a_rule_gives_it_a_transition() {
    for direction in [WritingDirection::LeftToRight, WritingDirection::RightToLeft] {
        let on = RwSignal::new(false);
        let mut plain = switch_scene("", &on, direction);
        let mut scene = switch_scene(SLIDE, &on, direction);
        let start = thumb(&scene);
        assert_eq!(start, thumb(&plain));
        assert!(!scene.window.app().is_animating(), "it mounts at rest");

        on.set(true);
        plain.window.frame();
        let end = thumb(&plain);
        assert!(
            !plain.window.app().is_animating(),
            "one frame without a rule"
        );
        assert_eq!((end - start).abs(), ON - OFF);
        assert!(scene.window.frame().layout_ran);
        assert_eq!(thumb(&scene), start);
        let mut last = start;
        let mut frames = 0;
        while scene.window.app().is_animating() {
            let report = scene.window.advance(FRAME);
            assert!(!report.layout_ran && report.nodes_painted == 1);
            let at = thumb(&scene);
            assert!((at - start).abs() >= (last - start).abs());
            assert!((at - start).abs() <= ON - OFF);
            last = at;
            frames += 1;
            scene.window.assert_matches_full_repaint();
        }
        assert_eq!(last, end);
        assert!((10..100).contains(&frames), "{frames}");
        assert!(scene.idle());
    }
}

#[test]
fn a_thumb_that_is_toggled_or_held_on_the_way_turns_around() {
    let on = RwSignal::new(false);
    let mut scene = switch_scene(SLIDE, &on, WritingDirection::LeftToRight);
    let at = Point { x: 10.0, y: 10.0 };
    scene.window.click(at);
    assert!(on.get());
    for _ in 0..8 {
        scene.window.advance(FRAME);
    }
    let before = thumb(&scene);
    assert!(before > OFF + 3.0 && before < ON);
    scene.window.button_down(at);
    scene.window.advance(FRAME);
    scene.window.move_to(Point { x: 24.0, y: 12.0 });
    scene.window.advance(FRAME);
    let held = thumb(&scene);
    assert!(held > before && held < ON, "a held press does not stop it");
    scene.window.button_up(Point { x: 24.0, y: 12.0 });
    assert!(!on.get());
    scene.window.frame();
    assert!((thumb(&scene) - held).abs() < 1e-3, "it goes on from there");
    scene.play();
    assert_eq!(thumb(&scene), OFF);
}

#[test]
fn a_thumb_does_not_slide_when_the_switch_moves_or_motion_is_reduced() {
    let (on, gap) = (RwSignal::new(false), RwSignal::new(0.0));
    let (read, space) = (on.clone(), gap.clone());
    let mut scene = scene(SLIDE, move || {
        let space = space.clone();
        panel()
            .child(panel().height(px(10.0)).width(move || px(space.get())))
            .child(switch("Snap", read.clone()))
    });
    scene.window.settle();
    gap.set(50.0);
    scene.window.frame();
    assert_eq!(thumb(&scene), OFF + 50.0);
    assert!(!scene.window.app().is_animating());

    on.set(true);
    scene.window.frame();
    scene.window.advance(FRAME * 3);
    assert!(thumb(&scene) < ON + 50.0);
    scene.window.app().set_reduced_motion(true);
    scene.window.frame();
    assert_eq!(thumb(&scene), ON + 50.0);
    assert!(scene.idle());
    on.set(false);
    scene.window.frame();
    assert_eq!(thumb(&scene), OFF + 50.0);
    assert!(scene.idle());
}

#[test]
fn the_gradients_of_a_thumb_slide_with_it() {
    /// How far each gradient of the thumb starts from the thumb's left side.
    fn starts(scene: &Scene) -> Vec<f32> {
        let gradients = scene.ops().filter_map(|op| match op {
            PaintOp::FillRect { rect, brush, .. }
            | PaintOp::StrokeRect { rect, brush, .. }
            | PaintOp::StrokeSides { rect, brush, .. } => Some((rect, brush.gradient()?)),
            _ => None,
        });
        let start = |(rect, gradient): (&Rect, &Gradient)| match gradient.shape() {
            GradientShape::Linear { start, .. } => start.x - rect.x0,
            other => panic!("{other:?}"),
        };
        gradients.map(start).collect()
    }

    for widths in ["2px", "2px 2px 2px 1px"] {
        let css = format!(
            "switch-thumb {{
                transition: spring(smooth);
                background: linear-gradient(to right, red, lime);
                border-width: {widths};
                border-color: linear-gradient(to right, blue, white);
            }}"
        );
        let on = RwSignal::new(false);
        let mut scene = switch_scene(&css, &on, WritingDirection::LeftToRight);
        let rest = starts(&scene);
        assert_eq!(rest.len(), 2, "the background and the border");
        on.set(true);
        scene.window.frame();
        for _ in 0..5 {
            scene.window.advance(FRAME);
            let moving = starts(&scene);
            assert_eq!(moving.len(), 2);
            for (moving, rest) in moving.iter().zip(&rest) {
                assert!((moving - rest).abs() < 1e-3, "{moving} and not {rest}");
            }
            scene.window.assert_matches_full_repaint();
        }
        assert!(scene.window.app().is_animating());
    }
}
