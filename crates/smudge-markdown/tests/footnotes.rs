//! Footnotes in a markdown view: numbering, the definitions at the end,
//! the links both ways and streaming, driven through the headless harness
//! with the bundled fonts.

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{Key, Modifiers};
use smudge_core::semantics::Role;
use smudge_core::style::{pct, px};
use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown, markdown_blocks};
use smudge_test::Harness;
use smudge_text::TextSystem;

/// A harness of `width` by `height` showing `source` in a view that fills
/// it, with a memory clipboard installed.
fn view_of(source: &MarkdownSource, width: f32, height: f32) -> (Harness, MemoryClipboard) {
    view_with(source, width, height, false, false)
}

fn view_with(
    source: &MarkdownSource,
    width: f32,
    height: f32,
    math: bool,
    fixed: bool,
) -> (Harness, MemoryClipboard) {
    TextSystem::bundled_only().install();
    let shown = source.clone();
    let mut harness = Harness::new(width, height, 1.0, move || {
        let options = if math {
            MarkdownOptions::default().math(|_, _| None)
        } else {
            MarkdownOptions::default()
        };
        let view = if fixed {
            markdown_blocks(&shown, options)
        } else {
            markdown(&shown, options)
        };
        view.width(pct(100.0)).height(px(height))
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
    select_and_copy_all(&mut harness);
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

fn command_key(harness: &mut Harness, key: &str) {
    let command = Modifiers {
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    };
    harness.press_key_with(Key::Character(String::from(key)), command);
    harness.frame();
}

fn select_and_copy_all(harness: &mut Harness) {
    command_key(harness, "a");
    command_key(harness, "c");
}

#[test]
fn shared_views_copy_and_number_only_their_own_footnotes() {
    let chunks = [
        "$x[^n]$\n\n",
        "Next[^M].\n\n",
        "[^n]: Hidden in math. See [^child].\n\n",
        "[^m]: Visible.\n\n[^M]: Duplicate.\n[^child]: Child.\n",
    ];
    for fixed in [false, true] {
        for math_first in [false, true] {
            for streamed in [false, true] {
                let source = MarkdownSource::new();
                if !streamed {
                    source.push(&chunks.concat());
                }
                let first = view_with(&source, 400.0, 600.0, math_first, fixed);
                let second = view_with(&source, 400.0, 600.0, !math_first, fixed);
                let (mut plain, mut math) = if math_first {
                    (second, first)
                } else {
                    (first, second)
                };
                if streamed {
                    for chunk in chunks {
                        source.push(chunk);
                        plain.0.settle();
                        math.0.settle();
                    }
                }
                source.finish();
                for (view, labels, copied) in [
                    (
                        &mut plain,
                        vec![
                            "$x¹$",
                            "Next².",
                            "1.",
                            "Hidden in math. See ³.",
                            "^",
                            "2.",
                            "Visible.",
                            "^",
                            "3.",
                            "Child.",
                            "^",
                        ],
                        "$x¹$\nNext².\nHidden in math. See ³.\nVisible.\nChild.",
                    ),
                    (
                        &mut math,
                        vec!["$x[^n]$", "Next¹.", "1.", "Visible.", "^"],
                        "$x[^n]$\nNext¹.\nVisible.",
                    ),
                ] {
                    view.0.settle();
                    assert_eq!(texts(&mut view.0), labels);
                    let first = bounds_of(&mut view.0, labels[0]).unwrap();
                    view.0.click(Point {
                        x: first.x0 + 1.0,
                        y: (first.y0 + first.y1) / 2.0,
                    });
                    view.0.frame();
                    select_and_copy_all(&mut view.0);
                    assert_eq!(view.1.get().as_deref(), Some(copied));
                }
                source.clear();
                source.push("Again[^fresh].\n\n[^fresh]: New.\n");
                for view in [&mut plain, &mut math] {
                    view.0.settle();
                    assert_eq!(texts(&mut view.0), ["Again¹.", "1.", "New.", "^"]);
                    view.1.set(String::from("after clear"));
                    command_key(&mut view.0, "c");
                    assert_eq!(view.1.get().as_deref(), Some("after clear"));
                }
            }
        }
    }
}

#[test]
fn closing_math_removes_the_last_reference_and_its_note() {
    for fixed in [false, true] {
        let source = MarkdownSource::new();
        let (mut view, mut clipboard) = view_with(&source, 400.0, 600.0, true, fixed);
        source.push("[^n]: Note.\n\n$x[^n]");
        view.settle();
        assert_eq!(texts(&mut view), ["$x¹", "1.", "Note.", "^"]);
        let open = bounds_of(&mut view, "$x¹").unwrap();
        view.click(Point {
            x: open.x0 + 1.0,
            y: (open.y0 + open.y1) / 2.0,
        });
        view.frame();
        select_and_copy_all(&mut view);
        assert_eq!(clipboard.get().as_deref(), Some("$x¹\nNote."));
        source.push("$");
        view.settle();
        assert_eq!(texts(&mut view), ["$x[^n]$"]);
        let formula = view
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.value.as_deref() == Some("$x[^n]$"))
            .unwrap();
        assert!(formula.links.is_empty());
        let app = view.app();
        app.visit_tree(|entry| {
            let name = app.node_details(entry.id).unwrap().styles.name;
            assert!(!matches!(name, Some("footnotes" | "thematic-break")));
        });
        command_key(&mut view, "c");
        assert_eq!(clipboard.get().as_deref(), Some("$x[^n]$"));
        source.push("\n\nSee[^N].");
        view.settle();
        assert_eq!(texts(&mut view), ["$x[^n]$", "See¹.", "1.", "Note.", "^"]);
        select_and_copy_all(&mut view);
        assert_eq!(clipboard.get().as_deref(), Some("$x[^n]$\nSee¹.\nNote."));
    }
}

#[test]
fn math_backlink_reveals_the_first_reference_outside_tex() {
    const HEIGHT: f32 = 120.0;
    let source = MarkdownSource::new();
    let page = "Filler paragraph.\n\n".repeat(40);
    source.push(&format!(
        "Begin $x[^N]$.\n\n{page}See[^n].\n\n{page}[^N]: The final note.\n"
    ));
    let (mut view, _) = view_with(&source, 400.0, HEIGHT, true, false);
    let intro = bounds_of(&mut view, "Begin $x[^N]$.").unwrap();
    view.click(Point {
        x: intro.x0 + 2.0,
        y: (intro.y0 + intro.y1) / 2.0,
    });
    view.frame();
    view.press_key_with(
        Key::End,
        Modifiers {
            control: true,
            shift: true,
            ..Modifiers::default()
        },
    );
    view.settle();
    for (label, target) in [("^", "See¹."), ("See¹.", "The final note.")] {
        let link = view
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.value.as_deref() == Some(label))
            .unwrap();
        assert!(view.app().press_link(link.id, 0));
        view.settle();
        assert!(
            bounds_of(&mut view, target).is_some_and(|rect| in_view(rect, HEIGHT)),
            "{target} should be in view"
        );
    }
}

fn copy_from(view: &mut (Harness, MemoryClipboard), first_label: &str) -> String {
    view.0.settle();
    let first = bounds_of(&mut view.0, first_label).expect("the first paragraph is visible");
    view.0.click(Point {
        x: first.x0 + 1.0,
        y: (first.y0 + first.y1) / 2.0,
    });
    view.0.frame();
    select_and_copy_all(&mut view.0);
    view.1.get().expect("the selection copied text")
}

fn copied_table_note(header: &str) -> [String; 2] {
    let source = MarkdownSource::new();
    source.push(&format!(
        "Root[^a].\n\n[^b]: B.\n\n[^a]:\n    | {header} | Tail |\n"
    ));
    let mut views = [
        view_of(&source, 400.0, 600.0),
        view_with(&source, 400.0, 600.0, true, false),
    ];
    for view in &mut views {
        assert!(copy_from(view, "Root¹.").contains("| Tail |"));
    }
    source.push("    | --- | --- |");
    views.each_mut().map(|view| copy_from(view, "Root¹."))
}

#[test]
fn streamed_note_cells_copy_in_distinct_selection_orders() {
    assert_eq!(
        copied_table_note("$x[^b]$"),
        ["Root¹.\n$x²$\nTail\nB.", "Root¹.\n$x[^b]$\nTail"]
    );
}

#[test]
fn streamed_note_cells_copy_in_a_shared_selection_order() {
    assert_eq!(
        copied_table_note("H $x$ [^b]"),
        ["Root¹.\nH $x$ ²\nTail\nB."; 2]
    );
}

#[test]
fn streamed_note_cells_copy_without_a_nested_reference() {
    assert_eq!(copied_table_note("H $x$"), ["Root¹.\nH $x$\nTail"; 2]);
}

#[test]
fn appended_note_paragraphs_copy_before_and_after_clear() {
    let source = MarkdownSource::new();
    let mut views = [
        view_of(&source, 400.0, 600.0),
        view_with(&source, 400.0, 600.0, true, false),
    ];
    for prefix in ["", "[^unused]: Hidden.\n\n"] {
        source.push(prefix);
        source.push("A[^n].\n\n[^n]: One.\n");
        for view in &mut views {
            assert_eq!(copy_from(view, "A¹."), "A¹.\nOne.");
        }
        source.push("\n    Two.\n");
        for view in &mut views {
            assert_eq!(copy_from(view, "A¹."), "A¹.\nOne.\nTwo.");
        }
        source.clear();
    }
}

#[test]
fn virtual_views_copy_offscreen_notes_and_reveal_a_reference_inside_a_note() {
    const HEIGHT: f32 = 120.0;
    let source = MarkdownSource::new();
    let continuation = "\n    More.\n".repeat(12);
    let more = "\nMore.".repeat(12);
    let paragraphs = "Filler.\n\n".repeat(80);
    source.push(&format!(
        "$x[^b]$ and [^a].\n\n[^a]: See [^b].\n{continuation}\n{paragraphs}[^b]: B.\n"
    ));
    let mut plain = view_of(&source, 400.0, HEIGHT);
    let mut math = view_with(&source, 400.0, HEIGHT, true, false);
    for (view, intro, suffix) in [
        (&mut plain, "$x¹$ and ².", format!("B.\nSee ¹.{more}")),
        (&mut math, "$x[^b]$ and ¹.", format!("See ².{more}\nB.")),
    ] {
        assert!(bounds_of(&mut view.0, "B.").is_none());
        let first = bounds_of(&mut view.0, intro).unwrap();
        view.0.click(Point {
            x: first.x0 + 1.0,
            y: (first.y0 + first.y1) / 2.0,
        });
        view.0.frame();
        select_and_copy_all(&mut view.0);
        let expected = format!("{intro}\n{}{suffix}", "Filler.\n".repeat(80));
        assert_eq!(view.1.get().as_deref(), Some(expected.as_str()));
    }

    for (label, occurrence, target) in [
        ("$x[^b]$ and ¹.", 0, "See ²."),
        ("See ².", 0, "B."),
        ("^", 1, "See ²."),
    ] {
        if label == "^" {
            let reference = bounds_of(&mut math.0, "See ².").unwrap();
            assert!(
                reference.y1 <= 0.0 || reference.y0 >= HEIGHT,
                "{reference:?}"
            );
        }
        let link = math
            .0
            .app()
            .semantics_nodes()
            .into_iter()
            .filter(|node| node.value.as_deref() == Some(label))
            .nth(occurrence)
            .unwrap();
        assert!(math.0.app().press_link(link.id, 0));
        math.0.settle();
        assert!(
            bounds_of(&mut math.0, target).is_some_and(|rect| in_view(rect, HEIGHT)),
            "activating {label} should reveal {target}"
        );
    }
}
