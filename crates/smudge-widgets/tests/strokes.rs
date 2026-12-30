//! The width, the cap and the join of the lines that widgets draw, set by
//! stylesheets and builders.

use smudge_core::element::{Element, IntoElement};
use smudge_core::geometry::Point;
use smudge_core::path::LineCap;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Align, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::{FrameReport, Harness};
use smudge_text::TextSystem;
use smudge_widgets::chart::{LiveLine, LiveLineExt, LiveSeries, live_line};
use smudge_widgets::{checkbox, spinner};

/// A spinner of 40 pixels in magenta, whose arc starts at the right.
const SPINNER: &str = "spinner { width: 40px; height: 40px; color: #ff00ff; }";

/// The same with a line of 8 pixels.
const WIDE_SPINNER: &str =
    "spinner { width: 40px; height: 40px; color: #ff00ff; stroke-width: 8px; }";

/// A check mark of 40 pixels in magenta with a wide line.
const MARK: &str = "checkbox-box { width: 60px; height: 60px; background: white; }
    mark { width: 40px; height: 40px; color: #ff00ff; stroke-width: 8px; }";

struct Scene {
    window: Harness,
    css: RwSignal<String>,
}

/// A still window that shows `build`'s element ten pixels from its corner.
fn scene<E: IntoElement + 'static>(css: &str, build: impl Fn() -> E + 'static) -> Scene {
    TextSystem::bundled_only().install();
    let mut window = Harness::new(160.0, 100.0, 1.0, move || {
        panel()
            .padding(px(10.0))
            .align_items(Align::Start)
            .child(build())
    });
    window.app().set_reduced_motion(true);
    let css = RwSignal::new(css.to_owned());
    let read = css.clone();
    window.app().bind_stylesheet(move || {
        let sheet = Stylesheet::parse("app.css", &read.get());
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        sheet
    });
    window.settle();
    Scene { window, css }
}

impl Scene {
    /// Adds `rules` to the stylesheet and returns what the next frame did.
    fn add(&mut self, rules: &str) -> FrameReport {
        self.css.update(|css| css.push_str(rules));
        let report = self.window.frame();
        self.window.assert_matches_full_repaint();
        report
    }

    fn marked(&self, x: u32, y: u32) -> bool {
        let [r, g, b, _] = self.window.pixel(x, y).expect("inside the window");
        r.min(b).saturating_sub(g) > 128
    }

    /// The first and last column and row with magenta ink, as left, top, right
    /// and bottom.
    fn ink(&self) -> [u32; 4] {
        let mut ink = [u32::MAX, u32::MAX, 0, 0];
        for (x, y) in (0..100).flat_map(|y| (0..160).map(move |x| (x, y))) {
            if self.marked(x, y) {
                ink = [ink[0].min(x), ink[1].min(y), ink[2].max(x), ink[3].max(y)];
            }
        }
        assert!(ink[0] <= ink[2], "something shows");
        ink
    }
}

/// Returns whether the start of the arc reaches past its end point, and
/// whether it fills the corner beside it.
fn ends(scene: &Scene) -> (bool, bool) {
    assert!(scene.marked(46, 32), "the arc starts at the right");
    (scene.marked(46, 27), scene.marked(49, 26))
}

fn line(samples: &[f32]) -> Element<LiveLine> {
    let series = LiveSeries::new(samples.len());
    series.extend(samples);
    live_line(&series)
        .range(0.0..=1.0)
        .width(px(100.0))
        .height(px(60.0))
        .text_color(smudge_core::geometry::Color::rgb(255, 0, 255))
}

fn rows(scene: &Scene) -> u32 {
    let [_, top, _, bottom] = scene.ink();
    bottom - top + 1
}

#[test]
fn the_ends_of_a_spinner_follow_the_cap() {
    let mut spinner = scene(WIDE_SPINNER, spinner);
    assert_eq!(ends(&spinner), (true, false), "round without a rule");
    spinner.add("spinner { stroke-linecap: butt; }");
    assert_eq!(ends(&spinner), (false, false), "butt");
    spinner.add("spinner { stroke-linecap: square; }");
    assert_eq!(ends(&spinner), (true, true), "square");
    spinner.add("spinner { stroke-linecap: initial; }");
    assert_eq!(ends(&spinner), (true, false), "its own ends again");
}

#[test]
fn a_desktop_theme_sets_the_stroke() {
    let mut spinner = scene(SPINNER, spinner);
    let theme = Stylesheet::parse(
        "theme.css",
        "spinner { stroke-linecap: butt; stroke-linejoin: bevel; stroke-width: 2px; }",
    );
    spinner.window.app().set_desktop_stylesheets(vec![theme]);
    spinner.window.frame();
    spinner.window.assert_matches_full_repaint();
    assert!(!spinner.marked(44, 32), "the line is thin");
    assert!(spinner.marked(49, 32));
    assert!(!spinner.marked(49, 28), "its ends are square");
}

#[test]
fn a_builder_sets_the_ends_over_a_rule() {
    let spinner = scene(
        &format!("{WIDE_SPINNER} spinner {{ stroke-linecap: square; }}"),
        || spinner().stroke_cap(LineCap::Butt),
    );
    assert_eq!(ends(&spinner), (false, false));
}

