//! Behavior tests for the laid out text block.
//!
//! Every test installs a bundled-only system first, so no layout depends on
//! the fonts installed on the machine running the tests.

use crate::layout::{LineBreaks, LinePlacement, TextLayout, line_width, style_ellipsis};
use crate::style::TextStyle;
use crate::system::TextSystem;
use proptest::prelude::*;
use smudge_core::geometry::{Color, Point, Size};
use smudge_core::style::WritingDirection::RightToLeft;

/// Installs a bundled-only system on this test thread.
fn setup() {
    TextSystem::bundled_only().install();
}

/// Returns the positioned glyphs of every run, in paint order.
fn glyph_positions(layout: &TextLayout) -> Vec<(u32, f32, f32)> {
    let origin = Point { x: 10.0, y: 20.0 };
    let mut positions = Vec::new();
    for run in layout.glyph_runs_at(origin, smudge_core::geometry::Color::BLACK) {
        for glyph in &run.glyphs {
            positions.push((glyph.id, glyph.x, glyph.y));
        }
    }
    positions
}

/// A layout that was broken at one width and re-broken at another must equal
/// a layout that was shaped once and broken straight at the second width.
#[test]
fn rebreaking_at_another_width_matches_a_fresh_layout() {
    setup();
    let style = TextStyle::default();
    let text = "The quick brown fox jumps over the lazy dog and keeps \
                running until the sentence wraps onto several lines.";

    let mut rebroken = TextLayout::new(text, &style, Some(220.0));
    rebroken.rebreak(Some(90.0));
    let fresh = TextLayout::new(text, &style, Some(90.0));

    assert_eq!(rebroken.size(), fresh.size());
    assert_eq!(rebroken.line_count(), fresh.line_count());
    assert_eq!(glyph_positions(&rebroken), glyph_positions(&fresh));
}

/// Re-breaking must also reach max content, the single-line layout, without
/// reshaping.
#[test]
fn rebreaking_at_max_content_matches_a_fresh_layout() {
    setup();
    let style = TextStyle::default();
    let text = "words at several widths";

    let mut rebroken = TextLayout::new(text, &style, Some(40.0));
    rebroken.rebreak(None);
    let fresh = TextLayout::new(text, &style, None);

    assert_eq!(rebroken.size(), fresh.size());
    assert_eq!(rebroken.line_count(), fresh.line_count(), "one line");
    assert_eq!(glyph_positions(&rebroken), glyph_positions(&fresh));
}

/// Any width sequence must leave the layout where shaping once and breaking
/// straight at the last width would have left it.
#[test]
fn any_rebreak_sequence_matches_a_fresh_layout() {
    setup();
    let style = TextStyle::default();
    let text = "several words of text that wrap at every width the engine \
                could offer, some of them narrow and some of them wide";

    proptest!(|(widths in proptest::collection::vec(1.0..300.0f32, 1..6))| {
        let mut rebroken = TextLayout::new(text, &style, None);
        for width in &widths {
            rebroken.rebreak(Some(*width));
        }
        let last = widths[widths.len() - 1];
        let fresh = TextLayout::new(text, &style, Some(last));

        prop_assert_eq!(rebroken.size(), fresh.size());
        prop_assert_eq!(rebroken.line_count(), fresh.line_count());
        prop_assert_eq!(glyph_positions(&rebroken), glyph_positions(&fresh));
    });
}

/// Thai puts no spaces between words, so it can only wrap where the break
/// dictionary finds a word boundary.
#[cfg(feature = "complex-scripts")]
#[test]
fn thai_without_spaces_wraps_between_words() {
    setup();
    let style = TextStyle::default();
    let text = "ภาษาไทยเป็นภาษาที่ไม่มีการเว้นวรรคระหว่างคำ";
    let width = TextLayout::new(text, &style, None).size().width;

    let wrapped = TextLayout::new(text, &style, Some(width / 3.0));

    assert!(wrapped.line_count() > 1);
    assert!(wrapped.size().width <= width / 3.0);
}

/// The glyph identifier the bundled font maps the horizontal ellipsis to.
fn ellipsis_glyph_id() -> u32 {
    let style = TextStyle::default();
    glyph_positions(&TextLayout::new("\u{2026}", &style, None))[0].0
}

/// Truncating to one line ends the line in the ellipsis glyph, fits the
/// width it was cut at, and reports the height of a single line.
#[test]
fn one_line_truncation_ends_in_the_ellipsis_glyph() {
    setup();
    let style = TextStyle::default();
    let text = "the quick brown fox jumps over the lazy dog";
    let mut layout = TextLayout::new(text, &style, Some(120.0));
    assert!(layout.line_count() > 1);
    layout.truncate(text, Some(1), Some(120.0), &style);

    assert_eq!(layout.line_count(), 1);
    assert!(layout.size().width <= 120.0);
    let positions = glyph_positions(&layout);
    assert_eq!(positions.last().unwrap().0, ellipsis_glyph_id());
    assert_eq!(
        layout.size().height,
        TextLayout::new("one line", &style, None).size().height
    );
}

/// The cut keeps the glyphs that fit before the ellipsis rather than the
/// whole line or nothing at all.
///
/// The width leaves room for a whole line of text minus a couple of pixels,
/// so the ellipsis cannot follow the last line's glyphs and the cut has to
/// give some back.
#[test]
fn the_cut_keeps_the_glyphs_that_fit_before_the_ellipsis() {
    setup();
    let style = TextStyle::default();
    let text = "wordthatfits wordthatislong";
    let line_width = TextLayout::new("wordthatfits", &style, None).size().width;
    let width = line_width + 2.0;
    let mut layout = TextLayout::new(text, &style, Some(width));
    assert!(layout.line_count() > 1);
    layout.truncate(text, Some(1), Some(width), &style);

    let positions = glyph_positions(&layout);
    assert!(positions.len() > 1, "some glyphs survive the cut");
    assert!(positions.len() < 13, "not every glyph survives the cut");
    assert_eq!(positions.last().unwrap().0, ellipsis_glyph_id());
    assert!(layout.size().width <= width);
}

/// Truncating a re-broken layout matches truncating a fresh one, so a
/// narrowed capped label pays for the break and the cut, not for shaping.
#[test]
fn rebreaking_then_truncating_matches_a_fresh_truncated_layout() {
    setup();
    let style = TextStyle::default();
    let text = "several words of text that wrap at narrow widths and need a cut";

    let mut rebroken = TextLayout::new(text, &style, Some(250.0));
    rebroken.rebreak(Some(110.0));
    rebroken.truncate(text, Some(2), Some(110.0), &style);
    let mut fresh = TextLayout::new(text, &style, Some(110.0));
    fresh.truncate(text, Some(2), Some(110.0), &style);

    assert_eq!(rebroken.size(), fresh.size());
    assert_eq!(rebroken.line_count(), fresh.line_count());
    assert_eq!(glyph_positions(&rebroken), glyph_positions(&fresh));
}

/// A truncation survives a re-break at another width: the cut is dropped
/// with the lines and a re-applied cut matches a fresh layout again.
#[test]
fn rebreaking_drops_the_cut_and_retruncating_restores_it() {
    setup();
    let style = TextStyle::default();
    let text = "the quick brown fox jumps over the lazy dog";

    let mut cut = TextLayout::new(text, &style, Some(120.0));
    cut.truncate(text, Some(1), Some(120.0), &style);
    cut.rebreak(Some(200.0));
    assert_eq!(cut.line_count(), cut.layout.len(), "the cut is dropped");

    cut.truncate(text, Some(1), Some(200.0), &style);
    let mut fresh = TextLayout::new(text, &style, Some(200.0));
    fresh.truncate(text, Some(1), Some(200.0), &style);
    assert_eq!(cut.size(), fresh.size());
    assert_eq!(glyph_positions(&cut), glyph_positions(&fresh));
}

