//! Footnotes in a markdown view: numbering, the definitions at the end,
//! the links both ways and streaming, driven through the headless harness
//! with the bundled fonts.

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{Key, Modifiers};
use smudge_core::semantics::Role;
use smudge_core::style::{pct, px};
use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown};
use smudge_test::Harness;
use smudge_text::TextSystem;

/// A harness of `width` by `height` showing `source` in a view that fills
/// it, with a memory clipboard installed.
fn view_of(source: &MarkdownSource, width: f32, height: f32) -> (Harness, MemoryClipboard) {
    TextSystem::bundled_only().install();
    let shown = source.clone();
    let mut harness = Harness::new(width, height, 1.0, move || {
        markdown(&shown, MarkdownOptions::default())
            .width(pct(100.0))
            .height(px(height))
    });
    let clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    harness.settle();
    (harness, clipboard)
}

/// The text of every label the view shows, in reading order.
fn texts(harness: &mut Harness) -> Vec<String> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.role == Role::Label)
        .filter_map(|node| node.value)
        .collect()
}

/// The bounds of the label whose text is `text`.
fn bounds_of(harness: &mut Harness, text: &str) -> Option<Rect> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Label && node.value.as_deref() == Some(text))
        .map(|node| node.bounds)
}

/// Whether `rect` lies within the window's first `height` pixels.
fn in_view(rect: Rect, height: f32) -> bool {
    rect.y0 >= -0.5 && rect.y1 <= height + 0.5
}

#[test]
fn footnotes_number_by_first_reference_and_show_at_the_end() {
    let source = MarkdownSource::new();
    source.push(concat!(
        "Second[^b] then first[^a] and again[^b].\n\n",
        "[^a]: Alpha note.\n",
        "[^b]: Beta note.\n",
        "[^unused]: Never shown.\n\n",
        "Missing[^none] stays.\n",
    ));
    let (mut harness, _) = view_of(&source, 400.0, 600.0);
    assert_eq!(
        texts(&mut harness),
        [
            "Second¹ then first² and again¹.",
            "Missing[^none] stays.",
            "1.",
            "Beta note.",
            "^",
            "2.",
            "Alpha note.",
            "^",
        ],
        "the references show numbers, the undefined one its source, and the \
         definitions follow the document in reference order without the unused one"
    );
}

#[test]
fn a_reference_and_its_back_link_jump_between_each_other() {
    const HEIGHT: f32 = 120.0;
    let source = MarkdownSource::new();
    let mut text = String::from("[^far] starts the document.\n\n");
    for index in 0..40 {
        text.push_str(&format!("Paragraph {index} fills the page.\n\n"));
    }
    text.push_str("[^far]: The far note.\n");
    source.push(&text);
    let (mut harness, _) = view_of(&source, 400.0, HEIGHT);
    assert!(bounds_of(&mut harness, "The far note.").is_none_or(|rect| !in_view(rect, HEIGHT)));

    let reference =
        bounds_of(&mut harness, "¹ starts the document.").expect("the referring paragraph shows");
    harness.click(Point {
        x: reference.x0 + 2.0,
        y: (reference.y0 + reference.y1) / 2.0,
    });
    harness.settle();
    let note = bounds_of(&mut harness, "The far note.").expect("the jump mounts the definition");
    assert!(in_view(note, HEIGHT), "the definition is in view: {note:?}");

    let back = bounds_of(&mut harness, "^").expect("the back link shows");
    harness.click(Point {
        x: back.x0 + 3.0,
        y: (back.y0 + back.y1) / 2.0,
    });
    harness.settle();
    let reference = bounds_of(&mut harness, "¹ starts the document.")
        .expect("the jump back mounts the reference");
    assert!(
        in_view(reference, HEIGHT),
        "the reference is in view: {reference:?}"
    );
}

#[test]
fn a_definition_that_arrives_later_links_earlier_references_without_renumbering() {
    let source = MarkdownSource::new();
    source.push("One[^b] two[^a].\n\nNext paragraph.\n\n");
    let (mut harness, _) = view_of(&source, 400.0, 600.0);
    assert_eq!(texts(&mut harness)[0], "One[^b] two[^a].");

    source.push("[^a]: Alpha.\n\n");
    harness.settle();
    assert_eq!(
        texts(&mut harness),
        ["One[^b] two¹.", "Next paragraph.", "1.", "Alpha.", "^"]
    );

    source.push("[^b]: Beta.\n");
    harness.settle();
    assert_eq!(
        texts(&mut harness),
        [
            "One² two¹.",
            "Next paragraph.",
            "1.",
            "Alpha.",
            "^",
            "2.",
            "Beta.",
            "^"
        ],
        "the footnote that showed first keeps its number"
    );
}

#[test]
fn copying_a_document_reads_the_numbers_and_the_notes_last() {
    let source = MarkdownSource::new();
    source.push("Text[^n] here.\n\n[^n]: The note.\n\nAfter.\n");
    let (mut harness, mut clipboard) = view_of(&source, 400.0, 600.0);
    let first = bounds_of(&mut harness, "Text¹ here.").expect("the paragraph shows");
    harness.click(Point {
        x: first.x1 - 2.0,
        y: (first.y0 + first.y1) / 2.0,
    });
    harness.frame();
    let command = Modifiers {
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    };
    harness.press_key_with(Key::Character(String::from("a")), command);
    harness.frame();
    harness.press_key_with(Key::Character(String::from("c")), command);
    harness.frame();
    assert_eq!(
        clipboard.get().as_deref(),
        Some("Text¹ here.\nAfter.\nThe note.")
    );
}

