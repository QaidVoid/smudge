//! Mirrors docs/guide/recipes/custom-drawing.md: its Rust samples, held as
//! functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs.
//! The page is the source of truth: change it here and there together.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_mut)]
#![allow(unused_imports)]

use std::rc::Rc;

use smudge::core::paint::PaintOp;
use smudge::core::semantics::{Role, Semantics};
use smudge::core::widget::{AvailableSpace, MeasureInput, PaintCx, Widget};
use smudge::prelude::*;

#[derive(Clone)]
struct Sparkline {
    samples: Rc<[f32]>,
}

impl Widget for Sparkline {
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        let width = input.known_width.unwrap_or(match input.available_width {
            AvailableSpace::Definite(width) => width,
            _ => 120.0,
        });
        Some(Size::new(width, 32.0))
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let area = cx.content;
        if self.samples.len() < 2 || area.width() <= 0.0 {
            return;
        }
        let step = area.width() / (self.samples.len() - 1) as f32;
        let top = area.y0 + 2.0;
        let bottom = area.y1 - 2.0;
        let line = Path::polyline(self.samples.iter().enumerate().map(|(index, sample)| Point {
            x: area.x0 + index as f32 * step,
            y: bottom - (bottom - top) * sample.clamp(0.0, 1.0),
        }));
        out.push(PaintOp::Path(std::sync::Arc::new(PathPaint::stroked(
            line,
            Stroke::new(1.5, cx.theme.color(ColorToken::ACCENT)),
        ))));
    }

    fn semantics(&self) -> Option<Semantics> {
        let values = self
            .samples
            .iter()
            .map(|sample| sample.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        Some(Semantics {
            label: Some(String::from("Recent values")),
            value: Some(values),
            ..Semantics::new(Role::Image)
        })
    }
}

#[test]
fn a_meter_draws_its_level() {
    use smudge::prelude::*;

    let level = RwSignal::new(0.6_f32);
    let shown = level.clone();
    let meter = canvas(move |painter| {
        let size = painter.size();
        let track = Rect::new(0.0, size.height / 2.0 - 6.0, size.width, size.height / 2.0 + 6.0);
        painter.fill_rect(track, Corners::all(3.0), painter.theme().color(ColorToken::BORDER));
        let fill = track.width() * shown.get().clamp(0.0, 1.0);
        painter.fill_rect(
            Rect::new(track.x0, track.y0, track.x0 + fill, track.y1),
            Corners::all(3.0),
            painter.theme().color(ColorToken::ACCENT),
        );
        painter.text(
            &format!("{}%", (shown.get() * 100.0) as u32),
            Point {
                x: 0.0,
                y: track.y1 + 8.0,
            },
            12.0,
            painter.theme().color(ColorToken::TEXT_MUTED),
        );
    })
    .width(pct(100.0))
    .height(px(48.0));
}

#[test]
fn a_sparkline_binds_its_samples() {
    use std::rc::Rc;

    use smudge::core::element::Element;
    use smudge::core::tree::Dirty;
    use smudge::prelude::*;

    struct Samples;

    fn sparkline(read: impl Fn() -> Rc<[f32]> + 'static) -> Element<Sparkline> {
        Element::new(Sparkline {
            samples: Rc::from(Vec::new()),
        })
        .bind(Samples, read, |chart, samples| {
            chart.samples = samples;
            Dirty::Paint
        })
    }

    let samples = RwSignal::new(Rc::from([0.2_f32, 0.5, 0.4, 0.8, 0.65]));
    let read = samples.clone();
    let chart = sparkline(move || read.get()).height(px(32.0));
}

#[test]
fn a_caption_keeps_its_runs() {
    use std::sync::Arc;

    use smudge::core::paint::{GlyphRun, PaintOp};
    use smudge::core::widget::{PaintCx, Widget};
    use smudge::prelude::*;
    use smudge::text::{TextLayout, TextStyle};

    struct Caption {
        runs: Vec<Arc<GlyphRun>>,
    }

    impl Caption {
        fn new(text: &str) -> Caption {
            let layout = TextLayout::new(text, &TextStyle::default(), None);
            Caption {
                runs: layout.paint_runs().into_iter().map(Arc::new).collect(),
            }
        }
    }

    impl Widget for Caption {
        fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
            for run in &self.runs {
                out.push(PaintOp::Glyphs {
                    origin: cx.content.origin(),
                    brush: cx.theme.color(ColorToken::TEXT).into(),
                    run: Arc::clone(run),
                });
            }
        }
    }
}
