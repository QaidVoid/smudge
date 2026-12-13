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
            PaintOp::FillRect { rect, color, .. } if *color == background => Some(*rect),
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
        .position(|op| matches!(op, PaintOp::Glyphs(_)))
        .unwrap();
    let last_background = ops
        .iter()
        .rposition(|op| matches!(op, PaintOp::FillRect { color, .. } if *color == background))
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
            PaintOp::FillRect { rect, color, .. } => Some((*rect, *color)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(strikes.len(), 2, "plain spans have no strike");
    assert_eq!(strikes[0].1, red);
    assert_eq!(strikes[1].1, Color::BLACK);
    let glyphs = ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::Glyphs(run) => Some(run),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(glyphs.len(), 3);
    for ((rect, color), run) in strikes.iter().zip(&glyphs[1..]) {
        assert_eq!(*color, run.color);
        assert!((rect.x0 - run.glyphs[0].x).abs() < 0.01);
        assert!(
            rect.y1 < run.glyphs[0].y,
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
                PaintOp::Glyphs(run) => {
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
            PaintOp::Glyphs(run) => {
                Some(run.glyphs.iter().map(|glyph| glyph.y).collect::<Vec<_>>())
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
