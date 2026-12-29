//! Nodes that blur what lies behind them, through the public API: what they
//! show, and that a repaint of a part leaves the bytes of a full one.

use std::rc::Rc;
use std::time::Duration;

use proptest::prelude::*;
use smudge_core::animation::Spring;
use smudge_core::element::Element;
use smudge_core::filter::Filter;
use smudge_core::geometry::{Color, PixelRect};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Edges, Length, px};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::transform::Transform;
use smudge_core::widget::{Panel, panel};
use smudge_test::Harness;

const INK: Color = Color::rgb(200, 100, 50);

/// The gray that has the brightness of the ink.
const GRAY: [u8; 4] = [118, 118, 118, 255];

fn place(left: f32, top: f32) -> Edges<Length> {
    Edges {
        left: Length::px(left),
        top: Length::px(top),
        right: Length::Auto,
        bottom: Length::Auto,
    }
}

fn boxed(left: f32, top: f32, width: f32, height: f32) -> Element<Panel> {
    panel()
        .absolute()
        .inset(place(left, top))
        .width(px(width))
        .height(px(height))
}

fn inked(left: f32, top: f32, width: f32, height: f32) -> Element<Panel> {
    boxed(left, top, width, height).background(INK)
}

fn is_ink(harness: &Harness, x: u32, y: u32) -> bool {
    harness.pixel(x, y) == Some([INK.r, INK.g, INK.b, 255])
}

fn is_empty(harness: &Harness, x: u32, y: u32) -> bool {
    harness.pixel(x, y) == Some([255; 4])
}

fn gray() -> Filter {
    Filter::new().grayscale(1.0)
}

#[test]
fn a_backdrop_changes_what_is_behind_the_box_and_nothing_else() {
    let mut harness = Harness::new(200.0, 100.0, 1.0, || {
        panel()
            .child(inked(0.0, 0.0, 200.0, 100.0))
            .child(
                boxed(50.0, 20.0, 100.0, 60.0)
                    .corner_radius(20.0)
                    .backdrop_filter(gray())
                    .child(inked(40.0, 20.0, 20.0, 20.0)),
            )
            .child(inked(120.0, 40.0, 10.0, 10.0))
    });
    harness.frame();
    assert_eq!(harness.pixel(70, 50), Some(GRAY));
    assert!(is_ink(&harness, 20, 50), "beside the box");
    assert!(is_ink(&harness, 51, 21), "outside of the round corner");
    assert!(is_ink(&harness, 100, 50), "the content of the box");
    assert!(is_ink(&harness, 125, 45), "what is drawn over the box");
}

#[test]
fn a_change_near_the_box_repaints_what_blurs_into_it() {
    let shows = RwSignal::new(false);
    let read = shows.clone();
    let mut harness = Harness::new(300.0, 100.0, 1.0, move || {
        let read = read.clone();
        panel()
            .child(
                boxed(88.0, 40.0, 10.0, 10.0).background(move || match read.get() {
                    true => INK.into(),
                    false => Color::WHITE.into(),
                }),
            )
            .child(boxed(100.0, 0.0, 200.0, 100.0).backdrop_filter(Filter::new().blur(5.0)))
    });
    harness.frame();
    assert!(is_empty(&harness, 101, 45));
    shows.set(true);
    let report = harness.frame();
    assert!(!report.full);
    assert!(!is_empty(&harness, 101, 45));
    let damage = report.damage.iter().copied().reduce(PixelRect::union);
    let damage = damage.expect("something changed");
    assert!(damage.x + damage.width < 160, "{damage:?}");
    harness.assert_matches_full_repaint();
}

#[test]
fn a_box_over_another_one_sees_its_filtered_picture() {
    let mut harness = Harness::new(200.0, 100.0, 1.0, || {
        panel()
            .child(inked(0.0, 0.0, 200.0, 100.0))
            .child(boxed(20.0, 0.0, 100.0, 100.0).backdrop_filter(gray()))
            .child(boxed(80.0, 0.0, 100.0, 100.0).backdrop_filter(Filter::new().brightness(0.5)))
    });
    harness.frame();
    assert_eq!(harness.pixel(50, 50), Some(GRAY));
    assert_eq!(harness.pixel(100, 50), Some([59, 59, 59, 255]));
    assert_eq!(harness.pixel(150, 50), Some([100, 50, 25, 255]));
}