#[test]
fn keyboard_selection_reveals_an_unmounted_footnote_and_stops_following() {
    use smudge_core::reactive::{RwSignal, prelude::*};

    const HEIGHT: f32 = 120.0;
    TextSystem::bundled_only().install();
    let source = MarkdownSource::new();
    source.push("Introduction[^far].\n\n");
    for index in 0..60 {
        source.push(&format!("Paragraph {index} fills the page.\n\n"));
    }
    source.push("[^far]: The final note.\n");
    source.finish();
    let follow = RwSignal::new(false);
    let shown = follow.clone();
    let mut harness = Harness::new(400.0, HEIGHT, 1.0, move || {
        markdown(&source, MarkdownOptions::default().follow_end(shown))
            .width(pct(100.0))
            .height(px(HEIGHT))
    });
    harness.settle();
    assert!(
        bounds_of(&mut harness, "The final note.").is_none(),
        "the notes row starts unmounted"
    );
    let first = bounds_of(&mut harness, "Introduction¹.").expect("the introduction is visible");
    harness.click(Point {
        x: first.x0 + 3.0,
        y: (first.y0 + first.y1) * 0.5,
    });
    harness.frame();

    follow.set(true);
    harness.press_key_with(
        Key::End,
        Modifiers {
            control: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
    assert!(
        !follow.get(),
        "selection, not the live tail, now controls scrolling"
    );
    let note = bounds_of(&mut harness, "The final note.")
        .expect("selection reveals the separate notes row");
    assert!(
        in_view(note, HEIGHT),
        "the selected note is in view: {note:?}"
    );
}

#[test]
fn a_footnote_activation_after_a_queued_keyboard_reveal_wins() {
    const HEIGHT: f32 = 120.0;
    let source = MarkdownSource::new();
    let rows = (0..100)
        .map(|index| {
            if index == 50 {
                "Middle reference[^far].\n\n".to_owned()
            } else {
                format!("Paragraph {index} fills the page.\n\n")
            }
        })
        .collect::<String>();
    source.push(&rows);
    source.push("[^far]: The far note.\n");
    source.finish();
    let (mut harness, _) = view_of(&source, 400.0, HEIGHT);

    let modifiers = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    let first = bounds_of(&mut harness, "Paragraph 0 fills the page.").expect("top is visible");
    harness.click(Point {
        x: first.x0 + 10.0,
        y: (first.y0 + first.y1) * 0.5,
    });
    harness.settle();
    let shifted = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let mut link = None;
    for _ in 0..140 {
        harness.press_key_with(Key::ArrowDown, shifted);
        harness.settle();
        if let Some(node) = harness.app().semantics_nodes().into_iter().find(|node| {
            node.value.as_deref() == Some("Middle reference¹.") && in_view(node.bounds, HEIGHT)
        }) {
            link = Some(node.id);
            break;
        }
        assert!(
            bounds_of(&mut harness, "Paragraph 52 fills the page.")
                .is_none_or(|rect| !in_view(rect, HEIGHT))
        );
    }
    let link = link.expect("keyboard scrolling reaches the middle link");
    assert!(bounds_of(&mut harness, "Paragraph 0 fills the page.").is_none());
    assert!(bounds_of(&mut harness, "The far note.").is_none());
    harness.press_key_with(Key::Home, modifiers);
    assert!(harness.app().press_link(link, 0));
    harness.settle();
    let note = bounds_of(&mut harness, "The far note.").expect("the explicit jump mounts the note");
    assert!(
        in_view(note, HEIGHT),
        "the explicit jump brings the note into view: {note:?}"
    );
}

#[test]
fn a_footnote_removed_before_paint_cannot_block_later_keyboard_navigation() {
    const HEIGHT: f32 = 120.0;
    let source = MarkdownSource::new();
    source.push("[^far]: The far note.\n\n");
    let rows = (0..80)
        .map(|index| format!("Paragraph {index} fills the page.\n\n"))
        .collect::<String>();
    source.push(&rows);
    source.push("Unclosed `code [^far]");
    let (mut harness, _) = view_of(&source, 400.0, HEIGHT);
    let first = bounds_of(&mut harness, "Paragraph 0 fills the page.").expect("top is visible");
    harness.click(Point {
        x: first.x0 + 10.0,
        y: (first.y0 + first.y1) * 0.5,
    });
    harness.settle();
    let whole = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    // Reach the open paragraph rather than Ctrl+End, which would seek to the
    // definition because NOTES is also a selection row.
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let mut reference = None;
    for _ in 0..190 {
        if let Some(found) = harness.app().semantics_nodes().into_iter().find(|node| {
            node.value
                .as_ref()
                .is_some_and(|text| text.starts_with("Unclosed"))
                && !node.links.is_empty()
        }) {
            reference = Some(found.id);
            break;
        }
        harness.press_key_with(Key::ArrowDown, shift);
        harness.settle();
    }
    assert!(
        harness
            .app()
            .press_link(reference.expect("open paragraph exposes a reference"), 0)
    );
    source.push("`");
    harness.settle();
    assert!(
        bounds_of(&mut harness, "The far note.").is_none(),
        "closed code has no footnote reference"
    );
    assert!(bounds_of(&mut harness, "Paragraph 0 fills the page.").is_none());
    harness.press_key_with(Key::Home, whole);
    harness.settle();
    let first = bounds_of(&mut harness, "Paragraph 0 fills the page.")
        .expect("Ctrl+Home still remounts the first paragraph");
    assert!(in_view(first, HEIGHT));
}
