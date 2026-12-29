//! What a node repaints when only the place, the color or the glyphs of a run
//! that it draws change.

use std::rc::Rc;
use std::sync::Arc;

use proptest::prelude::*;
use smudge_core::element::Element;
use smudge_core::geometry::{Color, PixelRect, Point, Rect};
use smudge_core::paint::{GlyphRun, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Widget};
use smudge_test::Harness;
use smudge_text::{TextLayout, TextStyle, TextSystem};

#[derive(Clone)]
struct Text {
    at: Point,
    color: Color,
    run: Arc<GlyphRun>,
}

struct Drawing(Rc<[Text]>);

impl Widget for Drawing {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let from = cx.rect.origin();
        out.extend(self.0.iter().map(|text| PaintOp::Glyphs {
            origin: Point {
                x: from.x + text.at.x,
                y: from.y + text.at.y,
            },
            brush: text.color.into(),
            run: Arc::clone(&text.run),
        }));
    }
}

struct TextsKey;

fn run(text: &str) -> Arc<GlyphRun> {
    TextSystem::bundled_only().install();
    let layout = TextLayout::new(text, &TextStyle::default(), None);
    let [run] = <[GlyphRun; 1]>::try_from(layout.paint_runs()).expect("one run");
    Arc::new(run)
}

fn text(run: &Arc<GlyphRun>, x: f32, y: f32) -> Text {
    Text {
        at: Point { x, y },
        color: Color::BLACK,
        run: Arc::clone(run),
    }
}

fn window(texts: &[Text], scale: f32) -> (Harness, RwSignal<Rc<[Text]>>) {
    let shown: RwSignal<Rc<[Text]>> = RwSignal::new(texts.into());
    let read = shown.clone();
    let mut harness = Harness::new(200.0, 100.0, scale, move || {
        Element::new(Drawing(Rc::default()))
            .width(px(200.0))
            .height(px(100.0))
            .bind(
                TextsKey,
                move || read.get(),
                |drawing, texts| {
                    drawing.0 = texts;
                    Dirty::Paint
                },
            )
    });
    harness.settle();
    (harness, shown)
}

/// The pixels that the ink of `text` can touch at a scale of 1.
fn ink(text: &Text) -> PixelRect {
    let Rect { x0, y0, x1, y1 } = text.run.ink_bounds.translated(text.at);
    let (x, y) = (x0.floor(), y0.floor());
    PixelRect {
        x: x as u32,
        y: y as u32,
        width: (x1.ceil() - x) as u32,
        height: (y1.ceil() - y) as u32,
    }
}

#[test]
fn a_new_color_damages_the_ink_of_its_run_alone() {
    let run = run("Drafts");
    let mut texts = [text(&run, 10.0, 10.0), text(&run, 100.0, 60.0)];
    let (mut harness, shown) = window(&texts, 1.0);
    texts[1].color = Color::rgb(200, 0, 0);
    shown.set(texts.as_slice().into());
    assert_eq!(harness.frame().damage, [ink(&texts[1])]);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_new_place_damages_the_old_and_the_new_ink() {
    let run = run("Drafts");
    let mut texts = [text(&run, 10.0, 10.0), text(&run, 100.0, 60.0)];
    let (mut harness, shown) = window(&texts, 1.0);
    let old = ink(&texts[1]);
    texts[1].at = Point { x: 10.0, y: 60.0 };
    shown.set(texts.as_slice().into());
    let mut damage = harness.frame().damage;
    damage.sort_by_key(|rect| rect.x);
    assert_eq!(damage, [ink(&texts[1]), old]);
    harness.assert_matches_full_repaint();
}

#[test]
fn an_equal_run_at_the_same_place_in_the_same_color_damages_nothing() {
    let run = run("Drafts");
    let (mut harness, shown) = window(&[text(&run, 10.0, 10.0)], 1.0);
    let copy = Arc::new(GlyphRun::clone(&run));
    shown.set([text(&copy, 10.0, 10.0)].as_slice().into());
    let report = harness.frame();
    assert_eq!(report.nodes_painted, 1);
    assert_eq!(report.damage, []);
}

#[test]
fn a_shared_run_equals_itself_without_a_look_at_its_glyphs() {
    let mut odd = GlyphRun::clone(&run("a"));
    odd.glyphs[0].x = f32::NAN;
    let (odd, copy) = (Arc::new(odd.clone()), Arc::new(odd));
    assert!(odd == Arc::clone(&odd));
    assert!(odd != copy);
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn changed_runs_repaint_as_a_whole_frame_does(
        frames in prop::collection::vec(
            prop::collection::vec((0usize..4, 0u8..4, 0u8..4, 0u8..3), 2),
            2..6,
        ),
        scale in prop_oneof![Just(1.0f32), Just(1.25), Just(2.0)],
    ) {
        let runs = ["Drafts", "jWf", "g", "Sent by Ada"].map(run);
        let texts = |frame: &[(usize, u8, u8, u8)]| -> Rc<[Text]> {
            let texts = frame.iter().map(|&(at, x, y, shade)| Text {
                at: Point { x: f32::from(x) * 23.3, y: f32::from(y) * 11.7 },
                color: Color::rgba(shade * 80, 0, 90, 255 - shade * 60),
                run: Arc::clone(&runs[at]),
            });
            texts.collect()
        };
        let (mut harness, shown) = window(&texts(&frames[0]), scale);
        for frame in &frames[1..] {
            shown.set(texts(frame));
            harness.frame();
            harness.assert_matches_full_repaint();
        }
    }
}
