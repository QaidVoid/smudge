//! The size the person asked the system to show text at.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::app::App;
use smudge_core::element::Element;
use smudge_core::geometry::{Rect, Size};
use smudge_core::paint::PaintOp;
use smudge_core::style::{ComputedText, em, pct, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::text::{TextRole, TextScale, text_scale};
use smudge_core::tree::Dirty;
use smudge_core::widget::{MeasureInput, PaintCx, Widget, panel};
use smudge_core::window::WindowAttributes;
use smudge_test::Harness;

/// Small text doubles, and large text hardly grows.
const CURVE: [f32; TextScale::SAMPLED.len()] = [
    16.0, 20.0, 24.0, 28.0, 30.0, 32.0, 34.0, 36.0, 40.0, 52.0, 66.0, 96.0,
];

/// A square as large as its text, which notes each new size.
struct Letter {
    size: f32,
    sizes: Rc<RefCell<Vec<f32>>>,
}

impl Widget for Letter {
    fn text_changed(&mut self, text: &ComputedText) -> Dirty {
        if self.size == text.size {
            return Dirty::Clean;
        }
        self.size = text.size;
        self.sizes.borrow_mut().push(self.size);
        Dirty::Layout
    }

    fn measure(&mut self, _input: MeasureInput) -> Option<Size> {
        Some(Size {
            width: self.size,
            height: self.size,
        })
    }

    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

fn letter(sizes: &Rc<RefCell<Vec<f32>>>) -> Element<Letter> {
    Element::new(Letter {
        size: 0.0,
        sizes: Rc::clone(sizes),
    })
    .shrink(0.0)
}

#[test]
fn one_change_of_the_setting_lays_each_text_out_once() {
    let linear = TextScale::sampled(TextScale::SAMPLED.map(|size| size * 1.5));
    let cases = [
        (TextScale::sampled(CURVE), [20.0, 28.0, 36.0, 52.0]),
        (linear, [15.0, 21.0, 36.0, 72.0]),
    ];
    for (scale, scaled) in cases {
        let sizes = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&sizes);
        let mut harness = Harness::new(400.0, 400.0, 1.0, move || {
            panel()
                .column()
                .child(letter(&log).font_size(px(10.0)))
                .child(letter(&log))
                .child(panel().font_size(px(24.0)).child(letter(&log)))
                .child(letter(&log).font_size(move || px(48.0)))
        });
        harness.frame();
        sizes.take();
        let frame = |harness: &mut Harness| {
            harness.app().set_text_scale(scale);
            harness.frame();
            let mut sizes = sizes.take();
            sizes.sort_by(f32::total_cmp);
            (sizes, harness.app().stats().layout_ran)
        };
        assert_eq!(frame(&mut harness), (scaled.to_vec(), true));
        assert_eq!(harness.app().stats().flush_rounds, 1, "one layout did");
        assert_eq!(frame(&mut harness), (Vec::new(), false), "nothing changed");
    }
}

#[test]
fn sizes_relative_to_the_text_scale_once_and_pixels_stay() {
    for sheet in [false, true] {
        let sizes = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&sizes);
        let mut harness = Harness::new(400.0, 400.0, 1.0, move || {
            let outer = panel().column().width(px(100.0)).style_name("outer");
            let inner = panel().style_name("inner");
            let (outer, inner) = if sheet {
                (outer, inner)
            } else {
                (outer.font_size(px(24.0)), inner.font_size(em(2.0)))
            };
            panel().child(outer.child(inner.height(em(1.0)).width(pct(100.0)).child(letter(&log))))
        });
        if sheet {
            harness.app().add_stylesheet(Stylesheet::parse(
                "app.css",
                ".outer { font-size: 24px; } outer { font-size: 24px; } inner { font-size: 2em; }",
            ));
        }
        harness.app().set_text_scale(TextScale::sampled(CURVE));
        harness.frame();
        assert_eq!(sizes.borrow().last(), Some(&52.0), "sheet {sheet}");
        let mut boxes = Vec::new();
        harness.app().visit_nodes(|_, _, rect| boxes.push(rect));
        assert!(
            boxes.contains(&Rect::new(0.0, 0.0, 100.0, 52.0)),
            "sheet {sheet}: {boxes:?}"
        );
    }
}

#[test]
fn a_binding_reads_the_setting() {
    let mut harness = Harness::new(100.0, 100.0, 1.0, || {
        panel().child(panel().height(|| px(text_scale().scaled(12.0, TextRole::Caption))))
    });
    harness.frame();
    harness.app().set_text_scale(TextScale::sampled(CURVE));
    harness.frame();
    let mut last = Rect::default();
    harness.app().visit_nodes(|_, _, rect| last = rect);
    assert_eq!(last.height(), 24.0);
}

#[test]
fn the_setting_holds_for_every_surface() {
    let mut harness = Harness::new(400.0, 400.0, 1.0, panel);
    let app = harness.app();
    let open = |app: &mut App| {
        app.open_surface(WindowAttributes::new(), || {
            let read = || px(text_scale().scaled(10.0, TextRole::Body));
            panel()
                .child(letter(&Rc::default()).font_size(px(10.0)))
                .child(panel().width(read).height(px(5.0)))
        })
        .id()
    };
    let before = open(app);
    app.set_text_scale(TextScale::sampled(CURVE));
    let after = open(app);
    for surface in [before, after] {
        let mut surface = app.surface_mut(surface).expect("it is open");
        surface.frame();
        let mut widths = Vec::new();
        surface.visit_nodes(|_, _, rect| widths.push(rect.width()));
        assert_eq!(widths[1..], [20.0, 20.0], "the text and the binding");
    }
}
