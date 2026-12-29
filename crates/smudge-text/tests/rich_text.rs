//! Whole-frame behavior of the rich text paragraph, driven through the
//! headless harness with the bundled fonts.

use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::ColorScheme;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use insta::assert_binary_snapshot;
use smudge_core::element::{Element, TOOLTIP_DELAY};
use smudge_core::geometry::{Color, Point, Rect, Size};
use smudge_core::input::{Key, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, SemanticsNode};
use smudge_core::style::{Align, px};
use smudge_core::text::TextScale;
use smudge_core::widget::panel;
use smudge_core::window::Cursor;
use smudge_test::Harness;
use smudge_text::{
    FontWeight, RichText, RichTextExt, RichTextWrapExt, Span, SpanStyle, TextSystem, rich_text,
};

/// The window the paragraphs sit in.
const WINDOW: (f32, f32) = (320.0, 120.0);

/// Where the paragraph sits in the window, so its rectangle is not the
/// window's.
const INSET: f32 = 20.0;

/// A plain span of `text`.
fn plain(text: &str) -> Span {
    Span::new(text, SpanStyle::default())
}

/// A link span of `text` whose handler counts its runs in `clicks`.
fn link(text: &str, clicks: &Rc<Cell<u32>>) -> Span {
    let clicks = Rc::clone(clicks);
    Span::new(
        text,
        SpanStyle {
            link: Some(Rc::new(move || clicks.set(clicks.get() + 1))),
            ..SpanStyle::default()
        },
    )
}

/// Builds a harness that shows the spans `spans` returns, sized to their
/// text and inset from the window's top left.
fn harness(spans: impl Fn() -> Rc<[Span]> + 'static) -> Harness {
    shaped_harness(spans, |paragraph| paragraph)
}

/// Builds a harness like [`harness`] whose paragraph `shape` sizes.
fn shaped_harness(
    spans: impl Fn() -> Rc<[Span]> + 'static,
    shape: impl Fn(Element<RichText>) -> Element<RichText> + 'static,
) -> Harness {
    TextSystem::bundled_only().install();
    let spans = Rc::new(spans);
    let shape = Rc::new(shape);
    Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
        let spans = Rc::clone(&spans);
        panel()
            .column()
            .align_items(Align::Start)
            .padding(px(INSET))
            .child(shape(rich_text(move || spans())))
    })
}

/// The rectangle of the paragraph, as left, top, right and bottom, from
/// the layout dump.
fn paragraph_rect(harness: &Harness) -> (f32, f32, f32, f32) {
    let dump = harness.layout_dump();
    let line = dump
        .lines()
        .find(|line| line.contains("RichText ["))
        .expect("the layout holds the paragraph");
    let start = line
        .find("RichText [")
        .expect("the line names the paragraph")
        + "RichText [".len();
    let values: Vec<f32> = line[start..line.len() - 1]
        .split(", ")
        .map(|value| value.parse().expect("the rectangle is numbers"))
        .collect();
    (values[0], values[1], values[2], values[3])
}

/// A point on the first line of the paragraph, `x` pixels into it.
fn on_first_line(harness: &Harness, x: f32) -> Point {
    let (left, top, _, _) = paragraph_rect(harness);
    Point {
        x: left + x,
        y: top + 8.0,
    }
}

#[test]
fn a_color_only_change_repaints_without_layout_inside_the_paragraph() {
    let color = RwSignal::new(Color::rgb(20, 120, 220));
    let bound = color.clone();
    let mut harness = harness(move || {
        Rc::from([
            plain("Status: "),
            Span::new(
                "running",
                SpanStyle {
                    color: Some(bound.get().into()),
                    ..SpanStyle::default()
                },
            ),
        ])
    });
    harness.frame();

    color.set(Color::rgb(220, 60, 40));
    let report = harness.frame();

    assert!(
        !report.layout_ran,
        "a color change never lays the paragraph out"
    );
    assert!(!report.damage.is_empty(), "the color change shows");
    let (left, top, right, bottom) = paragraph_rect(&harness);
    for rect in &report.damage {
        assert!(
            rect.x as f32 >= left - 1.0
                && rect.y as f32 >= top - 1.0
                && (rect.x + rect.width) as f32 <= right + 1.0
                && (rect.y + rect.height) as f32 <= bottom + 1.0,
            "the damage {rect:?} reaches past the paragraph"
        );
    }
    harness.assert_matches_full_repaint();
}

#[test]
fn a_text_change_lays_the_paragraph_out() {
    let text = RwSignal::new(String::from("short"));
    let bound = text.clone();
    let mut harness = harness(move || Rc::from([plain(&bound.get())]));
    harness.frame();

    text.set(String::from("a much longer text"));
    let report = harness.frame();

    assert!(report.layout_ran, "a text change lays the paragraph out");
    harness.assert_matches_full_repaint();
}

#[test]
fn emergency_wrapping_reflows_mounted_rich_text_without_changing_its_value() {
    const WIDTH: f32 = 80.0;
    const FIRST: &str = "LongUnbrokenIdentifier";
    const SECOND: &str = "AvecUneLettreAccentuéee";
    let source = format!("{FIRST}{SECOND}");
    let enabled = RwSignal::new(false);
    let bound = enabled.clone();
    let mut harness = shaped_harness(
        || Rc::from([plain(FIRST), plain(SECOND)]),
        move |paragraph| {
            let bound = bound.clone();
            paragraph
                .width(px(WIDTH))
                .overflow_wrap_anywhere(move || bound.get())
        },
    );
    let paragraph = |harness: &mut Harness| {
        harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.role == Role::Label)
            .expect("the paragraph projects")
    };
    let lines = |node: &SemanticsNode| {
        node.text_runs
            .iter()
            .filter(|run| !run.continues_line)
            .count()
    };

    harness.frame();
    let original = paragraph(&mut harness);
    assert_eq!(lines(&original), 1);
    assert!(
        original
            .text_runs
            .iter()
            .any(|run| run.bounds.width() > WIDTH)
    );

    enabled.set(true);
    assert!(harness.frame().layout_ran);
    let wrapped = paragraph(&mut harness);
    assert_eq!(wrapped.id, original.id);
    assert!(lines(&wrapped) > 1);
    assert!(
        wrapped
            .text_runs
            .iter()
            .all(|run| run.bounds.width() <= WIDTH)
    );
    assert_eq!(wrapped.value.as_deref(), Some(source.as_str()));
    let joined: String = wrapped
        .text_runs
        .iter()
        .map(|run| run.text.as_str())
        .collect();
    assert_eq!(joined, source);

    enabled.set(false);
    assert!(harness.frame().layout_ran);
    let restored = paragraph(&mut harness);
    assert_eq!(restored.id, original.id);
    assert_eq!(restored.text_runs, original.text_runs);
}

