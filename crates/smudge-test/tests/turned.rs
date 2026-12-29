//! Operations under a transform on the CPU renderer: what they look like, and
//! that every way to cut a repaint into pieces draws the same pixels.

use std::sync::Arc;

use insta::assert_binary_snapshot;
use proptest::prelude::*;
use smudge_core::app::FrameOutput;
use smudge_core::brush::{Brush, Gradient};
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::image::Image;
use smudge_core::paint::{
    DisplayItem, DisplayList, ExternalTable, FontBlob, GlyphRun, PaintOp, PositionedGlyph,
};
use smudge_core::path::{Path, PathPaint, Stroke};
use smudge_core::style::Edges;
use smudge_core::transform::{Affine, Transform};
use smudge_cpu::CpuRenderer;
use smudge_test::drawn::glyph_ops;
use smudge_text::{FontFamily, TextLayout, TextStyle, TextSystem};

const MIDDLE: Point = Point { x: 80.0, y: 60.0 };

const SIDES: (f32, f32) = (160.0, 120.0);

fn setup() {
    let mut system = TextSystem::bundled_only();
    for font in [smudge_test::COLR_FONT, smudge_test::CBDT_FONT] {
        system.register_font(font).expect("the test font registers");
    }
    system.install();
}

fn area(x: u32, y: u32, width: u32, height: u32) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

fn renderer(scale: f32) -> (CpuRenderer, PixelRect) {
    let (width, height) = ((SIDES.0 * scale) as u32, (SIDES.1 * scale) as u32);
    (CpuRenderer::new(width, height), area(0, 0, width, height))
}

fn draw(renderer: &mut CpuRenderer, list: &DisplayList, scale: f32, damage: &[PixelRect]) {
    renderer.render(&FrameOutput {
        list,
        externals: &ExternalTable::default(),
        damage,
        full: false,
        clear_color: Color::WHITE,
        scale,
    });
}

fn drawn(list: &DisplayList, scale: f32) -> CpuRenderer {
    let (mut renderer, whole) = renderer(scale);
    draw(&mut renderer, list, scale, &[whole]);
    renderer
}

/// Returns a list with what `build` adds under `map`.
fn under(map: Affine, build: impl FnOnce(&mut DisplayList)) -> DisplayList {
    let mut list = DisplayList::new();
    list.push_transform(map);
    build(&mut list);
    list.pop_transform();
    list.finish();
    list
}

fn tilted() -> Affine {
    let transform = Transform::new().rotate(24.0).skew(12.0, 0.0);
    transform.around(MIDDLE)
}

fn photo() -> Image {
    let shade = |at: u32| if (at / 2) % 2 == 0 { 220 } else { 60 };
    let pixels = (0..12 * 12)
        .flat_map(|at| [shade(at % 12), shade(at / 12), 120, 255])
        .collect();
    Image::from_straight_rgba(12, 12, pixels).expect("the pixels fill the image")
}

