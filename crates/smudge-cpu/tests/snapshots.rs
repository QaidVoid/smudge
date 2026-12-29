//! Pixel snapshots of scenes the CPU renderer draws.
//!
//! The scenes cover the parts of the renderer that a single pixel probe cannot
//! describe: rounded corners, a border that follows them, the hard edge a clip
//! leaves, and the anti-aliased ink of glyphs. One scene is rendered at a whole
//! scale and one at a fractional scale, where every logical coordinate lands
//! between pixels.

use std::sync::Arc;

use insta::assert_binary_snapshot;
use smudge_core::app::FrameOutput;
use smudge_core::brush::Gradient;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::paint::{DisplayItem, DisplayList, ExternalTable, PaintOp};
use smudge_core::style::Edges;
use smudge_cpu::CpuRenderer;
use smudge_test::drawn::glyph_ops;
use smudge_text::{FontFamily, FontWeight, TextLayout, TextStyle, TextSystem};

/// The scene size in logical pixels.
const SCENE: Rect = Rect {
    x0: 0.0,
    y0: 0.0,
    x1: 48.0,
    y1: 32.0,
};

/// A rounded background, a bordered panel on top of it, and a rounded fill that
/// overflows the clip around it.
fn scene() -> DisplayList {
    let mut list = DisplayList::new();
    list.push_op(PaintOp::FillRect {
        rect: SCENE,
        radius: Corners::all(8.0),
        brush: Color::rgb(245, 245, 245).into(),
    });
    let panel = Rect::new(4.0, 4.0, 44.0, 28.0);
    list.push_op(PaintOp::FillRect {
        rect: panel,
        radius: Corners::all(5.0),
        brush: Color::rgb(60, 120, 210).into(),
    });
    list.push_op(PaintOp::StrokeRect {
        rect: panel,
        radius: Corners::all(5.0),
        width: 2.0,
        brush: Color::rgb(20, 40, 80).into(),
    });
    list.push_clip(Rect::new(10.0, 10.0, 34.0, 22.0));
    list.push_op(PaintOp::FillRect {
        rect: Rect::new(12.0, 12.0, 50.0, 28.0),
        radius: Corners::all(4.0),
        brush: Color::rgb(250, 190, 60).into(),
    });
    list.pop_clip();
    list.finish();
    list
}

/// Renders the scene into a fresh renderer and returns its PNG encoding.
fn render(width: u32, height: u32, scale: f32) -> Vec<u8> {
    let mut renderer = CpuRenderer::new(width, height);
    let list = scene();
    let damage = [PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    }];
    renderer.render(&FrameOutput {
        externals: &ExternalTable::default(),
        list: &list,
        damage: &damage,
        full: true,
        clear_color: Color::WHITE,
        scale,
    });
    renderer.encode_png()
}

#[test]
fn rounded_scene_at_scale_one() {
    assert_binary_snapshot!(".png", render(48, 32, 1.0));
}

#[test]
fn rounded_scene_at_scale_one_and_a_half() {
    assert_binary_snapshot!(".png", render(72, 48, 1.5));
}

/// A rounded card on a dark backdrop with a full-bleed child inside a rounded
/// clip of the same shape, so the corners show the card's own anti-aliased
/// edge over the backdrop rather than the child's square corners.
fn rounded_clip_scene() -> DisplayList {
    let mut list = DisplayList::new();
    list.push_op(PaintOp::FillRect {
        rect: SCENE,
        radius: Corners::ZERO,
        brush: Color::rgb(40, 40, 60).into(),
    });
    let card = Rect::new(4.0, 4.0, 44.0, 28.0);
    let radii = Corners {
        top_left: 10.0,
        top_right: 4.0,
        bottom_right: 10.0,
        bottom_left: 0.0,
    };
    list.push_op(PaintOp::FillRect {
        rect: card,
        radius: radii,
        brush: Color::rgb(245, 245, 245).into(),
    });
    list.push_rounded_clip(card, radii);
    list.push_op(PaintOp::FillRect {
        rect: Rect::new(0.0, 0.0, 48.0, 32.0),
        radius: Corners::ZERO,
        brush: Color::rgb(220, 60, 40).into(),
    });
    list.pop_clip();
    list.finish();
    list
}

#[test]
fn a_rounded_clip_cuts_a_full_bleed_child_at_scale_one() {
    let list = rounded_clip_scene();
    assert_binary_snapshot!(".png", render_list(&list, 48, 32, 1.0));
}