#[test]
fn a_click_on_a_link_runs_its_handler_once_and_a_click_beside_it_none() {
    let clicks = Rc::new(Cell::new(0));
    let shared = Rc::clone(&clicks);
    let mut harness = harness(move || Rc::from([link("guide", &shared), plain(" and more words")]));
    harness.frame();

    harness.click(on_first_line(&harness, 6.0));
    harness.frame();
    assert_eq!(
        clicks.get(),
        1,
        "the click on the link ran its handler once"
    );

    let (left, _, right, _) = paragraph_rect(&harness);
    harness.click(on_first_line(&harness, right - left - 4.0));
    harness.frame();
    assert_eq!(
        clicks.get(),
        1,
        "a click on the plain words ran the handler"
    );

    harness.assert_matches_full_repaint();
}

#[test]
fn a_press_that_leaves_the_link_before_its_release_runs_nothing() {
    let clicks = Rc::new(Cell::new(0));
    let shared = Rc::clone(&clicks);
    let mut harness = harness(move || Rc::from([link("guide", &shared), plain(" and more words")]));
    harness.frame();

    let (left, _, right, _) = paragraph_rect(&harness);
    harness.button_down(on_first_line(&harness, 6.0));
    harness.button_up(on_first_line(&harness, right - left - 4.0));
    harness.frame();

    assert_eq!(clicks.get(), 0, "a release off the link ran the handler");
}

#[test]
fn the_pointer_shows_the_pointing_cursor_over_a_link_only() {
    let clicks = Rc::new(Cell::new(0));
    let shared = Rc::clone(&clicks);
    let mut harness = harness(move || Rc::from([link("guide", &shared), plain(" and more words")]));
    harness.frame();

    harness.move_to(on_first_line(&harness, 6.0));
    harness.frame();
    assert_eq!(harness.app().cursor(), Cursor::Pointer, "over the link");

    let (left, _, right, _) = paragraph_rect(&harness);
    let report = {
        harness.move_to(on_first_line(&harness, right - left - 4.0));
        harness.frame()
    };
    assert_eq!(
        harness.app().cursor(),
        Cursor::Default,
        "over the plain words"
    );
    assert_eq!(report.nodes_painted, 0, "a cursor change paints nothing");
}

/// The tooltip the window shows, if it shows one that reads `text`.
fn tooltip_reading(harness: &mut Harness, text: &str) -> Option<SemanticsNode> {
    let nodes = harness.app().semantics_nodes();
    let reads = nodes
        .iter()
        .any(|node| node.value.as_deref() == Some(text) || node.label.as_deref() == Some(text));
    nodes
        .into_iter()
        .find(|node| node.role == Role::Tooltip)
        .filter(|_| reads)
}

/// A span of `text` with `hint`, a link when `clicks` is given.
fn hinted(text: &str, hint: &str, clicks: Option<&Rc<Cell<u32>>>) -> Span {
    let mut span = match clicks {
        Some(clicks) => link(text, clicks),
        None => plain(text),
    };
    span.style.hint = Some(Rc::from(hint));
    span
}

/// Rests the pointer at `point` for as long as a tooltip waits.
fn rest_at(harness: &mut Harness, point: Point) {
    harness.move_to(point);
    harness.advance(TOOLTIP_DELAY + Duration::from_millis(10));
    harness.frame();
}

#[test]
fn resting_on_a_hinted_link_shows_its_hint_and_leaving_hides_it() {
    let clicks = Rc::new(Cell::new(0));
    let shared = Rc::clone(&clicks);
    let mut harness = harness(move || {
        Rc::from([
            hinted("guide", "https://example.com/guide", Some(&shared)),
            plain(" and more words"),
        ])
    });
    harness.frame();

    let point = on_first_line(&harness, 6.0);
    rest_at(&mut harness, point);
    assert!(
        tooltip_reading(&mut harness, "https://example.com/guide").is_some(),
        "the hint shows"
    );

    let (left, _, right, _) = paragraph_rect(&harness);
    harness.move_to(on_first_line(&harness, right - left - 4.0));
    harness.frame();
    assert!(
        tooltip_reading(&mut harness, "https://example.com/guide").is_none(),
        "leaving the link hides it"
    );
}

#[test]
fn a_hint_on_a_span_with_no_link_neither_responds_nor_shows() {
    let mut harness = harness(|| {
        Rc::from([
            hinted("guide", "https://example.com/guide", None),
            plain(" and more words"),
        ])
    });
    harness.frame();

    let point = on_first_line(&harness, 6.0);
    rest_at(&mut harness, point);
    assert_eq!(
        harness.app().cursor(),
        Cursor::Default,
        "no pointing cursor"
    );
    assert!(
        tooltip_reading(&mut harness, "https://example.com/guide").is_none(),
        "no tooltip"
    );
}

#[test]
fn a_hint_opens_below_its_link_s_line_not_below_the_paragraph() {
    let clicks = Rc::new(Cell::new(0));
    let shared = Rc::clone(&clicks);
    let mut harness = shaped_harness(
        move || {
            Rc::from([
                hinted("guide", "https://example.com/guide", Some(&shared)),
                plain(" and enough plain words to wrap onto three lines"),
            ])
        },
        |paragraph| paragraph.width(px(160.0)),
    );
    harness.frame();
    let (_, top, _, bottom) = paragraph_rect(&harness);
    let line = (bottom - top) / 3.0;
    assert!(line > 10.0, "the paragraph has three lines");

    let point = on_first_line(&harness, 6.0);
    rest_at(&mut harness, point);
    let tip = tooltip_reading(&mut harness, "https://example.com/guide").expect("the hint shows");
    assert!(
        tip.bounds.y0 >= top + line - 1.0 && tip.bounds.y0 < top + 2.0 * line,
        "below the first line at {}, the paragraph spans {top} to {bottom}",
        tip.bounds.y0
    );
}

