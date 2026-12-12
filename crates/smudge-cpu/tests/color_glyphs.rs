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

// The mixed CBDT/EBDT fixture has a left-hand L at 16 ppem and a right-hand
// L at 32 ppem, both for a heart with no outline and a star with an outline.
fn monochrome_scene(font: FontBlob, id: u32, size: f32, color: Color) -> DisplayList {
    let mut list = DisplayList::new();
    list.push_op(PaintOp::Glyphs(Arc::new(GlyphRun {
        font,
        size,
        color,
        glyphs: vec![PositionedGlyph {
            id,
            x: 6.0,
            y: 40.0,
        }],
        embolden: 0.0,
        skew: 0.0,
        coords: vec![],
        ink_bounds: Rect::new(0.0, 0.0, 64.0, 64.0),
    })));
    list.finish();
    list
}

fn monochrome_frame<'a>(
    list: &'a DisplayList,
    external: &'a ExternalTable,
    damage: &'a [PixelRect],
    full: bool,
) -> FrameOutput<'a> {
    FrameOutput {
        list,
        externals: external,
        damage,
        full,
        scale: 1.0,
        clear_color: Color::WHITE,
    }
}

const MONO_WHOLE: PixelRect = PixelRect {
    x: 0,
    y: 0,
    width: 64,
    height: 64,
};

fn monochrome_font(id: u64, bytes: Vec<u8>) -> FontBlob {
    FontBlob {
        id,
        index: 0,
        data: Arc::new(bytes),
    }
}

fn mono_pixel(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
    pixels.as_chunks::<4>().0[y * 64 + x]
}

#[test]
fn a_native_mask_draws_in_the_text_color_instead_of_its_outline() {
    let ext = ExternalTable::default();
    let mut cpu = CpuRenderer::new(64, 64);
    let list = monochrome_scene(
        monochrome_font(9260, smudge_test::MONO_STRIKES_FONT.to_vec()),
        3,
        16.0,
        Color::rgb(20, 110, 220),
    );
    cpu.render(&monochrome_frame(&list, &ext, &[MONO_WHOLE], true));
    assert_eq!(
        mono_pixel(cpu.pixels(), 6, 32),
        [20, 110, 220, 255],
        "left leg of the native mask"
    );
    assert_eq!(
        mono_pixel(cpu.pixels(), 11, 32),
        [255; 4],
        "inside the L is empty"
    );
    assert_eq!(
        mono_pixel(cpu.pixels(), 11, 39),
        [20, 110, 220, 255],
        "bottom leg of the native mask"
    );
    insta::assert_binary_snapshot!(".png", cpu.encode_png());
}

#[test]
fn a_non_native_mask_yields_to_the_available_outline() {
    let ext = ExternalTable::default();
    let mut cpu = CpuRenderer::new(64, 64);
    let font = smudge_test::MONO_STRIKES_FONT;
    let outline = smudge_test::set_table_length(font, b"EBLC", 0).expect("test has EBLC");
    let actual = monochrome_scene(monochrome_font(9260, font.to_vec()), 3, 20.0, Color::BLACK);
    let outline = monochrome_scene(monochrome_font(9261, outline), 3, 20.0, Color::BLACK);
    cpu.render(&monochrome_frame(&actual, &ext, &[MONO_WHOLE], true));
    let pixels = cpu.pixels().to_vec();
    assert!(
        pixels.as_chunks::<4>().0.iter().any(|p| p[0] < 32),
        "the outline must draw"
    );
    cpu.render(&monochrome_frame(&outline, &ext, &[MONO_WHOLE], true));
    assert!(
        pixels == cpu.pixels(),
        "a non-native size draws the exact outline"
    );
}

