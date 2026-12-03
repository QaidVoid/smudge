//! A widget that animates asks for frames only while what it paints shows,
//! and asks again once a scroll brings it back into view.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::Element;
use smudge_core::geometry::{Color, Corners, Point};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::RwSignal;
use smudge_core::reactive::prelude::*;
use smudge_core::style::{Overflow, px};
use smudge_core::widget::{PaintCx, Widget, panel};
use smudge_test::Harness;

/// One frame of a 60-hertz display.
const TICK: Duration = Duration::from_millis(16);

/// A box that fills itself and animates for ever, counting its paints.
struct Beacon {
    paints: Rc<Cell<u32>>,
}

impl Widget for Beacon {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        self.paints.set(self.paints.get() + 1);
        out.push(PaintOp::FillRect {
            rect: cx.rect,
            radius: Corners::ZERO,
            color: Color::rgb(200, 30, 30),
        });
    }

    fn animating(&self, _cx: &PaintCx<'_>) -> bool {
        true
    }
}

#[test]
fn an_animating_widget_scrolled_out_of_view_stops_and_resumes_in_view() {
    let paints = Rc::new(Cell::new(0u32));
    let offset = RwSignal::new(0.0_f32);
    let (counted, scrolled) = (Rc::clone(&paints), offset.clone());
    let mut harness = Harness::new(60.0, 40.0, 1.0, move || {
        let scrolled = scrolled.clone();
        panel()
            .width(px(60.0))
            .height(px(40.0))
            .overflow(Overflow::Scroll)
            .scroll_offset(move || Point {
                x: 0.0,
                y: scrolled.get(),
            })
            .child(
                Element::new(Beacon {
                    paints: Rc::clone(&counted),
                })
                .width(px(50.0))
                .height(px(20.0))
                .shrink(0.0),
            )
            .child(panel().height(px(200.0)).shrink(0.0))
    });
    harness.frame();
    harness.advance(TICK);
    assert!(harness.app().is_animating(), "in view it animates");

    offset.set(100.0);
    harness.advance(TICK);
    harness.advance(TICK);
    assert!(
        !harness.app().is_animating(),
        "out of view it asks for no frames"
    );
    let before = paints.get();
    harness.advance(TICK);
    assert_eq!(paints.get(), before, "and paints no more");

    offset.set(0.0);
    harness.advance(TICK);
    assert!(paints.get() > before, "back in view it paints");
    assert!(harness.app().is_animating(), "and animates again");
    harness.assert_matches_full_repaint();
}