#[test]
fn a_paragraph_of_styled_spans_draws_as_designed() {
    let clicks = Rc::new(Cell::new(0));
    let shared = Rc::clone(&clicks);
    let mut harness = harness(move || {
        Rc::from([
            plain("Run "),
            Span::new(
                "cargo test",
                SpanStyle {
                    monospace: true,
                    ..SpanStyle::default()
                },
            ),
            plain(", read the "),
            link("guide", &shared),
            plain(", and mind the "),
            Span::new(
                "warnings",
                SpanStyle {
                    weight: Some(FontWeight::BOLD),
                    color: Some(Color::rgb(200, 60, 40).into()),
                    ..SpanStyle::default()
                },
            ),
            plain(" in "),
            Span::new(
                "italic",
                SpanStyle {
                    italic: true,
                    ..SpanStyle::default()
                },
            ),
            plain(" and "),
            Span::new(
                "bold italic",
                SpanStyle {
                    italic: true,
                    weight: Some(FontWeight::BOLD),
                    ..SpanStyle::default()
                },
            ),
            plain(" text that wraps across lines."),
        ])
    });
    harness.frame();

    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn a_click_inside_the_paragraph_but_off_its_text_runs_nothing() {
    let clicks = Rc::new(Cell::new(0));
    let shared = Rc::clone(&clicks);
    let mut harness = shaped_harness(
        move || Rc::from([link("guide", &shared)]),
        |paragraph| paragraph.width(px(260.0)).height(px(80.0)),
    );
    harness.frame();

    // Beside the link on its line, and below it, inside the paragraph's
    // rectangle both times.
    harness.click(on_first_line(&harness, 200.0));
    let (left, top, _, _) = paragraph_rect(&harness);
    let below = Point {
        x: left + 6.0,
        y: top + 60.0,
    };
    harness.click(below);
    harness.frame();
    assert_eq!(clicks.get(), 0, "a click off the text ran the link");

    harness.move_to(below);
    harness.frame();
    assert_eq!(harness.app().cursor(), Cursor::Default, "below the link");
}

#[test]
fn a_link_that_wraps_takes_a_click_on_its_second_line() {
    let clicks = Rc::new(Cell::new(0));
    let shared = Rc::clone(&clicks);
    let mut harness = shaped_harness(
        move || {
            Rc::from([link(
                "a link long enough to wrap onto a second line",
                &shared,
            )])
        },
        |paragraph| paragraph.width(px(120.0)),
    );
    harness.frame();

    let (left, top, _, bottom) = paragraph_rect(&harness);
    assert!(bottom - top > 30.0, "the link wraps");
    harness.click(Point {
        x: left + 6.0,
        y: top + 26.0,
    });
    harness.frame();
    assert_eq!(
        clicks.get(),
        1,
        "the second line of the link took the click"
    );
}

#[test]
fn a_press_on_plain_words_reaches_the_row_around_the_paragraph() {
    TextSystem::bundled_only().install();
    let clicks = Rc::new(Cell::new(0));
    let rows = Rc::new(Cell::new(0));
    let shared = Rc::clone(&clicks);
    let row_presses = Rc::clone(&rows);
    let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
        let shared = Rc::clone(&shared);
        let row_presses = Rc::clone(&row_presses);
        panel()
            .column()
            .align_items(Align::Start)
            .padding(px(INSET))
            .on_press(move || row_presses.set(row_presses.get() + 1))
            .child(rich_text(move || {
                Rc::from([link("guide", &shared), plain(" and more words")])
            }))
    });
    harness.frame();

    let (left, _, right, _) = paragraph_rect(&harness);
    harness.click(on_first_line(&harness, right - left - 4.0));
    assert_eq!(rows.get(), 1, "the row took the press on the plain words");
    assert_eq!(clicks.get(), 0);

    harness.click(on_first_line(&harness, 6.0));
    assert_eq!(clicks.get(), 1, "the link took the press on it");
    assert_eq!(rows.get(), 1, "the row did not take the press on the link");
}

#[test]
fn a_theme_switch_repaints_a_link_in_the_new_link_color_without_layout() {
    let clicks = Rc::new(Cell::new(0));
    let shared = Rc::clone(&clicks);
    let mut harness = harness(move || Rc::from([plain("Read the "), link("guide", &shared)]));
    harness.frame();

    harness.app().set_color_scheme(Some(ColorScheme::Dark));
    let report = harness.frame();

    assert!(
        !report.layout_ran,
        "a theme switch never lays the paragraph out"
    );
    assert_eq!(report.nodes_painted, 1, "the paragraph repaints");
    harness.assert_matches_full_repaint();
}

#[test]
fn a_link_whose_handler_replaces_the_spans_leaves_plain_text() {
    let opened = RwSignal::new(false);
    let mut harness = harness(move || {
        let opened = opened.clone();
        if opened.get() {
            Rc::from([plain("Opened.")])
        } else {
            Rc::from([Span::link("open", move || opened.set(true))])
        }
    });
    harness.frame();

    let at = on_first_line(&harness, 6.0);
    harness.move_to(at);
    harness.frame();
    assert_eq!(harness.app().cursor(), Cursor::Pointer, "over the link");
    harness.click(at);
    harness.frame();

    assert_eq!(
        harness.app().cursor(),
        Cursor::Default,
        "the link under the pointer is gone"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_link_that_relabels_itself_keeps_the_pointing_cursor_under_a_still_pointer() {
    let clicks = RwSignal::new(0u32);
    let mut harness = harness(move || {
        let clicks = clicks.clone();
        let label = format!("clicked {} times", clicks.get());
        Rc::from([Span::link(label, move || {
            clicks.update(|count| *count += 1)
        })])
    });
    harness.frame();

    let at = on_first_line(&harness, 6.0);
    harness.move_to(at);
    harness.click(at);
    harness.frame();
    harness.frame();

    assert_eq!(
        harness.app().cursor(),
        Cursor::Pointer,
        "the relabelled link is still under the pointer"
    );
}

#[test]
fn a_link_that_moves_under_a_still_pointer_shows_the_pointing_cursor() {
    TextSystem::bundled_only().install();
    let gap = RwSignal::new(40.0f32);
    let bound = gap.clone();
    let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
        let bound = bound.clone();
        panel()
            .column()
            .align_items(Align::Start)
            .padding(px(INSET))
            .child(panel().height(move || px(bound.get())))
            .child(rich_text(Rc::from([Span::link("guide", || {})])))
    });
    harness.frame();

    // The pointer rests where the link lands once the gap above it closes.
    harness.move_to(Point {
        x: INSET + 6.0,
        y: INSET + 8.0,
    });
    harness.frame();
    assert_eq!(
        harness.app().cursor(),
        Cursor::Default,
        "the gap is under it"
    );

    gap.set(0.0);
    harness.frame();
    assert_eq!(
        harness.app().cursor(),
        Cursor::Pointer,
        "the link moved under the pointer"
    );
}

