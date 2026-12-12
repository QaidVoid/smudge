//! Color glyphs on the CPU renderer: damage equivalence, serially and across
//! parallel bands, and fonts whose color tables are corrupt.

use std::sync::Arc;

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, PixelRect, Point, Rect};
use smudge_core::paint::{
    DisplayList, ExternalTable, FontBlob, GlyphRun, PaintOp, PositionedGlyph,
};
use smudge_cpu::CpuRenderer;
use smudge_text::{FontFamily, TextLayout, TextStyle, TextSystem};

/// The surface width in physical pixels, wide enough for parallel bands.
const WIDTH: u32 = 1024;

/// The surface height in physical pixels.
const HEIGHT: u32 = 640;

/// Installs the bundled fonts and both color test fonts.
fn setup() {
    let mut system = TextSystem::bundled_only();
    for font in [smudge_test::COLR_FONT, smudge_test::CBDT_FONT] {
        system.register_font(font).expect("the test font registers");
    }
    system.install();
}

/// The runs `text` lays out in `family` at `size`, at `origin`, in `color`.
fn runs(family: &'static str, text: &str, size: f32, origin: Point, color: Color) -> Vec<GlyphRun> {
    let style = TextStyle {
        family: FontFamily::named(family),
        size,
        ..TextStyle::default()
    };
    TextLayout::new(text, &style, None).glyph_runs_at(origin, color)
}

/// Rows of emoji from both fonts at sizes that shrink and enlarge the
/// bitmaps, at origins between pixels, the star in two text colors, and a
/// slanted row.
fn scene() -> DisplayList {
    let mut list = DisplayList::new();
    let text = "\u{1F600}\u{2764}\u{2B50}\u{E000}\u{1F600}\u{2764}";
    let mut y = 7.3;
    for size in [11.0, 23.5, 64.0, 150.0] {
        let mut x = 5.35;
        for (family, color) in [
            (smudge_test::COLR_FAMILY, Color::rgb(200, 20, 40)),
            (smudge_test::CBDT_FAMILY, Color::BLACK),
            (smudge_test::COLR_FAMILY, Color::rgba(20, 90, 220, 160)),
        ] {
            for run in runs(family, text, size, Point { x, y }, color) {
                list.push_op(PaintOp::Glyphs(Arc::new(run)));
            }
            x += size * 3.2;
        }
        y += size * 1.3;
    }
    for run in runs(
        smudge_test::COLR_FAMILY,
        text,
        40.0,
        Point { x: 400.2, y: 20.6 },
        Color::BLACK,
    ) {
        let slanted = GlyphRun {
            skew: 14.0,
            ink_bounds: Rect::new(380.0, 0.0, 819.0, 120.0),
            ..run
        };
        list.push_op(PaintOp::Glyphs(Arc::new(slanted)));
    }
    list.finish();
    list
}

fn frame<'a>(
    list: &'a DisplayList,
    externals: &'a ExternalTable,
    damage: &'a [PixelRect],
    full: bool,
) -> FrameOutput<'a> {
    FrameOutput {
        list,
        externals,
        damage,
        full,
        clear_color: Color::WHITE,
        scale: 1.25,
    }
}

fn whole() -> PixelRect {
    PixelRect {
        x: 0,
        y: 0,
        width: WIDTH,
        height: HEIGHT,
    }
}

/// Tiles the surface with rectangles of odd sizes, so their edges cut
/// through every glyph.
fn tiles() -> Vec<PixelRect> {
    let (step_x, step_y) = (37, 23);
    let mut tiles = Vec::new();
    for y in (0..HEIGHT).step_by(step_y) {
        for x in (0..WIDTH).step_by(step_x) {
            tiles.push(PixelRect {
                x,
                y,
                width: (step_x as u32).min(WIDTH - x),
                height: (step_y as u32).min(HEIGHT - y),
            });
        }
    }
    tiles
}

