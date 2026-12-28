use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Size};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Align, ComputedText, px};
use smudge_core::tree::Dirty;
use smudge_core::widget::{AvailableSpace, MeasureInput, PaintCx, Widget, panel};

use super::FrameCounts;
use crate::{Label, TextSystem};

/// What the labels of a frame were asked for, and what each answer needs.
#[derive(Default)]
struct Trace {
    calls: u32,
    counts: FrameCounts,
}

/// More than the height of one line, and less than that of two.
const ONE_LINE: f32 = 25.0;

/// A label that notes each question for its size. It keeps its own account of
/// what the label has shaped and at which width.
struct Traced {
    label: Label,
    trace: Rc<RefCell<Trace>>,
    shaped: bool,
    /// The width of the last question that was not for the least one.
    asked: Option<AvailableSpace>,
    /// The width at which the lines were broken.
    broken: Option<AvailableSpace>,
    knows_least: bool,
}

impl Traced {
    fn forget(&mut self) {
        (self.shaped, self.knows_least) = (false, false);
        (self.asked, self.broken) = (None, None);
    }

    /// Whether the lines stay for a question that `size` answers: at the same
    /// width, and at a narrower one that still holds all of the text.
    fn keeps_lines(&self, asked: AvailableSpace, size: Option<Size>) -> bool {
        let width = |space| match space {
            AvailableSpace::Definite(width) => width,
            _ => f32::INFINITY,
        };
        let fits = size.is_some_and(|size| size.height < ONE_LINE);
        self.broken
            .is_some_and(|broken| asked == broken || (fits && width(asked) <= width(broken)))
    }
}

impl Widget for Traced {
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        let size = self.label.measure(input);
        let mut trace = self.trace.borrow_mut();
        trace.calls += 1;
        trace.counts.shapes += u32::from(!self.shaped);
        self.shaped = true;
        let asked = input.available_width;
        if asked == AvailableSpace::MinContent {
            if self.knows_least {
                trace.counts.text_cache_hits += 1;
            } else {
                trace.counts.line_breaks += 2;
                self.knows_least = true;
                self.asked = self.asked.or(Some(AvailableSpace::MaxContent));
                self.broken = self.asked;
            }
            return size;
        }
        if self.asked == Some(asked) {
            trace.counts.text_cache_hits += 1;
        } else if !self.keeps_lines(asked, size) {
            trace.counts.line_breaks += 1;
            self.broken = Some(asked);
        }
        self.asked = Some(asked);
        size
    }

    fn text_changed(&mut self, text: &ComputedText) -> Dirty {
        self.forget();
        self.label.text_changed(text)
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<smudge_core::paint::PaintOp>) {
        self.label.paint(cx, out);
    }
}

struct TextKey;

fn traced(text: impl Fn() -> String + 'static, trace: &Rc<RefCell<Trace>>) -> Element<Traced> {
    Element::new(Traced {
        label: Label::new(String::new()),
        trace: Rc::clone(trace),
        shaped: false,
        asked: None,
        broken: None,
        knows_least: false,
    })
    .bind(TextKey, text, |traced, text| {
        traced.forget();
        crate::label::set_text(&mut traced.label, text)
    })
}

/// Counts frames of labels in a grid that wraps, whose texts change, against
/// the trace of the same frames.
fn check(labels: usize, width: f32) {
    TextSystem::bundled_only().install();
    let trace: Rc<RefCell<Trace>> = Rc::default();
    let at = RwSignal::new(0);
    let (built, frame) = (Rc::clone(&trace), at.clone());
    let config = AppConfig {
        viewport: Size::new(width, 600.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let mut app = App::new(config, move || {
        let grid = panel().wrap(true).width(px(width)).gap(4.0);
        let grid = grid.children((0..labels).map(|index| {
            let frame = frame.clone();
            let text = move || format!("Label {index:03} frame {:05}", frame.get());
            traced(text, &built)
        }));
        panel().align_items(Align::Start).child(grid)
    });
    for step in 0..4 {
        let (stats, counts) = TextSystem::frame_counts(|| {
            app.frame();
            app.stats().clone()
        });
        let trace = trace.take();
        assert_eq!(counts, trace.counts, "frame {step}");
        assert_eq!(counts.shapes as usize, labels, "frame {step}");
        assert_eq!(
            stats.measure_queries - stats.layout_cache_hits,
            trace.calls,
            "frame {step}"
        );
        if step > 0 {
            assert_eq!(stats.measure_queries as usize, 7 * labels, "frame {step}");
        }
        at.set(step + 1);
    }
    app.frame();
    let ((), idle) = TextSystem::frame_counts(|| {
        app.frame();
    });
    assert_eq!(idle, FrameCounts::default());
}

#[test]
fn the_counts_of_a_frame_match_what_its_labels_were_asked_for() {
    check(3, 200.0);
}

#[test]
fn the_counts_of_hundreds_of_changing_labels_match_their_trace() {
    check(300, 1200.0);
}

#[test]
fn a_count_inside_another_counts_for_both() {
    TextSystem::bundled_only().install();
    let shape = || crate::TextLayout::new("Valley", &crate::TextStyle::default(), None);
    let (inner, outer) = TextSystem::frame_counts(|| {
        shape();
        TextSystem::frame_counts(shape).1
    });
    assert_eq!((inner.shapes, outer.shapes), (1, 2));
}

#[test]
fn a_question_that_a_label_answered_before_is_a_hit_of_the_layout() {
    TextSystem::bundled_only().install();
    let trace: Rc<RefCell<Trace>> = Rc::default();
    let built = Rc::clone(&trace);
    let size = |width| Size::new(width, 100.0);
    let config = AppConfig {
        viewport: size(100.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let mut app = App::new(config, move || {
        let text = || String::from("A label that breaks into lines");
        panel().column().child(traced(text, &built))
    });
    app.frame();
    let mut hits = 0;
    for width in [80.0, 100.0, 80.0, 100.0] {
        trace.take();
        app.set_viewport(size(width), 1.0);
        app.frame();
        let stats = app.stats();
        hits += stats.layout_cache_hits;
        let asked = stats.measure_queries - stats.layout_cache_hits;
        let settled = trace.borrow().calls - asked;
        assert!(
            settled <= 1,
            "at {width}: asked {settled} times after the layout"
        );
    }
    assert!(hits > 0);
}
