//! Headless integration tests for intrinsically sized Markdown fragments.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{InputEvent, Key, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{pct, px};
use smudge_core::widget::panel;
use smudge_image::{ImageSource, LoadState, load_image_bytes};
use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown_blocks};
use smudge_test::Harness;
use smudge_text::TextSystem;
use smudge_widgets::{ScrollExt, virtual_list_keyed};

const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 240.0;

fn source(text: &str) -> MarkdownSource {
    let source = MarkdownSource::new();
    source.push(text);
    source
}

fn fragment(source: &MarkdownSource, options: MarkdownOptions) -> Harness {
    TextSystem::bundled_only().install();
    let shown = source.clone();
    let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || {
        panel().column().child(
            markdown_blocks(&shown, options)
                .width(pct(100.0))
                .shrink(0.0),
        )
    });
    harness.frame();
    harness.settle();
    harness
}

fn rects(harness: &mut Harness, kind: &str) -> Vec<Rect> {
    let mut rects = Vec::new();
    harness.app().visit_nodes(|_, name, rect| {
        if name.rsplit("::").next() == Some(kind) {
            rects.push(rect);
        }
    });
    rects
}

fn fragment_rect(harness: &mut Harness) -> Rect {
    let mut fragment = None;
    harness.app().visit_nodes(|depth, _, rect| {
        if depth == 1 && fragment.is_none() {
            fragment = Some(rect);
        }
    });
    fragment.expect("the fragment is the root panel's child")
}

fn command() -> Modifiers {
    Modifiers {
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    }
}

fn wheel(harness: &mut Harness, x: f32, y: f32) {
    harness.event(InputEvent::Wheel {
        delta: Point { x, y },
    });
    harness.frame();
    harness.settle();
}

fn transcript(sources: &[MarkdownSource], following: RwSignal<bool>) -> Harness {
    TextSystem::bundled_only().install();
    let sources = sources.to_vec();
    let keys: Rc<[usize]> = (0..sources.len()).collect();
    let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || {
        panel().column().child(
            virtual_list_keyed(
                move || Rc::clone(&keys),
                |key| *key,
                64.0,
                move |key| {
                    markdown_blocks(&sources[*key], MarkdownOptions::default()).width(pct(100.0))
                },
            )
            .width(pct(100.0))
            .height(px(HEIGHT))
            .follow_end(following),
        )
    });
    harness.frame();
    harness.settle();
    harness
}

fn text_rect(harness: &mut Harness, text: &str) -> Rect {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some(text))
        .expect("the paragraph is mounted")
        .bounds
}

#[test]
fn three_paragraphs_have_their_combined_natural_height_without_a_scroll_view() {
    let paragraphs = ["First paragraph.", "Second paragraph.", "Third paragraph."];
    let mut expected_height = 0.0;
    for paragraph in paragraphs {
        let mut one = fragment(&source(paragraph), MarkdownOptions::default());
        expected_height += fragment_rect(&mut one).height();
    }
    let mut harness = fragment(
        &source(&format!("{}\n", paragraphs.join("\n\n"))),
        MarkdownOptions::default(),
    );
    let blocks = rects(&mut harness, "RichText");
    assert_eq!(blocks.len(), 3);
    assert!(rects(&mut harness, "ScrollView").is_empty());
    let bounds = fragment_rect(&mut harness);
    assert!(expected_height > 0.0 && expected_height < HEIGHT);
    assert!((bounds.height() - expected_height).abs() <= 1.0);
    assert!(
        blocks
            .iter()
            .all(|block| block.y0 >= bounds.y0 && block.y1 <= bounds.y1)
    );
    assert!(blocks.windows(2).all(|pair| pair[0].y1 <= pair[1].y0));
}