/// Truncating to four lines reports the height of four lines.
#[test]
fn four_lines_report_four_lines_of_height() {
    setup();
    let style = TextStyle::default();
    let text = "one two three four five six seven eight nine ten eleven twelve";
    let mut layout = TextLayout::new(text, &style, Some(90.0));
    let full = layout.size();
    let lines = layout.line_count();
    assert!(lines >= 5);
    layout.truncate(text, Some(4), Some(90.0), &style);

    let per_line = full.height / lines as f32;
    assert!((layout.size().height - 4.0 * per_line).abs() < 0.01);
    assert!(layout.size().height < full.height);
}

/// A cap of zero keeps no lines: the size is empty and nothing paints,
/// with or without a width to fit.
#[test]
fn a_cap_of_zero_keeps_nothing() {
    setup();
    let style = TextStyle::default();
    let mut layout = TextLayout::new("some text", &style, Some(120.0));
    layout.truncate("some text", Some(0), Some(120.0), &style);
    assert_eq!(layout.line_count(), 0);
    assert_eq!(
        layout.size(),
        Size {
            width: 0.0,
            height: 0.0
        }
    );
    assert!(glyph_positions(&layout).is_empty());

    let mut unbounded = TextLayout::new("some\ntext", &style, None);
    unbounded.truncate("some\ntext", Some(0), None, &style);
    assert_eq!(unbounded.line_count(), 0);
    assert!(glyph_positions(&unbounded).is_empty());
}

/// The cut line's own width reports no more once the cut shortens it, so a
/// first word wider than the offered width fits after truncation.
#[test]
fn the_cut_shortens_an_overflowing_first_word() {
    setup();
    let style = TextStyle::default();
    let word = TextLayout::new("extraordinarily", &style, None)
        .size()
        .width;
    let width = word * 0.6;
    let mut layout = TextLayout::new("extraordinarily wide", &style, Some(width));
    assert!(layout.line_count() > 1);
    layout.truncate("extraordinarily wide", Some(1), Some(width), &style);

    assert!(layout.size().width <= width);
    let positions = glyph_positions(&layout);
    assert_eq!(positions.last().unwrap().0, ellipsis_glyph_id());
}

/// A line that runs in both directions is cut to the width regardless of
/// which run the cut lands in, and the ellipsis closes the line.
#[test]
fn an_embedded_right_to_left_run_still_fits_the_cut() {
    setup();
    let style = TextStyle::default();
    // The Hebrew word splits the line into two runs, so the cut lands in
    // the second run and the ellipsis hangs off it.
    let text = "abc \u{5e9}\u{5dc}\u{5d5}\u{5dd} defgh";
    let width = TextLayout::new("abc \u{5e9}\u{5dc}\u{5d5}\u{5dd}", &style, None)
        .size()
        .width
        + 2.0;
    let mut layout = TextLayout::new(text, &style, Some(width));
    assert!(layout.line_count() > 1);
    layout.truncate(text, Some(1), Some(width), &style);

    assert_eq!(layout.line_count(), 1);
    assert!(layout.size().width <= width);
    let positions = glyph_positions(&layout);
    assert_eq!(positions.last().unwrap().0, ellipsis_glyph_id());
}

/// The cut falls back to a narrower ellipsis when giving glyphs back walks
/// the cut into another run, so a glyph the wider ellipsis displaced comes
/// back when the narrower one fits.
///
/// The font list sends the fi ligature to the second font, so the line has
/// two runs and the cut can cross between them.
#[test]
fn the_cut_recovers_glyphs_the_ellipsis_displaced() {
    setup();
    let style = TextStyle {
        family: parley::FontFamily::Source("Noto Sans Mono, Noto Sans".to_owned().into()),
        size: 14.0,
        ..TextStyle::default()
    };
    let text = "abcdefghi\u{fb01}\nmore";
    let width = 84.5;
    let mut layout = TextLayout::new(text, &style, Some(width));
    assert!(layout.line_count() > 1);
    layout.truncate(text, Some(1), Some(width), &style);

    let positions = glyph_positions(&layout);
    assert_eq!(positions.last().unwrap().0, ellipsis_glyph_id());
    assert!(
        positions.len() >= 10,
        "the kept glyphs survive the cut, found {}",
        positions.len()
    );
    assert!(layout.size().width <= width);
}

/// The rightmost edge of the ink `layout` paints, measured from the
/// layout's left edge.
///
/// Glyphs without ink, such as the whitespace that hangs past a line's end,
/// paint nothing and do not count.
fn painted_extent(layout: &TextLayout) -> f32 {
    use skrifa::MetadataProvider;
    let origin = Point { x: 10.0, y: 20.0 };
    let mut extent = 0.0f32;
    for run in layout.glyph_runs_at(origin, smudge_core::geometry::Color::BLACK) {
        let data: &[u8] = (*run.font.data).as_ref();
        let font = skrifa::FontRef::from_index(data, run.font.index).expect("a valid font");
        let metrics = font.glyph_metrics(
            skrifa::instance::Size::new(run.size),
            skrifa::instance::LocationRef::default(),
        );
        for glyph in &run.glyphs {
            let Some(bounds) = metrics.bounds(skrifa::GlyphId::new(glyph.id)) else {
                continue;
            };
            if bounds.x_max > bounds.x_min {
                extent = extent.max(glyph.x - origin.x + bounds.x_max);
            }
        }
    }
    extent
}

/// The number of distinct baselines `layout` paints glyphs on.
fn painted_lines(layout: &TextLayout) -> usize {
    let mut baselines: Vec<f32> = glyph_positions(layout)
        .iter()
        .map(|glyph| glyph.2)
        .collect();
    baselines.sort_by(f32::total_cmp);
    baselines.dedup();
    baselines.len()
}

/// Words in several scripts, with clusters of more than one glyph, a
/// ligature only the second font of a font list maps, and a right-to-left
/// word, so the cut meets several runs and directions.
const WORDS: &[&str] = &[
    "a",
    "word",
    "naïve",
    "q\u{301}x",
    "\u{1f1f3}\u{1f1f5}\u{1f1ef}\u{1f1f5}",
    "\u{5e9}\u{5dc}\u{5d5}\u{5dd}",
    "\u{fb01}ne",
    "\u{3a9}\u{3bc}\u{3ad}\u{3b3}\u{3b1}",
    "x",
];

/// No truncated layout paints past the width it was cut at or on more
/// lines than its cap, over random texts in several scripts and fonts as
/// well as random widths. Widths stay above the longest word's advance,
/// and inputs where the line breaker overflows a line the cut keeps whole
/// are skipped, since a cut only changes the last kept line.
#[test]
fn truncated_layouts_never_paint_past_the_width_or_the_cap() {
    setup();
    let styles = [
        TextStyle::default(),
        TextStyle {
            family: parley::FontFamily::Source("Noto Sans Mono, Noto Sans".to_owned().into()),
            ..TextStyle::default()
        },
    ];

    proptest!(|(
        words in proptest::collection::vec(proptest::sample::select(WORDS), 1..14),
        width in 70.0..200.0f32,
        lines in 1u32..4,
        mono in proptest::bool::ANY,
        forced_rtl in proptest::bool::ANY,
    )| {
        let style = &styles[usize::from(mono)];
        let text = words.join(" ");
        let mut layout = if forced_rtl {
            TextLayout::new_directed(&text, style, Some(width), RightToLeft)
        } else {
            TextLayout::new(&text, style, Some(width))
        };
        let kept = (lines as usize).min(layout.line_count());
        let rtl = layout.layout.is_rtl();
        let whole = if kept == layout.line_count() { kept } else { kept - 1 };
        let fits = layout.layout.lines().take(whole).all(|line| {
            let painted = if rtl { line.metrics().advance } else { line_width(&line) };
            painted <= width
        });
        if !fits {
            return Ok(());
        }
        layout.truncate(&text, Some(lines), Some(width), style);
        prop_assert!(
            layout.line_count() <= lines as usize,
            "{} lines reported for a cap of {lines} on {text:?}",
            layout.line_count()
        );
        prop_assert!(
            painted_lines(&layout) <= lines as usize,
            "{} lines painted for a cap of {lines} on {text:?}",
            painted_lines(&layout)
        );
        prop_assert!(
            painted_extent(&layout) <= width + 0.01,
            "{lines} lines at width {width} paint to {} for {text:?}",
            painted_extent(&layout)
        );
        prop_assert!(
            layout.size().width <= width + 0.01,
            "{lines} lines at width {width} report {} for {text:?}",
            layout.size().width
        );
    });
}