#[test]
fn monospace_draws_its_missing_bold_and_italic_synthesized() {
    let mono = |text: &str, weight: Option<FontWeight>, italic: bool| {
        Span::new(
            text,
            SpanStyle {
                monospace: true,
                weight,
                italic,
                ..SpanStyle::default()
            },
        )
    };
    let synthesized = RwSignal::new(true);
    let read = synthesized.clone();
    let mut harness = harness(move || {
        let synthesized = read.get();
        let weight = synthesized.then_some(FontWeight::BOLD);
        Rc::from([
            mono("regular ", None, false),
            mono("bold ", weight, false),
            mono("italic ", None, synthesized),
            mono("bold italic", weight, synthesized),
        ])
    });
    harness.frame();
    assert_binary_snapshot!(".png", harness.png());

    for synthesized_now in [false, true] {
        synthesized.set(synthesized_now);
        let report = harness.frame();
        assert!(!report.full, "the change repaints only what it damaged");
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn a_padded_paragraph_draws_and_takes_link_clicks_inside_its_padding() {
    let clicks = Rc::new(Cell::new(0));
    let shared = Rc::clone(&clicks);
    let mut harness = shaped_harness(
        move || Rc::from([link("guide", &shared)]),
        |paragraph| {
            paragraph.padding_xy(Size {
                width: 40.0,
                height: 20.0,
            })
        },
    );
    harness.frame();

    let (left, top, _, _) = paragraph_rect(&harness);
    let ink = harness.ink_bounds().expect("the paragraph draws its link");
    assert!(
        ink.x0 >= left + 40.0 && ink.y0 >= top + 20.0,
        "the text starts inside the padding, at {ink:?}"
    );

    harness.click(Point {
        x: (ink.x0 + ink.x1) / 2.0,
        y: (ink.y0 + ink.y1) / 2.0,
    });
    harness.frame();
    assert_eq!(clicks.get(), 1, "a click on the drawn link ran its handler");
}

/// The projected paragraph of a harness that shows `spans`.
fn projected(spans: Vec<Span>) -> (Harness, smudge_core::semantics::SemanticsNode) {
    TextSystem::bundled_only().install();
    let spans: Rc<[Span]> = Rc::from(spans);
    let mut harness = Harness::new(400.0, 100.0, 1.0, move || {
        panel().child(rich_text(Rc::clone(&spans)))
    });
    harness.frame();
    let node = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == smudge_core::semantics::Role::Label)
        .expect("the paragraph projects");
    (harness, node)
}

#[test]
fn a_link_in_a_paragraph_reaches_a_reader_and_its_press() {
    let presses = Rc::new(Cell::new(0));
    let counted = presses.clone();
    let (mut harness, node) = projected(vec![
        Span::new("see ", SpanStyle::default()),
        Span::link("guide", move || counted.set(counted.get() + 1)),
        Span::new(".", SpanStyle::default()),
    ]);
    assert_eq!(node.links, vec![std::ops::Range { start: 4, end: 9 }]);
    let texts: Vec<&str> = node.text_runs.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(
        texts,
        vec!["see ", "guide", "."],
        "no run straddles the link"
    );
    assert!(harness.app().press_link(node.id, 0));
    assert_eq!(presses.get(), 1);
}

#[test]
fn neighbouring_spans_of_one_link_are_one_link() {
    let handler: Rc<dyn Fn()> = Rc::new(|| {});
    let bold = SpanStyle {
        weight: Some(FontWeight::BOLD),
        link: Some(Rc::clone(&handler)),
        ..SpanStyle::default()
    };
    let plain = SpanStyle {
        link: Some(handler),
        ..SpanStyle::default()
    };
    let (_, node) = projected(vec![
        Span::new("the ", plain),
        Span::new("guide", bold),
        Span::link("other", || {}),
    ]);
    assert_eq!(node.links, vec![0..9, 9..14]);
}

#[test]
fn a_link_that_ends_inside_a_cluster_keeps_the_cluster_with_it() {
    let (_, node) = projected(vec![
        Span::new("see ", SpanStyle::default()),
        Span::link("guide", || {}),
        Span::new("\u{301}.", SpanStyle::default()),
    ]);
    let texts: Vec<&str> = node.text_runs.iter().map(|run| run.text.as_str()).collect();
    assert_eq!(texts, vec!["see ", "guide\u{301}", "."]);
}

#[test]
fn a_new_handler_on_the_same_text_reaches_a_reader() {
    TextSystem::bundled_only().install();
    let first: Rc<dyn Fn()> = Rc::new(|| {});
    let linked = |text: &str, handler: &Rc<dyn Fn()>| {
        Span::new(
            text,
            SpanStyle {
                link: Some(Rc::clone(handler)),
                ..SpanStyle::default()
            },
        )
    };
    let empty = Span::new("", SpanStyle::default());
    let spans: RwSignal<Rc<[Span]>> = RwSignal::new(Rc::from([
        linked("the ", &first),
        empty.clone(),
        linked("guide", &first),
    ]));
    let shown = spans.clone();
    let mut harness = Harness::new(400.0, 100.0, 1.0, move || {
        let shown = shown.clone();
        panel().child(rich_text(move || shown.get()))
    });
    harness.frame();
    harness.app().take_a11y_changes();

    let second: Rc<dyn Fn()> = Rc::new(|| {});
    spans.set(Rc::from([
        linked("the ", &first),
        empty,
        linked("guide", &second),
    ]));
    harness.frame();
    let changes = harness.app().take_a11y_changes();
    let paragraph = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == smudge_core::semantics::Role::Label)
        .expect("the paragraph projects");
    assert!(
        changes.reset || changes.changed.contains(&paragraph.id),
        "the paragraph is projected again"
    );
    assert_eq!(paragraph.links, vec![0..4, 4..9]);
}

/// A paragraph with plain text on both sides of one decorated span.
fn decorated_spans(
    background: Option<smudge_core::theme::ColorValue>,
    strikethrough: bool,
) -> Rc<[Span]> {
    Rc::from([
        plain("Run "),
        Span::new(
            "cargo test",
            SpanStyle {
                monospace: true,
                color: Some(Color::rgb(160, 35, 60).into()),
                background,
                strikethrough,
                ..SpanStyle::default()
            },
        ),
        plain(" before continuing."),
    ])
}

#[test]
fn independent_background_changes_repaint_without_layout_and_match_fresh_scenes() {
    let background = RwSignal::new(None);
    let read = background.clone();
    let mut changed = harness(move || decorated_spans(read.get(), true));
    changed.frame();
    for next in [
        Some(Color::rgb(245, 220, 170).into()),
        Some(Color::rgb(180, 225, 245).into()),
        None,
    ] {
        let before = changed.png();
        background.set(next);
        let report = changed.frame();
        assert!(
            !report.layout_ran,
            "a background change never lays out text"
        );
        assert!(!report.damage.is_empty(), "a background change repaints");
        assert_ne!(changed.png(), before, "the new background is visible");
        let mut fresh = harness(move || decorated_spans(next, true));
        fresh.frame();
        changed.assert_matches(&fresh);
        changed.assert_matches_full_repaint();
    }
}