/// One of every kind of operation but text, some of them in a clip or a group.
fn shapes(list: &mut DisplayList) {
    let ink = Color::rgb(40, 90, 200);
    let gradient = Gradient::linear(Point { x: 20.0, y: 0.0 }, Point { x: 70.0, y: 0.0 })
        .with_stop(0.0, Color::rgb(230, 60, 60))
        .with_stop(1.0, Color::rgb(250, 210, 60));
    list.push_op(PaintOp::Shadow {
        rect: Rect::new(20.0, 14.0, 70.0, 44.0),
        radius: 6.0,
        blur: 8.0,
        color: Color::rgba(0, 0, 0, 140),
    });
    list.push_op(PaintOp::FillRect {
        rect: Rect::new(20.0, 10.0, 70.0, 40.0),
        radius: Corners::all(6.0),
        brush: Brush::from(gradient),
    });
    list.push_op(PaintOp::StrokeSides {
        rect: Rect::new(80.0, 10.0, 130.0, 40.0),
        radius: Corners::all(8.0),
        widths: Edges {
            top: 1.0,
            right: 4.0,
            bottom: 2.0,
            left: 0.0,
        },
        brush: ink.into(),
    });
    list.push_rounded_clip(Rect::new(20.0, 52.0, 60.0, 92.0), Corners::all(12.0));
    list.push_op(PaintOp::Image {
        rect: Rect::new(16.0, 48.0, 64.0, 96.0),
        radius: Corners::ZERO,
        image: photo(),
        tint: None,
    });
    list.pop_clip();
    list.push_group(0.5);
    for left in [70.0, 84.0] {
        list.push_op(PaintOp::FillRect {
            rect: Rect::new(left, 54.0, left + 26.0, 80.0),
            radius: Corners::ZERO,
            brush: ink.into(),
        });
    }
    list.pop_group();
    let wave = Path::new()
        .move_to(Point { x: 70.0, y: 100.0 })
        .quad_to(Point { x: 95.0, y: 70.0 }, Point { x: 120.0, y: 100.0 });
    let stroke = Stroke::new(3.0, Color::rgb(200, 40, 90));
    list.push_op(PaintOp::Path(Arc::new(
        PathPaint::filled(Path::circle(Point { x: 130.0, y: 70.0 }, 12.0), ink)
            .with_stroke(stroke.clone()),
    )));
    list.push_op(PaintOp::Path(Arc::new(
        PathPaint::filled(wave.clone(), Color::TRANSPARENT).with_stroke(stroke),
    )));
    list.push_op(PaintOp::Path(Arc::new(
        PathPaint::filled(wave, Color::TRANSPARENT)
            .with_stroke(Stroke::new(3.0, Color::BLACK).with_blur(6.0)),
    )));
}

fn text(list: &mut DisplayList, family: FontFamily<'static>, text: &str, size: f32, at: Point) {
    let style = TextStyle {
        family,
        size,
        ..TextStyle::default()
    };
    let runs = TextLayout::new(text, &style, None).paint_runs();
    for op in glyph_ops(runs, at, Color::rgb(180, 30, 60)) {
        list.push_op(op);
    }
}

fn words(list: &mut DisplayList) {
    let at = |y| Point { x: 20.0, y };
    text(
        list,
        TextStyle::default().family,
        "Turned text",
        20.0,
        at(20.0),
    );
    text(
        list,
        TextStyle::default().family,
        "{small} 0123",
        11.0,
        at(60.0),
    );
}

/// A smiley that is a bitmap in one row, and has layers in the other, which
/// ends with a star whose first layer takes the color of the text.
fn emoji(list: &mut DisplayList) {
    let at = |y| Point { x: 20.0, y };
    let pictures = "\u{1F600}\u{2764}";
    let (bitmaps, layers) = (smudge_test::CBDT_FAMILY, smudge_test::COLR_FAMILY);
    text(list, FontFamily::named(bitmaps), pictures, 36.0, at(8.0));
    let pictures = "\u{1F600}\u{2B50}";
    text(list, FontFamily::named(layers), pictures, 36.0, at(56.0));
}

/// The star of the font with broken colors, which has an outline.
fn broken(list: &mut DisplayList) {
    let font = smudge_test::flip_table_bytes(smudge_test::COLR_FONT, b"CPAL", 8, usize::MAX);
    list.push_op(PaintOp::Glyphs {
        origin: Point { x: 50.0, y: 90.0 },
        brush: Color::rgb(180, 30, 60).into(),
        run: Arc::new(GlyphRun {
            font: FontBlob {
                id: u64::MAX - 77,
                data: Arc::new(font.expect("the font has the table")),
                index: 0,
            },
            size: 60.0,
            glyphs: vec![PositionedGlyph {
                id: 3,
                x: 0.0,
                y: 0.0,
            }],
            embolden: 0.0,
            skew: 0.0,
            coords: Vec::new(),
            ink_bounds: Rect::new(0.0, -70.0, 70.0, 20.0),
        }),
    });
}

type Build = fn(&mut DisplayList);

const SCENES: [Build; 4] = [shapes, words, emoji, broken];

