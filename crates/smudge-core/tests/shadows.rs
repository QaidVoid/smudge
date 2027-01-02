//! Outer and inner shadows through the public frame pipeline, without a renderer.

use smudge_core::stylesheet::Stylesheet;
use std::rc::Rc;

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect, Size};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Edges, Shadow, px};
use smudge_core::theme::ColorToken;
use smudge_core::widget::{PaintCx, Widget, panel};

/// A viewport large enough to keep every tested shadow away from its edges.
fn config() -> AppConfig {
    AppConfig {
        viewport: Size {
            width: 300.0,
            height: 180.0,
        },
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    }
}

/// Copies drawing operations while leaving structural display items alone.
fn operations(app: &mut App) -> Vec<PaintOp> {
    app.frame()
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(op) => Some(op.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn spread_grows_or_shrinks_the_box_and_largest_radius_without_layout() {
    for spread in [3.0, -3.0, -9.0] {
        let color = RwSignal::new(Color::BLACK);
        let read = color.clone();
        let mut app = App::new(config(), move || {
            panel().padding(px(40.0)).child(
                panel()
                    .width(px(40.0))
                    .height(px(30.0))
                    .corner_radii(Corners {
                        top_left: 1.0,
                        top_right: 4.0,
                        bottom_right: 7.0,
                        bottom_left: 2.0,
                    })
                    .shadows(move || {
                        Rc::<[Shadow]>::from([Shadow::new(
                            Point { x: 2.0, y: 4.0 },
                            0.0,
                            read.get(),
                        )
                        .with_spread(spread)])
                    }),
            )
        });
        let rect = Rect::new(42.0 - spread, 44.0 - spread, 82.0 + spread, 74.0 + spread);
        assert_eq!(
            operations(&mut app),
            vec![PaintOp::Shadow {
                rect,
                radius: (7.0 + spread).max(0.0),
                blur: 0.0,
                color: Color::BLACK,
            }]
        );
        color.set(Color::WHITE);
        let output = app.frame();
        assert_eq!(
            output.damage,
            &[PixelRect {
                x: rect.x0 as u32,
                y: rect.y0 as u32,
                width: rect.width() as u32,
                height: rect.height() as u32,
            }]
        );
        assert!(!app.stats().layout_ran);
    }
}

#[test]
fn blur_damage_reaches_three_sigmas_rounded_out_and_invalid_blur_is_zero() {
    for (blur, bounds) in [
        (2.5, Rect::new(38.0, 40.0, 86.0, 79.0)),
        (-2.0, Rect::new(42.0, 44.0, 83.0, 75.0)),
        (f32::NAN, Rect::new(42.0, 44.0, 83.0, 75.0)),
        (f32::INFINITY, Rect::new(42.0, 44.0, 83.0, 75.0)),
        (f32::NEG_INFINITY, Rect::new(42.0, 44.0, 83.0, 75.0)),
    ] {
        let color = RwSignal::new(Color::BLACK);
        let read = color.clone();
        let mut app = App::new(config(), move || {
            panel()
                .padding(px(40.0))
                .child(panel().width(px(40.0)).height(px(30.0)).shadows(move || {
                    Rc::<[Shadow]>::from([Shadow::new(Point { x: 2.25, y: 4.5 }, blur, read.get())])
                }))
        });
        let ops = operations(&mut app);
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].bounds(), bounds, "blur {blur}");
        color.set(Color::WHITE);
        let output = app.frame();
        assert_eq!(
            output.damage,
            &[PixelRect {
                x: bounds.x0 as u32,
                y: bounds.y0 as u32,
                width: bounds.width() as u32,
                height: bounds.height() as u32,
            }],
            "blur {blur}"
        );
        assert!(!app.stats().layout_ran);
    }
}

