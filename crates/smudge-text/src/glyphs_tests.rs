//! Behavior tests for converting a layout into glyph runs.

use crate::layout::TextLayout;
use crate::style::TextStyle;
use crate::system::TextSystem;
use smudge_core::geometry::{Color, Point};

/// Installs a bundled-only system, so the runs carry the bundled fonts and no
/// layout depends on the fonts installed on the machine.
fn setup() {
    TextSystem::bundled_only().install();
}

#[test]
fn runs_carry_the_bundled_font_bytes() {
    setup();

    let layout = TextLayout::new("Hand", &TextStyle::default(), None);
    let runs = layout.glyph_runs_at(Point { x: 0.0, y: 0.0 }, Color::BLACK);

    assert!(!runs.is_empty(), "text with letters shapes to a run");
    assert!(
        runs.iter().all(|run| run.font.id == runs[0].font.id),
        "one style of text shapes to one font"
    );
    #[cfg(feature = "bundled-fonts")]
    assert_eq!(
        runs[0].font.data.as_ref().as_ref(),
        crate::fonts::SANS_REGULAR,
        "the default style resolves to the bundled sans face"
    );
}

#[test]
fn positions_are_absolute_and_follow_the_origin() {
    setup();

    let layout = TextLayout::new("Ay", &TextStyle::default(), None);
    let at_origin = layout.glyph_runs_at(Point { x: 0.0, y: 0.0 }, Color::BLACK);
    let moved = layout.glyph_runs_at(Point { x: 30.5, y: 12.25 }, Color::BLACK);

    let mut origin_glyphs = at_origin.into_iter().flat_map(|run| run.glyphs);
    for run in moved {
        for glyph in run.glyphs {
            let local = origin_glyphs.next().expect("both conversions see the text");
            assert_eq!(glyph.id, local.id);
            assert_eq!(glyph.x, local.x + 30.5);
            assert_eq!(glyph.y, local.y + 12.25);
        }
    }
}

#[test]
fn glyphs_claim_ink_and_whitespace_does_not() {
    setup();

    let text = TextLayout::new("Ay", &TextStyle::default(), None);
    let runs: Vec<_> = text.glyph_runs_at(Point { x: 5.0, y: 20.0 }, Color::BLACK);
    assert!(!runs.is_empty());
    for run in runs {
        assert!(
            !run.ink_bounds.is_empty(),
            "letters have outlines, so the run claims ink"
        );
    }

    let spaces = TextLayout::new("   ", &TextStyle::default(), None);
    for run in spaces.glyph_runs_at(Point { x: 5.0, y: 20.0 }, Color::BLACK) {
        assert!(
            run.ink_bounds.is_empty(),
            "a space has no outline, so the run claims no ink"
        );
    }
}

/// Collects the points of a glyph outline, control points included, in font
/// coordinates scaled to the size it was drawn at, where y grows up.
#[derive(Default)]
struct Points(Vec<(f32, f32)>);

