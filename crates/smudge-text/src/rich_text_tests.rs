use std::rc::Rc;

use parley::FontWeight;
use smudge_core::geometry::Color;
use smudge_core::reactive::Owner;

use super::{Span, SpanChange, SpanStyle, span_change, span_font};
use crate::TextSystem;
use crate::layout::RichLayout;
use crate::style::TextStyle;

/// Two plain spans, the second in `color` when one is given.
fn spans(first: &str, second: &str, color: Option<Color>) -> Vec<Span> {
    vec![
        Span::new(first, SpanStyle::default()),
        Span::new(
            second,
            SpanStyle {
                color: color.map(Into::into),
                ..SpanStyle::default()
            },
        ),
    ]
}

#[test]
fn a_color_only_change_asks_for_paint() {
    let old = spans("Hello ", "world", None);
    let new = spans("Hello ", "world", Some(Color::rgb(200, 40, 40)));
    assert_eq!(span_change(&old, &new), SpanChange::Colors);
}

#[test]
fn a_text_or_font_change_asks_for_layout() {
    let old = spans("Hello ", "world", None);
    assert_eq!(
        span_change(&old, &spans("Hello ", "there", None)),
        SpanChange::Layout
    );
    let mut bold = old.clone();
    bold[1].style.weight = Some(FontWeight::BOLD);
    assert_eq!(span_change(&old, &bold), SpanChange::Layout);
    let mut link = old.clone();
    link[1].style.link = Some(Rc::new(|| {}));
    assert_eq!(span_change(&old, &link), SpanChange::Layout);
    assert_eq!(span_change(&old, &old[..1]), SpanChange::Layout);
}

#[test]
fn a_size_change_asks_for_layout_and_a_hint_change_for_nothing() {
    let old = spans("Hello ", "world", None);
    let mut smaller = old.clone();
    smaller[1].style.size = Some(12.0);
    assert_eq!(span_change(&old, &smaller), SpanChange::Layout);
    let mut hinted = old.clone();
    hinted[1].style.hint = Some(Rc::from("the world"));
    assert_eq!(span_change(&old, &hinted), SpanChange::Nothing);
}

#[test]
fn a_new_handler_on_a_link_changes_nothing_that_shows() {
    let mut old = spans("Hello ", "world", None);
    old[1].style.link = Some(Rc::new(|| {}));
    let mut new = old.clone();
    new[1].style.link = Some(Rc::new(|| {}));
    assert_eq!(span_change(&old, &new), SpanChange::Nothing);
}

#[test]
fn a_point_over_a_span_maps_to_that_span() {
    let _owner = Owner::new();
    TextSystem::bundled_only().install();
    let spans = spans("Hello ", "world", Some(Color::rgb(200, 40, 40)));
    let fonts: Vec<_> = [0..6, 6..11]
        .into_iter()
        .zip(&spans)
        .map(|(range, span)| (range, span_font(span)))
        .collect();
    let layout = RichLayout::new(
        "Hello world",
        &TextStyle::default(),
        &fonts,
        None,
        Default::default(),
    );
    let size = layout.size();
    let middle = size.height / 2.0;
    assert_eq!(layout.span_at(2.0, middle), Some(0), "the first letters");
    assert_eq!(
        layout.span_at(size.width - 2.0, middle),
        Some(1),
        "the last letters, which only a color sets apart"
    );
    assert_eq!(
        layout.span_at(size.width + 20.0, middle),
        None,
        "a point beside the text"
    );
}

