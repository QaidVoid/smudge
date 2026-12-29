//! Whole-frame behavior of a markdown view over a growing source, driven
//! through the headless harness with the bundled fonts.

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::geometry::Point;
use smudge_core::input::{Key, Modifiers};
use smudge_core::reactive::Owner;
use smudge_core::style::{pct, px};
use smudge_core::theme::ColorScheme;
use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown};
use smudge_test::Harness;
use smudge_text::TextSystem;

/// The window the view fills.
const WINDOW: (f32, f32) = (400.0, 600.0);

/// A harness showing `source` in a view that fills the window, with a
/// memory clipboard installed.
fn view_of(source: &MarkdownSource) -> (Harness, MemoryClipboard) {
    TextSystem::bundled_only().install();
    let shown = source.clone();
    let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
        markdown(&shown, MarkdownOptions::default())
            .width(pct(100.0))
            .height(px(WINDOW.1))
    });
    let clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    harness.settle();
    (harness, clipboard)
}

/// The vertical extent of every paragraph the view shows, top to bottom.
fn paragraphs(harness: &Harness) -> Vec<(f32, f32)> {
    harness
        .layout_dump()
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let rest = line.strip_prefix("RichText [")?;
            let values: Vec<f32> = rest
                .trim_end_matches(']')
                .split(", ")
                .map(|value| value.parse().expect("numbers"))
                .collect();
            Some((values[1], values[3]))
        })
        .collect()
}

/// The modifiers of the copy and select-all shortcuts on this platform.
fn command() -> Modifiers {
    Modifiers {
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    }
}

/// Selects everything the view shows and copies it.
fn copy_all(harness: &mut Harness, clipboard: &mut MemoryClipboard) -> Option<String> {
    let (top, bottom) = paragraphs(harness)[0];
    harness.click(Point {
        x: 10.0,
        y: (top + bottom) / 2.0,
    });
    harness.frame();
    harness.press_key_with(Key::Character(String::from("a")), command());
    harness.frame();
    harness.press_key_with(Key::Character(String::from("c")), command());
    harness.frame();
    clipboard.get()
}

#[test]
fn copy_keeps_the_markdown_selection_after_clicking_a_link() {
    let source = MarkdownSource::new();
    source.push("Kept text.\n\n[Link](/target)");
    TextSystem::bundled_only().install();
    let followed = std::rc::Rc::new(std::cell::Cell::new(false));
    let clicked = followed.clone();
    let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
        let clicked = clicked.clone();
        smudge_core::widget::panel().child(
            markdown(
                &source,
                MarkdownOptions::default().on_link(move |_| clicked.set(true)),
            )
            .width(pct(100.0))
            .height(px(WINDOW.1)),
        )
    });
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    harness.settle();
    let rows = paragraphs(&harness);
    let point = |row: usize, x| Point {
        x,
        y: (rows[row].0 + rows[row].1) / 2.0,
    };
    harness.button_down(point(0, 1.0));
    harness.move_to(point(0, 300.0));
    harness.button_up(point(0, 300.0));
    harness.press_key_with(Key::Character(String::from("c")), command());
    assert_eq!(clipboard.get().as_deref(), Some("Kept text."));
    clipboard.set(String::from("sentinel"));
    harness.click(point(1, 10.0));
    assert!(followed.get(), "the link still activates");
    harness.press_key_with(Key::Character(String::from("c")), command());
    assert_eq!(clipboard.get().as_deref(), Some("Kept text."));
}

#[test]
fn an_append_repaints_the_open_block_alone() {
    let source = MarkdownSource::new();
    source.push("The first paragraph.\n\nThe second one.\n\nThe third");
    let (mut harness, _) = view_of(&source);
    let shown = paragraphs(&harness);
    assert_eq!(shown.len(), 3, "three paragraphs show: {shown:?}");
    let open_top = shown[2].0;

    source.push(" keeps growing");
    let report = harness.frame();
    assert!(!report.full, "the append repaints part of the window");
    assert!(!report.damage.is_empty(), "the open paragraph repaints");
    for rect in &report.damage {
        assert!(
            rect.y as f32 >= open_top - 1.0,
            "the damage {rect:?} reaches above the open block at {open_top}"
        );
    }
    harness.assert_matches_full_repaint();
}