#[test]
fn an_outline_less_glyph_uses_the_nearest_larger_mask_and_repaints_when_tinted() {
    let ext = ExternalTable::default();
    let mut cpu = CpuRenderer::new(64, 64);
    let font = || monochrome_font(9260, smudge_test::MONO_STRIKES_FONT.to_vec());
    let first = monochrome_scene(font(), 2, 20.0, Color::rgb(210, 20, 50));
    let next = monochrome_scene(font(), 2, 20.0, Color::rgb(20, 110, 220));
    cpu.render(&monochrome_frame(&first, &ext, &[MONO_WHOLE], true));
    let first = cpu.pixels().to_vec();
    // The larger right-hand mask shrinks to 15 pixels, starting at x=6.
    assert_eq!(
        mono_pixel(&first, 20, 28),
        [210, 20, 50, 255],
        "right leg of the larger strike"
    );
    assert_eq!(mono_pixel(&first, 7, 28), [255; 4]);
    let damage = [PixelRect {
        x: 4,
        y: 22,
        width: 20,
        height: 20,
    }];
    cpu.render(&monochrome_frame(&next, &ext, &damage, false));
    let changed = cpu.pixels().to_vec();
    assert_eq!(mono_pixel(&changed, 20, 28), [20, 110, 220, 255]);
    cpu.render(&monochrome_frame(&next, &ext, &[MONO_WHOLE], true));
    assert!(
        changed == cpu.pixels(),
        "partial tinted repaint matches a full repaint"
    );
}

#[test]
fn a_shaped_bitmap_only_glyph_claims_ink_even_beside_a_color_bitmap_table() {
    let mut system = TextSystem::bundled_only();
    system
        .register_font(smudge_test::MONO_STRIKES_FONT)
        .expect("the mixed bitmap test font registers");
    system.install();
    let glyphs = runs(
        "Smudge Monochrome Test",
        "\u{2764}",
        20.0,
        Point { x: 6.0, y: 6.0 },
        Color::BLACK,
    );
    let [run] = glyphs.as_slice() else {
        panic!("the mixed font shapes one run");
    };
    assert_eq!(
        run.font.data.as_ref().as_ref(),
        smudge_test::MONO_STRIKES_FONT
    );
    assert_eq!(run.glyphs[0].id, 2);
    assert!(
        run.ink_bounds.width() >= 15.0 && run.ink_bounds.height() >= 15.0,
        "layout damage covers the bitmap-only glyph's resized strike"
    );
}

#[test]
fn an_asymmetric_mask_scales_the_horizontal_bearing_and_coverage_separately() {
    let ext = ExternalTable::default();
    let mut cpu = CpuRenderer::new(64, 64);
    let list = monochrome_scene(
        monochrome_font(9260, smudge_test::MONO_STRIKES_FONT.to_vec()),
        2,
        48.0,
        Color::BLACK,
    );
    cpu.render(&monochrome_frame(&list, &ext, &[MONO_WHOLE], true));
    assert_eq!(
        mono_pixel(cpu.pixels(), 25, 20),
        [0, 0, 0, 255],
        "right leg in its horizontal ppem"
    );
    assert_eq!(mono_pixel(cpu.pixels(), 26, 20), [255; 4]);
}

#[test]
fn an_outline_wins_when_the_size_is_only_near_the_native_mask_size() {
    let ext = ExternalTable::default();
    let mut cpu = CpuRenderer::new(64, 64);
    let font = smudge_test::MONO_STRIKES_FONT;
    let outline = smudge_test::set_table_length(font, b"EBLC", 0).expect("test has EBLC");
    let fixture = || monochrome_font(9260, font.to_vec());
    let native = monochrome_scene(fixture(), 3, 16.0, Color::BLACK);
    cpu.render(&monochrome_frame(&native, &ext, &[MONO_WHOLE], true));
    for size in [16.004, 48.0] {
        let actual = monochrome_scene(fixture(), 3, size, Color::BLACK);
        cpu.render(&monochrome_frame(&actual, &ext, &[MONO_WHOLE], true));
        let pixels = cpu.pixels().to_vec();
        let control = monochrome_scene(
            monochrome_font(9261, outline.clone()),
            3,
            size,
            Color::BLACK,
        );
        cpu.render(&monochrome_frame(&control, &ext, &[MONO_WHOLE], true));
        assert!(
            pixels == cpu.pixels(),
            "an outline wins at the non-native size {size}"
        );
    }
}