#[test]
fn a_removed_node_above_the_box_leaves_what_the_box_shows() {
    let above = RwSignal::new(true);
    let read = above.clone();
    let mut harness = Harness::new(200.0, 100.0, 1.0, move || {
        let read = read.clone();
        panel()
            .child(inked(30.0, 30.0, 40.0, 40.0))
            .child(boxed(20.0, 10.0, 160.0, 80.0).backdrop_filter(Filter::new().blur(6.0)))
            .child(inked(60.0, 20.0, 60.0, 50.0).hidden(move || !read.get()))
    });
    harness.frame();
    above.set(false);
    assert!(!harness.frame().full);
    harness.assert_matches_full_repaint();
    assert!(!is_ink(&harness, 100, 40));
}

#[test]
fn the_box_moves_and_fades_and_goes_with_its_backdrop() {
    let step = RwSignal::new(0);
    let read = step.clone();
    let mut harness = Harness::new(240.0, 100.0, 1.0, move || {
        let (at, wide, fades, goes) = (read.clone(), read.clone(), read.clone(), read.clone());
        panel().child(inked(0.0, 0.0, 240.0, 100.0)).child(
            boxed(0.0, 20.0, 60.0, 50.0)
                .inset(move || place(at.get().min(3) as f32 * 40.0, 20.0))
                .width(move || px(60.0 + wide.get().min(5) as f32 * 7.0))
                .opacity(move || if fades.get() > 5 { 0.5 } else { 1.0 })
                .backdrop_filter(move || match goes.get() {
                    8 => Filter::new(),
                    _ => gray(),
                }),
        )
    });
    harness.frame();
    for now in 1..=8 {
        step.set(now);
        harness.frame();
        harness.assert_matches_full_repaint();
        assert_eq!(is_ink(&harness, 150, 40), now == 1 || now == 8, "{now}");
    }
}