#[test]
fn a_closed_block_keeps_its_selection_while_the_document_grows() {
    let source = MarkdownSource::new();
    source.push("Kept text.\n\nGrowing");
    let (mut harness, mut clipboard) = view_of(&source);
    let (top, bottom) = paragraphs(&harness)[0];
    let middle = (top + bottom) / 2.0;
    harness.button_down(Point { x: 2.0, y: middle });
    harness.move_to(Point {
        x: 300.0,
        y: middle,
    });
    harness.button_up(Point {
        x: 300.0,
        y: middle,
    });
    harness.frame();

    for word in [" one", " two", " three\n\nA new block"] {
        source.push(word);
        harness.frame();
    }
    harness.press_key_with(Key::Character(String::from("c")), command());
    harness.frame();
    assert_eq!(
        clipboard.get().as_deref(),
        Some("Kept text."),
        "the closed block kept its selection while the document grew"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_reference_resolves_when_its_definition_arrives_and_only_its_block_repaints() {
    let source = MarkdownSource::new();
    source.push("See [x] here.\n\nb\n\nc\n\nd\n\n");
    let (mut harness, mut clipboard) = view_of(&source);
    assert_eq!(
        copy_all(&mut harness, &mut clipboard).as_deref(),
        Some("See [x] here.\nb\nc\nd"),
        "with no definition, the reference shows its source"
    );
    let unchanged = paragraphs(&harness)[1..4].to_vec();

    source.push("[x]: /target\n\ne\n");
    let report = harness.frame();
    for rect in &report.damage {
        let (top, bottom) = (rect.y as f32, (rect.y + rect.height) as f32);
        for (block_top, block_bottom) in &unchanged {
            assert!(
                bottom <= *block_top + 1.0 || top >= *block_bottom - 1.0,
                "the damage {rect:?} repainted a block between {block_top} and {block_bottom}"
            );
        }
    }
    harness.assert_matches_full_repaint();
    assert_eq!(
        copy_all(&mut harness, &mut clipboard).as_deref(),
        Some("See x here.\nb\nc\nd\ne"),
        "the reference became a link to its definition"
    );
}

#[test]
fn a_long_transcript_mounts_only_the_blocks_near_the_viewport_and_follows_its_end() {
    let source = MarkdownSource::new();
    let text: String = (0..1_000)
        .map(|block| format!("Paragraph number {block}.\n\n"))
        .collect();
    source.push(&text);
    TextSystem::bundled_only().install();
    let shown = source.clone();
    let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
        markdown(
            &shown,
            MarkdownOptions::default().follow_end(smudge_core::reactive::RwSignal::new(true)),
        )
        .width(pct(100.0))
        .height(px(WINDOW.1))
    });
    harness.frame();
    harness.settle();
    let mounted = paragraphs(&harness).len();
    assert!(
        mounted < 100,
        "a 1,000 block transcript mounted {mounted} paragraphs"
    );

    source.push("The streamed end");
    let report = harness.frame();
    assert!(
        !report.damage.is_empty(),
        "the end the view follows repaints as it grows"
    );
}