#[test]
fn a_rounded_clip_cuts_a_full_bleed_child_at_scale_one_and_a_half() {
    let list = rounded_clip_scene();
    assert_binary_snapshot!(".png", render_list(&list, 72, 48, 1.5));
}

/// A gradient image stretched over a small rounded rect, and a translucent
/// one over another, at twice the scale, so bilinear sampling, premultiplied
/// blending and rounded-rect coverage are all in the snapshot.
fn image_scene() -> DisplayList {
    let mut list = DisplayList::new();
    list.push_op(PaintOp::Image {
        tint: None,
        rect: Rect::new(4.0, 4.0, 26.0, 22.0),
        radius: Corners::all(6.0),
        image: gradient_image(16, 12),
    });
    list.push_op(PaintOp::Image {
        tint: None,
        rect: Rect::new(14.0, 12.0, 24.0, 26.0),
        radius: Corners::all(3.0),
        image: gradient_image(4, 4),
    });
    list.finish();
    list
}

/// A diagonal gradient with a translucent band, so sampling and
/// premultiplied blending both have something to interpolate.
fn gradient_image(width: u32, height: u32) -> smudge_core::image::Image {
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let alpha: u32 = if y % 3 == 0 { 128 } else { 255 };
            let red = (x * 255) / (width - 1).max(1);
            let green = (y * 255) / (height - 1).max(1);
            let premultiply = |channel: u32| ((channel * alpha + 127) / 255) as u8;
            pixels.push(premultiply(red));
            pixels.push(premultiply(green));
            pixels.push(premultiply(90));
            pixels.push(alpha as u8);
        }
    }
    smudge_core::image::Image::from_premultiplied_rgba(width, height, pixels)
        .expect("the gradient fills the buffer")
}

/// Renders `list` into a fresh renderer with full-surface damage.
fn render_list(list: &DisplayList, width: u32, height: u32, scale: f32) -> Vec<u8> {
    let mut renderer = CpuRenderer::new(width, height);
    let damage = [PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    }];
    renderer.render(&FrameOutput {
        externals: &ExternalTable::default(),
        list,
        damage: &damage,
        full: true,
        clear_color: Color::WHITE,
        scale,
    });
    renderer.encode_png()
}

#[test]
fn rounded_image_at_scale_one() {
    let list = image_scene();
    assert_binary_snapshot!(".png", render_list(&list, 32, 32, 1.0));
}

#[test]
fn rounded_image_at_scale_two() {
    let list = image_scene();
    assert_binary_snapshot!(".png", render_list(&list, 64, 64, 2.0));
}

/// An image whose rect is smaller than its pixel size, so sampling skips
/// source pixels instead of stretching across them.
#[test]
fn downsampled_image_at_scale_one() {
    let mut list = DisplayList::new();
    list.push_op(PaintOp::Image {
        tint: None,
        rect: Rect::new(4.0, 4.0, 12.0, 10.0),
        radius: Corners::all(3.0),
        image: gradient_image(16, 12),
    });
    list.finish();
    assert_binary_snapshot!(".png", render_list(&list, 16, 14, 1.0));
}

/// A white background with a line of black text on it.
///
/// The glyphs come from the bundled font, so the ink is the same on every
/// machine.
fn text_scene() -> DisplayList {
    TextSystem::bundled_only().install();
    let style = TextStyle::default();
    let layout = TextLayout::new("Wgx", &style, None);

    let mut list = DisplayList::new();
    list.push_op(PaintOp::FillRect {
        rect: SCENE,
        radius: Corners::ZERO,
        brush: Color::WHITE.into(),
    });
    list.extend_ops(&glyph_ops(
        layout.paint_runs(),
        Point { x: 4.0, y: 4.0 },
        Color::BLACK,
    ));
    list.finish();
    list
}