/// The bundled faces the glyph runs of `layout` paint with, in run order.
#[cfg(feature = "bundled-fonts")]
fn faces(layout: &RichLayout) -> Vec<&'static str> {
    use parley::PositionedLayoutItem;

    let named = [
        (crate::fonts::SANS_REGULAR, "regular"),
        (crate::fonts::SANS_BOLD, "bold"),
        (crate::fonts::SANS_ITALIC, "italic"),
        (crate::fonts::SANS_BOLD_ITALIC, "bold italic"),
        (crate::fonts::MONO_REGULAR, "mono"),
    ];
    layout
        .layout
        .lines()
        .flat_map(|line| line.items().collect::<Vec<_>>())
        .filter_map(|item| match item {
            PositionedLayoutItem::GlyphRun(run) => {
                let data: &[u8] = run.run().font().data.as_ref();
                named
                    .iter()
                    .find(|(face, _)| *face == data)
                    .map(|(_, name)| *name)
            }
            PositionedLayoutItem::InlineBox(_) => None,
        })
        .collect()
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn emphasis_draws_with_the_bundled_italic_faces() {
    let _owner = Owner::new();
    TextSystem::bundled_only().install();
    let styles = [
        SpanStyle::default(),
        SpanStyle {
            italic: true,
            ..SpanStyle::default()
        },
        SpanStyle {
            italic: true,
            weight: Some(FontWeight::BOLD),
            ..SpanStyle::default()
        },
        SpanStyle {
            weight: Some(FontWeight::BOLD),
            ..SpanStyle::default()
        },
        SpanStyle {
            monospace: true,
            ..SpanStyle::default()
        },
    ];
    let texts = ["plain ", "emphasis ", "strong ", "bold ", "code"];
    let mut ranges = Vec::new();
    let mut text = String::new();
    for (part, style) in texts.iter().zip(&styles) {
        let start = text.len();
        text.push_str(part);
        ranges.push((start..text.len(), span_font(&Span::new("", style.clone()))));
    }
    let layout = RichLayout::new(
        &text,
        &TextStyle::default(),
        &ranges,
        None,
        Default::default(),
    );
    assert_eq!(
        faces(&layout),
        ["regular", "italic", "bold italic", "bold", "mono"],
        "each span draws with the bundled face of its style"
    );
}

/// Captures the paragraph's drawing operations from a headless frame.
fn paint_ops(harness: &mut smudge_test::Harness) -> Vec<smudge_core::paint::PaintOp> {
    harness
        .app()
        .frame()
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            smudge_core::paint::DisplayItem::Op(op) => Some(op.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn wrapped_backgrounds_paint_behind_glyphs_without_hanging_spaces() {
    use crate::layout::TextLayout;
    use smudge_core::paint::PaintOp;
    use smudge_core::style::px;
    TextSystem::bundled_only().install();
    let text = "one two three four five six seven eight   ";
    let background = Color::rgb(240, 215, 170);
    let mut harness = smudge_test::Harness::new(180.0, 220.0, 1.0, move || {
        smudge_core::widget::panel().child(
            super::rich_text(Rc::from([Span::new(
                text,
                SpanStyle {
                    background: Some(background.into()),
                    ..SpanStyle::default()
                },
            )]))
            .width(px(90.0)),
        )
    });
    harness.frame();
    let ops = paint_ops(&mut harness);
    let rects = ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::FillRect {
                rect,
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            } if *color == background => Some(*rect),
            _ => None,
        })
        .collect::<Vec<_>>();
    let expected = TextLayout::new(text, &TextStyle::default(), Some(90.0));
    assert!(expected.line_count() > 1);
    assert_eq!(rects.len(), expected.line_count());
    for (rect, line) in rects.iter().zip(expected.layout.lines()) {
        let metrics = line.metrics();
        assert!((rect.width() - metrics.advance + metrics.hanging_advance).abs() < 0.01);
        assert!((rect.height() - line.metrics().line_height).abs() < 0.01);
    }
    let first_glyph = ops
        .iter()
        .position(|op| matches!(op, PaintOp::Glyphs { .. }))
        .unwrap();
    let last_background = ops
        .iter()
        .rposition(|op| matches!(op, PaintOp::FillRect { brush: smudge_core::brush::Brush::Solid(color), .. } if *color == background))
        .unwrap();
    assert!(
        last_background < first_glyph,
        "all backgrounds are behind the paragraph's glyphs"
    );
}