#[test]
fn layers_paint_first_lowest_before_the_widgets_fill() {
    let lower = Color::rgb(10, 20, 30);
    let upper = Color::rgb(40, 50, 60);
    let mut app = App::new(config(), move || {
        panel().padding(px(40.0)).child(
            panel()
                .width(px(40.0))
                .height(px(30.0))
                .background(Color::WHITE)
                .shadows(Rc::<[Shadow]>::from([
                    Shadow::new(Point { x: 1.0, y: 2.0 }, 6.0, lower),
                    Shadow::new(Point { x: 3.0, y: 4.0 }, 2.0, upper),
                ])),
        )
    });
    assert_eq!(
        operations(&mut app),
        vec![
            PaintOp::Shadow {
                rect: Rect::new(41.0, 42.0, 81.0, 72.0),
                radius: 0.0,
                blur: 6.0,
                color: lower
            },
            PaintOp::Shadow {
                rect: Rect::new(43.0, 44.0, 83.0, 74.0),
                radius: 0.0,
                blur: 2.0,
                color: upper
            },
            PaintOp::FillRect {
                rect: Rect::new(40.0, 40.0, 80.0, 70.0),
                radius: Corners::ZERO,
                brush: Color::WHITE.into()
            },
        ]
    );
}

#[test]
fn changing_a_reactive_layer_color_repaints_without_layout() {
    let color = RwSignal::new(Color::BLACK);
    let read = color.clone();
    let mut app = App::new(config(), move || {
        panel()
            .padding(px(40.0))
            .child(panel().width(px(40.0)).height(px(30.0)).shadows(move || {
                Rc::<[Shadow]>::from([Shadow::new(Point::default(), 4.0, read.get())])
            }))
    });
    operations(&mut app);
    color.set(Color::rgb(160, 20, 60));
    assert_eq!(
        operations(&mut app),
        vec![PaintOp::Shadow {
            rect: Rect::new(40.0, 40.0, 80.0, 70.0),
            radius: 0.0,
            blur: 4.0,
            color: Color::rgb(160, 20, 60),
        }]
    );
    assert_eq!(app.stats().nodes_painted, 1);
    assert!(!app.stats().layout_ran);
}

#[test]
fn changing_a_shadow_theme_token_repaints_without_layout() {
    let mut app = App::new(config(), || {
        panel()
            .padding(px(40.0))
            .child(
                panel()
                    .width(px(40.0))
                    .height(px(30.0))
                    .shadows(Rc::<[Shadow]>::from([Shadow::new(
                        Point::default(),
                        4.0,
                        ColorToken::ACCENT,
                    )])),
            )
    });
    operations(&mut app);
    let expected = Color::rgb(170, 30, 90);
    app.add_stylesheet(Stylesheet::new().tokens(|t| {
        t.color(ColorToken::ACCENT, expected);
    }));
    assert_eq!(
        operations(&mut app),
        vec![PaintOp::Shadow {
            rect: Rect::new(40.0, 40.0, 80.0, 70.0),
            radius: 0.0,
            blur: 4.0,
            color: expected,
        }]
    );
    assert_eq!(app.stats().nodes_painted, 1);
    assert!(!app.stats().layout_ran);
}

#[test]
fn moving_a_shadow_damages_its_complete_old_and_new_bounds() {
    let left = RwSignal::new(40.0);
    let read = left.clone();
    let mut app = App::new(config(), move || {
        panel().child(
            panel()
                .absolute()
                .inset(move || Edges {
                    left: px(read.get()),
                    top: px(40.0),
                    ..Edges::all(smudge_core::style::Length::Auto)
                })
                .width(px(30.0))
                .height(px(20.0))
                .background(Color::WHITE)
                .shadows(Rc::<[Shadow]>::from([Shadow::new(
                    Point { x: 4.0, y: 6.0 },
                    4.0,
                    Color::BLACK,
                )
                .with_spread(2.0)])),
        )
    });
    operations(&mut app);
    left.set(140.0);
    let output = app.frame();
    assert!(!output.full);
    let mut damage = output.damage.to_vec();
    damage.sort_by_key(|rect| rect.x);
    assert_eq!(
        damage,
        vec![
            PixelRect {
                x: 36,
                y: 38,
                width: 46,
                height: 36
            },
            PixelRect {
                x: 136,
                y: 38,
                width: 46,
                height: 36
            },
        ]
    );
}