#[test]
fn color_glyphs_repainted_in_small_pieces_match_a_full_repaint() {
    setup();
    let list = scene();
    let externals = ExternalTable::default();
    let mut full = CpuRenderer::new(WIDTH, HEIGHT);
    full.render(&frame(&list, &externals, &[whole()], true));

    let mut pieces = CpuRenderer::new(WIDTH, HEIGHT);
    pieces.render(&frame(&DisplayList::new(), &externals, &[whole()], true));
    for tile in tiles() {
        pieces.render(&frame(&list, &externals, &[tile], false));
    }
    assert!(
        full.pixels() == pieces.pixels(),
        "repainting tile by tile changed color glyph pixels"
    );
}

#[test]
fn color_glyphs_drawn_across_parallel_bands_match_a_serial_repaint() {
    setup();
    let list = scene();
    let externals = ExternalTable::default();
    let damage = [PixelRect {
        x: 3,
        y: 5,
        width: WIDTH - 9,
        height: HEIGHT - 11,
    }];
    let mut serial = CpuRenderer::new(WIDTH, HEIGHT);
    assert_eq!(
        serial.render_with_workers(&frame(&list, &externals, &damage, false), 1),
        1
    );
    let mut banded = CpuRenderer::new(WIDTH, HEIGHT);
    assert_eq!(
        banded.render_with_workers(&frame(&list, &externals, &damage, false), 4),
        4,
        "color entries warm like masks, so the frame splits into bands"
    );
    assert!(
        serial.pixels() == banded.pixels(),
        "parallel bands changed color glyph pixels"
    );
}

/// Counts the pixels with one channel at least 80 above another.
fn colored(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|&&[r, g, b, _]| r.max(g).max(b) - r.min(g).min(b) >= 80)
        .count()
}

/// Counts the pixels that are not white.
fn inked(pixels: &[u8]) -> usize {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|&&pixel| pixel != [255; 4])
        .count()
}

/// Every glyph of `font` in rows at 40 pixels, black, with ink bounds that
/// cover the surface.
fn every_glyph(font: Vec<u8>, id: u64) -> DisplayList {
    let face = skrifa::FontRef::new(&font).expect("the table directory still parses");
    let count = skrifa::MetadataProvider::glyph_metrics(
        &face,
        skrifa::instance::Size::new(40.0),
        skrifa::instance::LocationRef::default(),
    )
    .glyph_count();
    glyphs_of(font, id, 0..count)
}

/// The glyphs `ids` of `font` in rows at 40 pixels, black, with ink bounds
/// that cover the surface.
fn glyphs_of(font: Vec<u8>, id: u64, ids: impl Iterator<Item = u32>) -> DisplayList {
    let glyphs = ids
        .zip(0u32..)
        .map(|(id, slot)| PositionedGlyph {
            id,
            x: 4.0 + (slot % 20) as f32 * 48.0,
            y: 44.0 + (slot / 20) as f32 * 48.0,
        })
        .collect();
    let mut list = DisplayList::new();
    list.push_op(PaintOp::Glyphs(Arc::new(GlyphRun {
        font: FontBlob {
            id,
            data: Arc::new(font),
            index: 0,
        },
        size: 40.0,
        color: Color::BLACK,
        glyphs,
        embolden: 0.0,
        skew: 0.0,
        coords: Vec::new(),
        ink_bounds: Rect::new(0.0, 0.0, WIDTH as f32, HEIGHT as f32),
    })));
    list.finish();
    list
}

fn render(list: &DisplayList) -> Vec<u8> {
    let mut renderer = CpuRenderer::new(WIDTH, HEIGHT);
    renderer.render(&frame(list, &ExternalTable::default(), &[whole()], true));
    renderer.pixels().to_vec()
}

