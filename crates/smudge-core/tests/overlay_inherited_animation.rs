//! Inherited ink can stay on screen after the host has been clipped out.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::animation::Spring;
use smudge_core::element::Placement;
use smudge_core::geometry::Color;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorToken, ColorValue};
use smudge_core::widget::panel;
use smudge_test::Harness;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const TICK: Duration = Duration::from_millis(16);

struct Cover {
    harness: Harness,
    color: RwSignal<Color>,
    hidden: RwSignal<bool>,
    open: RwSignal<bool>,
    mounts: Rc<Cell<u32>>,
}

fn clipped_cover(spring: bool, nested: bool) -> Cover {
    let clip = RwSignal::new(false);
    let hidden = RwSignal::new(false);
    let open = RwSignal::new(true);
    let color = RwSignal::new(Color::rgb(255, 0, 0));
    let fill = RwSignal::new(ColorValue::from(Color::BLACK));
    let mounts = Rc::new(Cell::new(0));
    let mut harness = Harness::new(100.0, 60.0, 1.0, || {
        let (clipped, hide, tint, background) =
            (clip.clone(), hidden.clone(), color.clone(), fill.clone());
        let count = mounts.clone();
        let swatch = move || {
            count.set(count.get() + 1);
            panel().child(panel().class("swatch").width(px(20.0)).height(px(20.0)))
        };
        let mut source = panel()
            .width(px(80.0))
            .height(px(30.0))
            .shrink(0.0)
            .text_color(move || tint.get().into())
            .background(move || background.get());
        if spring {
            source = source.transition(Spring::SMOOTH);
        }
        let content = if nested {
            source.child(panel().overlay(open.clone(), Placement::Cover, swatch))
        } else {
            source.overlay(open.clone(), Placement::Cover, swatch)
        };
        panel().child(
            panel()
                .height(px(0.0))
                .clip(move || clipped.get())
                .hidden(move || hide.get())
                .child(content),
        )
    });
    harness.app().add_stylesheet(Stylesheet::parse(
        "overlay.css",
        ".swatch { background: currentColor; }",
    ));
    harness.frame();
    assert_eq!(harness.pixel(5, 5), Some(RED));
    assert_eq!(harness.pixel(60, 10), Some([0, 0, 0, 255]));
    clip.set(true);
    fill.set(ColorToken("unpainted").into());
    harness.frame();
    assert_eq!(harness.pixel(5, 5), Some(RED));
    assert_eq!(harness.pixel(60, 10), Some([255; 4]));
    assert!(!harness.app().is_animating());
    harness.assert_matches_full_repaint();
    Cover {
        harness,
        color,
        hidden,
        open,
        mounts,
    }
}

#[test]
fn a_visible_cover_follows_its_clipped_text_source_until_the_spring_lands() {
    for nested in [false, true] {
        let mut cover = clipped_cover(true, nested);
        let h = &mut cover.harness;
        cover.color.set(Color::rgb(0, 0, 255));
        assert!(!h.frame().layout_ran);
        assert_eq!(h.pixel(5, 5), Some(RED));
        assert!(h.app().is_animating());
        let frame = h.advance(TICK);
        assert!(!frame.layout_ran && !frame.full);
        assert!(!frame.damage.is_empty());
        let first = h.pixel(5, 5).expect("swatch is on screen");
        assert!(first[0] > 0 && first[2] > 0, "{first:?}");
        h.assert_matches_full_repaint();
        for _ in 2..=80 {
            assert!(!h.advance(TICK).layout_ran);
            h.assert_matches_full_repaint();
        }
        assert_eq!(cover.mounts.get(), 1);
        assert_eq!(h.pixel(5, 5), Some(BLUE));
        assert!(!h.app().is_animating());
        let idle = h.advance(TICK);
        assert!(idle.damage.is_empty());
        assert_eq!(idle.nodes_painted, 0);
    }
}

#[test]
fn a_still_cover_takes_its_clipped_hosts_target_immediately() {
    for spring in [false, true] {
        let mut cover = clipped_cover(spring, false);
        let h = &mut cover.harness;
        h.app().set_reduced_motion(spring);
        cover.color.set(Color::rgb(0, 0, 255));
        h.frame();
        assert_eq!(h.pixel(5, 5), Some(BLUE));
        assert!(!h.app().is_animating());
        h.assert_matches_full_repaint();
        h.app().set_reduced_motion(false);
        cover.color.set(Color::rgb(255, 0, 0));
        h.frame();
        assert_eq!(h.pixel(5, 5), Some(if spring { BLUE } else { RED }));
        h.advance(Duration::from_secs(2));
        assert_eq!(h.pixel(5, 5), Some(RED));
        assert!(!h.app().is_animating());
    }
}

#[test]
fn hidden_or_closed_covers_request_no_motion_and_recover_the_color_on_return() {
    for (hidden, open) in [(false, false), (true, true)] {
        let mut cover = clipped_cover(true, false);
        let h = &mut cover.harness;
        cover.hidden.set(hidden);
        cover.open.set(open);
        h.frame();
        cover.color.set(Color::rgb(0, 0, 255));
        h.frame();
        assert_eq!(h.pixel(5, 5), Some([255; 4]));
        assert!(!h.app().is_animating());
        h.assert_matches_full_repaint();
        let idle = h.advance(TICK);
        assert_eq!(idle.nodes_painted, 0);
        assert!(idle.damage.is_empty());
        assert!(!h.app().needs_frame());
        cover.hidden.set(false);
        cover.open.set(true);
        h.frame();
        assert!(h.app().is_animating() || h.pixel(5, 5) == Some(BLUE));
        h.advance(Duration::from_secs(2));
        assert_eq!(h.pixel(5, 5), Some(BLUE));
        assert!(!h.app().is_animating());
        h.assert_matches_full_repaint();
    }
}