#[test]
fn a_natural_rtl_label_puts_its_marker_at_the_left_origin() {
    setup();
    let style = TextStyle::default();
    let text = "السريع البني القفز فوق الكلب الكسول";
    let mut layout = TextLayout::new(text, &style, Some(60.0));
    assert!(layout.line_count() > 1);

    layout.truncate(text, Some(1), Some(60.0), &style);

    assert_eq!(layout.line_count(), 1);
    assert_eq!(painted_lines(&layout), 1);
    assert_eq!(
        layout.size().height,
        TextLayout::new("one line", &style, None).size().height
    );
    let glyphs = glyph_positions(&layout);
    assert_eq!(glyphs[0].0, ellipsis_glyph_id());
    assert!((glyphs[0].1 - 10.0).abs() < 0.01);
    assert!(glyphs.len() > 1);
    assert!(layout.size().width <= 60.0);
}

#[test]
fn a_cut_in_a_latin_run_keeps_the_combining_cluster_as_a_whole() {
    setup();
    let style = TextStyle::default();
    let mut layout = TextLayout::new_directed("ABCq\u{301}\nmore", &style, None, RightToLeft);
    let line = layout.layout.get(0).unwrap();
    let run = line.runs().find(|run| !run.is_rtl()).unwrap();
    let cluster = run
        .clusters()
        .find(|cluster| cluster.text_range() == (3..6))
        .unwrap();
    let expected: Vec<_> = cluster.glyphs().map(|glyph| glyph.id).collect();
    assert_eq!(expected.len(), 2, "a base and a separate mark");
    let marker = style_ellipsis(&style).unwrap();
    let width = marker.width() + cluster.advance() + 0.01;

    layout.truncate("ABCq\u{301}\nmore", Some(1), Some(width), &style);

    let glyphs = glyph_positions(&layout);
    assert_eq!(glyphs[0].0, marker.glyph);
    assert_eq!(
        glyphs[1..].iter().map(|glyph| glyph.0).collect::<Vec<_>>(),
        expected
    );
    let underlines = layout.underlines(Point { x: 10.0, y: 20.0 });
    assert_eq!(underlines.len(), 1);
    assert!((underlines[0].x0 - glyphs[0].1 - marker.width()).abs() < 0.01);
    assert!((underlines[0].x1 - 10.0 - layout.size().width).abs() < 0.01);
    assert!(layout.size().width <= width);
}

