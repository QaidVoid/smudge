//! The repeated motion of the spinner and of the stripe of a progress bar, set
//! by stylesheets.

use std::time::Duration;

use smudge_core::element::IntoElement;
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::path::Segment;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::Align;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::TextSystem;
use smudge_widgets::{column, progress, spinner};

const MS: Duration = Duration::from_millis(1);

struct Scene {
    window: Harness,
    css: RwSignal<String>,
}

/// A window of 300 by 200 with `build`'s element at its top left.
fn scene<E: IntoElement + 'static>(css: &str, build: impl Fn() -> E + 'static) -> Scene {
    TextSystem::bundled_only().install();
    let mut window = Harness::new(300.0, 200.0, 1.0, move || {
        panel().align_items(Align::Start).child(build())
    });
    let css = RwSignal::new(css.to_owned());
    let read = css.clone();
    window.app().bind_stylesheet(move || {
        let sheet = Stylesheet::parse("app.css", &read.get());
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        sheet
    });
    window.frame();
    Scene { window, css }
}

impl Scene {
    /// Replaces the rules without letting the clock run.
    fn set(&mut self, css: &str) {
        self.css.set(css.to_owned());
        self.window.frame();
    }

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

    /// Where the arc of the only spinner starts, in turns.
    fn turned(&self) -> f32 {
        let arc = self.ops().find_map(|op| match op {
            PaintOp::Path(arc) => Some(arc),
            _ => None,
        });
        let segments = arc.expect("the spinner paints").path.segments();
        let Segment::MoveTo(at) = segments[0] else {
            panic!("an arc begins at a point");
        };
        let turn = (at.y - 20.0).atan2(at.x - 20.0) / std::f32::consts::TAU;
        turn.rem_euclid(1.0)
    }

    /// The left and the right side of the last rectangle that paints.
    fn last_box(&self) -> (f32, f32) {
        let boxes = self.ops().filter_map(|op| match op {
            PaintOp::FillRect { rect, .. } => Some((rect.x0, rect.x1)),
            _ => None,
        });
        boxes.last().expect("a box paints")
    }

    /// Whether nothing asks for another frame, now or later.
    fn idle(&mut self) -> bool {
        self.window.settle();
        !self.window.app().is_animating() && self.window.app().next_deadline().is_none()
    }
}

fn near(left: f32, right: f32) -> bool {
    let apart = (left - right).rem_euclid(1.0);
    apart.min(1.0 - apart) < 1e-3
}

const SPINNER: &str = "spinner { width: 40px; height: 40px; } ";

#[test]
fn a_spinner_changes_its_speed_from_where_it_is() {
    let mut scene = scene(SPINNER, spinner);
    scene.window.advance(MS * 300);
    assert!(near(scene.turned(), 0.3));
    scene.set(&format!("{SPINNER} spinner {{ animation-duration: 4s; }}"));
    assert!(near(scene.turned(), 0.3), "{}", scene.turned());
    scene.window.advance(MS * 1000);
    assert!(near(scene.turned(), 0.55));
    scene.set(&format!(
        "{SPINNER} spinner {{ animation-duration: 500ms; }}"
    ));
    assert!(near(scene.turned(), 0.55));
    scene.window.advance(MS * 50);
    assert!(near(scene.turned(), 0.65));
    scene.set(SPINNER);
    scene.window.advance(MS * 100);
    assert!(near(scene.turned(), 0.75));
    scene.window.assert_matches_full_repaint();
}

#[test]
fn spinners_of_one_rule_turn_together_whenever_they_mount() {
    let css = format!("{SPINNER} spinner {{ animation-duration: 3s; }}");
    let mut early = scene(&css, spinner);
    early.window.advance(MS * 700);
    assert!(near(early.turned(), 0.7 / 3.0));
}

#[test]
fn a_spinner_with_no_time_rests_and_starts_again() {
    let still = format!("{SPINNER} spinner {{ animation-duration: 0s; }}");
    let mut scene = scene(SPINNER, spinner);
    scene.window.advance(MS * 300);
    scene.set(&still);
    assert!(near(scene.turned(), 0.0));
    assert!(scene.idle());
    assert_eq!(scene.window.advance(MS * 700).nodes_painted, 0);
    scene.set(SPINNER);
    assert!(near(scene.turned(), 0.0));
    scene.window.advance(MS * 250);
    assert!(near(scene.turned(), 0.25));
}

const BAR: &str = "progress { width: 160px; } ";

#[test]
fn a_stripe_changes_its_speed_from_where_it_is_and_rests() {
    let mut scene = scene(BAR, || progress(None));
    scene.window.advance(MS * 1000);
    assert_eq!(scene.last_box(), (60.0, 100.0));
    scene.set(&format!("{BAR} progress {{ animation-duration: 8s; }}"));
    assert_eq!(scene.last_box(), (60.0, 100.0));
    scene.window.advance(MS * 1000);
    assert_eq!(scene.last_box(), (85.0, 125.0));
    scene.set(&format!("{BAR} progress {{ animation-duration: 0s; }}"));
    assert_eq!(scene.last_box(), (0.0, 40.0));
    assert!(scene.idle());
    assert_eq!(scene.window.advance(MS * 700).nodes_painted, 0);
}

#[test]
fn reduced_motion_stills_a_spinner_and_a_stripe_whatever_the_rule_says() {
    let both = || column().child(spinner()).child(progress(None));
    let own = format!("{SPINNER}{BAR}");
    let fast = "spinner, progress { animation-duration: 20ms; }";
    let mut windows = [own.clone(), format!("{own}{fast}")].map(|css| {
        let mut scene = scene(&css, both);
        scene.window.app().set_reduced_motion(true);
        scene.window.settle();
        scene
    });
    for _ in 0..5 {
        let [plain, ruled] = &mut windows;
        assert_eq!(plain.window.png(), ruled.window.png());
        assert_eq!(
            plain.window.advance(MS * 300).nodes_painted,
            ruled.window.advance(MS * 300).nodes_painted
        );
        assert!(!ruled.window.app().is_animating());
    }
    let [_, still] = &mut windows;
    still.set(&format!(
        "{own}spinner, progress {{ animation-duration: 0s; }}"
    ));
    assert!(
        still.idle(),
        "a rule that rests them leaves no pulse either"
    );
    assert_eq!(still.window.advance(MS * 700).nodes_painted, 0);
}
