//! CPU snapshots of dashed borders.

use smudge_core::geometry::Color;
use smudge_core::path::Dash;
use smudge_core::style::{Edges, px};
use smudge_core::widget::panel;
use smudge_test::Harness;

const BORDER: Color = Color::rgb(40, 90, 200);

#[test]
fn a_dashed_rounded_border_leaves_gaps_along_its_sides() {
    let mut harness = Harness::new(120.0, 80.0, 1.0, || {
        panel().padding(px(10.0)).child(
            panel()
                .width(px(100.0))
                .height(px(60.0))
                .border(2.0)
                .border_color(BORDER)
                .border_dash(Dash::new([6.0, 4.0]))
                .corner_radius(10.0),
        )
    });
    harness.frame();
    let top: Vec<bool> = (20..100)
        .map(|x| harness.pixel(x, 11) == Some([BORDER.r, BORDER.g, BORDER.b, 255]))
        .collect();
    assert!(top.iter().any(|&inked| inked), "the top side has dashes");
    assert!(top.iter().any(|&inked| !inked), "the top side has gaps");
    assert_eq!(
        harness.pixel(60, 40),
        Some([255; 4]),
        "the inside stays clear"
    );
    harness.assert_matches_full_repaint();
    insta::assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn unequal_sides_dash_at_the_widest_width() {
    let mut harness = Harness::new(120.0, 80.0, 1.0, || {
        panel().padding(px(10.0)).child(
            panel()
                .width(px(100.0))
                .height(px(60.0))
                .border_edges(Edges {
                    top: 1.0,
                    right: 1.0,
                    bottom: 1.0,
                    left: 4.0,
                })
                .border_color(BORDER)
                .border_dash(Dash::new([8.0, 4.0])),
        )
    });
    harness.frame();
    let inked = |harness: &Harness, x: u32, y: u32| {
        harness.pixel(x, y) == Some([BORDER.r, BORDER.g, BORDER.b, 255])
    };
    assert!(
        (12..66).any(|y| inked(&harness, 109, y) && inked(&harness, 106, y)),
        "the right side is as wide as the left"
    );
    insta::assert_binary_snapshot!(".png", harness.png());
}