/// Renders the text scene into a fresh renderer, checks the ink it left, and
/// returns the PNG encoding of the surface.
///
/// The checks describe what the text must look like rather than which exact
/// bytes the snapshot holds: dark ink where the glyphs are, pixels of every
/// shade between ink and background where their edges are anti-aliased, and no
/// ink outside the bounds the glyph run claims.
fn render_text(width: u32, height: u32, scale: f32) -> Vec<u8> {
    let list = text_scene();
    let ink = list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(op @ PaintOp::Glyphs { .. }) => Some(op.bounds()),
            _ => None,
        })
        .fold(Rect::default(), Rect::union);
    assert!(!ink.is_empty(), "the text claims ink");
    let (logical_width, logical_height) = (width as f32 / scale, height as f32 / scale);
    assert!(
        ink.x0 >= 0.0 && ink.y0 >= 0.0 && ink.x1 <= logical_width && ink.y1 <= logical_height,
        "the text must fit the surface, so no glyph is cut off: ink {ink:?} on a \
         {logical_width} by {logical_height} surface"
    );

    let mut renderer = CpuRenderer::new(width, height);
    let damage = [PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    }];
    renderer.render(&FrameOutput {
        externals: &ExternalTable::default(),
        list: &list,
        damage: &damage,
        full: true,
        clear_color: Color::WHITE,
        scale,
    });

    let (pixels, _) = renderer.pixels().as_chunks::<4>();
    let claimed = PixelRect::from_logical(ink, scale, width, height)
        .expect("the ink sits inside the surface");
    let (mut dark, mut middle) = (0u32, 0u32);
    for (index, pixel) in pixels.iter().enumerate() {
        let &[red, green, blue, _] = pixel;
        let luminance = (u32::from(red) + u32::from(green) + u32::from(blue)) / 3;
        match luminance {
            0..=63 => dark += 1,
            64..=191 => middle += 1,
            _ => {}
        }
        if luminance <= 191 {
            let x = (index as u32 % width) as i64;
            let y = (index as u32 / width) as i64;
            let inside = x >= i64::from(claimed.x)
                && y >= i64::from(claimed.y)
                && x < i64::from(claimed.x + claimed.width)
                && y < i64::from(claimed.y + claimed.height);
            assert!(
                inside,
                "ink at ({x}, {y}) lies outside the bounds the run claims"
            );
        }
    }
    assert!(
        dark >= 20,
        "a line of glyphs must leave dark ink, found {dark} dark pixels"
    );
    assert!(
        middle >= 10,
        "anti-aliased glyph edges must leave pixels between ink and \
         background, found {middle}"
    );

    renderer.encode_png()
}

#[test]
fn text_at_scale_one() {
    assert_binary_snapshot!(".png", render_text(48, 32, 1.0));
}

#[test]
fn text_at_scale_two() {
    assert_binary_snapshot!(".png", render_text(96, 64, 2.0));
}

/// A colored backdrop with two overlapping squares drawn as one group at
/// half opacity, so the overlap shows only the upper square.
fn group_scene() -> DisplayList {
    let mut list = DisplayList::new();
    list.push_op(PaintOp::FillRect {
        rect: SCENE,
        radius: Corners::all(0.0),
        brush: Color::rgb(40, 120, 200).into(),
    });
    list.push_group(0.5);
    list.push_op(PaintOp::FillRect {
        rect: Rect::new(6.0, 6.0, 28.0, 26.0),
        radius: Corners::all(4.0),
        brush: Color::rgb(230, 60, 60).into(),
    });
    list.push_op(PaintOp::FillRect {
        rect: Rect::new(18.0, 10.0, 42.0, 28.0),
        radius: Corners::all(4.0),
        brush: Color::rgb(250, 220, 60).into(),
    });
    list.pop_group();
    list.finish();
    list
}

#[test]
fn a_group_at_half_opacity_over_a_colored_backdrop() {
    assert_binary_snapshot!(".png", render_list(&group_scene(), 48, 32, 1.0));
}

#[test]
fn nested_groups_multiply_their_opacities() {
    let mut list = DisplayList::new();
    list.push_op(PaintOp::FillRect {
        rect: SCENE,
        radius: Corners::all(0.0),
        brush: Color::rgb(245, 245, 245).into(),
    });
    list.push_group(0.8);
    list.push_op(PaintOp::FillRect {
        rect: Rect::new(4.0, 4.0, 44.0, 28.0),
        radius: Corners::all(6.0),
        brush: Color::rgb(40, 40, 40).into(),
    });
    list.push_group(0.5);
    list.push_op(PaintOp::FillRect {
        rect: Rect::new(12.0, 8.0, 36.0, 24.0),
        radius: Corners::all(4.0),
        brush: Color::rgb(60, 200, 120).into(),
    });
    list.pop_group();
    list.pop_group();
    list.finish();
    assert_binary_snapshot!(".png", render_list(&list, 48, 32, 1.0));
}