#[test]
fn a_cleared_source_shows_the_next_document_and_not_the_last() {
    let source = MarkdownSource::new();
    source.push("First reply.\n\nIts second block.");
    let (mut harness, mut clipboard) = view_of(&source);
    source.clear();
    source.push("Second reply.");
    harness.frame();
    harness.settle();
    assert_eq!(
        copy_all(&mut harness, &mut clipboard).as_deref(),
        Some("Second reply."),
        "every row shows the new document"
    );
    source.push(" Grows.");
    harness.frame();
    assert_eq!(
        copy_all(&mut harness, &mut clipboard).as_deref(),
        Some("Second reply. Grows."),
        "the open block's row follows the new document's signal"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_block_opened_under_an_owner_that_ends_keeps_repainting_as_it_grows() {
    let source = MarkdownSource::new();
    source.push("Kept.\n\n");
    let (mut harness, _) = view_of(&source);
    let passing = Owner::new();
    passing.with(|| source.push("Opened under a passing owner.\n\nNext"));
    passing.cleanup();
    drop(passing);
    harness.frame();
    harness.settle();
    let shown = paragraphs(&harness);
    assert_eq!(shown.len(), 3, "three paragraphs show: {shown:?}");
    source.push(" grows");
    let report = harness.frame();
    assert!(
        !report.damage.is_empty(),
        "the block opened under the passing owner repaints as it grows"
    );
    harness.assert_matches_full_repaint();
}

/// The rectangle of the first node of the dump whose line starts with
/// `prefix`, as x, y, width and height.
fn rect_of(harness: &Harness, prefix: &str) -> Vec<f32> {
    let dump = harness.layout_dump();
    let line = dump
        .lines()
        .map(str::trim_start)
        .find(|line| line.starts_with(prefix))
        .expect("the dump shows the node");
    line[line.find('[').expect("a rect") + 1..line.find(']').expect("a rect")]
        .split(", ")
        .map(|value| value.parse().expect("numbers"))
        .collect()
}

#[test]
fn a_long_list_number_gets_the_width_it_needs_beside_its_item_text() {
    TextSystem::bundled_only().install();
    let mut alone = Harness::new(WINDOW.0, WINDOW.1, 1.0, || {
        smudge_core::widget::panel().child(smudge_text::label("123456789."))
    });
    alone.frame();
    let needed = rect_of(&alone, "Label [")[2];

    let source = MarkdownSource::new();
    source.push("123456789. item\n");
    let (harness, _) = view_of(&source);
    let marker = rect_of(&harness, "Label [");
    let item = rect_of(&harness, "RichText [");
    assert!(
        marker[2] >= needed,
        "the marker {marker:?} is narrower than its text, {needed}"
    );
    assert!(
        marker[0] + marker[2] <= item[0],
        "the marker {marker:?} ends before the item {item:?} starts"
    );
}

#[test]
fn a_selection_in_the_streaming_paragraph_survives_its_line_ending() {
    let source = MarkdownSource::new();
    source.push("First.\n\nSecond");
    let (mut harness, mut clipboard) = view_of(&source);
    let (top, bottom) = paragraphs(&harness)[1];
    let middle = (top + bottom) / 2.0;
    harness.button_down(Point { x: 1.0, y: middle });
    harness.move_to(Point {
        x: 300.0,
        y: middle,
    });
    harness.button_up(Point {
        x: 300.0,
        y: middle,
    });
    harness.frame();

    source.push("\n");
    harness.frame();
    harness.press_key_with(Key::Character(String::from("c")), command());
    harness.frame();
    assert_eq!(
        clipboard.get().as_deref(),
        Some("Second"),
        "the paragraph moved into a block of its own and kept its selection"
    );
}

#[test]
fn a_list_that_replaces_another_shows_its_own_numbers() {
    let source = MarkdownSource::new();
    source.push("[a|\n|-\n3. old\n");
    let (mut harness, _) = view_of(&source);
    source.push("b]: /x\n\nNew paragraph\n\n5. new");
    harness.frame();
    harness.settle();

    let fresh = MarkdownSource::new();
    fresh.push(&source.text());
    let (expected, _) = view_of(&fresh);
    harness.assert_matches(&expected);
}

#[test]
fn a_selection_in_a_list_item_survives_the_list_turning_loose() {
    let source = MarkdownSource::new();
    source.push("- \\*one\n- two");
    let (mut harness, mut clipboard) = view_of(&source);
    let (top, bottom) = paragraphs(&harness)[0];
    let middle = (top + bottom) / 2.0;
    harness.button_down(Point { x: 30.0, y: middle });
    harness.move_to(Point {
        x: 390.0,
        y: middle,
    });
    harness.button_up(Point {
        x: 390.0,
        y: middle,
    });
    harness.frame();

    source.push("\n\n  more");
    harness.frame();
    harness.press_key_with(Key::Character(String::from("c")), command());
    harness.frame();
    assert_eq!(clipboard.get().as_deref(), Some("*one"));
}

#[test]
fn a_selection_end_inside_a_resolved_grapheme_copies_the_whole_grapheme() {
    let source = MarkdownSource::new();
    source.push("[e\u{301}]\n\n");
    let (mut harness, mut clipboard) = view_of(&source);
    let (top, bottom) = paragraphs(&harness)[0];
    harness.click(Point {
        x: 390.0,
        y: (top + bottom) / 2.0,
    });
    harness.frame();
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    for _ in 0..2 {
        harness.press_key_with(Key::ArrowLeft, shift);
        harness.frame();
    }

    source.push("[e\u{301}]: /target\n");
    harness.frame();
    harness.press_key_with(Key::Character(String::from("c")), command());
    harness.frame();
    assert_eq!(clipboard.get().as_deref(), Some("e\u{301}"));
}

#[test]
fn a_caret_placed_before_a_block_opens_still_extends_with_the_keyboard() {
    let source = MarkdownSource::new();
    source.push("First.\n\nSecond");
    let (mut harness, mut clipboard) = view_of(&source);
    let (top, bottom) = paragraphs(&harness)[1];
    harness.click(Point {
        x: 390.0,
        y: (top + bottom) / 2.0,
    });
    harness.frame();

    source.push("\n");
    harness.frame();
    harness.press_key_with(
        Key::ArrowLeft,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.frame();
    harness.press_key_with(Key::Character(String::from("c")), command());
    harness.frame();
    assert_eq!(clipboard.get().as_deref(), Some("d"));
}

#[test]
fn an_unmounted_block_s_grapheme_copies_whole_after_its_reference_resolves() {
    let source = MarkdownSource::new();
    let rest: String = (0..200)
        .map(|block| format!("Paragraph {block}.\n\n"))
        .collect();
    source.push(&format!("[e\u{301}]\n\n{rest}"));
    let (mut harness, mut clipboard) = view_of(&source);
    let (top, bottom) = paragraphs(&harness)[0];
    harness.click(Point {
        x: 390.0,
        y: (top + bottom) / 2.0,
    });
    harness.frame();
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    for _ in 0..2 {
        harness.press_key_with(Key::ArrowLeft, shift);
        harness.frame();
    }

    for _ in 0..20 {
        harness.event(smudge_core::input::InputEvent::Wheel {
            delta: Point { x: 0.0, y: 400.0 },
        });
        harness.frame();
    }
    harness.settle();
    let mounted = paragraphs(&harness).len();
    assert!(
        mounted < 100,
        "the view scrolled far enough to unmount most blocks: {mounted}"
    );
    source.push("[e\u{301}]: /target\n");
    harness.frame();
    harness.press_key_with(Key::Character(String::from("c")), command());
    harness.frame();
    assert_eq!(clipboard.get().as_deref(), Some("e\u{301}"));
}

#[test]
fn headings_reach_the_accessibility_tree_with_their_levels() {
    let source = MarkdownSource::new();
    source.push("# Title\n\nSome text.\n\n### Detail\n\nMore.\n");
    let (mut harness, _) = view_of(&source);
    let headings: Vec<(Option<String>, Option<usize>)> = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.role == smudge_core::semantics::Role::Heading)
        .map(|node| (node.label, node.level))
        .collect();
    assert_eq!(
        headings,
        vec![
            (Some("Title".to_owned()), Some(1)),
            (Some("Detail".to_owned()), Some(3)),
        ],
        "each heading is named by its text and reports its level"
    );
}

#[test]
fn a_document_reaches_the_accessibility_tree_as_no_list() {
    use smudge_core::semantics::Role;
    let source = MarkdownSource::new();
    source.push("# Title\n\nSome text.\n\nMore text.\n");
    let (mut harness, _) = view_of(&source);
    let nodes = harness.app().semantics_nodes();
    assert!(
        nodes
            .iter()
            .all(|node| node.role != Role::List && node.role != Role::ListItem),
        "the blocks of a document are no list items"
    );
    assert!(
        nodes.iter().any(|node| node.role == Role::Heading),
        "the blocks' own semantics still reach the tree"
    );
}

/// A streaming view that announces its blocks, over `source`.
fn announcing_view(source: &MarkdownSource) -> Harness {
    TextSystem::bundled_only().install();
    let shown = source.clone();
    Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
        markdown(&shown, MarkdownOptions::default().announce_blocks())
            .width(pct(100.0))
            .height(px(WINDOW.1))
    })
}