#[test]
fn a_code_fragment_only_scrolls_its_code_sideways() {
    let code = "let value = compute(1, 2); ".repeat(15);
    let mut harness = fragment(
        &source(&format!("Intro.\n\n```\n{code}\n```\n\nAfter.")),
        MarkdownOptions::default(),
    );
    assert_eq!(rects(&mut harness, "ScrollView").len(), 1);
    let before = rects(&mut harness, "RichText");
    assert_eq!(before.len(), 3);
    assert!(before[1].width() > WIDTH);
    assert!(before[1].height() < 2.0 * before[0].height());
    harness.move_to(Point {
        x: 100.0,
        y: (before[1].y0 + before[1].y1) / 2.0,
    });
    wheel(&mut harness, 120.0, 0.0);
    let sideways = rects(&mut harness, "RichText");
    assert_eq!(sideways[1].x0, before[1].x0 - 120.0);
    assert_eq!(sideways[0], before[0]);
    assert_eq!(sideways[2], before[2]);
    wheel(&mut harness, 0.0, 50.0);
    assert_eq!(rects(&mut harness, "RichText"), sideways);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_streamed_block_grows_its_virtual_row_and_keeps_the_outer_end_pinned() {
    let sources: Vec<_> = (0..8)
        .map(|index| source(&format!("Row {index}.\n\nMore.\n")))
        .collect();
    let following = RwSignal::new(true);
    let mut harness = transcript(&sources, following.clone());
    let before = rects(&mut harness, "MeasureRow");
    let last = before.last().expect("the final row is mounted");
    assert_eq!(last.y1, HEIGHT);
    let previous_height = last.height();

    sources.last().unwrap().push("\n\nNew streamed block.\n");
    harness.frame();
    let immediate = rects(&mut harness, "MeasureRow");
    let last = immediate
        .last()
        .expect("the growing final row stays mounted");
    assert!(last.height() > previous_height);
    assert_eq!(last.y1, HEIGHT, "the first growing frame is pinned too");
    harness.settle();

    let after = rects(&mut harness, "MeasureRow");
    let last = after.last().expect("the final row stays mounted");
    assert!(last.height() > previous_height);
    assert_eq!(last.y1, HEIGHT);
    assert!(following.get(), "the outer list keeps following");
    let end = text_rect(&mut harness, "New streamed block.");
    assert!(end.y0 >= 0.0 && end.y1 <= HEIGHT, "{end:?}");
    assert_eq!(rects(&mut harness, "ScrollView").len(), 1);
    harness.assert_matches_full_repaint();
}

#[test]
fn a_nonfollowing_virtual_list_keeps_its_anchor_when_an_earlier_fragment_grows() {
    let sources: Vec<_> = (0..12)
        .map(|index| source(&format!("Row {index}.\n\nMore.\n")))
        .collect();
    let following = RwSignal::new(false);
    let mut harness = transcript(&sources, following.clone());
    let row_height = rects(&mut harness, "MeasureRow")[0].height();
    harness.move_to(Point { x: 200.0, y: 120.0 });
    wheel(&mut harness, 0.0, row_height * 3.0 + 5.0);
    let before = text_rect(&mut harness, "Row 3.");
    assert!(before.y0 < HEIGHT && before.y1 > 0.0, "{before:?}");
    let earlier = text_rect(&mut harness, "Row 0.");
    assert!(
        earlier.y1 <= 0.0,
        "the earlier fragment is above the viewport"
    );

    sources[0].push("\n\nAn appended block above the anchor.\n");
    harness.frame();
    harness.settle();

    assert!(rects(&mut harness, "MeasureRow")[0].height() > row_height);
    assert_eq!(text_rect(&mut harness, "Row 3.").y0, before.y0);
    assert!(!following.get());
    harness.assert_matches_full_repaint();
}

#[test]
fn dragging_across_two_fragment_blocks_copies_both_to_the_memory_clipboard() {
    let mut harness = fragment(
        &source("First block.\n\nSecond block.\n"),
        MarkdownOptions::default(),
    );
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    let blocks = rects(&mut harness, "RichText");
    assert_eq!(blocks.len(), 2);
    harness.button_down(Point {
        x: blocks[0].x0,
        y: (blocks[0].y0 + blocks[0].y1) / 2.0,
    });
    harness.frame();
    let end = Point {
        x: WIDTH - 1.0,
        y: (blocks[1].y0 + blocks[1].y1) / 2.0,
    };
    harness.move_to(end);
    harness.button_up(end);
    harness.frame();
    harness.press_key_with(Key::Character("c".to_owned()), command());
    harness.frame();
    assert_eq!(
        clipboard.get().as_deref(),
        Some("First block.\nSecond block.")
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn dragging_into_the_next_virtual_row_copies_only_the_starting_fragment() {
    let sources = [
        source("First row.\n\nStill first row.\n"),
        source("Second row.\n"),
    ];
    let mut harness = transcript(&sources, RwSignal::new(false));
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    let first = text_rect(&mut harness, "First row.");
    let last = text_rect(&mut harness, "Still first row.");
    let next = text_rect(&mut harness, "Second row.");
    assert!(last.y1 <= next.y0 && next.y1 <= HEIGHT);
    harness.button_down(Point {
        x: first.x0 + 1.0,
        y: (first.y0 + first.y1) / 2.0,
    });
    harness.frame();
    harness.move_to(Point {
        x: WIDTH - 1.0,
        y: (last.y0 + last.y1) / 2.0,
    });
    harness.frame();
    let end = Point {
        x: WIDTH - 1.0,
        y: (next.y0 + next.y1) / 2.0,
    };
    harness.move_to(end);
    harness.frame();
    harness.button_up(end);
    harness.frame();
    harness.press_key_with(Key::Character("c".to_owned()), command());
    harness.frame();
    assert_eq!(
        clipboard.get().as_deref(),
        Some("First row.\nStill first row.")
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_fragment_ignores_follow_end_and_leaves_its_signal_unchanged() {
    let document = source(&"A paragraph.\n\n".repeat(20));
    let following = RwSignal::new(true);
    let mut harness = fragment(
        &document,
        MarkdownOptions::default().follow_end(following.clone()),
    );
    let mut plain = fragment(&document, MarkdownOptions::default());
    let original_top = rects(&mut harness, "RichText")[0].y0;
    assert_eq!(
        rects(&mut harness, "RichText"),
        rects(&mut plain, "RichText")
    );
    assert_eq!(fragment_rect(&mut harness), fragment_rect(&mut plain));
    assert!(rects(&mut harness, "ScrollView").is_empty());
    assert!(fragment_rect(&mut harness).height() > HEIGHT);
    harness.move_to(Point { x: 100.0, y: 40.0 });
    wheel(&mut harness, 0.0, -100.0);
    assert!(following.get());
    following.set(false);
    document.push("Another block.");
    harness.frame();
    harness.settle();
    assert!(!following.get());
    assert_eq!(rects(&mut harness, "RichText")[0].y0, original_top);
}

#[test]
fn a_fragment_runs_its_link_handler_with_the_destination() {
    let clicked = Rc::new(RefCell::new(Vec::new()));
    let recorded = Rc::clone(&clicked);
    let mut harness = fragment(
        &source("[Open the guide](https://example.test/guide)"),
        MarkdownOptions::default().on_link(move |destination| {
            recorded.borrow_mut().push(destination.to_owned());
        }),
    );
    let link = rects(&mut harness, "RichText")[0];
    harness.click(Point {
        x: link.x0 + 12.0,
        y: (link.y0 + link.y1) / 2.0,
    });
    harness.frame();
    assert_eq!(&*clicked.borrow(), &["https://example.test/guide"]);
}

#[test]
fn a_fragment_announces_completed_blocks_but_not_streamed_tokens() {
    let document = MarkdownSource::new();
    let mut harness = fragment(&document, MarkdownOptions::default().announce_blocks());
    harness.app().take_a11y_changes();
    document.push("First");
    harness.frame();
    assert!(harness.app().take_a11y_changes().announcements.is_empty());
    document.push(" block.\n\nSecond block.\n");
    harness.frame();
    let messages: Vec<_> = harness
        .app()
        .take_a11y_changes()
        .announcements
        .into_iter()
        .map(|announcement| announcement.message)
        .collect();
    assert_eq!(messages, ["First block."]);
    document.finish();
    harness.frame();
    let messages: Vec<_> = harness
        .app()
        .take_a11y_changes()
        .announcements
        .into_iter()
        .map(|announcement| announcement.message)
        .collect();
    assert_eq!(messages, ["Second block."]);
}

#[test]
fn a_fragment_resolves_a_standalone_image_at_its_natural_size() {
    let resolved = Rc::new(RefCell::new(None::<ImageSource>));
    let record = Rc::clone(&resolved);
    TextSystem::bundled_only().install();
    let document = source("![Wide chart](chart.png)");
    let mut harness = Harness::new(WIDTH, HEIGHT, 1.0, move || {
        panel().column().child(markdown_blocks(
            &document,
            MarkdownOptions::default().images(move |destination| {
                assert_eq!(destination, "chart.png");
                let source = load_image_bytes(include_bytes!("fixtures/wide.png").as_slice());
                *record.borrow_mut() = Some(source.clone());
                source
            }),
        ))
    });
    let (wake, ready) = mpsc::channel();
    harness.app().set_remote_waker(move || {
        let _ = wake.send(());
    });
    harness.frame();
    harness.settle();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if matches!(
            resolved.borrow().as_ref().map(ImageSource::state),
            Some(LoadState::Ready(_))
        ) {
            break;
        }
        ready
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("the image worker delivered its result");
        harness.frame();
        harness.settle();
    }
    harness.frame();
    harness.settle();
    let picture = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Image && node.label.as_deref() == Some("Wide chart"))
        .expect("the resolved image retains its description");
    assert_eq!(
        (picture.bounds.width(), picture.bounds.height()),
        (80.0, 40.0)
    );
    assert!(fragment_rect(&mut harness).height() >= picture.bounds.height());
    assert!(rects(&mut harness, "RichText").is_empty());
    assert!(rects(&mut harness, "ScrollView").is_empty());
    harness.assert_matches_full_repaint();
}