#[test]
fn a_group_repainted_through_part_of_it_matches_a_full_repaint() {
    let list = group_scene();
    let full = {
        let mut renderer = CpuRenderer::new(48, 32);
        let damage = [PixelRect {
            x: 0,
            y: 0,
            width: 48,
            height: 32,
        }];
        renderer.render(&FrameOutput {
            externals: &ExternalTable::default(),
            list: &list,
            damage: &damage,
            full: true,
            clear_color: Color::WHITE,
            scale: 1.0,
        });
        renderer.pixels().to_vec()
    };
    let mut renderer = CpuRenderer::new(48, 32);
    let mut blank = DisplayList::new();
    blank.finish();
    let everything = [PixelRect {
        x: 0,
        y: 0,
        width: 48,
        height: 32,
    }];
    renderer.render(&FrameOutput {
        externals: &ExternalTable::default(),
        list: &blank,
        damage: &everything,
        full: true,
        clear_color: Color::WHITE,
        scale: 1.0,
    });
    // The damage cuts through both squares of the group, so the group draws
    // into a layer that covers only part of it.
    let part = PixelRect {
        x: 15,
        y: 12,
        width: 20,
        height: 9,
    };
    renderer.render(&FrameOutput {
        externals: &ExternalTable::default(),
        list: &list,
        damage: &[part],
        full: false,
        clear_color: Color::WHITE,
        scale: 1.0,
    });
    let damaged = renderer.pixels();
    for y in part.y..part.y + part.height {
        let start = ((y * 48 + part.x) * 4) as usize;
        let end = start + part.width as usize * 4;
        assert_eq!(&damaged[start..end], &full[start..end], "row {y}");
    }
}

/// The weights the variable font scene draws its three lines at.
const VARIABLE_WEIGHTS: [f32; 3] = [300.0, 500.0, 800.0];

/// The height of each line of the variable font scene, in pixels at scale
/// one.
const VARIABLE_LINE: f32 = 24.0;

/// Renders one line of the test variable font at each of
/// [`VARIABLE_WEIGHTS`], black on white, and returns the variation
/// coordinates of each line's runs with the PNG encoding of the surface and
/// how many dark pixels each line left.
fn render_variable_weights() -> (Vec<Vec<i16>>, Vec<u8>, Vec<u32>) {
    TextSystem::bundled_only().install();
    TextSystem::with(|system| system.register_font(smudge_test::VARIABLE_FONT))
        .expect("the test font is a font");
    let mut list = DisplayList::new();
    list.push_op(PaintOp::FillRect {
        rect: Rect::new(0.0, 0.0, 64.0, 72.0),
        radius: Corners::ZERO,
        brush: Color::WHITE.into(),
    });
    let mut coords = Vec::new();
    for (line, weight) in VARIABLE_WEIGHTS.into_iter().enumerate() {
        let style = TextStyle {
            family: FontFamily::named(smudge_test::VARIABLE_FAMILY),
            weight: FontWeight::new(weight),
            ..TextStyle::default()
        };
        let layout = TextLayout::new("Wgx", &style, None);
        let origin = Point {
            x: 4.0,
            y: 2.0 + line as f32 * VARIABLE_LINE,
        };
        let runs = layout.paint_runs();
        for run in &runs {
            assert_eq!(run.embolden, 0.0, "the weight axis draws the weight");
            coords.push(run.coords.clone());
        }
        list.extend_ops(&glyph_ops(runs, origin, Color::BLACK));
    }
    list.finish();

    let (width, height) = (64, 72);
    let mut renderer = CpuRenderer::new(width, height);
    let damage = [PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    }];
    renderer.render(&FrameOutput {
        externals: &ExternalTable::default(),
        list: &list,
        damage: &damage,
        full: true,
        clear_color: Color::WHITE,
        scale: 1.0,
    });
    let (pixels, _) = renderer.pixels().as_chunks::<4>();
    let mut dark = vec![0u32; VARIABLE_WEIGHTS.len()];
    for (index, &[red, green, blue, _]) in pixels.iter().enumerate() {
        let luminance = (u32::from(red) + u32::from(green) + u32::from(blue)) / 3;
        let line = (index as u32 / width) as usize / VARIABLE_LINE as usize;
        if luminance <= 63
            && let Some(count) = dark.get_mut(line)
        {
            *count += 1;
        }
    }
    (coords, renderer.encode_png(), dark)
}