#[test]
fn independent_strike_changes_repaint_without_layout_and_match_fresh_scenes() {
    let strike = RwSignal::new(false);
    let read = strike.clone();
    let background = Some(Color::rgb(245, 220, 170).into());
    let mut changed = harness(move || decorated_spans(background, read.get()));
    changed.frame();
    for next in [true, false, true] {
        let before = changed.png();
        strike.set(next);
        let report = changed.frame();
        assert!(!report.layout_ran, "a strike change never lays out text");
        assert!(!report.damage.is_empty(), "a strike change repaints");
        assert_ne!(changed.png(), before, "the strike change is visible");
        let mut fresh = harness(move || decorated_spans(background, next));
        fresh.frame();
        changed.assert_matches(&fresh);
        changed.assert_matches_full_repaint();
    }
}

#[test]
fn token_background_and_small_radius_changes_repaint_without_layout() {
    use smudge_core::geometry::Corners;
    use smudge_core::paint::{DisplayItem, PaintOp};
    use smudge_core::theme::{ColorToken, RadiusToken};
    let spans = || decorated_spans(Some(ColorToken::SURFACE_SELECTED.into()), false);
    let mut changed = harness(spans);
    changed.frame();
    for (color, radius) in [
        (Color::rgb(180, 225, 245), 2.0),
        (Color::rgb(180, 225, 245), 8.0),
    ] {
        let before = changed.png();
        let sheet = Stylesheet::new().tokens(|t| {
            t.color(ColorToken::SURFACE_SELECTED, color);
            t.radius(RadiusToken::SMALL, radius);
        });
        changed.app().add_stylesheet(sheet.clone());
        let report = changed.frame();
        assert!(!report.layout_ran, "background theme values only repaint");
        assert!(!report.damage.is_empty());
        assert_ne!(changed.png(), before, "the theme change is visible");
        let fills = changed
            .app()
            .frame()
            .list
            .items()
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Op(PaintOp::FillRect {
                    brush: smudge_core::brush::Brush::Solid(fill),
                    radius,
                    ..
                }) if *fill == color => Some(*radius),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(fills, [Corners::all(radius)]);
        let mut fresh = harness(spans);
        fresh.app().add_stylesheet(sheet);
        fresh.frame();
        changed.assert_matches(&fresh);
        changed.assert_matches_full_repaint();
    }
}

#[test]
fn a_paragraph_with_backgrounds_and_strikes_draws_as_designed() {
    let mut harness = harness(|| {
        Rc::from([
            plain("Run "),
            Span::new(
                "cargo test",
                SpanStyle {
                    monospace: true,
                    background: Some(Color::rgb(220, 235, 250).into()),
                    ..SpanStyle::default()
                },
            ),
            plain(" before replacing "),
            Span::new(
                "old behavior",
                SpanStyle {
                    color: Some(Color::rgb(175, 40, 60).into()),
                    strikethrough: true,
                    ..SpanStyle::default()
                },
            ),
            plain(" with "),
            Span::new(
                "clear tested behavior that wraps",
                SpanStyle {
                    background: Some(Color::rgb(230, 240, 205).into()),
                    strikethrough: true,
                    ..SpanStyle::default()
                },
            ),
            plain(" across lines."),
        ])
    });
    harness.frame();
    assert_binary_snapshot!(".png", harness.png());
}

/// A paragraph with a 24 by 16 blue image in place of "passing badge",
/// selectable in a scope whose clipboard the test reads.
fn badge_paragraph() -> (Harness, smudge_core::clipboard::MemoryClipboard) {
    use smudge_core::image::Image;
    use smudge_text::{InlineImage, SelectableExt, selection_scope};

    TextSystem::bundled_only().install();
    let blue = Image::from_premultiplied_rgba(24, 16, [23, 63, 199, 255].repeat(24 * 16))
        .expect("the buffer holds every pixel");
    let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
        let blue = blue.clone();
        selection_scope(
            || Rc::from([0]),
            |_: &i32| String::from("Build passing badge today."),
            move || {
                let blue = blue.clone();
                panel()
                    .column()
                    .align_items(Align::Start)
                    .padding(px(INSET))
                    .child(
                        rich_text(move || {
                            Rc::from([
                                plain("Build "),
                                Span::image(
                                    "passing badge",
                                    InlineImage {
                                        image: blue.clone(),
                                        size: Size {
                                            width: 24.0,
                                            height: 16.0,
                                        },
                                        descent: 0.0,
                                    },
                                ),
                                plain(" today."),
                            ])
                        })
                        .selectable(0),
                    )
            },
        )
    });
    let clipboard = smudge_core::clipboard::MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.settle();
    (harness, clipboard)
}

/// The rectangles of the frame's image operations and of its selection
/// highlights.
fn images_and_highlights(harness: &mut Harness) -> (Vec<Rect>, Vec<Rect>) {
    use smudge_core::paint::{DisplayItem, PaintOp};

    let frame = harness.app().frame();
    let mut images = Vec::new();
    let mut highlights = Vec::new();
    for item in frame.list.items() {
        match item {
            DisplayItem::Op(PaintOp::Image { rect, .. }) => images.push(*rect),
            DisplayItem::Op(PaintOp::FillRect {
                rect,
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) if color.a == 96 => highlights.push(*rect),
            _ => {}
        }
    }
    (images, highlights)
}

#[test]
fn an_inline_image_flows_in_the_line_and_selects_as_one_unit() {
    use smudge_core::clipboard::Clipboard;
    use smudge_core::input::{ClipboardAction, InputEvent};

    let (mut harness, mut clipboard) = badge_paragraph();
    let label = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Label)
        .expect("the paragraph projects");
    assert_eq!(label.value.as_deref(), Some("Build passing badge today."));
    let (images, highlights) = images_and_highlights(&mut harness);
    let [image] = images[..] else {
        panic!("one image paints: {images:?}");
    };
    assert!(highlights.is_empty());
    assert!((image.width() - 24.0).abs() < 0.01 && (image.height() - 16.0).abs() < 0.01);
    assert!(
        image.x0 > label.bounds.x0 + 10.0,
        "the image follows the first word"
    );
    assert!(
        label.bounds.x1 < image.x1 + 60.0,
        "the description takes no width: {label:?} {image:?}"
    );

    let y = (image.y0 + image.y1) / 2.0;
    harness.button_down(Point {
        x: image.x0 + 3.0,
        y,
    });
    let end = Point {
        x: image.x1 - 3.0,
        y,
    };
    harness.move_to(end);
    harness.button_up(end);
    harness.settle();
    let selection = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Label)
        .and_then(|node| node.text_selection)
        .expect("the drag selects");
    assert_eq!(
        (selection.anchor.byte, selection.focus.byte),
        (6, 6 + "passing badge".len()),
        "a drag across the image selects its whole span"
    );
    harness.event(InputEvent::Clipboard(ClipboardAction::Copy));
    assert_eq!(clipboard.get().as_deref(), Some("passing badge"));
    let (_, highlights) = images_and_highlights(&mut harness);
    assert_eq!(
        highlights,
        [image],
        "selecting only the image tints it once without a text-height highlight"
    );
    harness.assert_matches_full_repaint();
    assert_binary_snapshot!(".png", harness.png());
}

