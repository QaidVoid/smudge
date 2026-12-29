//! Damage equivalence of content under rounded clips.
//!
//! A child that changes under a rounded clip is repainted from damage that
//! covers only part of a corner, serially and across parallel bands whose
//! edges cut through corners, and the surface must equal a full repaint byte
//! for byte.

use std::sync::Arc;

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};
use smudge_core::path::{Path, PathPaint};
use smudge_cpu::CpuRenderer;

/// The surface width in physical pixels.
const WIDTH: u32 = 1024;

/// The surface height in physical pixels.
const HEIGHT: u32 = 640;

/// The physical pixels per logical pixel, so clip edges and corners fall
/// between pixels.
const SCALE: f32 = 1.25;

/// A card whose rounded clip holds a full-bleed child of `color`, a group, a
/// path, and a nested rounded clip under an offset.
///
/// The card's top corners span physical rows 125 to 175 and its bottom ones
/// rows 450 to 500, across the band edges at rows 160 and 480 that four
/// workers split a full-height damage at.
fn scene(color: Color) -> DisplayList {
    let mut list = DisplayList::new();
    list.push_op(fill(
        Rect::new(0.0, 0.0, 819.2, 512.0),
        Color::rgb(30, 30, 50),
    ));
    let card = Rect::new(40.3, 100.0, 700.1, 400.0);
    let radii = Corners {
        top_left: 40.0,
        top_right: 33.3,
        bottom_right: 40.0,
        bottom_left: 12.5,
    };
    list.push_op(PaintOp::FillRect {
        rect: card,
        radius: radii,
        brush: Color::rgb(245, 245, 245).into(),
    });
    list.push_rounded_clip(card, radii);
    list.push_op(fill(Rect::new(0.0, 0.0, 819.2, 512.0), color));
    list.push_group(0.6);
    list.push_op(PaintOp::Path(Arc::new(PathPaint::filled(
        Path::polygon([
            Point { x: 20.0, y: 90.0 },
            Point { x: 400.0, y: 120.0 },
            Point { x: 90.0, y: 420.0 },
        ]),
        Color::rgba(20, 120, 220, 200),
    ))));
    list.pop_group();
    list.push_offset(Point { x: 3.7, y: -2.2 });
    list.push_rounded_clip(Rect::new(500.0, 300.0, 720.0, 420.0), Corners::all(30.0));
    list.push_op(fill(
        Rect::new(480.0, 280.0, 760.0, 440.0),
        Color::rgba(0, 180, 90, 220),
    ));
    list.pop_clip();
    list.pop_offset();
    list.pop_clip();
    list.finish();
    list
}

/// A filled rectangle with square corners.
fn fill(rect: Rect, color: Color) -> PaintOp {
    PaintOp::FillRect {
        rect,
        radius: Corners::ZERO,
        brush: color.into(),
    }
}

/// Renders `list` over `damage` with at most `workers` threads and returns
/// how many drew.
fn render(
    renderer: &mut CpuRenderer,
    list: &DisplayList,
    damage: &[PixelRect],
    workers: usize,
) -> usize {
    renderer.render_with_workers(
        &FrameOutput {
            list,
            externals: &ExternalTable::default(),
            damage,
            full: false,
            clear_color: Color::WHITE,
            scale: SCALE,
        },
        workers,
    )
}

/// The whole surface.
const SURFACE: PixelRect = PixelRect {
    x: 0,
    y: 0,
    width: WIDTH,
    height: HEIGHT,
};

/// Changes the child under the clips and repaints `damage` with at most
/// `workers` threads. Asserts that every damaged pixel equals a full serial
/// repaint of the new list and every other pixel a full repaint of the old
/// one, and returns how many threads drew the damage.
fn repaint_matches_full(damage: &[PixelRect], workers: usize) -> usize {
    let before = scene(Color::rgb(220, 60, 40));
    let after = scene(Color::rgb(40, 200, 120));
    let mut damaged = CpuRenderer::new(WIDTH, HEIGHT);
    render(&mut damaged, &before, &[SURFACE], 1);
    let drew = render(&mut damaged, &after, damage, workers);
    let mut old = CpuRenderer::new(WIDTH, HEIGHT);
    render(&mut old, &before, &[SURFACE], 1);
    let mut new = CpuRenderer::new(WIDTH, HEIGHT);
    render(&mut new, &after, &[SURFACE], 1);
    let width = WIDTH as usize;
    let differs = (0..width * HEIGHT as usize)
        .map(|index| ((index % width) as u32, (index / width) as u32))
        .find(|&(x, y)| {
            let inside = damage.iter().any(|rect| {
                (rect.x..rect.x + rect.width).contains(&x)
                    && (rect.y..rect.y + rect.height).contains(&y)
            });
            let expected = if inside { &new } else { &old };
            let at = (y as usize * width + x as usize) * 4;
            damaged.pixels()[at..at + 4] != expected.pixels()[at..at + 4]
        });
    assert_eq!(differs, None, "damage {damage:?} on {workers} workers");
    drew
}