#[test]
fn a_variable_font_draws_at_the_weight_the_text_asks_for() {
    let (coords, png, dark) = render_variable_weights();
    assert_eq!(coords.len(), VARIABLE_WEIGHTS.len());
    assert!(
        coords.iter().all(|coords| !coords.is_empty()),
        "every line names an instance off the default: {coords:?}"
    );
    assert!(
        coords[0] != coords[1] && coords[1] != coords[2],
        "each weight is its own instance: {coords:?}"
    );
    assert!(
        dark[0] < dark[1] && dark[1] < dark[2],
        "a heavier weight leaves more dark ink, found {dark:?}"
    );
    assert_binary_snapshot!(".png", png);
}

/// The color the border scenes draw their borders in.
const BORDER: Color = Color::rgb(30, 60, 140);

/// Renders a white surface of 48 by 40 pixels with one border of `widths`
/// on the rectangle from (4, 4) to (44, 36), rounded by `radius`, and
/// returns the renderer that drew it.
fn render_border(widths: Edges<f32>, radius: f32) -> CpuRenderer {
    let mut list = DisplayList::new();
    list.push_op(PaintOp::StrokeSides {
        rect: Rect::new(4.0, 4.0, 44.0, 36.0),
        radius: Corners::all(radius),
        widths,
        brush: BORDER.into(),
    });
    list.finish();
    let (width, height) = (48, 40);
    let mut renderer = CpuRenderer::new(width, height);
    renderer.render(&FrameOutput {
        externals: &ExternalTable::default(),
        list: &list,
        damage: &[PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        }],
        full: true,
        clear_color: Color::WHITE,
        scale: 1.0,
    });
    renderer
}

/// The pixel at `(x, y)` of a 48 pixel wide surface, without its alpha.
fn rgb_at(renderer: &CpuRenderer, x: usize, y: usize) -> [u8; 3] {
    let start = (y * 48 + x) * 4;
    let pixel = &renderer.pixels()[start..start + 3];
    [pixel[0], pixel[1], pixel[2]]
}

/// The border color without its alpha.
const BORDER_RGB: [u8; 3] = [30, 60, 140];

/// White without its alpha.
const WHITE_RGB: [u8; 3] = [255, 255, 255];

#[test]
fn a_bottom_border_alone_draws_one_band_along_the_bottom() {
    let renderer = render_border(
        Edges {
            top: 0.0,
            right: 0.0,
            bottom: 3.0,
            left: 0.0,
        },
        0.0,
    );
    for x in [4, 24, 43] {
        for y in 33..36 {
            assert_eq!(
                rgb_at(&renderer, x, y),
                BORDER_RGB,
                "the band at ({x}, {y})"
            );
        }
        assert_eq!(rgb_at(&renderer, x, 32), WHITE_RGB, "above the band at {x}");
        assert_eq!(rgb_at(&renderer, x, 4), WHITE_RGB, "no top border at {x}");
    }
    assert_eq!(rgb_at(&renderer, 4, 20), WHITE_RGB, "no left border");
    assert_eq!(rgb_at(&renderer, 43, 20), WHITE_RGB, "no right border");
    assert_binary_snapshot!(".png", renderer.encode_png());
}

#[test]
fn four_border_widths_each_draw_their_side_inside_rounded_corners() {
    let renderer = render_border(
        Edges {
            top: 1.0,
            right: 2.0,
            bottom: 4.0,
            left: 6.0,
        },
        8.0,
    );
    let (mid_x, mid_y) = (24, 20);
    assert_eq!(rgb_at(&renderer, mid_x, 4), BORDER_RGB, "the top band");
    assert_eq!(rgb_at(&renderer, mid_x, 5), WHITE_RGB, "one pixel of top");
    assert_eq!(rgb_at(&renderer, 42, mid_y), BORDER_RGB, "the right band");
    assert_eq!(
        rgb_at(&renderer, 41, mid_y),
        WHITE_RGB,
        "two pixels of right"
    );
    assert_eq!(rgb_at(&renderer, mid_x, 32), BORDER_RGB, "the bottom band");
    assert_eq!(
        rgb_at(&renderer, mid_x, 31),
        WHITE_RGB,
        "four pixels of bottom"
    );
    assert_eq!(rgb_at(&renderer, 9, mid_y), BORDER_RGB, "the left band");
    assert_eq!(
        rgb_at(&renderer, 10, mid_y),
        WHITE_RGB,
        "six pixels of left"
    );
    assert_eq!(
        rgb_at(&renderer, 4, 4),
        WHITE_RGB,
        "the rounded corner leaves its outer pixel unpainted"
    );
    assert_binary_snapshot!(".png", renderer.encode_png());
}