#[test]
fn an_inline_image_wider_than_its_paragraph_scales_down_to_fit() {
    use smudge_core::image::Image;
    use smudge_text::InlineImage;

    let wide = Image::from_premultiplied_rgba(4, 2, [23, 63, 199, 255].repeat(8))
        .expect("the buffer holds every pixel");
    let mut harness = shaped_harness(
        move || {
            Rc::from([
                plain("A "),
                Span::image(
                    "wide chart",
                    InlineImage {
                        image: wide.clone(),
                        size: Size {
                            width: 400.0,
                            height: 100.0,
                        },
                        descent: 0.0,
                    },
                ),
                plain(" below."),
            ])
        },
        |paragraph| paragraph.width(px(200.0)),
    );
    harness.frame();
    let (images, _) = images_and_highlights(&mut harness);
    let [image] = images[..] else {
        panic!("one image paints: {images:?}");
    };
    assert!(
        (image.width() - 200.0).abs() < 0.01 && (image.height() - 50.0).abs() < 0.01,
        "{image:?}"
    );
    let (left, _, right, _) = paragraph_rect(&harness);
    assert!(
        right - left <= 200.0 + 0.01,
        "the paragraph keeps its width"
    );
    assert!(
        image.x0 >= left - 0.01 && image.x1 <= right + 0.01,
        "{image:?}"
    );
}

/// The bottom of the one image a paragraph of text around an image of
/// `descent` paints, less the baseline of its text.
fn image_bottom_below_baseline(descent: f32) -> f32 {
    use smudge_core::image::Image;
    use smudge_core::paint::{DisplayItem, PaintOp};
    use smudge_text::InlineImage;

    let pixels = Image::from_premultiplied_rgba(1, 1, vec![23, 63, 199, 255])
        .expect("the buffer holds every pixel");
    let mut harness = shaped_harness(
        move || {
            Rc::from([
                plain("Area "),
                Span::image(
                    "$x_1$",
                    InlineImage {
                        descent,
                        ..InlineImage::new(
                            pixels.clone(),
                            Size {
                                width: 20.0,
                                height: 18.0,
                            },
                        )
                    },
                ),
                plain(" here."),
            ])
        },
        |paragraph| paragraph,
    );
    harness.frame();
    let (images, _) = images_and_highlights(&mut harness);
    let [image] = images[..] else {
        panic!("one image paints: {images:?}");
    };
    let frame = harness.app().frame();
    let baseline = frame
        .list
        .items()
        .iter()
        .find_map(|item| match item {
            DisplayItem::Op(PaintOp::Glyphs { origin, run, .. }) => {
                run.glyphs.first().map(|glyph| origin.y + glyph.y)
            }
            _ => None,
        })
        .expect("the text paints glyphs");
    image.y1 - baseline
}

#[test]
fn an_inline_image_extends_its_descent_below_the_baseline() {
    let flush = image_bottom_below_baseline(0.0);
    assert!(
        flush.abs() < 0.5,
        "no descent sits on the baseline: {flush}"
    );
    let below = image_bottom_below_baseline(5.0);
    assert!(
        (below - 5.0).abs() < 0.5,
        "the image's bottom sits its descent below the baseline: {below}"
    );
}

#[test]
fn inline_images_keep_original_accessible_text_byte_ranges() {
    use smudge_core::image::Image;
    use smudge_text::InlineImage;

    let image = Image::from_premultiplied_rgba(1, 1, vec![0, 0, 0, 255]).unwrap();
    let mut harness = harness(move || {
        let icon = || {
            InlineImage::new(
                image.clone(),
                Size {
                    width: 11.0,
                    height: 12.0,
                },
            )
        };
        Rc::from([
            plain("A"),
            Span::image("", icon()),
            Span::image("é", icon()),
            plain("z"),
        ])
    });
    harness.settle();
    let node = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Label)
        .unwrap();
    let source = "Aéz";
    assert_eq!(node.value.as_deref(), Some(source));
    let mut at = 0;
    for run in &node.text_runs {
        assert_eq!(run.start, at);
        assert_eq!(source.get(at..at + run.text.len()), Some(run.text.as_str()));
        at += run.text.len();
    }
    assert_eq!(at, source.len());
    assert_eq!(images_and_highlights(&mut harness).0.len(), 2);
}

#[test]
fn keyboard_focus_moves_between_link_stops_and_paints_only_their_ring() {
    TextSystem::bundled_only().install();
    let first = Rc::new(Cell::new(0));
    let second = Rc::new(Cell::new(0));
    let third = Rc::new(Cell::new(0));
    let a = Rc::clone(&first);
    let b = Rc::clone(&second);
    let c = Rc::clone(&third);
    let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
        let (a, b, c) = (Rc::clone(&a), Rc::clone(&b), Rc::clone(&c));
        panel()
            .column()
            .padding(px(12.0))
            .child(rich_text(move || {
                Rc::from([link("First", &a), plain(" and "), link("Second", &b)])
            }))
            .child(rich_text(move || Rc::from([link("Third", &c)])))
    });
    let ring = Color::rgb(209, 29, 177);
    harness.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.color(smudge_core::theme::ColorToken::FOCUS_RING, ring);
    }));
    harness.settle();

    let nodes = harness.app().semantics_nodes();
    let first_para = nodes
        .iter()
        .find(|node| node.value.as_deref() == Some("First and Second"))
        .unwrap();
    let second_para = nodes
        .iter()
        .find(|node| node.value.as_deref() == Some("Third"))
        .unwrap();
    let first_rect = first_para
        .text_runs
        .iter()
        .find(|run| run.text == "First")
        .unwrap()
        .bounds;
    let count_ring = |harness: &Harness, rect: Rect| {
        let (x0, x1) = (rect.x0.floor() as u32, rect.x1.ceil() as u32);
        let (y0, y1) = (rect.y0.floor() as u32, rect.y1.ceil() as u32);
        (y0..y1)
            .map(|y| {
                (x0..x1)
                    .filter(|&x| harness.pixel(x, y) == Some([ring.r, ring.g, ring.b, 255]))
                    .count()
            })
            .sum::<usize>()
    };
    assert_eq!(count_ring(&harness, first_rect), 0);
    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(harness.app().focused_stop(), Some((first_para.id, 0)));
    assert!(
        count_ring(&harness, first_rect) > 4,
        "the first link's ring draws in the pixels"
    );
    harness.press_key(Key::Enter);
    assert_eq!((first.get(), second.get(), third.get()), (1, 0, 0));

    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(harness.app().focused_stop(), Some((first_para.id, 1)));
    assert_eq!(
        count_ring(&harness, first_rect),
        0,
        "changing stops erases the old ring"
    );
    harness.press_key(Key::Enter);
    assert_eq!((first.get(), second.get(), third.get()), (1, 1, 0));
    harness.press_key(Key::Tab);
    harness.settle();
    assert_eq!(harness.app().focused_stop(), Some((second_para.id, 0)));
    harness.press_key(Key::Enter);
    assert_eq!((first.get(), second.get(), third.get()), (1, 1, 1));
    harness.press_key_with(
        Key::Tab,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
    assert_eq!(harness.app().focused_stop(), Some((first_para.id, 1)));
    harness.assert_matches_full_repaint();
}