#[test]
fn corrupt_colr_and_cpal_tables_draw_outlines_in_the_text_color() {
    let clean = render(&every_glyph(smudge_test::COLR_FONT.to_vec(), u64::MAX));
    assert!(colored(&clean) > 1000, "the clean font draws in color");
    for (index, tag) in [b"COLR", b"CPAL"].into_iter().enumerate() {
        let font = smudge_test::flip_table_bytes(smudge_test::COLR_FONT, tag, 0, 1)
            .expect("the font has the table");
        let pixels = render(&every_glyph(font, u64::MAX - 1 - index as u64));
        assert_eq!(colored(&pixels), 0, "{tag:?} broken leaves no color");
        assert!(inked(&pixels) > 1000, "{tag:?} broken still draws outlines");
    }
}

#[test]
fn a_colrv1_glyph_whose_paint_fails_falls_back_to_its_colrv0_record() {
    let colr = smudge_test::table(smudge_test::COLR_FONT, b"COLR").expect("the font has COLR");
    let layers = u32::from_be_bytes(colr[18..22].try_into().expect("four bytes")) as usize;
    let broken = smudge_test::flip_table_bytes(smudge_test::COLR_FONT, b"COLR", layers + 4, 1)
        .expect("the font has COLR");
    let draw =
        |font: &[u8], glyph: u32, id| render(&glyphs_of(font.to_vec(), id, glyph..glyph + 1));

    let face = draw(smudge_test::COLR_FONT, 1, u64::MAX - 20);
    let heart = draw(smudge_test::COLR_FONT, 2, u64::MAX - 21);
    let star = draw(smudge_test::COLR_FONT, 3, u64::MAX - 22);
    assert!(colored(&face) > 300 && colored(&heart) > 300);
    assert!(heart != star, "the clean heart draws its COLRv1 paint");

    assert_eq!(
        colored(&draw(&broken, 1, u64::MAX - 23)),
        0,
        "the face has no other color form, so it draws its empty outline"
    );
    assert!(
        draw(&broken, 2, u64::MAX - 24) == star,
        "the heart draws its COLRv0 record, the star's layers"
    );
}

#[test]
fn a_corrupt_cbdt_table_draws_the_missing_outlines() {
    let clean = render(&every_glyph(smudge_test::CBDT_FONT.to_vec(), u64::MAX - 10));
    assert!(colored(&clean) > 1000, "the clean font draws in color");
    let broken = [
        smudge_test::break_cbdt_images(smudge_test::CBDT_FONT),
        smudge_test::flip_table_bytes(smudge_test::CBDT_FONT, b"CBDT", 0, 1),
        smudge_test::flip_table_bytes(smudge_test::CBDT_FONT, b"CBLC", 0, 1),
    ];
    for (index, font) in broken.into_iter().enumerate() {
        let font = font.expect("the font has the table");
        let pixels = render(&every_glyph(font, u64::MAX - 11 - index as u64));
        assert_eq!(inked(&pixels), 0, "case {index} draws the empty outlines");
    }
}

#[test]
fn a_bitmap_whose_png_claims_another_size_draws_its_outline() {
    for (index, (width, height)) in [(3000, 3000), (u32::MAX, 1), (1, 1)]
        .into_iter()
        .enumerate()
    {
        let font = smudge_test::resize_cbdt_images(smudge_test::CBDT_FONT, width, height)
            .expect("the font has CBDT");
        let pixels = render(&every_glyph(font, u64::MAX - 40 - index as u64));
        assert_eq!(
            inked(&pixels),
            0,
            "{width} by {height} draws the empty outlines"
        );
    }
}