/// The messages announced since the last call, after a frame.
fn spoken(harness: &mut Harness) -> Vec<String> {
    harness.frame();
    harness
        .app()
        .take_a11y_changes()
        .announcements
        .into_iter()
        .map(|announcement| announcement.message)
        .collect()
}

#[test]
fn a_streamed_reply_is_announced_a_block_at_a_time_and_never_a_token_at_a_time() {
    let source = MarkdownSource::new();
    source.push("Already here.\n\n");
    let mut harness = announcing_view(&source);
    source.push("# Answer\n");
    assert_eq!(
        spoken(&mut harness),
        vec!["Already here.".to_owned()],
        "the block the heading closed, though its text came before the view"
    );
    source.push("The build ");
    assert!(spoken(&mut harness).is_empty(), "no token is spoken");
    source.push("passed.\n");
    assert_eq!(spoken(&mut harness), vec!["Answer".to_owned()]);
    source.push("\n- one\n- two\n");
    assert_eq!(spoken(&mut harness), vec!["The build passed.".to_owned()]);
    source.push("\nDone.\n\nMore.\n");
    assert_eq!(
        spoken(&mut harness),
        vec!["one\ntwo".to_owned(), "Done.".to_owned()],
        "every block a push completes, in order"
    );
    source.finish();
    assert_eq!(spoken(&mut harness), vec!["More.".to_owned()]);
    source.finish();
    assert!(spoken(&mut harness).is_empty(), "a block is spoken once");
}

#[test]
fn a_cleared_source_announces_its_next_document_from_the_start() {
    let source = MarkdownSource::new();
    let mut harness = announcing_view(&source);
    source.push("First.\n\nSecond.\n\n");
    spoken(&mut harness);
    source.clear();
    source.push("New.\n\nNext\n");
    assert_eq!(spoken(&mut harness), vec!["New.".to_owned()]);
}

#[test]
fn blocks_complete_before_the_view_mounts_are_not_spoken() {
    let source = MarkdownSource::new();
    source.push("First.\n\nSecond.\n\n");
    let mut harness = announcing_view(&source);
    assert!(spoken(&mut harness).is_empty());
    source.push("Third.\n");
    assert_eq!(spoken(&mut harness), vec!["Second.".to_owned()]);
}

#[test]
fn a_view_that_does_not_announce_speaks_nothing() {
    let source = MarkdownSource::new();
    let (mut harness, _) = view_of(&source);
    harness.app().take_a11y_changes();
    source.push("One.\n\nTwo.\n\n");
    source.finish();
    assert!(spoken(&mut harness).is_empty());
}

#[test]
fn a_link_with_styles_inside_it_is_one_link_to_a_reader() {
    TextSystem::bundled_only().install();
    let source = MarkdownSource::new();
    source.push("See [the **bold** guide](https://x)[this](https://x) now.\n");
    let shown = source.clone();
    let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
        markdown(&shown, MarkdownOptions::default().on_link(|_| {}))
            .width(pct(100.0))
            .height(px(WINDOW.1))
    });
    harness.frame();
    harness.settle();
    let paragraph = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| !node.links.is_empty())
        .expect("the paragraph reports its links");
    let text = paragraph.value.clone().unwrap_or_default();
    let named: Vec<&str> = paragraph
        .links
        .iter()
        .map(|range| &text[range.clone()])
        .collect();
    assert_eq!(
        named,
        vec!["the bold guide", "this"],
        "one link however it is styled, and two links to the same place stay two"
    );
}

/// The rectangles of the paragraphs the window shows, in window
/// coordinates after every scroll, top to bottom.
fn shown_paragraphs(harness: &mut Harness) -> Vec<smudge_core::geometry::Rect> {
    let mut rects = Vec::new();
    harness.app().visit_nodes(|_, type_name, rect| {
        if type_name.ends_with("RichText") {
            rects.push(rect);
        }
    });
    rects
}