/// Renders a list holding one border into a 64 by 40 surface, whole, and
/// returns its pixels.
fn border_pixels(list: &DisplayList, damage: Option<PixelRect>) -> Vec<u8> {
    let (width, height) = (64, 40);
    let everything = PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let mut renderer = CpuRenderer::new(width, height);
    let mut blank = DisplayList::new();
    blank.finish();
    renderer.render(&FrameOutput {
        externals: &ExternalTable::default(),
        list: if damage.is_some() { &blank } else { list },
        damage: &[everything],
        full: true,
        clear_color: Color::WHITE,
        scale: 1.0,
    });
    if let Some(part) = damage {
        renderer.render(&FrameOutput {
            externals: &ExternalTable::default(),
            list,
            damage: &[part],
            full: false,
            clear_color: Color::WHITE,
            scale: 1.0,
        });
    }
    renderer.pixels().to_vec()
}

#[test]
fn a_border_of_unequal_sides_repainted_from_any_column_matches_a_full_repaint() {
    let borders = [
        (
            Rect::new(2.0, 0.5, 20.25, 21.25),
            5.0,
            Edges {
                top: 0.0,
                right: 2.75,
                bottom: 5.0,
                left: 0.0,
            },
        ),
        (
            Rect::new(5.0, 1.5, 47.5, 28.25),
            25.5,
            Edges {
                top: 0.25,
                right: 0.0,
                bottom: 2.5,
                left: 0.0,
            },
        ),
        (
            Rect::new(4.0, 4.0, 44.0, 24.0),
            10.0,
            Edges {
                top: 0.0,
                right: 0.0,
                bottom: 4.0,
                left: 0.0,
            },
        ),
        (
            Rect::new(2.0, 2.0, 42.0, 22.0),
            10.0,
            Edges {
                top: 0.0,
                right: 0.0,
                bottom: 15.0,
                left: 0.0,
            },
        ),
    ];
    for (rect, radius, widths) in borders {
        let mut list = DisplayList::new();
        list.push_op(PaintOp::StrokeSides {
            rect,
            radius: Corners::all(radius),
            widths,
            brush: BORDER.into(),
        });
        list.finish();
        let full = border_pixels(&list, None);
        for x in 0..48 {
            let part = PixelRect {
                x,
                y: 0,
                width: 64 - x,
                height: 40,
            };
            let damaged = border_pixels(&list, Some(part));
            for y in 0..40 {
                let row =
                    |pixels: &[u8]| pixels[(y * 64 + x as usize) * 4..(y + 1) * 64 * 4].to_vec();
                assert_eq!(
                    row(&damaged),
                    row(&full),
                    "{rect:?} rounded {radius} with {widths:?}, row {y} repainted from column {x}"
                );
            }
        }
    }
}

#[test]
fn a_pill_with_a_bottom_border_leaves_its_top_corners_blank() {
    let mut list = DisplayList::new();
    list.push_op(PaintOp::StrokeSides {
        rect: Rect::new(4.0, 4.0, 44.0, 24.0),
        radius: Corners::all(10.0),
        widths: Edges {
            top: 0.0,
            right: 0.0,
            bottom: 4.0,
            left: 0.0,
        },
        brush: BORDER.into(),
    });
    list.finish();
    let pixels = border_pixels(&list, None);
    let (pixels, _) = pixels.as_chunks::<4>();
    for y in 4..12 {
        for x in 4..44 {
            let [red, ..] = pixels[y * 64 + x];
            assert_eq!(red, 255, "ink at ({x}, {y}), above the bottom border");
        }
    }
}