#[test]
fn same_handler_links_stay_separate_across_an_unlinked_empty_alt_image() {
    use smudge_core::image::Image;
    use smudge_text::InlineImage;

    let icon = Image::from_premultiplied_rgba(1, 1, vec![23, 63, 199, 255]).unwrap();
    let action: Rc<dyn Fn()> = Rc::new(|| {});
    let mut harness = harness(move || {
        let linked = |text| {
            Span::new(
                text,
                SpanStyle {
                    link: Some(Rc::clone(&action)),
                    ..SpanStyle::default()
                },
            )
        };
        Rc::from([
            linked("A"),
            Span::image(
                "",
                InlineImage::new(
                    icon.clone(),
                    Size {
                        width: 28.0,
                        height: 14.0,
                    },
                ),
            ),
            linked("B"),
        ])
    });
    harness.settle();
    let owner = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some("AB"))
        .unwrap();
    assert_eq!(
        owner.links,
        [0..1, 1..2],
        "the displayed unlinked box breaks link grouping"
    );
    let a = harness.app().focus_stop_rect(owner.id, 0).unwrap();
    let b = harness.app().focus_stop_rect(owner.id, 1).unwrap();
    assert!(
        b.x0 - a.x1 >= 26.0,
        "neither stop's ring covers the middle image"
    );
    harness.press_key(Key::Tab);
    assert_eq!(harness.app().focused_stop(), Some((owner.id, 0)));
    harness.press_key(Key::Tab);
    assert_eq!(harness.app().focused_stop(), Some((owner.id, 1)));
}

#[test]
fn a_link_over_hanging_whitespace_has_visible_stop_geometry() {
    let clicks = Rc::new(Cell::new(0));
    let count = clicks.clone();
    let mut harness = harness(move || Rc::from([plain("Visible"), link("   ", &count)]));
    harness.settle();
    harness.press_key(Key::Tab);
    let (owner, index) = harness.app().focused_stop().expect("the action has a stop");
    let rect = harness
        .app()
        .focus_stop_rect(owner, index)
        .expect("the stop has a visible boundary box");
    assert!(!rect.is_empty());
    harness.press_key(Key::Enter);
    assert_eq!(clicks.get(), 1);
}

#[test]
fn a_standalone_whitespace_link_uses_the_allocated_width_for_its_ring() {
    for text in ["   ", "\n", "\u{200b}"] {
        let clicks = Rc::new(Cell::new(0));
        let count = Rc::clone(&clicks);
        let mut harness = shaped_harness(
            move || Rc::from([link(text, &count)]),
            |text| text.width(px(100.0)).height(px(28.0)),
        );
        harness.settle();
        harness.press_key(Key::Tab);
        harness.settle();
        let (owner, index) = harness
            .app()
            .focused_stop()
            .expect("the logical link takes focus");
        let rect = harness
            .app()
            .focus_stop_rect(owner, index)
            .unwrap_or_else(|| panic!("allocated content box should show the ring of {text:?}"));
        assert!(rect.width() >= 7.0);
        assert!(
            harness.ink_bounds().is_some(),
            "the ring is painted on screen"
        );
        harness.press_key(Key::Enter);
        assert_eq!(clicks.get(), 1);
    }
}

#[test]
fn revealing_an_rtl_link_after_reshaping_uses_its_current_alignment() {
    use smudge_core::style::{Overflow, WritingDirection};

    TextSystem::bundled_only().install();
    let replaced = RwSignal::new(false);
    let text = replaced.clone();
    let offset = RwSignal::new(0.0);
    let read = offset.clone();
    let write = offset.clone();
    let mut harness = Harness::new(100.0, 60.0, 1.0, move || {
        let text = text.clone();
        panel()
            .row()
            .overflow(Overflow::Scroll)
            .scroll_offset(move || Point {
                x: read.get(),
                y: 0.0,
            })
            .on_reveal(move |point| write.set(point.x))
            .child(
                rich_text(move || {
                    Rc::from([Span::link(if text.get() { "New" } else { "Old" }, || {})])
                })
                .writing_direction(WritingDirection::RightToLeft)
                .width(px(400.0))
                .height(px(28.0))
                .shrink(0.0),
            )
    });
    harness.settle();
    let owner = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some("Old"))
        .unwrap()
        .id;
    assert!(harness.app().focus_stop_rect(owner, 0).unwrap().x0 > 300.0);
    assert_eq!(offset.get(), 0.0);

    replaced.set(true);
    assert!(harness.app().request_focus_stop(owner, 0));
    harness.frame();
    let rect = harness.app().focus_stop_rect(owner, 0).unwrap();
    assert!(
        rect.x0 >= -0.5 && rect.x1 <= 100.5,
        "the first frame must use the right-aligned link geometry: {rect:?}"
    );
    assert!(offset.get() > 250.0);
}

fn revealed_height(marker: Element<RichText>, width: f32, height: f32, scale: f32) -> f32 {
    use smudge_core::clipboard::MemoryClipboard;
    use smudge_core::element::RevealOrder;
    use smudge_core::style::Overflow;

    let mut harness = Harness::new(width, height, scale, || {
        panel()
            .column()
            .height(px(height))
            .overflow(Overflow::Scroll)
            .on_reveal(|_| {})
            .child(panel().height(px(250.0)).shrink(0.0))
            .child(marker.shrink(0.0).reveal_measured(|| {
                Some((RevealOrder::now(), RichText::text_run_bounds(|| Some(0))))
            }))
            .child(panel().height(px(200.0)).shrink(0.0))
    });
    harness
        .app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    harness.frame();
    harness
        .ink_bounds()
        .expect("the first frame paints the marker")
        .height()
}