#[test]
fn a_long_line_of_code_scrolls_sideways_and_a_vertical_wheel_scrolls_the_document() {
    let source = MarkdownSource::new();
    let line = "let value = compute(1, 2); ".repeat(15);
    let mut text = format!("Intro\n\n```\n{line}\n```\n\n");
    for index in 0..40 {
        text.push_str(&format!("Paragraph {index}.\n\n"));
    }
    source.push(&text);
    let (mut harness, _) = view_of(&source);

    let rects = shown_paragraphs(&mut harness);
    let (intro, code) = (rects[0], rects[1]);
    assert!(
        code.height() < 2.0 * intro.height(),
        "the code is one line tall, not wrapped: {code:?}"
    );
    assert!(code.width() > WINDOW.0, "and wider than the window");

    let over_code = Point {
        x: 100.0,
        y: (code.y0 + code.y1) / 2.0,
    };
    harness.move_to(over_code);
    harness.event(smudge_core::input::InputEvent::Wheel {
        delta: Point { x: 120.0, y: 0.0 },
    });
    harness.settle();
    let moved = shown_paragraphs(&mut harness);
    assert_eq!(moved[1].x0, code.x0 - 120.0, "the code scrolls sideways");
    assert_eq!(moved[0], intro, "and the document stays");

    harness.event(smudge_core::input::InputEvent::Wheel {
        delta: Point { x: 0.0, y: 50.0 },
    });
    harness.settle();
    let scrolled = shown_paragraphs(&mut harness);
    assert_eq!(
        scrolled[0].y0,
        intro.y0 - 50.0,
        "a vertical wheel scrolls the document"
    );
    harness.assert_matches_full_repaint();
}

/// A document of an intro, a code block with one line far wider than the
/// window, and forty short paragraphs.
fn wide_code_document() -> MarkdownSource {
    let source = MarkdownSource::new();
    let line = "let value = compute(1, 2); ".repeat(15);
    let mut text = format!("Intro\n\n```\n{line}\n```\n\n");
    for index in 0..40 {
        text.push_str(&format!("Paragraph {index}.\n\n"));
    }
    source.push(&text);
    source
}

#[test]
fn a_touchpad_swipe_with_a_little_sideways_over_a_code_block_scrolls_the_document() {
    let source = wide_code_document();
    let (mut harness, _) = view_of(&source);
    let rects = shown_paragraphs(&mut harness);
    let (intro, code) = (rects[0], rects[1]);
    harness.move_to(Point {
        x: 100.0,
        y: (code.y0 + code.y1) / 2.0,
    });

    harness.event(smudge_core::input::InputEvent::Wheel {
        delta: Point { x: 0.4, y: 6.0 },
    });
    harness.settle();

    let moved = shown_paragraphs(&mut harness);
    assert_eq!(moved[0].y0, intro.y0 - 6.0, "the document scrolled");
    assert_eq!(moved[1].x0, code.x0, "and the code did not drift");
}

#[test]
fn a_selection_drag_that_starts_in_a_code_block_runs_past_it_and_down_the_document() {
    let source = wide_code_document();
    let (mut harness, mut clipboard) = view_of(&source);
    let code = shown_paragraphs(&mut harness)[1];

    harness.button_down(Point {
        x: code.x0 + 2.0,
        y: (code.y0 + code.y1) / 2.0,
    });
    harness.frame();
    harness.move_to(Point {
        x: 200.0,
        y: WINDOW.1 + 40.0,
    });
    for _ in 0..40 {
        harness.advance(std::time::Duration::from_millis(16));
    }
    harness.button_up(Point {
        x: 200.0,
        y: WINDOW.1 + 40.0,
    });
    harness.frame();
    harness.press_key_with(Key::Character(String::from("c")), command());
    harness.frame();

    let copied = clipboard.get().expect("the drag selected something");
    assert!(copied.starts_with("let value"), "{copied:?}");
    assert!(
        copied.contains("Paragraph 5."),
        "the selection ran on past the block: {copied:?}"
    );
}

#[test]
fn a_code_block_in_a_list_item_or_a_quote_keeps_its_line_whole() {
    let source = MarkdownSource::new();
    let line = "call(one, two, three); ".repeat(15);
    source.push(&format!(
        "- item\n\n  ```\n  {line}\n  ```\n\n> quoted\n>\n> ```\n> {line}\n> ```\n"
    ));
    let (mut harness, _) = view_of(&source);
    let rects = shown_paragraphs(&mut harness);
    let line_height = rects[0].height();
    let wide: Vec<_> = rects
        .iter()
        .filter(|rect| rect.width() > WINDOW.0)
        .collect();
    assert_eq!(
        wide.len(),
        2,
        "both blocks keep their line whole: {rects:?}"
    );
    assert!(
        wide.iter().all(|rect| rect.height() < 2.0 * line_height),
        "on one line each"
    );
}

#[test]
fn a_code_block_s_scrollbar_runs_below_its_text() {
    let source = wide_code_document();
    let (mut harness, _) = view_of(&source);
    let code = shown_paragraphs(&mut harness)[1];
    let mut thumb = None;
    harness.app().visit_nodes(|_, type_name, rect| {
        if type_name.ends_with("Panel") && rect.height() == 4.0 && rect.width() > 4.0 {
            thumb = Some(rect);
        }
    });
    let thumb = thumb.expect("the code block's thumb shows");
    assert!(
        thumb.y0 >= code.y1,
        "the thumb {thumb:?} sits below the text {code:?}"
    );
}

#[test]
fn a_selection_drag_from_a_code_block_holds_its_end_over_the_gap_between_paragraphs() {
    let source = wide_code_document();
    let (mut harness, mut clipboard) = view_of(&source);
    let rects = shown_paragraphs(&mut harness);
    let (code, fifth) = (rects[1], rects[7]);

    harness.button_down(Point {
        x: code.x0 + 2.0,
        y: (code.y0 + code.y1) / 2.0,
    });
    harness.frame();
    harness.move_to(Point {
        x: fifth.x0 + 40.0,
        y: (fifth.y0 + fifth.y1) / 2.0,
    });
    harness.frame();
    let gap = Point {
        x: fifth.x0 + 40.0,
        y: fifth.y1 + 2.0,
    };
    harness.move_to(gap);
    harness.frame();
    harness.button_up(gap);
    harness.frame();
    harness.press_key_with(Key::Character(String::from("c")), command());
    harness.frame();

    let copied = clipboard.get().expect("the drag selected something");
    assert!(
        copied.contains("Paragraph 4."),
        "the end stayed down in the document: {copied:?}"
    );
}