/// Fills by both rules, strokes with every join and cap, a dashed circle, an
/// arc, and quadratic and cubic curves.
fn path_scene() -> DisplayList {
    use smudge_core::path::{Dash, FillRule, LineCap, LineJoin, Path, PathPaint, Stroke};

    let point = |x: f32, y: f32| Point { x, y };
    let mut list = DisplayList::new();
    let mut push = |paint: PathPaint| list.push_op(PaintOp::Path(Arc::new(paint)));
    let star = |cx: f32, cy: f32| {
        Path::polygon((0..5).map(|index| {
            let angle =
                -std::f32::consts::FRAC_PI_2 + index as f32 * 4.0 * std::f32::consts::PI / 5.0;
            point(cx + 14.0 * angle.cos(), cy + 14.0 * angle.sin())
        }))
    };
    push(PathPaint::filled(
        star(18.0, 18.0),
        Color::rgb(230, 160, 40),
    ));
    push(
        PathPaint::filled(star(52.0, 18.0), Color::rgb(60, 140, 220))
            .with_fill_rule(FillRule::EvenOdd)
            .with_stroke(Stroke::new(1.5, Color::rgb(20, 40, 80))),
    );
    for (index, join) in [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel]
        .into_iter()
        .enumerate()
    {
        let x = 74.0 + index as f32 * 16.0;
        push(PathPaint::stroked(
            Path::polyline([point(x, 30.0), point(x + 6.0, 8.0), point(x + 12.0, 30.0)]),
            Stroke::new(4.0, Color::rgb(40, 40, 40)).with_join(join),
        ));
    }
    for (index, cap) in [LineCap::Butt, LineCap::Round, LineCap::Square]
        .into_iter()
        .enumerate()
    {
        let y = 44.0 + index as f32 * 10.0;
        push(PathPaint::stroked(
            Path::line(point(10.0, y), point(40.0, y)),
            Stroke::new(6.0, Color::rgb(200, 60, 60)).with_cap(cap),
        ));
    }
    push(PathPaint::stroked(
        Path::circle(point(66.0, 56.0), 14.0),
        Stroke::new(2.0, Color::rgb(40, 150, 90)).with_dash(Dash::new([6.0, 3.0])),
    ));
    push(PathPaint::stroked(
        Path::new().arc(point(102.0, 56.0), point(14.0, 10.0), 0.0, 4.0),
        Stroke::new(3.0, Color::rgb(130, 70, 190)).with_cap(LineCap::Round),
    ));
    push(PathPaint::stroked(
        Path::new()
            .move_to(point(4.0, 76.0))
            .quad_to(point(30.0, 60.0), point(56.0, 76.0))
            .cubic_to(point(70.0, 90.0), point(90.0, 60.0), point(124.0, 76.0)),
        Stroke::new(2.0, Color::rgb(30, 110, 200)),
    ));
    list.finish();
    list
}

/// Blurred lines beside the same ones without a blur, over a filled shape.
fn glow_scene() -> DisplayList {
    use smudge_core::path::{LineCap, LineJoin, Path, PathPaint, Stroke};

    let mut list = DisplayList::new();
    let mut push = |paint: PathPaint| list.push_op(PaintOp::Path(Arc::new(paint)));
    let point = |x: f32, y: f32| Point { x, y };
    let blue = Color::rgb(40, 110, 230);
    for (index, blur) in [0.0, 2.0, 6.0, 16.0].into_iter().enumerate() {
        let x = 32.0 * index as f32;
        let beat = [
            (4.0, 24.0),
            (12.0, 24.0),
            (16.0, 8.0),
            (20.0, 34.0),
            (28.0, 24.0),
        ];
        let stroke = Stroke::new(3.0, blue)
            .with_join(LineJoin::Round)
            .with_cap(LineCap::Round)
            .with_blur(blur);
        let beat = Path::polyline(beat.map(|(across, y)| point(x + across, y)));
        push(PathPaint::stroked(beat, stroke));
        let circle = Path::circle(point(x + 16.0, 58.0), 7.0);
        let ring = Stroke::new(3.0, Color::rgba(220, 70, 40, 200)).with_blur(blur);
        push(PathPaint::filled(circle, Color::rgb(250, 210, 90)).with_stroke(ring));
    }
    list.finish();
    list
}

#[test]
fn glows_at_scale_one() {
    assert_binary_snapshot!(".png", render_list(&glow_scene(), 128, 80, 1.0));
}

#[test]
fn glows_at_scale_two() {
    assert_binary_snapshot!(".png", render_list(&glow_scene(), 256, 160, 2.0));
}