#[test]
fn a_width_and_a_height_resize_the_arc() {
    let ink = "spinner { color: #ff00ff; }";
    let own = scene(ink, spinner);
    let [left, top, right, bottom] = own.ink();
    assert!(right - left < 20 && bottom - top < 20);

    let grown = scene(ink, || panel().width(px(80.0)).child(spinner().grow(1.0)));
    let [left, _, right, _] = grown.ink();
    assert!(right - left < 20, "room alone does not resize it");

    let mut sized = scene(ink, spinner);
    sized.add("spinner { width: 60px; height: 40px; }");
    assert_eq!(sized.ink(), [20, 10, 59, 49], "the shorter side counts");
    sized.add("spinner { padding: 0 0 0 20px; }");
    assert_eq!(sized.ink(), [30, 10, 69, 49], "inside the padding");
}

#[test]
fn a_line_wider_than_the_arc_stays_in_its_circle() {
    let mut spinner = scene(SPINNER, spinner);
    spinner.add("spinner { stroke-linecap: butt; stroke-width: 500px; }");
    assert_eq!(spinner.ink(), [10, 10, 49, 49]);
    spinner.add("spinner { stroke-width: 0; }");
    assert_eq!(spinner.window.ink_bounds(), None);
}

#[test]
fn a_mark_follows_the_width_and_the_join() {
    let mut mark = scene(MARK, || checkbox("", RwSignal::new(true)));
    let round = mark.ink()[3];
    mark.add("mark { stroke-linejoin: bevel; }");
    let bevel = mark.ink()[3];
    mark.add("mark { stroke-linejoin: miter; }");
    let miter = mark.ink()[3];
    assert!(bevel < round && round < miter, "{bevel} {round} {miter}");

    let [left, ..] = mark.ink();
    mark.add("mark { stroke-width: 2px; }");
    assert!(mark.ink()[0] > left, "a thin line reaches less far");
}

#[test]
fn a_live_line_follows_the_stroke() {
    let mut chart = scene("", || line(&[0.5, 0.5]));
    assert_eq!(rows(&chart), 2);
    chart.add("live-line { stroke-width: 10px; }");
    assert_eq!(rows(&chart), 10);
    assert!(!chart.marked(10, 35), "round ends leave the corner");
    chart.add("live-line { stroke-linecap: square; }");
    assert!(chart.marked(10, 35));

    let mut peak = scene("live-line { stroke-width: 10px; }", || {
        line(&[0.2, 0.8, 0.2])
    });
    let round = peak.ink()[1];
    peak.add("live-line { stroke-linejoin: bevel; }");
    assert!(peak.ink()[1] > round, "a bevel cuts the peak off");
}

#[test]
fn a_lone_sample_shows_with_every_cap() {
    let mut chart = scene("live-line { stroke-width: 10px; }", || {
        line(&[f32::NAN, 0.5, f32::NAN])
    });
    for cap in ["round", "butt", "square"] {
        chart.add(&format!("live-line {{ stroke-linecap: {cap}; }}"));
        let [left, top, right, bottom] = chart.ink();
        assert_eq!(bottom - top, 9, "{cap}");
        assert!((9..=11).contains(&(right - left)), "{cap}");
    }
}

#[test]
fn the_line_width_of_a_chart_is_an_inline_value() {
    let mut chart = scene("live-line { stroke-width: 10px; }", || {
        line(&[0.5, 0.5]).line_width(4.0)
    });
    assert_eq!(rows(&chart), 4, "a value in code wins over a normal rule");
    chart.add("live-line:hover { stroke-width: 8px; }");
    chart.window.move_to(Point { x: 40.0, y: 40.0 });
    chart.window.frame();
    chart.window.assert_matches_full_repaint();
    assert_eq!(rows(&chart), 8, "the rule of a state wins over it");
    chart.add("live-line { stroke-width: 6px !important; }");
    assert_eq!(rows(&chart), 6, "and so does an important rule");
}

#[test]
fn a_change_of_the_stroke_repaints_without_layout() {
    let spinner = scene(SPINNER, spinner);
    let mark = scene(MARK, || checkbox("", RwSignal::new(true)));
    let chart = scene("", || line(&[0.2, 0.8, 0.2]));
    for (name, mut scene) in [("spinner", spinner), ("mark", mark), ("live-line", chart)] {
        for stroke in [
            "stroke-width: 16px",
            "stroke-linecap: square",
            "stroke-linejoin: miter",
            "stroke-width: 1px",
        ] {
            let before = scene.window.png();
            let report = scene.add(&format!("{name} {{ {stroke}; }}"));
            assert!(!report.layout_ran, "{name} {stroke}");
            assert_eq!(report.nodes_painted, 1, "{name} {stroke}");
            let join_of_an_arc = name == "spinner" && stroke.contains("linejoin");
            assert_eq!(
                before == scene.window.png(),
                join_of_an_arc,
                "{name} {stroke}"
            );
        }
    }
}

#[test]
fn a_desktop_theme_enlarges_the_arc_with_a_minimum() {
    let ink = "spinner { color: #ff00ff; }";
    let mut themed = scene(ink, spinner);
    let own = themed.ink();
    let mut theme = |css| {
        let sheet = Stylesheet::parse("theme.css", css);
        assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
        themed.window.app().set_desktop_stylesheets(vec![sheet]);
        themed.window.settle();
        themed.window.assert_matches_full_repaint();
        themed.ink()
    };
    assert_eq!(
        theme("spinner { min-width: 40px; min-height: 40px; }"),
        [10, 10, 49, 49]
    );
    assert_eq!(theme("spinner { min-width: 0; min-height: 0; }"), own);

    let grown = scene("spinner { color: #ff00ff; min-width: 0; }", || {
        let spinner = spinner().grow(1.0);
        panel().width(px(80.0)).height(px(80.0)).child(spinner)
    });
    let [left, _, right, _] = grown.ink();
    assert!(right - left < 20, "a minimum of nothing does not resize it");
}
