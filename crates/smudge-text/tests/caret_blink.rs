//! The time of a blink of the caret, set by stylesheets.

use std::time::Duration;

use smudge_core::element::IntoElement;
use smudge_core::geometry::Point;
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::stylesheet::Stylesheet;
use smudge_test::Harness;
use smudge_text::{text_area, text_input};

const MS: Duration = Duration::from_millis(1);

struct Scene {
    window: Harness,
    css: RwSignal<String>,
}

/// A focused field with `css`, right after its caret showed.
fn scene(css: &str, area: bool) -> Scene {
    let mut window = Harness::new(200.0, 60.0, 1.0, move || {
        let text = RwSignal::new(String::from("text"));
        let (width, height) = (px(200.0), px(60.0));
        if area {
            smudge_core::element::IntoElement::into_any(text_area(text).width(width).height(height))
        } else {
            text_input(text).width(width).height(height).into_any()
        }
    });
    let css = RwSignal::new(css.to_owned());
    let read = css.clone();
    window.app().bind_stylesheet(move || {
        let sheet = Stylesheet::parse("app.css", &read.get());
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        sheet
    });
    window.settle();
    window.click(Point { x: 60.0, y: 30.0 });
    window.settle();
    Scene { window, css }
}

impl Scene {
    fn shows(&self) -> bool {
        let list = self.window.list();
        list.items().iter().any(|item| {
            matches!(item, DisplayItem::Op(PaintOp::FillRect { rect, .. }) if rect.width() == 1.0)
        })
    }

    fn set(&mut self, css: &str) {
        self.css.set(css.to_owned());
        self.window.settle();
    }

    /// Lets the clock run in steps of 10 milliseconds and returns after how
    /// many milliseconds the caret came or went, with the frames a window
    /// would have drawn.
    fn flips(&mut self, for_ms: u64) -> (Vec<u64>, u32) {
        let (mut flips, mut frames) = (Vec::new(), 0);
        let mut shown = self.shows();
        for step in 1..=for_ms / 10 {
            let before = self.window.app().next_deadline();
            let report = self.window.advance(MS * 10);
            frames += u32::from(self.window.app().next_deadline() != before);
            assert!(report.nodes_painted <= 1);
            if self.shows() != shown {
                shown = !shown;
                flips.push(step * 10);
            }
        }
        (flips, frames)
    }
}

#[test]
fn a_rule_sets_the_time_of_a_blink_and_a_slow_one_wakes_less_often() {
    for area in [false, true] {
        let mut own = scene("", area);
        assert_eq!(own.flips(2200), (vec![530, 1060, 1590, 2120], 4));
        let mut slow = scene("text-caret { animation-duration: 2s; }", area);
        assert_eq!(slow.flips(2200), (vec![1000, 2000], 2));
    }
}

#[test]
fn a_new_time_keeps_the_share_of_the_blink_that_is_left() {
    let mut scene = scene("text-caret { animation-duration: 800ms; }", false);
    assert_eq!(scene.flips(300).0, []);
    scene.set("text-caret { animation-duration: 1600ms; }");
    assert!(scene.shows());
    assert_eq!(scene.flips(1200).0, [200, 1000]);
    scene.set("text-caret { animation-duration: 400ms; }");
    assert!(scene.shows());
    assert_eq!(scene.flips(500).0, [150, 350]);
    scene.set("");
    assert_eq!(scene.flips(300).0, [140], "a quarter of 530 is left");
}

#[test]
fn a_time_of_zero_shows_the_caret_without_a_timer() {
    let steady = "text-caret { animation-duration: 0s; }";
    let mut scene = scene("", false);
    scene.window.advance(MS * 530);
    assert!(!scene.shows());
    scene.set(steady);
    let quiet = |scene: &mut Scene| {
        scene.window.settle();
        assert!(scene.shows());
        assert_eq!(scene.window.app().next_deadline(), None);
        assert_eq!(scene.window.advance(MS * 5000).nodes_painted, 0);
    };
    quiet(&mut scene);
    scene.window.type_text("a");
    quiet(&mut scene);
    scene.set("text-caret { animation-duration: 1s; }");
    assert_eq!(scene.flips(1100).0, [500, 1000]);
}

#[test]
fn reduced_motion_lets_a_rule_slow_the_blink_and_not_speed_it_up() {
    let mut scene = scene("text-caret { animation-duration: 100ms; }", false);
    assert_eq!(scene.flips(100).0, [50, 100]);
    scene.window.app().set_reduced_motion(true);
    scene.window.settle();
    assert_eq!(scene.flips(1100).0, [530, 1060]);
    scene.set("text-caret { animation-duration: 4s; }");
    scene.window.type_text("a");
    scene.window.settle();
    assert_eq!(scene.flips(2100).0, [2000]);
    scene.set("text-caret { animation-duration: 0s; }");
    assert_eq!(scene.window.app().next_deadline(), None);
}