impl skrifa::outline::OutlinePen for Points {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push((x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push((x, y));
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.extend([(cx0, cy0), (x, y)]);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.extend([(cx0, cy0), (cx1, cy1), (x, y)]);
    }
    fn close(&mut self) {}
}

#[test]
fn a_slanted_bold_run_claims_the_ink_of_its_widened_sheared_outlines() {
    use crate::layout::{RichLayout, SpanFont};
    use skrifa::MetadataProvider;
    use skrifa::instance::{LocationRef, Size};
    use skrifa::outline::DrawSettings;
    use smudge_core::paint::EMBOLDEN_MITER_LIMIT;

    setup();
    let text = "Wolf jumped |/{}";
    let mono = TextStyle {
        family: parley::FontFamily::named("Noto Sans Mono"),
        ..TextStyle::default()
    };
    let font = SpanFont {
        weight: Some(parley::FontWeight::BOLD),
        italic: Some(true),
        monospace: false,
        underline: false,
        size: None,
        inline_box: None,
        inline_descent: 0.0,
    };
    let layout = RichLayout::new(
        text,
        &mono,
        &[(0..text.len(), font)],
        None,
        Default::default(),
    );
    let (runs, _) = crate::glyphs::rich_glyph_runs(&layout, Point { x: 10.0, y: 10.0 }, &[]);

    assert!(!runs.is_empty());
    for run in &runs {
        assert!(run.embolden > 0.0, "the mono has no bold face");
        assert_eq!(run.skew, 14.0, "the mono has no italic face");
        let face = skrifa::FontRef::from_index(run.font.data.as_ref().as_ref(), run.font.index)
            .expect("the run's font parses");
        let outlines = face.outline_glyphs();
        let slope = run.skew.to_radians().tan();
        let reach = run.embolden * EMBOLDEN_MITER_LIMIT;
        for glyph in &run.glyphs {
            let mut points = Points::default();
            if let Some(outline) = outlines.get(skrifa::GlyphId::new(glyph.id)) {
                outline
                    .draw(
                        DrawSettings::unhinted(Size::new(run.size), LocationRef::default()),
                        &mut points,
                    )
                    .expect("the outline draws");
            }
            for (x, y) in points.0 {
                for (dx, dy) in [
                    (-reach, -reach),
                    (-reach, reach),
                    (reach, -reach),
                    (reach, reach),
                ] {
                    let (x, y) = (x + dx, y + dy);
                    let at = Point {
                        x: glyph.x + x + y * slope,
                        y: glyph.y - y,
                    };
                    let bounds = run.ink_bounds;
                    assert!(
                        at.x >= bounds.x0
                            && at.x <= bounds.x1
                            && at.y >= bounds.y0
                            && at.y <= bounds.y1,
                        "glyph {} reaches {at:?} outside the claimed {bounds:?}",
                        glyph.id
                    );
                }
            }
        }
    }
}

/// Returns the box around the outlines of `run`, drawn at its own size and
/// instance.
fn drawn_box(run: &smudge_core::paint::GlyphRun) -> smudge_core::geometry::Rect {
    use skrifa::MetadataProvider;
    use skrifa::instance::{LocationRef, Size};
    use skrifa::outline::DrawSettings;

    let face = skrifa::FontRef::from_index(run.font.data.as_ref().as_ref(), run.font.index)
        .expect("the run's font parses");
    let location = super::location(&run.coords);
    let settings = || DrawSettings::unhinted(Size::new(run.size), LocationRef::new(&location));
    let mut ink = smudge_core::geometry::Rect::default();
    for glyph in &run.glyphs {
        let mut points = Points::default();
        if let Some(outline) = face.outline_glyphs().get(skrifa::GlyphId::new(glyph.id)) {
            outline
                .draw(settings(), &mut points)
                .expect("the outline draws");
        }
        let across = points.0.iter().map(|point| glyph.x + point.0);
        let down = points.0.iter().map(|point| glyph.y - point.1);
        ink = ink.union(smudge_core::geometry::Rect::new(
            across.clone().fold(f32::MAX, f32::min),
            down.clone().fold(f32::MAX, f32::min),
            across.fold(f32::MIN, f32::max),
            down.fold(f32::MIN, f32::max),
        ));
    }
    ink
}

#[test]
fn ink_follows_the_size_and_the_weight_of_text_painted_before() {
    setup();
    TextSystem::with(|system| system.register_font(smudge_test::VARIABLE_FONT))
        .expect("the test font is a font");

    let mut widths = Vec::new();
    for (size, weight) in [
        (16.0, 400.0),
        (64.0, 400.0),
        (64.0, 900.0),
        (64.0, 100.0),
        (16.0, 900.0),
        (16.0, 400.0),
    ] {
        let style = TextStyle {
            family: parley::FontFamily::named(smudge_test::VARIABLE_FAMILY),
            weight: parley::FontWeight::new(weight),
            size,
            ..TextStyle::default()
        };
        let layout = TextLayout::new("m", &style, None);
        let runs = layout.glyph_runs_at(Point { x: 10.0, y: 10.0 }, Color::BLACK);
        assert_eq!(runs.len(), 1);
        let (claimed, drawn) = (runs[0].ink_bounds, drawn_box(&runs[0]));
        for (claimed, drawn) in [
            (claimed.x0, drawn.x0 - 1.0),
            (claimed.y0, drawn.y0 - 1.0),
            (claimed.x1, drawn.x1 + 1.0),
            (claimed.y1, drawn.y1 + 1.0),
        ] {
            assert!(
                (claimed - drawn).abs() < 0.05,
                "{size} at {weight} claims {claimed} and not {drawn}"
            );
        }
        widths.push(drawn.x1 - drawn.x0);
    }
    assert!(
        widths[2] > widths[3] + 1.0,
        "the weight changes the outline"
    );
}

#[test]
fn ink_of_color_glyphs_follows_the_size_when_they_are_painted_again() {
    for (font, family) in [
        (smudge_test::COLR_FONT, smudge_test::COLR_FAMILY),
        (smudge_test::CBDT_FONT, smudge_test::CBDT_FAMILY),
    ] {
        setup();
        TextSystem::with(|system| system.register_font(font)).expect("the test font is a font");
        let heights = [20.0, 20.0, 60.0].map(|size| {
            let style = TextStyle {
                family: parley::FontFamily::named(family),
                size,
                ..TextStyle::default()
            };
            let layout = TextLayout::new("\u{1f600}", &style, None);
            let runs = layout.glyph_runs_at(Point { x: 0.0, y: 0.0 }, Color::BLACK);
            runs[0].ink_bounds.y1 - runs[0].ink_bounds.y0 - 2.0
        });
        assert!(heights[0] > 10.0, "{family} claims {heights:?}");
        assert_eq!(heights[0], heights[1], "{family}");
        assert!(
            (heights[2] - 3.0 * heights[0]).abs() < 0.05,
            "{family} claims {heights:?}"
        );
    }
}

#[test]
fn glyph_extents_do_not_pile_up_while_a_weight_animates() {
    let font = parley::FontData::new(smudge_test::VARIABLE_FONT.to_vec().into(), 0);
    let extent = super::GlyphExtent {
        outline: None,
        colored: false,
    };
    let mut kept = super::Extents::default();
    for weight in 0..5000 {
        kept.with(
            &font,
            &[weight],
            || 0.0,
            |instance| instance.glyphs.extend((0..30).map(|glyph| (glyph, extent))),
        );
        let instances = kept.faces.values().flat_map(|face| face.values());
        let glyphs: usize = instances.map(|instance| instance.glyphs.len()).sum();
        assert!(glyphs <= super::EXTENTS_MOST + 30, "{glyphs} are kept");
    }
}

/// A link span of the whole `text`.
fn link_span(text: &str) -> crate::rich_text::Span {
    use std::rc::Rc;

    crate::rich_text::Span {
        text: String::from(text),
        style: crate::rich_text::SpanStyle {
            link: Some(Rc::new(|| {})),
            ..Default::default()
        },
        image: None,
    }
}

/// A wrapped paragraph's link underline ends before the whitespace the line
/// hangs past its end edge, and every run underlines something.
#[test]
fn a_link_span_underlines_its_runs_before_the_hanging_whitespace() {
    setup();

    let span = link_span("the quick brown fox jumps over the lazy dog");
    let style = TextStyle::default();
    let fonts = vec![(
        0..span.text.len(),
        crate::layout::SpanFont {
            underline: true,
            ..Default::default()
        },
    )];
    let width =
        crate::layout::RichLayout::new(&span.text, &style, &fonts, None, Default::default())
            .size()
            .width;
    let layout = crate::layout::RichLayout::new(
        &span.text,
        &style,
        &fonts,
        Some(width / 2.0),
        Default::default(),
    );
    let origin = Point { x: 3.0, y: 4.0 };

    let (runs, underlines) = super::rich_glyph_runs(&layout, origin, &[]);

    assert!(!runs.is_empty(), "the link span paints glyphs");
    assert!(
        !underlines.is_empty(),
        "a link span underlines the runs it covers"
    );
    assert!(
        underlines.iter().all(|(rect, _)| rect.width() > 0.0),
        "a whitespace-only run leaves no underline"
    );
    let line = layout.layout.lines().next().unwrap();
    let metrics = line.metrics();
    assert!(
        metrics.hanging_advance > 0.0,
        "the first line ends the wrap in whitespace"
    );
    let first_line_y0 = underlines[0].0.y0;
    let widest = underlines
        .iter()
        .filter(|(rect, _)| rect.y0 == first_line_y0)
        .map(|(rect, _)| rect.x1)
        .fold(f32::MIN, f32::max);
    assert!(
        (widest - origin.x - (metrics.advance - metrics.hanging_advance)).abs() < 0.01,
        "the first line's underline ends before the hanging whitespace: {widest}"
    );
}

#[test]
fn only_png_headers_that_expand_to_rgba_can_supply_reveal_bounds() {
    use skrifa::GlyphId;
    use skrifa::bitmap::{BitmapData, BitmapFormat, BitmapStrikes};

    let face = skrifa::FontRef::new(smudge_test::MONO_STRIKES_FONT).unwrap();
    let strikes = BitmapStrikes::with_format(&face, BitmapFormat::Sbix).unwrap();
    let bitmap = strikes.get(0).unwrap().get(GlyphId::new(4)).unwrap();
    let BitmapData::Png(png) = bitmap.data else {
        panic!("the sbix fixture contains a PNG");
    };
    let mut header = png[..33].to_vec();
    let usable = |header: &[u8]| {
        super::usable_bitmap(
            BitmapFormat::Sbix,
            &skrifa::bitmap::BitmapGlyph {
                data: BitmapData::Png(header),
                ..bitmap
            },
        )
    };
    for (depth, kind) in [
        (1, 3),
        (2, 3),
        (4, 3),
        (8, 3),
        (8, 2),
        (16, 2),
        (8, 6),
        (16, 6),
    ] {
        header[24..29].copy_from_slice(&[depth, kind, 0, 0, 1]);
        assert!(usable(&header), "depth {depth}, color type {kind}");
    }
    let rejected = [
        [8, 0, 0, 0, 0],
        [8, 4, 0, 0, 0],
        [8, 5, 0, 0, 0],
        [16, 3, 0, 0, 0],
        [4, 2, 0, 0, 0],
        [4, 6, 0, 0, 0],
        [8, 6, 1, 0, 0],
        [8, 6, 0, 1, 0],
        [8, 6, 0, 0, 2],
    ];
    for fields in rejected {
        header[24..29].copy_from_slice(&fields);
        assert!(!usable(&header), "unsupported IHDR fields {fields:?}");
    }
    header[24..29].copy_from_slice(&[8, 6, 0, 0, 0]);
    assert!(!usable(&header[..32]), "truncated IHDR");
}

#[test]
fn transformed_color_fills_follow_the_outline_and_active_clip() {
    use skrifa::color::{Brush, ColorGlyphFormat, ColorPainter, Transform};
    use skrifa::instance::LocationRef;
    use skrifa::raw::types::BoundingBox;
    use skrifa::{GlyphId, MetadataProvider};
    use smudge_core::geometry::Rect;

    let face = skrifa::FontRef::new(smudge_test::COLR_FONT).unwrap();
    let outlines = face.outline_glyphs();
    let location = LocationRef::default();
    let square = GlyphId::new(19);
    let color = face
        .color_glyphs()
        .get_with_format(square, ColorGlyphFormat::ColrV1)
        .unwrap();
    let mut ink = super::ColorInk::new(&outlines, location, 0.125, 0.5);
    ink.push_transform(Transform {
        dy: 100.0,
        ..Default::default()
    });
    ink.push_transform(Transform::from_elements([0.0, 1.0, -1.0, 0.0, 0.0, 0.0]));
    color.paint(location, &mut ink).unwrap();

    let rotated = Rect::new(
        (-819.0 + 101.0) / 8.0,
        202.0 / 8.0,
        510.5 / 8.0,
        1021.0 / 8.0,
    );
    assert_eq!(ink.bounds, rotated);
    ink.pop_transform();
    ink.pop_transform();

    ink.push_clip_box(BoundingBox {
        x_min: 500.0,
        y_min: 0.0,
        x_max: 700.0,
        y_max: 50.0,
    });
    ink.fill_glyph(
        square,
        Some(Transform {
            dy: 4000.0,
            ..Default::default()
        }),
        Brush::Solid {
            palette_index: 0,
            alpha: 1.0,
        },
    );
    ink.pop_clip();
    assert_eq!(
        ink.bounds,
        rotated.union(Rect::new(62.5, 0.0, 725.0 / 8.0, 6.25))
    );
}

#[test]
fn nested_rectangular_clips_reveal_only_the_enclosed_part_of_an_outline() {
    use skrifa::color::{Brush, ColorPainter, Transform};
    use skrifa::raw::types::BoundingBox;
    use skrifa::{GlyphId, MetadataProvider};
    use smudge_core::geometry::Rect;

    let face = skrifa::FontRef::new(smudge_test::COLR_FONT).unwrap();
    let outlines = face.outline_glyphs();
    for right in [350.0, 400.0] {
        let mut ink = super::ColorInk::new(&outlines, Default::default(), 1.0, 0.0);
        ink.push_clip_glyph(GlyphId::new(19));
        ink.push_clip_box(BoundingBox {
            x_min: 300.0,
            y_min: 100.0,
            x_max: right,
            y_max: 200.0,
        });
        ink.push_transform(Transform::from_elements([
            -1.0, 1.0, 1.0, 1.0, 450.0, 100.0,
        ]));
        ink.push_clip_box(BoundingBox {
            x_min: 0.0,
            y_min: 0.0,
            x_max: 100.0,
            y_max: 100.0,
        });
        ink.fill(Brush::Solid {
            palette_index: 0,
            alpha: 1.0,
        });
        let expected = if right == 350.0 {
            Rect::default()
        } else {
            Rect::new(350.0, 150.0, 400.0, 200.0)
        };
        assert_eq!(ink.bounds, expected);
    }
}