#[test]
fn turned_shapes() {
    assert_binary_snapshot!(".png", drawn(&under(tilted(), shapes), 2.0).encode_png());
}

#[test]
fn turned_text() {
    setup();
    assert_binary_snapshot!(".png", drawn(&under(tilted(), words), 2.0).encode_png());
}

#[test]
fn turned_color_glyphs() {
    setup();
    assert_binary_snapshot!(".png", drawn(&under(tilted(), emoji), 2.0).encode_png());
}

#[test]
fn a_turned_glyph_with_broken_colors_draws_its_outline() {
    let renderer = drawn(&under(tilted(), broken), 1.0);
    let colors = renderer.pixels().as_chunks::<4>().0;
    let inked = colors.iter().filter(|pixel| **pixel != [255; 4]);
    let other = inked.clone().filter(|[r, g, b, _]| r < g || r < b);
    assert!(inked.count() > 300);
    assert_eq!(other.count(), 0, "it has the color of the text alone");
}

/// A repaint in tiles whose edges cut through everything.
fn check_tiles(list: &DisplayList, scale: f32, (across, down): (usize, usize)) {
    let whole = drawn(list, scale);
    let (mut tiled, all) = renderer(scale);
    draw(&mut tiled, &DisplayList::new(), scale, &[all]);
    for y in (0..all.height).step_by(down) {
        for x in (0..all.width).step_by(across) {
            let width = (across as u32).min(all.width - x);
            let height = (down as u32).min(all.height - y);
            draw(&mut tiled, list, scale, &[area(x, y, width, height)]);
        }
    }
    assert!(whole.pixels() == tiled.pixels(), "at scale {scale}");
}

#[test]
fn turned_operations_repainted_in_small_pieces_match_a_full_repaint() {
    setup();
    for build in SCENES {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            check_tiles(&under(tilted(), build), scale, (37, 23));
        }
    }
}

/// How far apart two pictures are: the mean of all channels, and the share of
/// them that differ by more than 40.
#[test]
fn a_turned_sheet_that_comes_first_hides_only_what_it_covers() {
    let whole = Rect::new(0.0, 0.0, SIDES.0, SIDES.1);
    let sheet = under(tilted(), |list| {
        list.push_op(PaintOp::FillRect {
            rect: whole,
            radius: Corners::ZERO,
            brush: Color::rgb(20, 60, 200).into(),
        });
    });
    let (mut kept, all) = renderer(1.0);
    let mut before = DisplayList::new();
    before.push_op(PaintOp::FillRect {
        rect: whole,
        radius: Corners::ZERO,
        brush: Color::BLACK.into(),
    });
    before.finish();
    draw(&mut kept, &before, 1.0, &[all]);
    draw(&mut kept, &sheet, 1.0, &[all]);
    assert!(kept.pixels() == drawn(&sheet, 1.0).pixels());
    assert_eq!(kept.pixels()[..4], [255; 4]);
}

fn apart(one: &CpuRenderer, other: &CpuRenderer) -> (f64, f64) {
    let pairs = one.pixels().iter().zip(other.pixels());
    let by = pairs.map(|(one, other)| f64::from(one.abs_diff(*other)));
    let count = one.pixels().len() as f64;
    let sum = by.clone().sum::<f64>() / count;
    (sum, by.filter(|by| *by > 40.0).count() as f64 / count)
}

#[test]
fn a_scaled_node_looks_like_one_on_a_finer_screen() {
    setup();
    for build in SCENES {
        let plain = under(Affine::IDENTITY, build);
        let (mut scaled, whole) = renderer(2.0);
        let list = under(Affine::scaling(2.0), build);
        draw(&mut scaled, &list, 1.0, &[whole]);
        let (mean, far) = apart(&scaled, &drawn(&plain, 2.0));
        assert!(mean < 1.2 && far < 0.012, "{mean} {far}");
    }
}