#[test]
fn strikes_paint_only_marked_spans_in_their_resolved_foreground() {
    use smudge_core::paint::PaintOp;
    TextSystem::bundled_only().install();
    let red = Color::rgb(200, 30, 60);
    let mut harness = smudge_test::Harness::new(320.0, 100.0, 1.0, move || {
        super::rich_text(Rc::from([
            Span::new("plain ", SpanStyle::default()),
            Span::new(
                "xxxx",
                SpanStyle {
                    color: Some(red.into()),
                    strikethrough: true,
                    ..SpanStyle::default()
                },
            ),
            Span::new(
                " tail",
                SpanStyle {
                    strikethrough: true,
                    ..SpanStyle::default()
                },
            ),
        ]))
        .text_color(Color::BLACK)
    });
    harness.frame();
    let ops = paint_ops(&mut harness);
    let strikes = ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::FillRect {
                rect,
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            } => Some((*rect, *color)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(strikes.len(), 2, "plain spans have no strike");
    assert_eq!(strikes[0].1, red);
    assert_eq!(strikes[1].1, Color::BLACK);
    let glyphs = ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::Glyphs {
                origin,
                brush: smudge_core::brush::Brush::Solid(color),
                run,
            } => Some((origin, color, run)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(glyphs.len(), 3);
    for ((rect, color), (origin, ink, run)) in strikes.iter().zip(&glyphs[1..]) {
        assert_eq!(color, *ink);
        assert!((rect.x0 - origin.x - run.glyphs[0].x).abs() < 0.01);
        assert!(
            rect.y1 < origin.y + run.glyphs[0].y,
            "the strike is above the baseline"
        );
    }
}

#[cfg(feature = "bundled-fonts")]
#[test]
fn upright_overrides_follow_the_same_spans_in_paint_and_intrinsic_width() {
    use super::RichText;
    use smudge_core::paint::PaintOp;
    use smudge_core::reactive::{prelude::*, signal_local};
    use smudge_core::widget::panel;

    TextSystem::bundled_only().install();
    let mut pair = spans("WmWm", "WWmm", None);
    pair[1].style.italic = true;
    let pair: Rc<[Span]> = pair.into();
    let source = Rc::clone(&pair);
    let (base, set_base) = signal_local(true);
    let (mask, set_mask) = signal_local(None::<Rc<[bool]>>);
    let mut harness = smudge_test::Harness::new(240.0, 60.0, 1.0, move || {
        panel()
            .italic(move || base.get())
            .child(RichText::with_upright_spans(move || {
                (Rc::clone(&source), mask.get())
            }))
    });
    let mut check = |italic, mask: Option<Rc<[bool]>>, expected: [bool; 2]| {
        set_base.set(italic);
        let style = TextStyle {
            italic,
            ..TextStyle::default()
        };
        let measured = RichText::unwrapped_width_with_upright(
            &pair,
            &style,
            mask.as_deref().unwrap_or_default(),
        );
        set_mask.set(mask);
        harness.frame();
        let ops = paint_ops(&mut harness);
        let italic: Vec<_> = ops
            .iter()
            .filter_map(|op| match op {
                PaintOp::Glyphs { run, .. } => {
                    Some(run.font.data.as_ref().as_ref() == crate::fonts::SANS_ITALIC)
                }
                _ => None,
            })
            .collect();
        assert_eq!(italic, expected);
        let paragraph = harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.value.as_deref() == Some("WmWmWWmm"))
            .expect("the spans share one paragraph");
        let first = paragraph.text_runs.first().expect("the first span");
        let last = paragraph.text_runs.last().expect("the last span");
        let width = last.bounds.x1 - first.bounds.x0;
        assert!((measured - width).abs() < 0.01, "{measured} vs {width}");
        harness.assert_matches_full_repaint();
    };
    check(true, None, [true, true]);
    check(true, Some(Rc::from([true, false])), [false, true]);
    check(true, Some(Rc::from([true])), [true, true]);
    check(true, Some(Rc::from([false, true])), [true, false]);
    check(true, Some(Rc::from([true, true, true])), [true, true]);
    check(true, Some(Rc::from([true, true])), [false, false]);
    check(true, None, [true, true]);
    check(false, Some(Rc::from([true, false])), [false, true]);
}

#[test]
fn unwrapped_width_matches_max_content_of_a_formatted_paragraph() {
    use super::{RichText, set_spans};
    use smudge_core::style::{ComputedText, FontFamily};
    use smudge_core::widget::{AvailableSpace, MeasureInput, Widget};

    TextSystem::bundled_only().install();
    let spans = Rc::from([
        Span::new("AV\tTo", SpanStyle::default()),
        Span::new(
            "World",
            SpanStyle {
                size: Some(23.0),
                weight: Some(FontWeight::BOLD),
                italic: true,
                ..SpanStyle::default()
            },
        ),
        Span::new(
            " = 1;",
            SpanStyle {
                monospace: true,
                ..SpanStyle::default()
            },
        ),
    ]);
    let mut paragraph = RichText::new(
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
    );
    set_spans(&mut paragraph, Rc::clone(&spans));
    for family in [FontFamily::Monospace, FontFamily::SansSerif] {
        let text = ComputedText {
            family: Some(family.into()),
            size: 17.0,
            ..ComputedText::default()
        };
        paragraph.text_changed(&text);
        let size = paragraph
            .measure(MeasureInput {
                known_width: None,
                known_height: None,
                available_width: AvailableSpace::MaxContent,
                available_height: AvailableSpace::MaxContent,
                scale: 1.0,
            })
            .expect("a paragraph has intrinsic size");
        assert_eq!(
            RichText::unwrapped_width(&spans, &TextStyle::from(&text)),
            size.width
        );
    }
}

#[test]
fn text_in_a_max_content_grid_column_draws_on_one_line() {
    use smudge_core::paint::PaintOp;
    use smudge_core::style::{Display, Track, px};
    use smudge_core::widget::panel;
    TextSystem::bundled_only().install();
    let headers = [
        "First column",
        "Second column",
        "Third column",
        "Fourth column",
    ];
    let mut harness = smudge_test::Harness::new(120.0, 200.0, 1.0, move || {
        let mut grid = panel()
            .display(Display::Grid)
            .grid_columns(vec![Track::MaxContent; headers.len()]);
        for header in headers {
            grid = grid.child(panel().padding(px(6.0)).border(1.0).child(super::rich_text(
                Rc::from([Span::new(
                    header,
                    SpanStyle {
                        weight: Some(FontWeight::BOLD),
                        ..SpanStyle::default()
                    },
                )]),
            )));
        }
        panel().width(px(120.0)).child(grid)
    });
    harness.frame();
    let baselines: Vec<f32> = paint_ops(&mut harness)
        .iter()
        .filter_map(|op| match op {
            PaintOp::Glyphs { origin, run, .. } => {
                let baselines = run.glyphs.iter().map(|glyph| origin.y + glyph.y);
                Some(baselines.collect::<Vec<_>>())
            }
            _ => None,
        })
        .flatten()
        .collect();
    assert!(!baselines.is_empty());
    assert!(
        baselines.iter().all(|y| *y == baselines[0]),
        "each cell draws on one line: {baselines:?}"
    );
}

#[test]
fn memoized_unwrapped_width_follows_a_new_font_preference() {
    use crate::GenericFamily;
    use smudge_core::reactive::{Get, Memo};

    TextSystem::bundled_only().install();
    let owner = Owner::new();
    let width = owner.with(|| {
        Memo::new(|| {
            let style = TextStyle {
                family: GenericFamily::SansSerif.into(),
                ..TextStyle::default()
            };
            super::RichText::unwrapped_width(&spans("iiii", "iiii", None), &style)
        })
    });
    let before = width.get();
    TextSystem::with(|system| {
        system
            .prefer_family(GenericFamily::SansSerif, "Noto Sans Mono")
            .expect("bundled mono is registered")
    });
    assert!(width.get() > before);
}

#[test]
fn a_styled_span_reveals_both_fallback_font_runs() {
    let mut system = TextSystem::bundled_only();
    system
        .register_font(include_bytes!("../tests/assets/SmudgeWordsOnly.ttf"))
        .unwrap();
    system
        .register_font(include_bytes!("../tests/assets/SmudgeFullStopOnly.ttf"))
        .unwrap();
    system.install();
    let style = TextStyle::from(&smudge_core::style::ComputedText {
        family: Some(
            vec![
                smudge_core::style::FontFamily::named("Smudge Words Only"),
                smudge_core::style::FontFamily::named("Smudge Full Stop Only"),
            ]
            .into(),
        ),
        ..Default::default()
    });
    let font = span_font(&Span::new("", Default::default()));
    let layout = RichLayout::new("a.", &style, &[(0..2, font)], None, Default::default());
    let line = layout.layout.lines().next().unwrap();
    let runs: Vec<_> = line
        .items()
        .filter_map(|item| match item {
            parley::PositionedLayoutItem::GlyphRun(run) => Some(run),
            _ => None,
        })
        .collect();
    assert_eq!(runs.len(), 2);
    assert_ne!(runs[0].run().font(), runs[1].run().font());
    for byte in [0, 1] {
        let rect = layout
            .text_run_bounds(byte, 0, f32::INFINITY, None, &mut Vec::new())
            .unwrap();
        let ink = layout
            .text_run_bounds(byte, 0, 1.0, None, &mut Vec::new())
            .unwrap();
        assert_eq!((ink.x0, ink.x1), (rect.x0, rect.x1));
        assert!(ink.height() < rect.height());
        assert_eq!(rect.x0, runs[0].offset());
        assert_eq!(rect.x1, runs[1].offset() + runs[1].advance());
    }
}

#[test]
fn zero_advance_mark_reveals_its_origin_and_fitting_font_metrics() {
    TextSystem::bundled_only().install();
    let mark = "\u{301}";
    let layout = RichLayout::new(
        mark,
        &TextStyle {
            size: 40.0,
            ..Default::default()
        },
        &[(0..mark.len(), Default::default())],
        None,
        Default::default(),
    );
    let bounds = |height| {
        layout
            .text_run_bounds(0, 0, height, None, &mut Vec::new())
            .unwrap()
    };
    let full = bounds(120.0);
    let tight = bounds(1.0);
    assert!(
        full.y0 < tight.y0 && full.y1 > tight.y1,
        "full {full:?}, tight {tight:?}"
    );
    assert!(tight.x0 < 0.0);
    assert_eq!(tight.x1, 0.0);
    assert_eq!((full.x0, full.x1), (tight.x0, tight.x1));
}

#[test]
fn measured_span_includes_italic_ink_at_both_edges() {
    TextSystem::bundled_only().install();
    let text = "j⁷";
    let font = span_font(&Span::new(
        text,
        SpanStyle {
            italic: true,
            size: Some(60.0),
            ..Default::default()
        },
    ));
    let layout = RichLayout::new(
        text,
        &TextStyle::default(),
        &[(0..text.len(), font)],
        None,
        Default::default(),
    );
    let runs = crate::glyphs::rich_glyph_runs(&layout).runs;
    let ink = runs
        .iter()
        .map(|(run, _)| run.ink_bounds)
        .reduce(smudge_core::geometry::Rect::union)
        .unwrap();
    for height in [1.0, f32::INFINITY] {
        let bounds = layout
            .text_run_bounds(0, 0, height, None, &mut Vec::new())
            .unwrap();
        assert!(
            bounds.x0 <= ink.x0 + 1.0 && bounds.x1 >= ink.x1 - 1.0,
            "{bounds:?} around {ink:?}"
        );
    }
}

#[test]
fn combining_mark_at_a_span_boundary_reveals_its_source_span() {
    TextSystem::bundled_only().install();
    let mut text = super::RichText::new(
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
    );
    super::set_spans(&mut text, spans("prefix a", "\u{301} suffix", None).into());
    text.style.size = 40.0;
    text.shape_and_break(None);
    let bounds = |byte| super::RichText::text_run_bounds(|| Some(byte))(&text, 1.0);
    let mark = bounds(8).unwrap();
    assert_eq!(mark, bounds(11).unwrap());
    assert!(mark.x0 > bounds(7).unwrap().x0);
    assert_eq!(bounds(usize::MAX), None);
}

#[test]
fn a_period_keeps_the_color_glyph_in_the_revealed_ink() {
    use smudge_core::clipboard::MemoryClipboard;
    use smudge_core::element::RevealOrder;
    use smudge_core::style::{FontFamilies, FontFamily};
    use std::cell::Cell;
    for (font, family) in [
        (smudge_test::COLR_FONT, smudge_test::COLR_FAMILY),
        (smudge_test::CBDT_FONT, smudge_test::CBDT_FAMILY),
    ] {
        let mut system = TextSystem::bundled_only();
        system.register_font(font).unwrap();
        system.install();
        let measured = Rc::new(Cell::new(None));
        let found = measured.clone();
        let mut harness = smudge_test::Harness::new(120.0, 100.0, 1.0, move || {
            let families: FontFamilies =
                Rc::from([FontFamily::named(family), FontFamily::named("Noto Sans")]);
            super::rich_text(Rc::from([Span::new("😀.", Default::default())]))
                .font_family(families)
                .font_size(40.0)
                .reveal_measured(move || {
                    let found = found.clone();
                    Some((RevealOrder::now(), move |text: &super::RichText, _| {
                        found.set(super::RichText::text_run_bounds(|| Some(0))(text, 1.0));
                        None
                    }))
                })
        });
        harness
            .app()
            .set_clipboard(Box::new(MemoryClipboard::default()));
        harness.frame();
        let pixels = harness.ink_bounds().unwrap();
        let bounds = measured.get().unwrap();
        assert!(pixels.height() > 30.0, "{family}: {pixels:?}");
        let (above, below) = if family == smudge_test::CBDT_FAMILY {
            (3.0, 4.0)
        } else {
            (0.0, 0.0)
        };
        assert_eq!(
            (bounds.y0.round(), bounds.y1.round()),
            (pixels.y0 - above, pixels.y1 + below),
            "{family}: {bounds:?} around painted rows {pixels:?}"
        );
    }
}

#[test]
fn short_reveal_keeps_zero_advance_fallback_metrics() {
    use smudge_core::style::{ComputedText, FontFamily};

    let mut system = TextSystem::bundled_only();
    system.register_font(smudge_test::VARIABLE_FONT).unwrap();
    system.install();
    let style = TextStyle::from(&ComputedText {
        family: Some(
            vec![
                FontFamily::named(smudge_test::VARIABLE_FAMILY),
                FontFamily::named("Noto Sans"),
            ]
            .into(),
        ),
        size: 40.0,
        ..Default::default()
    });
    for text in ["\u{200b}⁷", "⁷\u{200b}"] {
        let layout = RichLayout::new(
            text,
            &style,
            &[(0..text.len(), Default::default())],
            None,
            Default::default(),
        );
        let line = layout.layout.lines().next().unwrap();
        let space = line
            .items()
            .find_map(|item| match item {
                parley::PositionedLayoutItem::GlyphRun(run) if run.advance() == 0.0 => Some(run),
                _ => None,
            })
            .unwrap();
        let metrics = space.run().font_metrics();
        let bounds = layout
            .text_run_bounds(0, 0, 1.0, None, &mut Vec::new())
            .unwrap();
        assert_eq!(
            (bounds.y0, bounds.y1),
            (
                space.baseline() - metrics.ascent,
                space.baseline() + metrics.descent
            )
        );
        assert_eq!((bounds.x0, bounds.x1), (0.0, line.metrics().advance));
    }
}

#[test]
fn short_reveal_keeps_measured_layers_and_uses_metrics_for_unavailable_geometry() {
    let original = smudge_test::COLR_FONT;
    let table = smudge_test::table(original, b"COLR").unwrap();
    let start = table.as_ptr() as usize - original.as_ptr() as usize;
    for loose_clip in [false, true] {
        for (last_format, last_glyph) in [(10, 0u16), (10, u16::MAX), (255, 0)] {
            let mut font = original.to_vec();
            let colr = &mut font[start..start + table.len()];
            colr[0x5c..0x62].copy_from_slice(&[1, 2, 0, 0, 0, 13]);
            colr[0x1f9..0x1fb].copy_from_slice(&19u16.to_be_bytes());
            colr[0x20f..0x213].copy_from_slice(&(1024i32 << 16).to_be_bytes());
            colr[0x213] = last_format;
            colr[0x217..0x219].copy_from_slice(&last_glyph.to_be_bytes());
            if loose_clip {
                colr[0x252..0x256].copy_from_slice(&[0, 19, 0, 19]);
                colr[0x272..0x274].copy_from_slice(&3000i16.to_be_bytes());
            }
            let mut system = TextSystem::bundled_only();
            system.register_font(font).unwrap();
            system.install();
            let style = TextStyle {
                family: parley::FontFamily::named(smudge_test::COLR_FAMILY),
                size: 40.0,
                ..Default::default()
            };
            let text = "\u{e000}";
            let layout = RichLayout::new(
                text,
                &style,
                &[(0..text.len(), Default::default())],
                None,
                Default::default(),
            );
            let line = layout.layout.lines().next().unwrap();
            let parley::PositionedLayoutItem::GlyphRun(run) = line.items().next().unwrap() else {
                panic!("expected the color glyph");
            };
            let metrics = run.run().font_metrics();
            let bounds = layout
                .text_run_bounds(0, 0, 1.0, None, &mut Vec::new())
                .unwrap();
            let expected_bottom = if last_format == 10 && last_glyph == 0 {
                run.baseline() - 40.0
            } else {
                run.baseline() + metrics.descent
            };
            assert_eq!(
                (bounds.y0, bounds.y1),
                (run.baseline() - 72.0, expected_bottom),
                "loose clip {loose_clip}, layer format {last_format}, glyph {last_glyph}"
            );
        }
    }
}

#[test]
fn a_remeasured_rtl_span_reveals_where_it_will_paint() {
    TextSystem::bundled_only().install();
    let mut text = super::RichText::new(
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
    );
    text.direction = super::WritingDirection::RightToLeft;
    super::set_spans(&mut text, spans("אב ", "גד", None).into());
    text.shape_and_break(Some(120.0));
    text.update_content_width(120.0);
    super::set_spans(&mut text, spans("א ", "גד", None).into());
    text.shape_and_break(Some(120.0));
    let query = super::RichText::text_run_bounds(|| Some("א ".len()));
    let measured = query(&text, 12.0).unwrap();
    text.update_content_width(120.0);
    assert_eq!(measured, query(&text, 12.0).unwrap());
}