#[test]
fn task_items_report_checked_states_without_actions() {
    use smudge_core::semantics::{Checked, Role};

    let source = MarkdownSource::new();
    source.push("- [ ] pending\n- [x] **done**\n- ordinary\n  - [ ] nested\n");
    let (mut harness, _) = view_of(&source);
    let tasks: Vec<_> = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.role == Role::CheckBox)
        .collect();
    assert_eq!(
        tasks
            .iter()
            .map(|node| (node.label.as_deref(), node.checked))
            .collect::<Vec<_>>(),
        [
            (Some("pending"), Some(Checked::False)),
            (Some("done"), Some(Checked::True)),
            (Some("nested"), Some(Checked::False))
        ]
    );
    assert!(tasks.iter().all(|node| !node.pressable && !node.focusable));
    for task in &tasks {
        harness.click(Point {
            x: task.bounds.x0 + 8.0,
            y: task.bounds.y0 + 8.0,
        });
        harness.frame();
    }
    let after: Vec<_> = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.role == Role::CheckBox)
        .map(|node| (node.label, node.checked))
        .collect();
    assert_eq!(
        after,
        tasks
            .into_iter()
            .map(|node| (node.label, node.checked))
            .collect::<Vec<_>>()
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_streamed_task_marker_replaces_its_bullet_and_keeps_its_name_current() {
    use smudge_core::semantics::{Checked, Role};

    let source = MarkdownSource::new();
    source.push("- [");
    let (mut harness, _) = view_of(&source);
    assert!(
        harness
            .app()
            .semantics_nodes()
            .iter()
            .all(|node| node.role != Role::CheckBox)
    );
    source.push("x] completed");
    harness.frame();
    harness.settle();
    let task = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::CheckBox)
        .expect("the task marker replaces the bullet");
    assert_eq!(task.checked, Some(Checked::True));
    assert_eq!(task.label.as_deref(), Some("completed"));
    source.push(" **today**");
    harness.frame();
    let task = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::CheckBox)
        .expect("the task stays mounted");
    assert_eq!(task.label.as_deref(), Some("completed today"));
    harness.assert_matches_full_repaint();
}

#[test]
fn table_body_text_aligns_within_columns_its_headers_size() {
    let source = MarkdownSource::new();
    source.push("| Left | Center | Right | Default |\n|:---|:---:|---:|---|\n| a | b | c | d |\n");
    let (mut harness, _) = view_of(&source);
    let rects = shown_paragraphs(&mut harness);
    assert_eq!(rects.len(), 8);
    let (head, body) = rects.split_at(4);
    for (column, (head, text)) in head.iter().zip(body).enumerate() {
        let (actual, expected) = match column {
            1 => ((text.x0 + text.x1) / 2.0, (head.x0 + head.x1) / 2.0),
            2 => (text.x1, head.x1),
            _ => (text.x0, head.x0),
        };
        assert!(
            (actual - expected).abs() <= 1.0,
            "column {column}: {text:?}, header {head:?}"
        );
    }
}

#[test]
fn inline_chips_and_strikes_paint_in_both_themes_without_relayout() {
    use smudge_core::paint::{DisplayItem, PaintOp};
    use smudge_core::theme::{ColorToken, Theme};

    let source = MarkdownSource::new();
    source.push("`chip` and ~~old~~.\n\n```\nblock\n```\n");
    let (mut harness, _) = view_of(&source);
    let paragraph = shown_paragraphs(&mut harness)[0];
    for (scheme, theme) in [
        (ColorScheme::Light, Theme::light()),
        (ColorScheme::Dark, Theme::dark()),
    ] {
        harness.app().set_color_scheme(Some(scheme));
        let report = harness.frame();
        assert!(!report.layout_ran, "theme colors do not change text layout");
        harness.settle();
        let frame = harness.app().frame();
        let chip_color = theme.color(ColorToken::SURFACE_HOVER);
        let text_color = theme.color(ColorToken::TEXT);
        let fills: Vec<_> = frame
            .list
            .items()
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Op(PaintOp::FillRect {
                    rect,
                    brush: smudge_core::brush::Brush::Solid(color),
                    ..
                }) => Some((*rect, *color)),
                _ => None,
            })
            .collect();
        let chips: Vec<_> = fills
            .iter()
            .filter(|(_, color)| *color == chip_color)
            .collect();
        assert_eq!(
            chips.len(),
            2,
            "one inline chip and the code block's outer surface, not another chip inside it"
        );
        assert!(
            chips.iter().any(|(rect, _)| rect.y0 >= paragraph.y0 - 1.0
                && rect.y1 <= paragraph.y1 + 1.0
                && rect.width() > 10.0
                && rect.width() < paragraph.width()),
            "paragraph {paragraph:?}, chips {chips:?}"
        );
        let strikes: Vec<_> = fills
            .iter()
            .filter(|(rect, color)| {
                *color == text_color
                    && rect.height() <= 2.0
                    && rect.y0 > paragraph.y0
                    && rect.y1 < paragraph.y1
            })
            .collect();
        assert_eq!(
            strikes.len(),
            1,
            "only the struck span paints a line through its glyphs"
        );
        assert!(strikes[0].0.width() > 10.0);
        harness.assert_matches_full_repaint();
    }
}