#[test]
fn short_viewport_reveals_the_full_emboldened_superscript() {
    TextSystem::bundled_only().install();
    for (text, italic, scale) in [("¹", false, 1.0), ("²³", true, 1.25)] {
        let visible = |height| {
            let marker = rich_text(Rc::<[Span]>::from([Span::new(
                text,
                SpanStyle {
                    italic,
                    monospace: true,
                    weight: Some(FontWeight::BOLD),
                    ..Default::default()
                },
            )]))
            .font_size(96.0);
            revealed_height(marker, 240.0, height, scale)
        };
        let full = visible(200.0);
        let height = ((full + 1.0) / scale).ceil();
        assert_eq!(visible(height), full, "{text}");
    }
}

fn check_curved_marker(text: &'static str, style: SpanStyle) {
    let mut system = TextSystem::bundled_only();
    system
        .register_font(smudge_test::COLR_ALPHA_OVERLAP_FONT)
        .expect("the test font registers");
    system.install();
    let visible = |height| {
        let marker = rich_text(Rc::from([Span::new(text, style.clone())]))
            .font_family(smudge_core::style::FontFamily::named(
                smudge_test::COLR_FAMILY,
            ))
            .font_size(512.0);
        revealed_height(marker, 800.0, height, 1.0)
    };
    let full = visible(900.0);
    assert_eq!(visible(full), full);
}

#[test]
fn short_viewport_reveals_the_full_curved_outline() {
    check_curved_marker("⭐", SpanStyle::default());
}

#[test]
fn short_viewport_reveals_the_full_curved_color_layers() {
    check_curved_marker(
        "❤",
        SpanStyle {
            weight: Some(FontWeight::BOLD),
            ..Default::default()
        },
    );
}

/// Returns the first frame's horizontal reveal offset and painted ink.
fn reveal_mono_run(text: &'static str, italic: bool, left: f32, width: f32) -> (f32, Rect) {
    use smudge_core::clipboard::MemoryClipboard;
    use smudge_core::element::RevealOrder;
    use smudge_core::style::{Edges, Overflow};

    let offset = Rc::new(Cell::new(0.0));
    let applied = Rc::clone(&offset);
    let mut harness = Harness::new(width, 180.0, 1.0, || {
        let marker = rich_text(Rc::<[Span]>::from([Span::new(
            text,
            SpanStyle {
                monospace: true,
                italic,
                ..Default::default()
            },
        )]))
        .font_size(100.0)
        .width(px(240.0))
        .margin_edges(Edges {
            left,
            ..Edges::all(0.0)
        })
        .reveal_measured(|| Some((RevealOrder::now(), RichText::text_run_bounds(|| Some(0)))));
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(move |point| applied.set(point.x))
            .child(marker)
            .child(panel().width(px(480.0)).height(px(1.0)))
    });
    harness
        .app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    harness.frame();
    (
        offset.get(),
        harness.ink_bounds().expect("the marker draws ink"),
    )
}

#[test]
fn visible_slanted_superscript_keeps_its_horizontal_position() {
    TextSystem::bundled_only().install();
    let (offset, full) = reveal_mono_run("⁴", true, 2.0, 320.0);
    assert_eq!(offset, 0.0);
    assert!(full.x1 <= 64.0);
    assert_eq!(reveal_mono_run("⁴", true, 2.0, 64.0), (0.0, full));
}

#[test]
fn horizontal_reveal_exposes_the_slanted_run_without_overscrolling() {
    TextSystem::bundled_only().install();
    const LEFT: f32 = 96.0;
    for text in [
        "⁴", "⁰", "¹", "²", "³", "⁵", "⁶", "⁷", "⁸", "⁹", "²³", "A", "4",
    ] {
        for italic in [true, false] {
            let (_, full) = reveal_mono_run(text, italic, LEFT, 320.0);
            let advance = 60.0 * text.chars().count() as f32;
            let right = full.x1.max(LEFT + advance);
            let width = right - LEFT + 3.0;
            let (offset, ink) = reveal_mono_run(text, italic, LEFT, width);
            assert!(
                (offset - (right - width)).abs() <= 1.0,
                "{text}, italic {italic}, offset {offset}"
            );
            assert_eq!(
                ink,
                full.translated(Point { x: -offset, y: 0.0 }),
                "{text}, italic {italic}"
            );
        }
    }
}

#[test]
fn every_size_of_a_paragraph_grows_with_the_text_the_person_wants() {
    let paragraph = |times: f32, sheet: bool| {
        let mut harness = shaped_harness(
            move || {
                let span = |text, monospace, size| {
                    let style = SpanStyle {
                        monospace,
                        size,
                        ..SpanStyle::default()
                    };
                    Span::new(text, style)
                };
                Rc::new([
                    span("one ", false, None),
                    span("two ", false, Some(14.0 * times)),
                    span("three", true, None),
                ])
            },
            move |paragraph| {
                let paragraph = paragraph.font_size(px(10.0 * times));
                if sheet {
                    paragraph
                } else {
                    paragraph.code_size(px(8.0 * times))
                }
            },
        );
        if sheet {
            let size = 9.0 * times;
            let rules = format!("rich-text::code {{ font-size: {size}px; }}");
            harness
                .app()
                .add_stylesheet(Stylesheet::parse("code.css", &rules));
        }
        harness
    };
    for sheet in [false, true] {
        let mut wanted = paragraph(2.0, sheet);
        wanted.frame();
        let mut scaled = paragraph(1.0, sheet);
        scaled.frame();
        let twice = TextScale::sampled(TextScale::SAMPLED.map(|size| 2.0 * size));
        scaled.app().set_text_scale(twice);
        scaled.frame();
        scaled.assert_matches(&wanted);
    }
}

#[test]
fn a_span_follows_the_setting_when_the_text_around_it_keeps_its_size() {
    let paragraph = |size: f32| {
        shaped_harness(
            move || {
                let small = SpanStyle {
                    size: Some(size),
                    ..SpanStyle::default()
                };
                Rc::new([plain("large "), Span::new("small", small)])
            },
            |paragraph| paragraph.font_size(px(48.0)),
        )
    };
    let mut wanted = paragraph(24.0);
    wanted.frame();
    let mut scaled = paragraph(12.0);
    scaled.frame();
    let curve = TextScale::SAMPLED.map(|size| if size < 48.0 { 2.0 * size } else { size });
    scaled.app().set_text_scale(TextScale::sampled(curve));
    scaled.frame();
    scaled.assert_matches(&wanted);
}