#[test]
fn a_transition_and_a_stylesheet_move_the_backdrop() {
    let css = "glass { backdrop-filter: none; }
        glass.on { backdrop-filter: grayscale(100%) blur(4px); }";
    let sheet = Stylesheet::parse("glass.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    let on = RwSignal::new(false);
    let read = on.clone();
    let mut harness = Harness::new(100.0, 100.0, 1.0, move || {
        let read = read.clone();
        panel().child(inked(0.0, 0.0, 100.0, 100.0)).child(
            boxed(20.0, 20.0, 60.0, 60.0)
                .style_name("glass")
                .class_if("on", move || read.get())
                .transition(Spring::SMOOTH),
        )
    });
    harness.app().add_stylesheet(sheet);
    harness.frame();
    assert!(is_ink(&harness, 50, 50));
    on.set(true);
    let mut between = false;
    for _ in 0..200 {
        assert!(!harness.advance(Duration::from_millis(16)).layout_ran);
        harness.assert_matches_full_repaint();
        between |= !is_ink(&harness, 50, 50) && harness.pixel(50, 50) != Some(GRAY);
    }
    assert!(between, "it shows the way");
    assert_eq!(harness.pixel(50, 50), Some(GRAY));
    assert!(!harness.app().needs_frame());
}

#[test]
fn a_stylesheet_makes_the_box_solid_where_nothing_blurs() {
    let css = "glass { background: rgba(255, 255, 255, 0.5); }
        @media (prefers-reduced-transparency: reduce) { glass { background: #fff; } }";
    let mut harness = Harness::new(100.0, 100.0, 1.0, || {
        panel()
            .child(inked(0.0, 0.0, 100.0, 100.0))
            .child(boxed(20.0, 20.0, 60.0, 60.0).style_name("glass"))
    });
    harness
        .app()
        .add_stylesheet(Stylesheet::parse("glass.css", css));
    harness.frame();
    assert!(!is_empty(&harness, 50, 50) && !is_ink(&harness, 50, 50));
    harness.app().set_reduced_transparency(true);
    harness.frame();
    assert!(is_empty(&harness, 50, 50));
}

#[test]
fn a_turned_box_shows_the_upright_picture_behind_it() {
    let mut harness = Harness::new(200.0, 200.0, 1.0, || {
        panel().child(inked(0.0, 0.0, 200.0, 100.0)).child(
            boxed(60.0, 90.0, 80.0, 20.0)
                .transform(Transform::new().rotate(90.0))
                .backdrop_filter(gray()),
        )
    });
    harness.frame();
    assert_eq!(harness.pixel(100, 70), Some(GRAY));
    assert!(is_empty(&harness, 100, 130) && is_ink(&harness, 70, 95));
}

#[test]
fn a_backdrop_in_a_filtered_node_is_left_out() {
    let mut harness = Harness::new(100.0, 100.0, 1.0, || {
        panel().child(inked(0.0, 0.0, 100.0, 100.0)).child(
            boxed(0.0, 0.0, 100.0, 100.0)
                .filter(Filter::new().blur(2.0))
                .child(boxed(20.0, 20.0, 60.0, 60.0).backdrop_filter(gray())),
        )
    });
    harness.frame();
    assert!(is_ink(&harness, 50, 50));
}

#[derive(Clone, Debug)]
struct Glass {
    at: (f32, f32),
    size: (f32, f32),
    radius: f32,
    blur: f32,
}

fn glass() -> impl Strategy<Value = Glass> {
    let at = (-20.0f32..200.0, -20.0f32..140.0);
    let size = (20.0f32..160.0, 20.0f32..120.0);
    (at, size, 0.0f32..20.0, 0.2f32..14.0).prop_map(|(at, size, radius, blur)| Glass {
        at,
        size,
        radius,
        blur,
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Small changes far from each other, below, between and above boxes that
    /// overlap, leave the bytes of a full repaint.
    #[test]
    fn split_damage_under_boxes_that_overlap_matches_a_full_repaint(
        boxes in prop::collection::vec(glass(), 1..4),
        dots in prop::collection::vec((0.0f32..220.0, 0.0f32..160.0, 0usize..4), 6),
        frames in prop::collection::vec(prop::collection::vec(0usize..6, 1..4), 1..5),
        scale in prop::sample::select(vec![1.0f32, 1.25, 2.0]),
    ) {
        let on: Rc<Vec<RwSignal<bool>>> =
            Rc::new(dots.iter().map(|_| RwSignal::new(true)).collect());
        let read = Rc::clone(&on);
        let mut harness = Harness::new(240.0, 180.0, scale, move || {
            let dot = |layer: usize| {
                let dots = dots.iter().enumerate();
                dots.filter(move |(_, dot)| dot.2 == layer)
                    .map(|(at, (x, y, _))| {
                        let shown = read[at].clone();
                        boxed(*x, *y, 9.0, 7.0)
                            .background(Color::rgb(at as u8 * 40, 60, 220 - at as u8 * 30))
                            .hidden(move || !shown.get())
                    })
                    .collect::<Vec<_>>()
            };
            let mut scene = panel()
                .child(inked(30.0, 30.0, 90.0, 60.0))
                .children(dot(0));
            for (layer, glass) in boxes.iter().enumerate() {
                scene = scene
                    .child(
                        boxed(glass.at.0, glass.at.1, glass.size.0, glass.size.1)
                            .corner_radius(glass.radius)
                            .background(Color::rgba(255, 255, 255, 60))
                            .backdrop_filter(Filter::new().blur(glass.blur).saturate(1.5)),
                    )
                    .children(dot(layer + 1));
            }
            scene
        });
        harness.frame();
        for frame in frames {
            for at in frame {
                let shown = on[at].get();
                on[at].set(!shown);
            }
            harness.frame();
            harness.assert_matches_full_repaint();
        }
    }
}