#[test]
fn tasks_strikes_aligned_tables_and_code_chips_draw_as_designed() {
    TextSystem::bundled_only().install();
    let source = MarkdownSource::new();
    source.push("- [ ] Write the draft\n- [x] Review the changes\n\nUse `ready()` instead of ~~old()~~.\n\n| Left | Center | Right | Default |\n|:---|:---:|---:|---|\n| one | two | three | four |\n");
    let mut harness = Harness::new(400.0, 220.0, 1.0, move || {
        markdown(&source, MarkdownOptions::default())
            .width(pct(100.0))
            .height(pct(100.0))
    });
    harness.frame();
    harness.settle();
    harness.assert_matches_full_repaint();
    insta::assert_binary_snapshot!(".png", harness.png());
}

fn virtual_selection_document(tall_end: bool) -> MarkdownSource {
    let source = MarkdownSource::new();
    let rows = (0..120)
        .map(|index| format!("Selection row {index:03}.\n\n"))
        .collect::<String>();
    source.push(&rows);
    if tall_end {
        source.push(&format!(
            "{}The final marker.",
            "A very tall last row. ".repeat(130)
        ));
    }
    source.finish();
    source
}

fn click_first_selection_row(harness: &mut Harness) {
    let first = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some("Selection row 000."))
        .expect("the first virtual row is mounted");
    harness.click(Point {
        x: first.bounds.x0 + 2.0,
        y: (first.bounds.y0 + first.bounds.y1) * 0.5,
    });
    harness.frame();
}

#[test]
fn keyboard_selection_reveals_the_end_of_a_tall_unmounted_markdown_row() {
    let source = virtual_selection_document(true);
    let (mut harness, _) = view_of(&source);
    click_first_selection_row(&mut harness);
    let extended = Modifiers {
        control: true,
        shift: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::End, extended);
    harness.settle();

    let last = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| {
            node.value
                .as_ref()
                .is_some_and(|text| text.ends_with("The final marker."))
        })
        .expect("keyboard selection mounts the last markdown row");
    assert!(
        last.bounds.height() > WINDOW.1,
        "the last row is taller than the view"
    );
    let last_line = last.text_runs.last().expect("the last line is measured");
    let end_y = last_line.bounds.y1;
    assert!(
        (0.0..=WINDOW.1 + 1.0).contains(&end_y),
        "the last line is in view, not only its row: {end_y}"
    );

    harness.press_key_with(
        Key::Home,
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
    let first = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some("Selection row 000."))
        .expect("keyboard selection remounts the first markdown row");
    assert!(
        (0.0..WINDOW.1).contains(&first.bounds.y0),
        "the first caret is in view"
    );
}

#[test]
fn markdown_shift_down_reveals_rows_past_the_mounted_window() {
    let source = virtual_selection_document(false);
    let (mut harness, _) = view_of(&source);
    let target = "Selection row 072.";
    let target_bounds = |h: &mut Harness| {
        h.app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.value.as_deref() == Some(target) && node.text_selection.is_some())
            .map(|node| node.bounds)
    };
    assert!(
        !harness
            .app()
            .semantics_nodes()
            .into_iter()
            .any(|node| node.value.as_deref() == Some(target)),
        "the target starts well outside the mounted window"
    );
    click_first_selection_row(&mut harness);
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    for _ in 0..220 {
        harness.press_key_with(Key::ArrowDown, shift);
        harness.settle();
        if target_bounds(&mut harness)
            .is_some_and(|rect| rect.y0 >= 0.0 && rect.y1 <= WINDOW.1 + 1.0)
        {
            return;
        }
    }
    panic!("Shift+Down did not reveal the selection as it entered the unmounted row");
}

#[test]
fn cancelling_a_selection_before_paint_does_not_jump_to_its_former_end() {
    let source = virtual_selection_document(false);
    let (mut harness, _) = view_of(&source);
    click_first_selection_row(&mut harness);
    let whole = Modifiers {
        control: true,
        shift: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::End, whole);
    harness.press_key(Key::Escape);
    harness.settle();

    assert!(
        harness.app().semantics_nodes().iter().any(|node| {
            node.value.as_deref() == Some("Selection row 000.") && node.bounds.y0 >= 0.0
        }),
        "Escape must cancel the queued row jump as well as the selection"
    );
    assert!(
        !harness
            .app()
            .semantics_nodes()
            .iter()
            .any(|node| { node.value.as_deref() == Some("Selection row 119.") })
    );
}
#[test]
fn superseded_selection_before_paint_does_not_jump_to_its_former_end() {
    let source = virtual_selection_document(false);
    let (mut harness, _) = view_of(&source);
    click_first_selection_row(&mut harness);
    let whole = Modifiers {
        control: true,
        shift: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::End, whole);
    harness.press_key_with(Key::Home, whole);
    harness.settle();

    assert!(
        harness.app().semantics_nodes().iter().any(|node| {
            node.value.as_deref() == Some("Selection row 000.") && node.bounds.y0 >= 0.0
        }),
        "a later jump to an already mounted target replaces the queued row jump"
    );
    assert!(
        !harness
            .app()
            .semantics_nodes()
            .iter()
            .any(|node| { node.value.as_deref() == Some("Selection row 119.") })
    );
}