#[test]
fn scattered_flips_in_color_tables_never_panic() {
    let cases = [
        (smudge_test::COLR_FONT, b"COLR"),
        (smudge_test::COLR_FONT, b"CPAL"),
        (smudge_test::COLR_FONT, b"glyf"),
        (smudge_test::CBDT_FONT, b"CBDT"),
        (smudge_test::CBDT_FONT, b"CBLC"),
    ];
    let colr = smudge_test::table(smudge_test::COLR_FONT, b"COLR").expect("the font has COLR");
    let layers = u32::from_be_bytes(colr[18..22].try_into().expect("four bytes")) as usize;
    let mut id = u64::MAX - 100;
    for font in [smudge_test::COLR_FONT, smudge_test::CBDT_FONT] {
        let font = smudge_test::set_table_length(font, b"head", 8).expect("the font has head");
        render(&every_glyph(font, id));
        id -= 1;
    }
    for (font, tag) in cases {
        let deep = if tag == b"COLR" {
            layers..layers + 64
        } else {
            0..0
        };
        for start in (0..24).chain(deep) {
            for step in [3, 7, 29, 101] {
                let font = smudge_test::flip_table_bytes(font, tag, start, step)
                    .expect("the font has the table");
                render(&every_glyph(font, id));
                id -= 1;
            }
        }
    }
}

// Make the two layers share a silhouette. A fade applied before compositing
// lets the red bottom layer bleed through the blue foreground.
fn overlap_scene(alpha: u8, outer_group: bool) -> DisplayList {
    let mut list = DisplayList::new();
    if outer_group {
        list.push_group(f32::from(alpha) / 255.0);
    }
    list.push_op(PaintOp::Glyphs(Arc::new(GlyphRun {
        font: FontBlob {
            id: 9254,
            index: 0,
            data: Arc::new(smudge_test::COLR_ALPHA_OVERLAP_FONT.to_vec()),
        },
        size: 48.0,
        color: Color::rgba(0, 0, 255, if outer_group { 255 } else { alpha }),
        glyphs: vec![PositionedGlyph {
            id: 2,
            x: 10.0,
            y: 75.0,
        }],
        embolden: 0.0,
        skew: 0.0,
        coords: Vec::new(),
        ink_bounds: Rect::new(0.0, 0.0, 128.0, 128.0),
    })));
    if outer_group {
        list.pop_group();
    }
    list.finish();
    list
}

#[test]
fn a_fading_color_glyph_matches_an_opacity_group_without_bleed_through() {
    let external = ExternalTable::default();
    let whole = [PixelRect {
        x: 0,
        y: 0,
        width: 160,
        height: 160,
    }];
    let mut cpu = CpuRenderer::new(160, 160);
    cpu.render(&frame(&overlap_scene(128, true), &external, &whole, true));
    let expected = cpu.pixels().to_vec();
    let solid =
        expected.as_chunks::<4>().0.iter().any(|&[r, g, b, a]| {
            r.abs_diff(127) <= 1 && g.abs_diff(127) <= 1 && b == 255 && a == 255
        });
    assert!(solid, "the group contains a blue interior at half alpha");
    cpu.render(&frame(&overlap_scene(128, false), &external, &whole, true));
    assert!(
        cpu.pixels() == expected,
        "only the blue top layer is visible in the faded glyph"
    );
}

#[test]
fn animating_the_color_glyph_alpha_matches_a_full_repaint() {
    let external = ExternalTable::default();
    let whole = [PixelRect {
        x: 0,
        y: 0,
        width: 160,
        height: 160,
    }];
    let mut cpu = CpuRenderer::new(160, 160);
    let damage = [PixelRect {
        x: 0,
        y: 0,
        width: 125,
        height: 125,
    }];
    cpu.render(&frame(&overlap_scene(255, false), &external, &whole, true));
    let opaque = cpu.pixels().to_vec();
    let list = overlap_scene(0, false);
    cpu.render(&frame(&list, &external, &damage, false));
    let faded = cpu.pixels().to_vec();
    assert!(
        faded != opaque,
        "the damaged repaint actually fades the glyph"
    );
    assert!(
        faded
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [255; 4]),
        "a zero-alpha glyph leaves no residual palette on damaged pixels"
    );
    cpu.render(&frame(&list, &external, &whole, true));
    assert!(cpu.pixels() == faded, "damage matches a full repaint");
}
