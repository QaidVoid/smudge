//! Behavior tests for literal and theme-based layout spacing.

use smudge_core::stylesheet::Stylesheet;
use std::cell::Cell;
use std::rc::Rc;

use smudge_core::element::Element;
use smudge_core::geometry::{Color, Rect, Size};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{prelude::*, signal_local};
use smudge_core::style::{Align, Edges, Length, pct, px};
use smudge_core::theme::{ColorScheme, SpaceToken, Spacing};
use smudge_core::widget::{MeasureInput, PaintCx, Widget, panel};
use smudge_test::Harness;

struct Measured(Rc<Cell<usize>>);

impl Widget for Measured {
    fn measure(&mut self, _: MeasureInput) -> Option<Size> {
        self.0.set(self.0.get() + 1);
        Some(Size::new(10.0, 10.0))
    }

    fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
}

fn rects(harness: &mut Harness) -> Vec<Rect> {
    let mut rects = Vec::new();
    harness.app().visit_nodes(|depth, _, rect| {
        if depth > 0 {
            rects.push(rect);
        }
    });
    rects
}

fn measured(calls: &Rc<Cell<usize>>, left: f32) -> Element<Measured> {
    Element::new(Measured(Rc::clone(calls)))
        .width(px(32.0))
        .absolute()
        .inset(Edges {
            left: px(left),
            top: px(0.0),
            right: Length::Auto,
            bottom: Length::Auto,
        })
        .background(Color::BLACK)
}

#[test]
fn changing_spacing_remeasures_only_the_leaf_using_the_changed_token() {
    let changed = Rc::new(Cell::new(0));
    let fixed = Rc::new(Cell::new(0));
    let unchanged = Rc::new(Cell::new(0));
    let mut harness = Harness::new(120.0, 60.0, 1.0, || {
        panel()
            .child(measured(&changed, 0.0).padding(SpaceToken::SMALL))
            .child(measured(&fixed, 40.0).padding(px(4.0)))
            .child(measured(&unchanged, 80.0).padding(SpaceToken::MEDIUM))
    });
    harness.frame();
    let before = rects(&mut harness);
    assert_eq!(before[0].height(), 18.0);
    assert_eq!(before[1].height(), 18.0);
    assert_eq!(before[2].height(), 26.0);
    assert!(changed.get() > 0 && fixed.get() > 0 && unchanged.get() > 0);
    for calls in [&changed, &fixed, &unchanged] {
        calls.set(0);
    }

    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    assert!(!harness.frame().layout_ran);

    harness.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.space(SpaceToken::SMALL, 10.0);
    }));
    assert!(harness.frame().layout_ran);
    let after = rects(&mut harness);
    assert_eq!(after[0].height(), 30.0);
    assert_eq!(after[1..], before[1..]);
    assert!(changed.get() > 0);
    assert_eq!(fixed.get(), 0);
    assert_eq!(unchanged.get(), 0);
    harness.assert_matches_full_repaint();
}

#[test]
fn reactive_gap_and_custom_margin_use_the_current_theme() {
    const CUSTOM: SpaceToken = SpaceToken("extra_margin");
    let (gap, set_gap) = signal_local(SpaceToken::SMALL);
    let mut harness = Harness::new(100.0, 100.0, 1.0, || {
        panel()
            .column()
            .align_items(Align::Start)
            .padding_xy(Spacing::xy(SpaceToken::MEDIUM, px(3.0)))
            .gap(move || Spacing::xy(px(0.0), gap.get()))
            .child(panel().size(Size::new(10.0, 10.0)).margin(CUSTOM))
            .child(panel().size(Size::new(10.0, 10.0)))
    });
    harness.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.space(CUSTOM, 2.0);
    }));
    harness.frame();
    assert_eq!(
        rects(&mut harness),
        [
            Rect::new(10.0, 5.0, 20.0, 15.0),
            Rect::new(8.0, 21.0, 18.0, 31.0)
        ]
    );

    set_gap.set(SpaceToken::LARGE);
    assert!(harness.frame().layout_ran);
    assert_eq!(rects(&mut harness)[1].y0, 29.0);

    harness.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.space(SpaceToken::SMALL, 6.0);
    }));
    assert!(!harness.frame().layout_ran);

    harness.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.space(SpaceToken::LARGE, 16.0);
        t.space(CUSTOM, 1.0);
    }));
    assert!(harness.frame().layout_ran);
    assert_eq!(
        rects(&mut harness),
        [
            Rect::new(9.0, 4.0, 19.0, 14.0),
            Rect::new(8.0, 31.0, 18.0, 41.0)
        ]
    );
}

#[test]
fn theme_changes_follow_the_active_spacing_variant() {
    let (disabled, set_disabled) = signal_local(true);
    let mut harness = Harness::new(100.0, 100.0, 1.0, || {
        panel().align_items(Align::Start).child(
            panel()
                .padding(SpaceToken::SMALL)
                .disabled(move || disabled.get())
                .disabled_style(|p| p.padding_xy(Spacing::xy(SpaceToken::MEDIUM, px(2.0))))
                .child(panel().size(Size::new(10.0, 10.0))),
        )
    });
    harness.frame();
    assert_eq!(rects(&mut harness)[1], Rect::new(8.0, 2.0, 18.0, 12.0));

    harness.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.space(SpaceToken::SMALL, 6.0);
    }));
    assert!(!harness.frame().layout_ran);

    harness.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.space(SpaceToken::MEDIUM, 10.0);
    }));
    assert!(harness.frame().layout_ran);
    assert_eq!(rects(&mut harness)[1], Rect::new(10.0, 2.0, 20.0, 12.0));

    set_disabled.set(false);
    assert!(harness.frame().layout_ran);
    assert_eq!(rects(&mut harness)[1], Rect::new(6.0, 6.0, 16.0, 16.0));
}

#[test]
fn percentage_and_signed_gaps_keep_their_layout_meaning() {
    let mut harness = Harness::new(100.0, 100.0, 1.0, || {
        panel()
            .column()
            .gap(pct(10.0))
            .child(
                panel()
                    .gap(-2.0)
                    .child(panel().size(Size::new(10.0, 10.0)))
                    .child(panel().size(Size::new(10.0, 10.0))),
            )
            .child(panel().size(Size::new(10.0, 10.0)))
    });
    harness.frame();
    let rects = rects(&mut harness);
    assert_eq!(rects[2].x0, 8.0);
    assert_eq!(rects[3].y0, 20.0);
}