#[test]
fn a_quarter_turn_keeps_the_edges_of_whole_pixels_sharp() {
    let turn = Transform::new()
        .rotate(90.0)
        .around(Point { x: 60.0, y: 60.0 });
    let fill = |rect| {
        move |list: &mut DisplayList| {
            list.push_op(PaintOp::FillRect {
                rect,
                radius: Corners::ZERO,
                brush: Color::BLACK.into(),
            });
        }
    };
    let turned = under(turn, fill(Rect::new(20.0, 40.0, 100.0, 50.0)));
    let plain = under(Affine::IDENTITY, fill(Rect::new(70.0, 20.0, 80.0, 100.0)));
    assert!(drawn(&turned, 1.0).pixels() == drawn(&plain, 1.0).pixels());
}

#[test]
fn a_transform_that_only_moves_keeps_text_as_sharp_as_a_place() {
    setup();
    let by = Point { x: 7.0, y: 12.0 };
    let moved = under(Affine::translation(by), words);
    let mut placed = DisplayList::new();
    placed.push_place(by);
    words(&mut placed);
    placed.pop_place();
    placed.finish();
    assert!(drawn(&moved, 1.25).pixels() == drawn(&placed, 1.25).pixels());
}

#[test]
fn what_is_not_a_map_draws_nothing_and_what_follows_is_drawn() {
    setup();
    let broken = [
        Affine::scaling(0.0),
        Affine::scaling(f32::NAN),
        Affine::scaling(f32::INFINITY),
        Affine {
            xy: f32::MAX,
            yx: f32::MAX,
            ..Affine::scaling(f32::MAX)
        },
        Affine::translation(Point {
            x: f32::NAN,
            y: 0.0,
        }),
    ];
    let mut after = DisplayList::new();
    words(&mut after);
    after.finish();
    for map in broken {
        for build in SCENES {
            let mut list = DisplayList::new();
            list.push_transform(map);
            build(&mut list);
            list.push_transform(Affine::scaling(1e30));
            build(&mut list);
            list.pop_transform();
            list.pop_transform();
            words(&mut list);
            list.finish();
            assert!(
                drawn(&list, 1.0).pixels() == drawn(&after, 1.0).pixels(),
                "{map:?}"
            );
        }
    }
}

fn any_map() -> impl Strategy<Value = Affine> {
    let part = |reach: f32| {
        prop_oneof![
            20 => -reach..reach,
            2 => Just(0.0f32),
            1 => prop::sample::select(vec![1e-6, 1e4, 1e12, f32::NAN]),
        ]
    };
    let scale =
        || prop_oneof![20 => 0.2f32..2.5, 1 => Just(0.0), 1 => Just(-1.0f32), 1 => Just(300.0)];
    (
        (part(30.0), part(30.0)),
        part(180.0),
        part(50.0),
        (scale(), scale()),
    )
        .prop_map(|((x, y), degrees, slant, (wide, high))| {
            Transform::new()
                .translate(x, y)
                .rotate(degrees)
                .skew(slant, 0.0)
                .scale_xy(wide, high)
                .around(MIDDLE)
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn nested_transforms_repainted_in_pieces_match_a_full_repaint(
        maps in prop::collection::vec((any_map(), 0..SCENES.len(), any::<bool>()), 1..4),
        scale in prop::sample::select(vec![1.0f32, 1.25, 1.5, 2.0]),
        tile in (9usize..60, 9usize..60),
    ) {
        setup();
        let mut list = DisplayList::new();
        for (map, scene, clips) in &maps {
            list.push_transform(*map);
            list.push_offset(Point { x: 3.3, y: -2.7 });
            if *clips {
                let clip = Rect::new(10.0, 10.0, 120.0, 100.0);
                list.push_rounded_clip(clip, Corners::all(9.0));
            } else {
                list.push_group(0.7);
            }
            SCENES[*scene](&mut list);
        }
        for (_, _, clips) in maps.iter().rev() {
            if *clips { list.pop_clip() } else { list.pop_group() }
            list.pop_offset();
            list.pop_transform();
        }
        list.finish();
        prop_assert!(list.items().iter().any(|item| matches!(item, DisplayItem::Op(_))));
        check_tiles(&list, scale, tile);
    }
}