#[test]
fn damage_over_part_of_a_corner_matches_a_full_repaint() {
    let damage = [
        PixelRect {
            x: 50,
            y: 125,
            width: 30,
            height: 17,
        },
        PixelRect {
            x: 66,
            y: 140,
            width: 50,
            height: 50,
        },
        PixelRect {
            x: 840,
            y: 470,
            width: 41,
            height: 60,
        },
        PixelRect {
            x: 860,
            y: 126,
            width: 9,
            height: 9,
        },
    ];
    assert_eq!(repaint_matches_full(&damage, 1), 1);
    for rect in damage {
        repaint_matches_full(&[rect], 1);
    }
}

#[test]
fn bands_that_split_a_corner_match_a_full_repaint() {
    let damage = PixelRect {
        x: 0,
        y: 150,
        width: WIDTH,
        height: 490,
    };
    assert!(
        repaint_matches_full(&[damage], 4) > 1,
        "the damage is drawn in bands"
    );
    assert!(repaint_matches_full(&[SURFACE], 4) > 1);
}

#[test]
fn a_rounded_clip_hides_the_child_outside_its_corners() {
    let mut renderer = CpuRenderer::new(WIDTH, HEIGHT);
    render(
        &mut renderer,
        &scene(Color::rgb(220, 60, 40)),
        &[SURFACE],
        1,
    );
    let pixel = |x: u32, y: u32| {
        let at = (y * WIDTH + x) as usize * 4;
        renderer.pixels()[at..at + 4].to_vec()
    };
    assert_eq!(pixel(52, 127), [30, 30, 50, 255], "outside the curve");
    assert_eq!(pixel(400, 300), [220, 60, 40, 255], "inside the clip");
}

/// Renders `list` on a fresh 40 by 40 surface at scale one and returns the
/// pixel at `x`, `y`.
fn small_pixel(list: &DisplayList, x: u32, y: u32) -> [u8; 4] {
    let mut renderer = CpuRenderer::new(40, 40);
    let whole = PixelRect {
        x: 0,
        y: 0,
        width: 40,
        height: 40,
    };
    renderer.render(&FrameOutput {
        list,
        externals: &ExternalTable::default(),
        damage: &[whole],
        full: true,
        clear_color: Color::WHITE,
        scale: 1.0,
    });
    let at = (y * 40 + x) as usize * 4;
    renderer.pixels()[at..at + 4]
        .try_into()
        .expect("a pixel is four bytes")
}

/// A black square inside a rounded clip of radius `outer` holding one of
/// radius `inner`, both on the same 40 by 40 rectangle.
fn nested(outer: f32, inner: f32) -> DisplayList {
    let mut list = DisplayList::new();
    let rect = Rect::new(0.0, 0.0, 40.0, 40.0);
    list.push_rounded_clip(rect, Corners::all(outer));
    list.push_rounded_clip(rect, Corners::all(inner));
    list.push_op(fill(rect, Color::BLACK));
    list.pop_clip();
    list.pop_clip();
    list.finish();
    list
}

#[test]
fn a_rounded_clip_inside_another_keeps_the_outer_corners() {
    assert_eq!(
        small_pixel(&nested(20.0, 1.0), 3, 3),
        [255; 4],
        "outside the outer curve, beside the inner corner"
    );
    assert_eq!(
        small_pixel(&nested(20.0, 10.0), 6, 1),
        [255; 4],
        "outside the outer curve, inside the inner corner"
    );
    assert_eq!(small_pixel(&nested(20.0, 10.0), 20, 20), [0, 0, 0, 255]);
}

#[test]
fn a_rounded_clip_inside_a_group_blends_at_the_group_opacity() {
    let rect = Rect::new(0.0, 0.0, 40.0, 40.0);
    let mut clipped = DisplayList::new();
    clipped.push_group(0.5);
    clipped.push_rounded_clip(rect, Corners::all(8.0));
    clipped.push_op(fill(rect, Color::BLACK));
    clipped.pop_clip();
    clipped.pop_group();
    clipped.finish();
    let mut rounded = DisplayList::new();
    rounded.push_group(0.5);
    rounded.push_op(PaintOp::FillRect {
        rect,
        radius: Corners::all(8.0),
        brush: Color::BLACK.into(),
    });
    rounded.pop_group();
    rounded.finish();
    assert_eq!(small_pixel(&clipped, 20, 20), [127, 127, 127, 255]);
    assert_eq!(small_pixel(&clipped, 0, 0), [255; 4]);
    assert_eq!(
        small_pixel(&clipped, 2, 2),
        small_pixel(&rounded, 2, 2),
        "a corner pixel blends like a rounded fill in the group"
    );
}