#[test]
fn a_cbdt_color_strike_beats_a_mask_when_sbix_has_no_matching_glyph() {
    let ext = ExternalTable::default();
    let mut cpu = CpuRenderer::new(64, 64);
    let list = monochrome_scene(
        monochrome_font(9260, smudge_test::MONO_STRIKES_FONT.to_vec()),
        1,
        16.0,
        Color::BLACK,
    );
    cpu.render(&monochrome_frame(&list, &ext, &[MONO_WHOLE], true));
    assert_eq!(
        mono_pixel(cpu.pixels(), 6, 32),
        [20, 190, 70, 255],
        "CBDT color wins over the mask"
    );
}

#[test]
fn a_mask_exact_in_both_axes_wins_when_two_strikes_share_vertical_ppem() {
    let ext = ExternalTable::default();
    let mut cpu = CpuRenderer::new(64, 64);
    let list = monochrome_scene(
        monochrome_font(9260, smudge_test::MONO_STRIKES_FONT.to_vec()),
        2,
        16.0,
        Color::BLACK,
    );
    cpu.render(&monochrome_frame(&list, &ext, &[MONO_WHOLE], true));
    assert_eq!(
        mono_pixel(cpu.pixels(), 6, 32),
        [0, 0, 0, 255],
        "the exact left-hand strike wins over the earlier right-hand strike"
    );
}

#[test]
fn an_unreadable_outline_does_not_hide_the_only_usable_mask() {
    let bytes = smudge_test::MONO_STRIKES_FONT;
    let head = smudge_test::table(bytes, b"head").expect("test font has head");
    let locations = smudge_test::table(bytes, b"loca").expect("test font has loca");
    let glyphs = smudge_test::table(bytes, b"glyf").expect("test font has glyf");
    let at = if head[50..52] == [0, 0] {
        usize::from(u16::from_be_bytes(
            locations[6..8].try_into().expect("short offset"),
        )) * 2
    } else {
        u32::from_be_bytes(locations[12..16].try_into().expect("long offset")) as usize
    };
    let at = at + (glyphs.as_ptr() as usize - bytes.as_ptr() as usize);
    let mut broken = bytes.to_vec();
    // Keep the star's valid header bounds but replace its outline with a
    // composite referencing a nonexistent subglyph.
    broken[at..at + 2].copy_from_slice(&[0xff, 0xff]);
    broken[at + 10..at + 18].copy_from_slice(&[0, 3, 0xff, 0xfe, 0, 0, 0, 0]);
    let ext = ExternalTable::default();
    let mut cpu = CpuRenderer::new(64, 64);
    let list = monochrome_scene(monochrome_font(9262, broken), 3, 20.0, Color::BLACK);
    cpu.render(&monochrome_frame(&list, &ext, &[MONO_WHOLE], true));
    assert_eq!(
        mono_pixel(cpu.pixels(), 20, 28),
        [0, 0, 0, 255],
        "an unreadable outline yields to the mask"
    );
}

#[test]
fn two_sizes_in_the_same_raster_bin_can_choose_different_mask_strikes() {
    let ext = ExternalTable::default();
    let mut cpu = CpuRenderer::new(64, 64);
    let font = || monochrome_font(9260, smudge_test::MONO_STRIKES_FONT.to_vec());
    let lower = monochrome_scene(font(), 2, 15.996, Color::BLACK);
    let higher = monochrome_scene(font(), 2, 16.004, Color::BLACK);
    cpu.render(&monochrome_frame(&lower, &ext, &[MONO_WHOLE], true));
    let lower = cpu.pixels().to_vec();
    cpu.render(&monochrome_frame(&higher, &ext, &[MONO_WHOLE], true));
    assert!(
        lower != cpu.pixels(),
        "requesting just above the strike chooses a larger strike"
    );
    assert_eq!(
        mono_pixel(&lower, 6, 32),
        [0, 0, 0, 255],
        "the smaller request uses the 16 ppem left-hand mask"
    );
    assert_eq!(
        mono_pixel(cpu.pixels(), 6, 32),
        [255; 4],
        "the larger request uses the 32 ppem right-hand mask"
    );
}