#[test]
fn a_mixed_rtl_cut_keeps_the_visual_suffix_across_runs() {
    let mut system = TextSystem::bundled_only();
    let names = system
        .register_font(
            include_bytes!("../../smudge-test/assets/fonts/SmudgeHebrewTest-Regular.ttf")
                .as_slice(),
        )
        .unwrap();
    system
        .prefer_family(parley::GenericFamily::SansSerif, &names[0])
        .unwrap();
    system.install();
    let style = TextStyle::default();
    let mut layout = TextLayout::new_directed("שלום ABCD\nmore", &style, None, RightToLeft);
    let line = layout.layout.get(0).unwrap();
    let run = line.runs().find(|run| !run.is_rtl()).unwrap();
    let leftmost = run.clusters().next().unwrap();
    assert_eq!(leftmost.text_range().len(), 1);
    let excluded = leftmost.advance();
    let marker = style_ellipsis(&style).unwrap();
    let width = line_width(&line) - excluded + marker.width() + 0.01;
    let before = glyph_positions(&layout);
    let expected: Vec<_> = before
        .iter()
        .skip(1)
        .take_while(|glyph| glyph.2 == before[0].2)
        .map(|glyph| glyph.0)
        .collect();

    layout.truncate("שלום ABCD\nmore", Some(1), Some(width), &style);
    let after = glyph_positions(&layout);
    assert_eq!(after[0].0, marker.glyph);
    assert_eq!(
        after[1..].iter().map(|glyph| glyph.0).collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn an_rtl_cut_cannot_keep_half_a_ligature_in_a_latin_run() {
    setup();
    let style = TextStyle::default();
    let mut layout = TextLayout::new_directed("ABfi\nmore", &style, None, RightToLeft);
    let line = layout.layout.get(0).unwrap();
    let run = line.runs().find(|run| !run.is_rtl()).unwrap();
    let mut clusters = run.clusters().skip(2);
    let head = clusters.next().unwrap();
    let tail = clusters.next().unwrap();
    assert!(head.is_ligature_start() && tail.is_ligature_continuation());
    let advance = head.advance() + tail.advance();
    drop(clusters);
    let marker = style_ellipsis(&style).unwrap();

    layout.truncate(
        "ABfi\nmore",
        Some(1),
        Some(marker.width() + advance * 0.75),
        &style,
    );
    let glyphs = glyph_positions(&layout);
    assert_eq!(
        glyphs.len(),
        1,
        "the whole ligature must go when it will not fit"
    );
    assert_eq!(glyphs[0].0, marker.glyph);
    assert!((layout.size().width - marker.width()).abs() < 0.01);

    layout.truncate(
        "ABfi\nmore",
        Some(1),
        Some(marker.width() + advance + 0.01),
        &style,
    );
    assert_eq!(
        glyph_positions(&layout).len(),
        2,
        "the whole ligature fits now"
    );
}

#[test]
fn rtl_cuts_do_not_keep_a_piece_of_a_grapheme_split_by_bidi() {
    setup();
    let style = TextStyle::default();
    let text = "\u{0600}\u{0623}\u{064f}\nmore";
    let mut layout = TextLayout::new_directed(text, &style, None, RightToLeft);
    let line = layout.layout.get(0).unwrap();
    let right = line.runs().last().unwrap().clusters().next().unwrap();
    assert_eq!(
        right.text_range(),
        0..2,
        "itemization split the Arabic grapheme"
    );
    let marker = style_ellipsis(&style).unwrap();
    let width = marker.width() + right.advance() + 0.01;
    layout.truncate(text, Some(1), Some(width), &style);
    assert_eq!(
        glyph_positions(&layout).len(),
        1,
        "a whole grapheme does not fit"
    );
    assert_eq!(glyph_positions(&layout)[0].0, marker.glyph);
}

#[test]
fn rtl_ellipsis_does_not_keep_a_wide_space_or_tab_at_the_cut() {
    setup();
    let style = TextStyle::default();
    let marker = style_ellipsis(&style).unwrap();
    let word = "سلام";
    let expected = TextLayout::new(word, &style, None).size().width + marker.width();
    for blank in ['\u{3000}', '\t'] {
        let text = format!("{word}{blank}\nmore");
        let mut layout = TextLayout::new_directed(&text, &style, None, RightToLeft);
        layout.truncate(&text, Some(1), None, &style);
        assert!(
            (layout.size().width - expected).abs() < 0.01,
            "no gap before {blank:?}"
        );
    }
}

#[test]
fn natural_rtl_wrapped_rows_and_the_marker_use_the_same_left_origin() {
    setup();
    let style = TextStyle::default();
    let word = "אבג";
    let text = "אבג אבג אבג";
    let width = TextLayout::new(word, &style, None).size().width + 0.01;
    let mut layout = TextLayout::new(text, &style, Some(width));
    assert_eq!(layout.line_count(), 3);
    layout.truncate(text, Some(2), Some(width), &style);
    let underlines = layout.underlines(Point::default());
    assert!(!underlines.is_empty());
    assert!(
        underlines[0].x0.abs() < 0.01,
        "no space before the first kept row: {underlines:?}"
    );
    assert!(underlines[0].x1 <= width, "the first underline fits");
    let marker = glyph_positions(&layout)
        .into_iter()
        .find(|glyph| glyph.0 == ellipsis_glyph_id())
        .unwrap();
    assert!(
        (marker.1 - 10.0).abs() < 0.01,
        "the marker starts at the same origin"
    );
}

#[test]
fn an_invisible_direction_mark_does_not_save_the_space_before_the_marker() {
    setup();
    let style = TextStyle::default();
    let text = "ABC \u{200f}\nmore";
    let expected =
        TextLayout::new("ABC", &style, None).size().width + style_ellipsis(&style).unwrap().width();
    let mut layout = TextLayout::new_directed(text, &style, None, RightToLeft);
    layout.truncate(text, Some(1), None, &style);
    assert!(
        (layout.size().width - expected).abs() < 0.01,
        "no gap survives before the marker"
    );
}

#[test]
fn rtl_caps_keep_the_font_fallback_and_tiny_width_rules() {
    setup();
    let style = TextStyle::default();
    let clipped = |layout: &TextLayout| {
        glyph_positions(layout)
            .into_iter()
            .map(|glyph| glyph.0)
            .collect::<Vec<_>>()
    };
    let mut layout = TextLayout::new_directed("ABCDEFG\nmore", &style, None, RightToLeft);
    let marker = style_ellipsis(&style).unwrap();
    layout.truncate_resolving("ABCDEFG\nmore", Some(1), Some(0.0), &style, &mut |_| None);
    assert_eq!(clipped(&layout), [marker.glyph]);
    assert!((layout.size().width - marker.width()).abs() < 0.01);
    assert!(layout.underlines(Point::default()).is_empty());

    layout.truncate_with("ABCDEFG\nmore", Some(1), Some(30.0), &mut |_| None);
    assert_eq!(layout.line_count(), 1);
    assert!(!clipped(&layout).is_empty());
    assert!(!clipped(&layout).contains(&marker.glyph));
    assert!(layout.size().width <= 30.0);

    layout.truncate("ABCDEFG\nmore", Some(0), Some(0.0), &style);
    assert_eq!(
        layout.size(),
        Size {
            width: 0.0,
            height: 0.0
        }
    );
    assert!(clipped(&layout).is_empty());

    let mut fits = TextLayout::new_directed("ABC", &style, Some(120.0), RightToLeft);
    let before = glyph_positions(&fits);
    fits.truncate("ABC", Some(1), Some(120.0), &style);
    assert_eq!(glyph_positions(&fits), before);
}

/// The cut keeps or drops a grapheme cluster whole. Every flag is one
/// cluster of two glyphs, so a cut that splits one paints an odd number of
/// glyphs before the ellipsis.
#[test]
fn the_cut_never_splits_a_cluster() {
    setup();
    let style = TextStyle::default();
    let flags = "\u{1f1f3}\u{1f1f5}".repeat(16);
    let ellipsis = ellipsis_glyph_id();
    for step in 0..120 {
        let width = 20.0 + step as f32 * 0.75;
        let mut layout = TextLayout::new(&flags, &style, Some(width));
        layout.truncate(&flags, Some(1), Some(width), &style);
        let kept = glyph_positions(&layout)
            .iter()
            .filter(|glyph| glyph.0 != ellipsis)
            .count();
        assert_eq!(kept % 2, 0, "a cut at width {width} split a flag");
    }
}

/// A cap without a width limit keeps the whole first line and closes it
/// with the ellipsis, since nothing limits how wide the line may be.
#[test]
fn a_cap_without_a_width_keeps_the_whole_first_line() {
    setup();
    let style = TextStyle::default();
    let mut layout = TextLayout::new("Hi there\nsecond line", &style, None);
    layout.truncate("Hi there\nsecond line", Some(1), None, &style);

    let mut expected: Vec<u32> = glyph_positions(&TextLayout::new("Hi there", &style, None))
        .iter()
        .map(|glyph| glyph.0)
        .collect();
    expected.push(ellipsis_glyph_id());
    let painted: Vec<u32> = glyph_positions(&layout)
        .iter()
        .map(|glyph| glyph.0)
        .collect();
    assert_eq!(painted, expected);
}

/// A single line wider than the width is cut too, so a capped label with
/// one long word can narrow to its ellipsis.
#[test]
fn a_single_line_wider_than_the_width_is_cut() {
    setup();
    let style = TextStyle::default();
    let word = TextLayout::new("extraordinarily", &style, None)
        .size()
        .width;
    let width = word * 0.5;
    let mut layout = TextLayout::new("extraordinarily", &style, Some(width));
    assert_eq!(layout.line_count(), 1);
    layout.truncate("extraordinarily", Some(1), Some(width), &style);

    assert_eq!(
        glyph_positions(&layout).last().unwrap().0,
        ellipsis_glyph_id()
    );
    assert!(painted_extent(&layout) <= width);
    assert!(layout.size().width <= width);
}

/// A cut whose fonts map no ellipsis still keeps the cap: the kept lines
/// end without one and still fit the width.
#[test]
fn a_cut_without_any_ellipsis_still_keeps_the_cap() {
    setup();
    let style = TextStyle::default();
    let text = "the quick brown fox jumps over the lazy dog";
    let mut layout = TextLayout::new(text, &style, Some(120.0));
    assert!(layout.line_count() > 1);
    layout.truncate_with(text, Some(1), Some(120.0), &mut |_| None);

    assert_eq!(layout.line_count(), 1);
    assert_eq!(painted_lines(&layout), 1);
    assert!(painted_extent(&layout) <= 120.0);
    assert!(
        glyph_positions(&layout)
            .iter()
            .all(|glyph| glyph.0 != ellipsis_glyph_id())
    );
}

/// An ellipsis from another font than the cut run's paints in a run of its
/// own, with that font, right after the kept clusters.
#[test]
fn an_ellipsis_from_another_font_paints_with_that_font() {
    setup();
    let style = TextStyle::default();
    let mono = TextStyle {
        family: parley::FontFamily::Source("Noto Sans Mono".to_owned().into()),
        ..TextStyle::default()
    };
    let foreign = style_ellipsis(&mono).expect("the bundled mono maps an ellipsis");
    let text = "the quick brown fox jumps over the lazy dog";
    let mut layout = TextLayout::new(text, &style, Some(120.0));
    layout.truncate_with(text, Some(1), Some(120.0), &mut |_| Some(foreign.clone()));

    let runs = layout.glyph_runs_at(
        Point { x: 10.0, y: 20.0 },
        smudge_core::geometry::Color::BLACK,
    );
    let last = runs.last().expect("the cut line paints");
    let mono_runs = TextLayout::new("\u{2026}", &mono, None).glyph_runs_at(
        Point { x: 0.0, y: 0.0 },
        smudge_core::geometry::Color::BLACK,
    );
    assert_eq!(
        last.font, mono_runs[0].font,
        "the ellipsis paints with its own font"
    );
    assert_eq!(last.glyphs.len(), 1);
    assert_eq!(last.glyphs[0].id, foreign.glyph);
    assert_ne!(runs[0].font, last.font);
    assert!(painted_extent(&layout) <= 120.0);
}

/// The fallback ellipsis comes from the style's primary font.
#[test]
fn the_fallback_ellipsis_comes_from_the_styles_font() {
    setup();
    let ellipsis = style_ellipsis(&TextStyle::default()).expect("the bundled sans maps one");
    assert_eq!(ellipsis.glyph, ellipsis_glyph_id());
    assert_eq!(ellipsis.dots, 1);
}

/// The number of times this thread has shaped text so far.
fn shapes() -> usize {
    crate::layout::SHAPES.with(std::cell::Cell::get)
}

/// A cut whose run font maps no ellipsis takes the style's, resolves it
/// once for the shaped text and reuses it after a re-break, and a cut whose
/// font maps one never resolves it.
#[test]
fn the_cut_falls_back_to_the_style_ellipsis_resolved_once() {
    setup();
    let style = TextStyle::default();
    let text = "the quick brown fox jumps over the lazy dog";
    let ellipsis = ellipsis_glyph_id();

    let mut own = TextLayout::new(text, &style, Some(120.0));
    let before = shapes();
    own.truncate(text, Some(1), Some(120.0), &style);
    assert_eq!(
        shapes(),
        before,
        "a font with its own ellipsis needs no fallback"
    );

    let mut layout = TextLayout::new(text, &style, Some(120.0));
    let before = shapes();
    layout.truncate_resolving(text, Some(1), Some(120.0), &style, &mut |_| None);
    assert_eq!(shapes(), before + 1, "the fallback is laid out once");
    let positions = glyph_positions(&layout);
    assert_eq!(
        positions.last().expect("the cut line paints").0,
        ellipsis,
        "the style's ellipsis closes the line"
    );
    assert!(painted_extent(&layout) <= 120.0);

    let before = shapes();
    layout.rebreak(Some(100.0));
    layout.truncate_resolving(text, Some(1), Some(100.0), &style, &mut |_| None);
    assert_eq!(
        shapes(),
        before,
        "a second cut of the same text reuses the fallback"
    );
    assert_eq!(
        glyph_positions(&layout)
            .last()
            .expect("the cut line paints")
            .0,
        ellipsis
    );
}

/// A run drawn emboldened ends in an ellipsis drawn emboldened too.
#[test]
fn truncation_ends_an_emboldened_run_in_an_emboldened_ellipsis() {
    setup();
    let style = TextStyle {
        family: parley::FontFamily::named("Noto Sans Mono"),
        weight: parley::FontWeight::BOLD,
        ..TextStyle::default()
    };
    let text = "the quick brown fox jumps over the lazy dog";
    let mut layout = TextLayout::new(text, &style, Some(120.0));
    layout.truncate(text, Some(1), Some(120.0), &style);

    let runs = layout.glyph_runs_at(Point { x: 0.0, y: 0.0 }, Color::BLACK);
    let ellipsis = runs.last().expect("the cut line paints runs");
    assert_eq!(ellipsis.glyphs.len(), 1, "the ellipsis paints alone");
    assert!(ellipsis.embolden > 0.0, "the mono has no bold face");
}

/// The full stops that stand in for a missing ellipsis are spaced by their
/// advance at the instance of a variable font the line is drawn at, as the
/// same full stops shaped at that weight are.
#[test]
fn an_ellipsis_in_a_variable_font_is_spaced_at_the_line_weight() {
    setup();
    TextSystem::with(|system| system.register_font(smudge_test::VARIABLE_FONT))
        .expect("the test font is a font");
    let style = TextStyle {
        family: parley::FontFamily::named(smudge_test::VARIABLE_FAMILY),
        weight: parley::FontWeight::new(900.0),
        ..TextStyle::default()
    };
    let text = "the quick brown fox jumps over the lazy dog";
    let mut layout = TextLayout::new(text, &style, Some(120.0));
    layout.truncate(text, Some(1), Some(120.0), &style);
    let cut = glyph_positions(&layout);
    let dots = &cut[cut.len() - 3..];

    let shaped = glyph_positions(&TextLayout::new("...", &style, None));
    assert_eq!(dots[0].0, shaped[0].0, "the ellipsis is three full stops");
    let spacing = dots[1].1 - dots[0].1;
    let expected = shaped[1].1 - shaped[0].1;
    assert!(
        (spacing - expected).abs() < 0.01,
        "the full stops are {spacing} apart, but {expected} at the line weight"
    );
}

/// In a left-to-right paragraph, the first wrapped line's underline ends
/// before the whitespace the line hangs past its end edge.
#[test]
fn underlines_trim_the_hanging_whitespace_of_a_left_to_right_line() {
    setup();
    let style = TextStyle::default();
    let text = "the quick brown fox jumps over the lazy dog";
    let width = TextLayout::new(text, &style, None).size().width;
    let layout = TextLayout::new(text, &style, Some(width / 2.0));
    assert!(layout.line_count() > 1, "the text wraps onto several lines");
    let origin = Point { x: 3.0, y: 4.0 };

    let rects = layout.underlines(origin);

    let line = layout.layout.lines().next().unwrap();
    let hanging = line.metrics().hanging_advance;
    assert!(hanging > 0.0, "the first line ends the wrap in whitespace");
    let first_line_y0 = rects.first().unwrap().y0;
    let widest = rects
        .iter()
        .filter(|rect| rect.y0 == first_line_y0)
        .map(|rect| rect.x1)
        .fold(f32::MIN, f32::max);
    assert!(
        (widest - origin.x - line_width(&line)).abs() < 0.01,
        "the first line's underline ends before the hanging whitespace: {widest}"
    );
    assert!(
        rects.iter().all(|rect| rect.width() > 0.0),
        "a whitespace-only run leaves no underline"
    );
}

/// In a right-to-left paragraph the line's whitespace hangs past the left
/// edge, so the underline trims there and keeps the runs' whole advance on
/// the right.
#[test]
fn underlines_trim_the_hanging_whitespace_of_a_right_to_left_line() {
    setup();
    let style = TextStyle::default();
    let text =
        "\u{5d0}\u{5d1}\u{5d2} \u{5d3}\u{5d4}\u{5d5} \u{5d6}\u{5d7}\u{5d8} \u{5d9}\u{5db}\u{5dc}";
    let width = TextLayout::new(text, &style, None).size().width;
    let layout = TextLayout::new(text, &style, Some(width / 2.0));
    assert!(layout.line_count() > 1, "the text wraps onto several lines");
    assert!(
        layout.layout.is_rtl(),
        "the hebrew paragraph reads right to left"
    );
    let origin = Point { x: 3.0, y: 4.0 };

    let rects = layout.underlines(origin);

    let line = layout.layout.lines().next().unwrap();
    let hanging = line.metrics().hanging_advance;
    assert!(hanging > 0.0, "the first line ends the wrap in whitespace");
    let first_line_y0 = rects.first().unwrap().y0;
    let mut leftmost = f32::MAX;
    let mut widest = f32::MIN;
    for rect in rects.iter().filter(|rect| rect.y0 == first_line_y0) {
        leftmost = leftmost.min(rect.x0);
        widest = widest.max(rect.x1);
    }
    assert!(
        (leftmost - origin.x - line.metrics().offset - hanging).abs() < 0.01,
        "the underline starts after the whitespace hanging on the left: {leftmost}"
    );
    assert!(
        (widest - origin.x - line.metrics().offset - line.metrics().advance).abs() < 0.01,
        "the right edge keeps the runs' whole advance: {widest}"
    );
    assert!(
        rects.iter().all(|rect| rect.width() > 0.0),
        "a whitespace-only run leaves no underline"
    );
}

/// A layout truncated to one line underlines only the glyphs that survive
/// the cut, and the last underline ends where the ellipsis begins.
#[test]
fn underlines_end_where_a_truncation_cut_replaces_text() {
    setup();
    let style = TextStyle::default();
    let text = "the quick brown fox jumps over the lazy dog";
    let mut layout = TextLayout::new(text, &style, Some(120.0));
    assert!(layout.line_count() > 1);
    layout.truncate(text, Some(1), Some(80.0), &style);
    let origin = Point { x: 3.0, y: 4.0 };

    let rects = layout.underlines(origin);

    let cut = layout
        .truncation
        .as_ref()
        .and_then(|truncation| truncation.cut.as_ref())
        .expect("the single kept line cuts");
    assert!(!rects.is_empty(), "the kept glyphs underline");
    for rect in &rects {
        assert!(
            rect.x1 <= origin.x + cut.x + 0.01,
            "no underline runs past the ellipsis: {rect:?}"
        );
    }
    let last = rects.last().unwrap();
    assert!(
        (last.x1 - origin.x - cut.x).abs() < 0.01,
        "the last underline ends at the ellipsis: {last:?}"
    );
    assert!(
        rects.iter().all(|rect| rect.width() > 0.0),
        "a run past the cut leaves no underline"
    );
}

#[test]
fn rich_backgrounds_wrap_once_per_line_and_trim_hanging_spaces() {
    setup();
    let style = TextStyle::default();
    let text = "one two three four five six seven eight   ";
    let layout = crate::layout::RichLayout::new(
        text,
        &style,
        &[(0..text.len(), crate::layout::SpanFont::default())],
        Some(90.0),
        Default::default(),
    );
    let origin = Point { x: 7.0, y: 11.0 };
    let rects = layout.span_backgrounds(origin);
    assert!(layout.layout.len() > 1);
    assert_eq!(rects.len(), layout.layout.len());
    assert!(
        layout
            .layout
            .lines()
            .any(|line| line.metrics().hanging_advance > 0.0)
    );
    for ((rect, span), line) in rects.iter().zip(layout.layout.lines()) {
        let metrics = line.metrics();
        assert_eq!(*span, 0);
        assert!((rect.x0 - origin.x - metrics.offset).abs() < 0.01);
        assert!(
            (rect.x1 - origin.x - metrics.offset - metrics.advance + metrics.hanging_advance).abs()
                < 0.01
        );
        assert!((rect.y0 - origin.y - metrics.block_min_coord).abs() < 0.01);
        assert!((rect.y1 - origin.y - metrics.block_max_coord).abs() < 0.01);
        assert!(rect.width() > 0.0);
    }
    let word_width = TextLayout::new("word", &style, None).size().width;
    let trailing = crate::layout::RichLayout::new(
        "word   ",
        &style,
        &[
            (0..4, crate::layout::SpanFont::default()),
            (4..5, crate::layout::SpanFont::default()),
            (5..7, crate::layout::SpanFont::default()),
        ],
        Some(word_width),
        Default::default(),
    );
    let rects = trailing.span_backgrounds(origin);
    assert_eq!(
        rects.len(),
        1,
        "whitespace-only trailing spans paint nothing"
    );
    assert_eq!(rects[0].1, 0);
    assert!((rects[0].0.width() - word_width).abs() < 0.01);
}

#[test]
fn rich_backgrounds_keep_span_boundaries_and_merge_contiguous_bidi_runs() {
    setup();
    let text = "start abc אבג end tail";
    let middle_end = text.len() - " tail".len();
    let layout = crate::layout::RichLayout::new(
        text,
        &TextStyle::default(),
        &[
            (0..6, crate::layout::SpanFont::default()),
            (6..middle_end, crate::layout::SpanFont::default()),
            (middle_end..text.len(), crate::layout::SpanFont::default()),
        ],
        None,
        Default::default(),
    );
    let line = layout.layout.lines().next().unwrap();
    assert!(
        line.items().count() > 3,
        "the middle span has several visual runs"
    );
    let rects = layout.span_backgrounds(Point::default());
    assert_eq!(
        rects.iter().map(|(_, span)| *span).collect::<Vec<_>>(),
        [0, 1, 2]
    );
    assert!(rects[0].0.x0.abs() < 0.01);
    for neighbours in rects.windows(2) {
        assert!((neighbours[0].0.x1 - neighbours[1].0.x0).abs() < 0.01);
    }
    assert!((rects.last().unwrap().0.x1 - layout.size().width).abs() < 0.01);
    for (rect, span) in rects {
        assert_eq!(
            layout.span_at((rect.x0 + rect.x1) / 2.0, (rect.y0 + rect.y1) / 2.0),
            Some(span)
        );
    }
}

#[test]
fn rich_strikes_use_each_runs_font_metrics_inside_its_glyph_box() {
    use parley::PositionedLayoutItem;
    use skrifa::MetadataProvider;
    setup();
    let text = "xxxxMMMM";
    let layout = crate::layout::RichLayout::new(
        text,
        &TextStyle {
            size: 32.0,
            ..TextStyle::default()
        },
        &[
            (0..4, crate::layout::SpanFont::default()),
            (
                4..8,
                crate::layout::SpanFont {
                    monospace: true,
                    ..Default::default()
                },
            ),
        ],
        None,
        Default::default(),
    );
    let origin = Point { x: 7.0, y: 11.0 };
    let rects = layout.strikethroughs(origin);
    let runs = layout
        .layout
        .lines()
        .flat_map(|line| line.items())
        .filter_map(|item| match item {
            PositionedLayoutItem::GlyphRun(run) => Some(run),
            PositionedLayoutItem::InlineBox(_) => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(rects.len(), 2);
    assert_eq!(rects.len(), runs.len());
    for ((rect, span), run) in rects.iter().zip(runs) {
        let metrics = run.run().font_metrics();
        assert_eq!(*span, run.style().brush as usize);
        assert!(metrics.strikethrough_size > 0.0);
        assert!((rect.y0 - origin.y - run.baseline() + metrics.strikethrough_offset).abs() < 0.01);
        assert!((rect.height() - metrics.strikethrough_size.max(1.0)).abs() < 0.01);
        assert!((rect.x0 - origin.x - run.offset()).abs() < 0.01);
        assert!((rect.width() - run.advance()).abs() < 0.01);
        let font = run.run().font();
        let data: &[u8] = font.data.as_ref();
        let font = skrifa::FontRef::from_index(data, font.index).unwrap();
        let glyph_metrics = font.glyph_metrics(
            skrifa::instance::Size::new(run.run().font_size()),
            skrifa::instance::LocationRef::default(),
        );
        let glyph = run.positioned_glyphs().next().unwrap();
        let bounds = glyph_metrics
            .bounds(skrifa::GlyphId::new(glyph.id))
            .unwrap();
        assert!(rect.y0 > origin.y + glyph.y - bounds.y_max);
        assert!(rect.y1 < origin.y + glyph.y - bounds.y_min);
    }
}

#[test]
fn aligned_rtl_backgrounds_merge_at_fractional_positions() {
    setup();
    let text = "abc אבג end";
    let mut layout = crate::layout::RichLayout::new(
        text,
        &TextStyle::default(),
        &[(0..text.len(), crate::layout::SpanFont::default())],
        None,
        crate::layout::RichLayoutOptions {
            direction: RightToLeft,
            ..Default::default()
        },
    );
    for step in 0..100 {
        let width = 160.0 + step as f32 * 0.13;
        crate::layout::break_rtl(&mut layout.layout, None, width);
        let rects = layout.span_backgrounds(Point { x: 7.3, y: 11.1 });
        assert_eq!(
            rects.len(),
            1,
            "one continuous span at width {width}: {rects:?}"
        );
        assert!((rects[0].0.x1 - 7.3 - width).abs() < 0.01);
    }
}

#[test]
fn text_flows_around_an_inline_box() {
    setup();
    let style = TextStyle::default();
    let before = "aaa bbb ";
    let description = "a long description";
    let text = format!("{before}{description} ccc");
    let image_end = before.len() + description.len();
    let boxed = crate::layout::SpanFont {
        inline_box: Some(Size {
            width: 40.0,
            height: 30.0,
        }),
        ..crate::layout::SpanFont::default()
    };
    let spans = [
        (0..before.len(), crate::layout::SpanFont::default()),
        (before.len()..image_end, boxed),
        (image_end..text.len(), crate::layout::SpanFont::default()),
    ];
    let layout = crate::layout::RichLayout::new(&text, &style, &spans, None, Default::default());
    let plain = TextLayout::new(&format!("{before} ccc"), &style, None).size();
    let size = layout.size();
    let [(rect, span)] = layout.inline_boxes(Point::default())[..] else {
        panic!("one inline box is laid out");
    };
    assert_eq!(span, 1);
    assert!((rect.width() - 40.0).abs() < 0.01 && (rect.height() - 30.0).abs() < 0.01);
    assert!(
        (size.width - plain.width - 40.0).abs() < 0.5,
        "the box adds its width and the description adds none: {} against {}",
        size.width,
        plain.width
    );
    assert!(size.height >= 30.0);
    let after = parley::Cursor::from_byte_index(
        &layout.layout,
        layout.shaped_offset(image_end),
        parley::Affinity::Downstream,
    );
    assert!(after.geometry(&layout.layout, 0.0).x0 as f32 >= rect.x1 - 0.5);
    assert_eq!(layout.span_at(rect.x0 + 1.0, rect.y0 + 1.0), Some(1));

    let wrapped = crate::layout::RichLayout::new(
        &text,
        &style,
        &spans,
        Some(plain.width.max(rect.x0) + 1.0),
        Default::default(),
    );
    let [(moved, _)] = wrapped.inline_boxes(Point::default())[..] else {
        panic!("one inline box is laid out");
    };
    assert!(
        moved.x0.abs() < 0.01,
        "a box that does not fit moves to the next line"
    );
    assert!(moved.y0 > 0.0);
}

#[test]
fn min_content_with_an_inline_box_is_its_visible_text_alone() {
    setup();
    let style = TextStyle::default();
    let text = "wide image";
    let boxed = crate::layout::SpanFont {
        inline_box: Some(Size {
            width: 300.0,
            height: 20.0,
        }),
        ..crate::layout::SpanFont::default()
    };
    let spans = [
        (0..4, crate::layout::SpanFont::default()),
        (4..5, crate::layout::SpanFont::default()),
        (5..text.len(), boxed),
    ];
    let layout =
        crate::layout::RichLayout::new(text, &style, &spans, Some(0.0), Default::default());
    let word = TextLayout::new("wide", &style, None).size().width;
    assert!(
        (layout.size().width - word).abs() < 0.5,
        "min content {} against the word's {word}",
        layout.size().width
    );
}

#[test]
fn an_italic_span_uses_the_negative_slant_axis() {
    use crate::layout::{RichLayout, RichLayoutOptions, SpanFont};
    use parley::PositionedLayoutItem;

    setup();
    TextSystem::with(|system| system.register_font(smudge_test::SLANT_FONT)).unwrap();
    let style = TextStyle {
        family: crate::FontFamily::named(smudge_test::SLANT_FAMILY),
        ..TextStyle::default()
    };
    let rich = RichLayout::new(
        "l",
        &style,
        &[(
            0..1,
            SpanFont {
                italic: Some(true),
                ..Default::default()
            },
        )],
        None,
        RichLayoutOptions::default(),
    );
    let run = rich
        .layout
        .lines()
        .flat_map(|line| line.items())
        .find_map(|item| match item {
            PositionedLayoutItem::GlyphRun(run) => Some(run),
            PositionedLayoutItem::InlineBox(_) => None,
        })
        .expect("the span has a glyph run");
    let coords = crate::glyphs::coords_of(run.run());
    assert!(
        matches!(coords.as_slice(), [slant] if *slant < 0),
        "{coords:?}"
    );
}

#[test]
fn a_tab_draws_nothing_and_is_four_spaces_wide() {
    setup();
    let style = TextStyle::default();
    let of = |text: &str| TextLayout::new(text, &style, None);

    let tabbed = of("a\tb\t\tc");

    let spaced = of("a    b        c");
    assert!(
        (tabbed.size().width - spaced.size().width).abs() < 0.01,
        "a tab takes the room of four spaces"
    );
    assert_eq!(tabbed.size().height, spaced.size().height);
    assert!(
        glyph_positions(&tabbed).iter().all(|(id, ..)| *id != 0),
        "a tab draws no box"
    );
}

#[test]
fn control_characters_draw_nothing_and_take_no_room() {
    setup();
    let style = TextStyle::default();
    let plain = TextLayout::new("ab", &style, None);

    let controls = ('\0'..='\u{9f}').filter(|c| c.is_control() && !"\t\n\r".contains(*c));
    for control in controls {
        let layout = TextLayout::new(&format!("a{control}b"), &style, None);

        assert!(
            (layout.size().width - plain.size().width).abs() < 0.01,
            "{control:?} takes no room"
        );
        assert_eq!(layout.size().height, plain.size().height, "{control:?}");
        assert!(
            glyph_positions(&layout).iter().all(|(id, ..)| *id != 0),
            "{control:?} draws no box"
        );
    }
}

#[test]
fn a_tab_in_rich_text_is_four_spaces_of_its_own_span_wide() {
    setup();
    let of = |text: &str, code: std::ops::Range<usize>| {
        let mono = crate::layout::SpanFont {
            monospace: true,
            size: Some(20.0),
            ..Default::default()
        };
        crate::layout::RichLayout::new(
            text,
            &TextStyle::default(),
            &[(code, mono)],
            None,
            Default::default(),
        )
    };

    let tabbed = of("a\tb\u{1}\tc", 3..6);

    assert_eq!(tabbed.size(), of("a    b    c", 6..11).size());
    let (runs, _) =
        crate::glyphs::rich_glyph_runs(&tabbed, Point { x: 0.0, y: 0.0 }, &[Color::BLACK]);
    assert!(
        runs.iter()
            .flat_map(|run| &run.glyphs)
            .all(|glyph| glyph.id != 0)
    );
}

#[test]
fn a_text_with_very_many_tabs_lays_out() {
    setup();
    let style = TextStyle::default();
    let text = "a \t".repeat(70_000);

    let label = TextLayout::new(&text, &style, None);
    let rich = crate::layout::RichLayout::new(
        &text,
        &style,
        &[(0..text.len(), crate::layout::SpanFont::default())],
        None,
        Default::default(),
    );

    assert!(label.size().width > 0.0);
    assert!(rich.size().width > 0.0);
}

#[test]
fn a_space_between_tabs_keeps_its_own_width() {
    setup();
    let style = TextStyle::default();
    let width = |text: &str| TextLayout::new(text, &style, None).size().width;

    assert!((width("a\tb c\td\u{1}e\tf") - width("a    b c    de    f")).abs() < 0.01);
}

/// How the texts of the line break tests are set.
#[derive(Clone, Debug)]
struct Setting {
    letter_spacing: f32,
    word_spacing: f32,
    word_break: parley::WordBreak,
    overflow_wrap: parley::OverflowWrap,
    wraps: bool,
    preserves_space: bool,
    rtl: bool,
    box_width: f32,
}

impl Setting {
    const PLAIN: Setting = Setting {
        letter_spacing: 0.0,
        word_spacing: 0.0,
        word_break: parley::WordBreak::Normal,
        overflow_wrap: parley::OverflowWrap::Normal,
        wraps: true,
        preserves_space: true,
        rtl: false,
        box_width: 20.0,
    };

    fn shape(&self, text: &str) -> parley::Layout<()> {
        use parley::StyleProperty as Property;
        TextSystem::with(|system| {
            let mut builder = system
                .layouts
                .ranged_builder(&mut system.fonts, text, 1.0, false);
            if self.rtl {
                builder.set_base_direction(parley::BaseDirection::Rtl);
            }
            builder.push_default(Property::FontFamily("Noto Sans".into()));
            builder.push_default(Property::LetterSpacing(self.letter_spacing));
            builder.push_default(Property::WordSpacing(self.word_spacing));
            builder.push_default(Property::WordBreak(self.word_break));
            builder.push_default(Property::OverflowWrap(self.overflow_wrap));
            if !self.wraps {
                builder.push_default(Property::TextWrapMode(parley::TextWrapMode::NoWrap));
            }
            if !self.preserves_space {
                builder.push_default(Property::WhiteSpaceCollapse(
                    parley::WhiteSpaceCollapse::Collapse,
                ));
            }
            for (index, _) in text.match_indices('\u{fffc}') {
                builder.push_inline_box(parley::InlineBox {
                    id: 0,
                    kind: parley::InlineBoxKind::InFlow,
                    index,
                    width: self.box_width,
                    height: 30.0,
                    baseline: Some(20.0),
                    vertical_align: parley::VerticalAlign::default(),
                });
            }
            builder.build(text)
        })
    }
}

/// The lines of a layout with the places of their glyphs.
fn broken_lines(layout: &parley::Layout<()>) -> Vec<String> {
    layout
        .lines()
        .map(|line| {
            let metrics = line.metrics();
            let glyphs: Vec<_> = line
                .items()
                .map(|item| match item {
                    parley::PositionedLayoutItem::GlyphRun(run) => run
                        .positioned_glyphs()
                        .map(|glyph| (glyph.id, glyph.x, glyph.y))
                        .collect(),
                    parley::PositionedLayoutItem::InlineBox(at) => vec![(0, at.x, at.y)],
                })
                .collect();
            format!(
                "{:?} {:?} {} {} {} {} {glyphs:?}",
                line.text_range(),
                line.break_reason(),
                metrics.advance,
                metrics.hanging_advance,
                metrics.offset,
                metrics.baseline,
            )
        })
        .collect()
}

fn breaks() -> usize {
    crate::layout::BREAKS.with(std::cell::Cell::get)
}

/// Breaks `layout` at `width` and compares it with a new one. Returns whether
/// the lines were kept.
fn breaks_like_a_new_one(
    breaker: &mut LineBreaks,
    layout: &mut parley::Layout<()>,
    fresh: &mut parley::Layout<()>,
    width: Option<f32>,
) -> bool {
    let before = breaks();
    breaker.rebreak(layout, width);
    let kept = breaks() == before;
    LineBreaks::default().rebreak(fresh, width);
    assert_eq!(broken_lines(layout), broken_lines(fresh), "at {width:?}");
    assert_eq!(
        (layout.width(), layout.height()),
        (fresh.width(), fresh.height())
    );
    kept
}

/// The width of the widest line that shows.
fn shown_width(layout: &parley::Layout<()>) -> f32 {
    layout
        .lines()
        .map(|line| line_width(&line))
        .fold(0.0, f32::max)
}

fn setting() -> impl Strategy<Value = Setting> {
    use parley::{OverflowWrap, WordBreak};
    (
        prop_oneof![6 => Just(0.0f32), 1 => 0.0f32..4.0, 1 => -9.0f32..0.0],
        prop_oneof![6 => Just(0.0f32), 1 => 0.0f32..9.0, 1 => -30.0f32..0.0],
        proptest::sample::select(vec![
            WordBreak::Normal,
            WordBreak::BreakAll,
            WordBreak::KeepAll,
        ]),
        proptest::sample::select(vec![
            OverflowWrap::Normal,
            OverflowWrap::Anywhere,
            OverflowWrap::BreakWord,
        ]),
        (proptest::bool::weighted(0.9), any::<bool>(), any::<bool>()),
        0.0f32..80.0,
    )
        .prop_map(
            |(letter_spacing, word_spacing, word_break, overflow_wrap, flags, box_width)| Setting {
                letter_spacing,
                word_spacing,
                word_break,
                overflow_wrap,
                wraps: flags.0,
                preserves_space: flags.1,
                rtl: flags.2,
                box_width,
            },
        )
}

#[test]
fn kept_lines_are_those_of_a_new_break_at_every_width() {
    const WORDS: &[&str] = &[
        "a",
        "To",
        "office",
        "AVAVA",
        "considerable",
        "well-known",
        "a\u{a0}b",
        "مرحبا",
        "بالعالم",
        "שלום",
        "สวัสดีครับผม",
        "日本語の文章。",
        "한국어",
        "e\u{301}",
        "👩‍👩‍👧",
        "\n",
        "  ",
        "\t",
        "\u{fffc}",
        "",
    ];
    setup();
    proptest!(|(
        words in proptest::collection::vec(proptest::sample::select(WORDS), 1..14),
        setting in setting(),
        widths in proptest::collection::vec((0.0f32..320.0, 0..9_u8), 1..8),
    )| {
        let text = words.join(" ");
        let mut layout = setting.shape(&text);
        let mut fresh = layout.clone();
        let mut breaker = LineBreaks::default();
        let mut last = 0.0f32;
        for (width, end) in widths {
            let shown = shown_width(&layout);
            let width = match end {
                0 => Some(shown),
                1 => Some(shown.next_down()),
                2 => Some(shown.next_up()),
                3 => None,
                4 => Some(shown * 0.98),
                5 => Some(last.next_up()),
                6 => Some(last * 1.1),
                _ => Some(width),
            };
            breaks_like_a_new_one(&mut breaker, &mut layout, &mut fresh, width);
            last = width.unwrap_or(last);
        }
    });
}

#[test]
fn the_lines_stay_from_the_widest_line_up_to_the_width_they_broke_at() {
    setup();
    let text = "The quick brown fox jumps over the lazy dog";
    let mut layout = Setting::PLAIN.shape(text);
    let mut fresh = layout.clone();
    let mut check = |breaker: &mut LineBreaks, width| {
        breaks_like_a_new_one(breaker, &mut layout, &mut fresh, Some(width))
    };
    let mut broken = LineBreaks::default();
    assert!(!check(&mut broken, 120.0));
    let (narrowest, widest) = broken.widths.expect("the lines are broken");
    assert!(narrowest < 119.0, "the lines have room");
    assert_eq!(widest, 120.0);
    for kept in [widest, 119.0, narrowest] {
        assert!(check(&mut broken.clone(), kept), "{kept}");
    }
    for other in [widest.next_up(), narrowest.next_down()] {
        assert!(!check(&mut broken.clone(), other), "{other}");
        check(&mut LineBreaks::default(), 120.0);
    }
}

#[test]
fn a_line_that_overflows_breaks_again_at_every_width() {
    setup();
    let text = "an incomprehensibilities";
    let breaking = Setting {
        overflow_wrap: parley::OverflowWrap::Anywhere,
        ..Setting::PLAIN
    };
    for (setting, overflows) in [(Setting::PLAIN, true), (breaking, false)] {
        let mut layout = setting.shape(text);
        let mut fresh = layout.clone();
        let mut breaker = LineBreaks::default();
        breaks_like_a_new_one(&mut breaker, &mut layout, &mut fresh, Some(80.0));
        assert_eq!(shown_width(&layout) > 80.0, overflows);
        let again = [Some(80.0), Some(79.9)]
            .map(|width| breaks_like_a_new_one(&mut breaker, &mut layout, &mut fresh, width));
        assert_eq!(again, [!overflows; 2]);
    }
}

#[test]
fn a_text_that_goes_back_along_its_line_breaks_again_at_every_width() {
    setup();
    let setting = Setting {
        word_spacing: -30.0,
        ..Setting::PLAIN
    };
    let mut layout = setting.shape("mmmm i mmmm i");
    let mut fresh = layout.clone();
    let mut breaker = LineBreaks::default();
    for width in [
        None,
        Some(400.0),
        Some(90.0),
        Some(70.0),
        Some(60.0),
        Some(50.0),
    ] {
        assert!(!breaks_like_a_new_one(
            &mut breaker,
            &mut layout,
            &mut fresh,
            width
        ));
    }
    let shown = shown_width(&layout);
    breaks_like_a_new_one(&mut breaker, &mut layout, &mut fresh, None);
    for step in 0..40 {
        let width = shown_width(&fresh).max(shown) + step as f32 * 0.5;
        breaks_like_a_new_one(&mut breaker, &mut layout, &mut fresh, Some(width));
    }
}

#[test]
fn a_new_break_at_a_kept_width_moves_centered_lines_back_to_the_left() {
    use smudge_core::style::{TextAlign, WritingDirection};
    setup();
    let style = TextStyle::default();
    let text = "Two short lines";
    let mut layout = TextLayout::new(text, &style, Some(80.0));
    let natural = glyph_positions(&layout);
    let centered = LinePlacement::new(200.0, TextAlign::Center, WritingDirection::LeftToRight);
    layout.place_lines(Some(80.0), centered);
    assert_ne!(glyph_positions(&layout), natural);
    layout.rebreak(Some(80.0));
    assert_eq!(glyph_positions(&layout), natural);
}