#[test]
fn paths_at_scale_one() {
    assert_binary_snapshot!(".png", render_list(&path_scene(), 128, 84, 1.0));
}

#[test]
fn paths_at_scale_one_and_a_half() {
    assert_binary_snapshot!(".png", render_list(&path_scene(), 192, 126, 1.5));
}

fn gradient_scene() -> DisplayList {
    let mut list = DisplayList::new();
    for paint in smudge_test::gradients::gradients() {
        list.push_op(PaintOp::Path(Arc::new(paint)));
    }
    list.finish();
    list
}

#[test]
fn gradients_at_scale_one() {
    assert_binary_snapshot!(".png", render_list(&gradient_scene(), 200, 150, 1.0));
}

#[test]
fn gradients_at_scale_two() {
    assert_binary_snapshot!(".png", render_list(&gradient_scene(), 400, 300, 2.0));
}

fn gradient_box_scene() -> DisplayList {
    let mut list = DisplayList::new();
    list.extend_ops(&smudge_test::gradients::boxes());
    list.finish();
    list
}

#[test]
fn gradients_in_boxes_at_scale_one() {
    assert_binary_snapshot!(".png", render_list(&gradient_box_scene(), 200, 90, 1.0));
}

#[test]
fn gradients_in_boxes_at_scale_one_and_a_half() {
    assert_binary_snapshot!(".png", render_list(&gradient_box_scene(), 300, 135, 1.5));
}

#[test]
fn gradients_in_text_run_on_from_line_to_line() {
    TextSystem::bundled_only().install();
    let layout = TextLayout::new("Wide\nwords", &TextStyle::default(), None);
    let (red, blue) = (Color::rgb(230, 40, 50), Color::rgb(40, 90, 230));
    let gradient = Gradient::linear(Point { x: 4.0, y: 0.0 }, Point { x: 44.0, y: 0.0 });
    let gradient = gradient.with_stop(0.0, red).with_stop(1.0, blue);
    let mut list = DisplayList::new();
    let origin = Point { x: 4.0, y: 4.0 };
    list.extend_ops(&glyph_ops(layout.paint_runs(), origin, gradient));
    list.finish();
    assert_binary_snapshot!(".png", render_list(&list, 100, 90, 2.0));
}

/// Renders a rounded card with a shadow in a window that shows what is behind it.
fn render_card(card: Color, shadow: Color, scale: f32) -> CpuRenderer {
    let mut list = DisplayList::new();
    let rect = Rect::new(10.0, 8.0, 38.0, 22.0);
    list.push_op(PaintOp::Shadow {
        rect: Rect::new(10.0, 10.0, 38.0, 24.0),
        radius: 6.0,
        blur: 5.0,
        color: shadow,
    });
    list.push_op(PaintOp::FillRect {
        rect,
        radius: Corners::all(6.0),
        brush: card.into(),
    });
    list.finish();
    let width = (SCENE.width() * scale) as u32;
    let height = (SCENE.height() * scale) as u32;
    let mut renderer = CpuRenderer::new(width, height);
    renderer.render(&FrameOutput {
        externals: &ExternalTable::default(),
        list: &list,
        damage: &[PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        }],
        full: true,
        clear_color: Color::TRANSPARENT,
        scale,
    });
    renderer
}

#[test]
fn a_card_with_a_shadow_on_a_transparent_window() {
    let themes = [
        ("light", Color::rgb(250, 250, 252), Color::rgba(0, 0, 0, 90)),
        ("dark", Color::rgb(36, 38, 44), Color::rgba(0, 0, 0, 170)),
    ];
    for (theme, card, shadow) in themes {
        for scale in [1.0, 1.5] {
            let renderer = render_card(card, shadow, scale);
            let width = (SCENE.width() * scale) as usize;
            let alpha = |x: f32, y: f32| {
                let at = (y * scale) as usize * width + (x * scale) as usize;
                renderer.pixels()[at * 4 + 3]
            };
            assert_eq!(alpha(24.0, 15.0), 255, "the card is opaque");
            assert_eq!(alpha(0.0, 0.0), 0, "nothing is in the corner");
            let below = alpha(24.0, 24.0);
            assert!(below > 0 && below < shadow.a, "{below} below the card");
            let name = format!("card_{theme}_{scale}.png").replace(".5", "_5");
            assert_binary_snapshot!(&name, renderer.encode_png());
        }
    }
}