/// A non-panel widget whose own drawing must remain above its shadows.
struct Mark;

impl Widget for Mark {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        out.push(PaintOp::FillRect {
            rect: cx.rect,
            radius: Corners::ZERO,
            brush: Color::WHITE.into(),
        });
    }
}

#[test]
fn custom_widgets_receive_shadows_beneath_their_own_paint() {
    let mut app = App::new(config(), || {
        panel().padding(px(40.0)).child(
            Element::new(Mark)
                .width(px(40.0))
                .height(px(30.0))
                .shadows(Rc::<[Shadow]>::from([Shadow::new(
                    Point { x: 2.0, y: 3.0 },
                    4.0,
                    Color::BLACK,
                )])),
        )
    });
    assert_eq!(
        operations(&mut app),
        vec![
            PaintOp::Shadow {
                rect: Rect::new(42.0, 43.0, 82.0, 73.0),
                radius: 0.0,
                blur: 4.0,
                color: Color::BLACK
            },
            PaintOp::FillRect {
                rect: Rect::new(40.0, 40.0, 80.0, 70.0),
                radius: Corners::ZERO,
                brush: Color::WHITE.into()
            },
        ]
    );
}

/// A tile of 40 by 30 pixels at 40 pixels from the corner, with a red border of
/// two pixels over a white fill, under `css`.
fn tile(css: &str, code: Option<Rc<[Shadow]>>) -> Vec<PaintOp> {
    let mut app = App::new(config(), move || {
        let tile = panel()
            .class("tile")
            .width(px(40.0))
            .height(px(30.0))
            .corner_radius(6.0)
            .background(Color::WHITE)
            .border(2.0)
            .border_color(Color::rgb(255, 0, 0));
        panel().padding(px(40.0)).child(match code.clone() {
            Some(layers) => tile.inner_shadows(layers),
            None => tile,
        })
    });
    let sheet = Stylesheet::parse("tile.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    app.add_stylesheet(sheet);
    operations(&mut app)
}

#[test]
fn an_inset_layer_lies_between_the_fill_and_the_border_inside_of_it() {
    let inner = PaintOp::InnerShadow {
        rect: Rect::new(42.0, 42.0, 78.0, 68.0),
        radius: Corners::all(4.0),
        hole: Rect::new(44.0, 46.0, 78.0, 70.0),
        hole_radius: 3.0,
        blur: 5.0,
        color: Color::BLACK,
    };
    for css in [
        ".tile { box-shadow: inset 1px 3px 5px 1px black; }",
        ".tile { box-shadow: black 1px 3px 5px 1px INSET, 0 1px 2px blue; }",
        ".tile { box-shadow: inset black 1px 3px 5px 1px; }",
    ] {
        let ops = tile(css, None);
        let fill = ops
            .iter()
            .position(|op| matches!(op, PaintOp::FillRect { .. }))
            .expect("the fill");
        assert_eq!(ops[fill + 1], inner, "{css}");
        assert!(matches!(ops[fill + 2], PaintOp::StrokeRect { .. }));
        let outer = ops[..fill]
            .iter()
            .filter(|op| matches!(op, PaintOp::Shadow { .. }))
            .count();
        assert_eq!(outer, usize::from(css.contains("blue")), "{css}");
    }
}

#[test]
fn inner_shadows_in_code_take_the_place_of_a_sheet() {
    let layer = Shadow::new(Point { x: 0.0, y: 2.0 }, 4.0, Color::BLACK);
    let ops = tile(
        ".tile { box-shadow: inset 0 0 9px red, 0 0 9px red; }",
        Some(Rc::from([layer])),
    );
    let blurs: Vec<f32> = ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::InnerShadow { blur, .. } | PaintOp::Shadow { blur, .. } => Some(*blur),
            _ => None,
        })
        .collect();
    assert_eq!(blurs, [4.0]);
    let none = tile(
        ".tile { box-shadow: inset 0 0 9px red; box-shadow: none; }",
        None,
    );
    assert!(
        !none
            .iter()
            .any(|op| matches!(op, PaintOp::InnerShadow { .. }))
    );
}