#[test]
fn a_mounted_keyboard_selection_releases_the_live_tail_before_streaming() {
    use smudge_core::reactive::{RwSignal, prelude::*};

    TextSystem::bundled_only().install();
    let source = virtual_selection_document(false);
    let shown = source.clone();
    let following = RwSignal::new(true);
    let view_following = following.clone();
    let mut harness = Harness::new(320.0, 140.0, 1.0, move || {
        markdown(
            &shown,
            MarkdownOptions::default().follow_end(view_following),
        )
        .width(pct(100.0))
        .height(px(140.0))
    });
    harness.settle();
    let last = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some("Selection row 119."))
        .expect("the tail follows to the last mounted row");
    harness.click(Point {
        x: last.bounds.x0 + 35.0,
        y: (last.bounds.y0 + last.bounds.y1) * 0.5,
    });
    harness.frame();
    harness.press_key_with(
        Key::ArrowLeft,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
    assert!(
        !following.get(),
        "keyboard selection pauses following even if the caret was already visible"
    );
    let rest = (120..190)
        .map(|index| format!("Selection row {index:03}.\n\n"))
        .collect::<String>();
    source.push(&rest);
    harness.settle();
    assert!(
        harness.app().semantics_nodes().iter().any(|node| {
            node.value.as_deref() == Some("Selection row 119.") && node.text_selection.is_some()
        }),
        "streaming keeps the visible selection instead of moving to the new tail"
    );
}

#[test]
fn a_caret_reveal_waits_for_a_deep_clipped_code_leaf() {
    let source = virtual_selection_document(false);
    let quote = (0..110)
        .map(|index| format!("> Tall quote paragraph {index}.\n>\n"))
        .collect::<String>();
    source.push(&quote);
    source.push("> ```text\n> Deep fenced terminus\n> ```\n");
    source.finish();
    let (mut harness, _) = view_of(&source);
    click_first_selection_row(&mut harness);
    harness.press_key_with(
        Key::End,
        Modifiers {
            control: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
    let terminal = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| {
            node.value
                .as_ref()
                .is_some_and(|text| text.contains("Deep fenced terminus"))
        })
        .expect("mounts the tall quoted row with its fenced code");
    let line = terminal
        .text_runs
        .last()
        .expect("the code line was laid out");
    assert!(
        (0.0..=WINDOW.1 + 1.0).contains(&line.bounds.y1),
        "the initially clipped code caret is revealed after the true row height is known: {:?}",
        line.bounds
    );
}

#[test]
fn keyboard_caret_reaches_an_overscan_row_before_its_first_paint() {
    let source = MarkdownSource::new();
    let rows = (0..23)
        .map(|index| format!("Selection row {index:03}.\n\n"))
        .collect::<String>();
    source.push(&rows);
    source.push(&format!(
        "{}Overscan terminus.",
        "A very tall last row. ".repeat(130)
    ));
    source.finish();
    let (mut harness, _) = view_of(&source);
    click_first_selection_row(&mut harness);
    let tail = |h: &mut Harness| {
        h.app()
            .semantics_nodes()
            .into_iter()
            .find(|node| {
                node.value
                    .as_ref()
                    .is_some_and(|text| text.ends_with("Overscan terminus."))
            })
            .expect("the tail is already mounted")
    };
    let before = tail(&mut harness).bounds;
    assert!(
        before.y0 >= WINDOW.1,
        "the mounted overscan row has not painted: {before:?}"
    );

    harness.press_key_with(
        Key::End,
        Modifiers {
            control: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
    let end = tail(&mut harness)
        .text_runs
        .last()
        .expect("last line is laid out")
        .bounds;
    assert!(
        (0.0..=WINDOW.1 + 1.0).contains(&end.y1),
        "the last line is now in view: {end:?}"
    );
}

#[test]
fn a_keyboard_focused_markdown_link_leaves_scope_selection_and_copy_working() {
    let source = MarkdownSource::new();
    source.push("Kept text.\n\n[Link](/target)");
    let activated = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = activated.clone();
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(WINDOW.0, WINDOW.1, 1.0, move || {
        markdown(
            &source,
            MarkdownOptions::default().on_link(move |_| seen.set(true)),
        )
        .width(pct(100.0))
        .height(px(WINDOW.1))
    });
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.settle();
    let (top, bottom) = paragraphs(&harness)[0];
    let y = (top + bottom) * 0.5;
    harness.button_down(Point { x: 1.0, y });
    harness.move_to(Point { x: 300.0, y });
    harness.button_up(Point { x: 300.0, y });
    harness.press_key(Key::Tab);
    harness.settle();
    let owner = harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some("Link"))
        .unwrap()
        .id;
    assert_eq!(harness.app().focused_stop(), Some((owner, 0)));
    harness.press_key_with(
        Key::ArrowLeft,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.press_key_with(Key::Character("c".into()), command());
    assert_eq!(clipboard.get().as_deref(), Some("Kept text"));
    assert_eq!(harness.app().focused_stop(), Some((owner, 0)));
    harness.press_key(Key::Enter);
    assert!(activated.get());
}
