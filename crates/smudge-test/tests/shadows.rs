//! CPU snapshots and damage equivalence for layered card shadows.

use std::rc::Rc;

use proptest::prelude::*;
use smudge_core::geometry::{Color, Corners, Point};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Edges, Shadow, px};
use smudge_core::theme::{ColorToken, Theme};
use smudge_core::widget::panel;
use smudge_test::Harness;

#[test]
fn a_card_paints_layered_shadows_below_its_fill() {
    let mut harness = Harness::new(120.0, 96.0, 1.0, || {
        panel().padding(px(24.0)).child(
            panel()
                .width(px(64.0))
                .height(px(40.0))
                .background(Color::rgb(245, 248, 255))
                .corner_radii(Corners {
                    top_left: 3.0,
                    top_right: 8.0,
                    bottom_right: 12.0,
                    bottom_left: 5.0,
                })
                .shadows(Rc::<[Shadow]>::from([
                    Shadow::new(Point { x: 2.0, y: 7.0 }, 12.0, Color::rgba(20, 35, 70, 100))
                        .with_spread(3.0),
                    Shadow::new(
                        Point { x: -3.0, y: 2.0 },
                        3.0,
                        Color::rgba(130, 55, 160, 150),
                    )
                    .with_spread(-1.0),
                ])),
        )
    });
    harness.frame();
    assert_eq!(harness.pixel(55, 44), Some([245, 248, 255, 255]));
    assert_ne!(harness.pixel(60, 70), Some([255; 4]));
    harness.assert_matches_full_repaint();
    insta::assert_binary_snapshot!(".png", harness.png());
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 24,
        failure_persistence: Some(Box::new(proptest::test_runner::FileFailurePersistence::Direct(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/proptest-regressions/shadows.txt"),
        ))),
        ..ProptestConfig::default()
    })]

    #[test]
    fn shadow_damage_matches_full_repaint_after_movement_and_paint_updates(
        edits in prop::collection::vec((24u16..160, 24u16..96, any::<[u8; 3]>(), -5i8..6), 1..9),
        scale in prop_oneof![Just(1.0f32), Just(1.25), Just(1.5), Just(2.0)],
    ) {
        let position = RwSignal::new((24.0, 24.0));
        let color = RwSignal::new(Color::rgba(20, 40, 80, 170));
        let spread = RwSignal::new(2.0);
        let (at, ink, growth) = (position.clone(), color.clone(), spread.clone());
        let mut harness = Harness::new(240.0, 160.0, scale, move || {
            panel().child(
                panel().absolute().inset(move || {
                    let (left, top) = at.get();
                    Edges { left: px(left), top: px(top), ..Edges::all(smudge_core::style::Length::Auto) }
                }).width(px(40.0)).height(px(28.0))
                    .background(Color::rgb(240, 245, 255)).corner_radius(7.0)
                    .shadows(move || Rc::<[Shadow]>::from([
                        Shadow::new(Point { x: 3.0, y: 5.0 }, 6.5, ink.get())
                            .with_spread(growth.get()),
                        Shadow::new(Point { x: -2.0, y: 1.0 }, 2.0, ColorToken::ACCENT),
                    ])),
            )
        });
        harness.frame();
        harness.assert_matches_full_repaint();
        for (x, y, rgb, amount) in edits {
            position.set((f32::from(x) + 0.25, f32::from(y) + 0.5));
            let moved = harness.frame();
            prop_assert!(!moved.full);
            harness.assert_matches_full_repaint();

            color.set(Color::rgba(rgb[0], rgb[1], rgb[2], 170));
            spread.set(f32::from(amount));
            let painted = harness.frame();
            prop_assert!(!painted.layout_ran);
            prop_assert!(!painted.full);
            harness.assert_matches_full_repaint();

            let mut theme = Theme::light();
            theme.colors.insert(ColorToken::ACCENT.0, Color::rgb(rgb[2], rgb[0], rgb[1]));
            harness.app().set_theme(theme);
            let themed = harness.frame();
            prop_assert!(!themed.layout_ran);
            harness.assert_matches_full_repaint();
        }
    }
}
