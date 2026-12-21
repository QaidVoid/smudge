//! Footnotes in a markdown view: numbering, the definitions at the end,
//! the links both ways and streaming, driven through the headless harness
//! with the bundled fonts.

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::element::RevealOrder;
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::input::{Key, Modifiers};
use smudge_core::reactive::Owner;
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
fn streamed_code_lines_copy_before_the_notes() {
    let chunks = [
        ("A[^n].\n\n[^n]: Note.\n\nAfter.\n~~~\none\n", "one"),
        ("two\n", "one\ntwo"),
        ("\nthr", "one\ntwo\n\nthr"),
        ("ee\n~", "one\ntwo\n\nthree\n~"),
        ("~~\n", "one\ntwo\n\nthree"),
        ("\nEnd.\n", "one\ntwo\n\nthree\nEnd."),
    ];
    let source = MarkdownSource::new();
    let mut views = [
        view_of(&source, 400.0, 600.0),
        view_with(&source, 400.0, 600.0, true, false),
        view_with(&source, 400.0, 60.0, false, false),
    ];
    for _ in 0..2 {
        let mut text = String::new();
        for (chunk, code) in chunks {
            source.push(chunk);
            text.push_str(chunk);
            let expected = format!("A¹.\nAfter.\n{code}\nNote.");
            for view in &mut views {
                assert_eq!(copy_from(view, "A¹."), expected);
            }
            let whole = MarkdownSource::new();
            whole.push(&text);
            assert_eq!(
                copy_from(&mut view_of(&whole, 400.0, 600.0), "A¹."),
                expected
            );
        }
        source.clear();
    }
}

#[test]
fn a_selection_into_the_notes_keeps_its_end_while_code_streams_above() {
    let source = MarkdownSource::new();
    source.push("A[^n].\n\n[^n]: Note.\n\n~~~\none\n");
    let mut view = view_of(&source, 400.0, 600.0);
    assert_eq!(copy_from(&mut view, "A¹."), "A¹.\none\nNote.");
    source.push("two\n");
    view.0.settle();
    command_key(&mut view.0, "c");
    assert_eq!(view.1.get().as_deref(), Some("A¹.\none\ntwo\nNote."));
    source.clear();
    source.push("B[^n].\n\n[^n]: Next.\n");
    view.0.settle();
    command_key(&mut view.0, "c");
    assert_eq!(view.1.get().as_deref(), Some("A¹.\none\ntwo\nNote."));
    assert_eq!(copy_from(&mut view, "B¹."), "B¹.\nNext.");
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

const MARKER_HEIGHT: f32 = 120.0;

fn select_to_last_note(view: &mut Harness) {
    view.click(Point { x: 8.0, y: 10.0 });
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
}

fn press_back(view: &mut Harness, index: usize) {
    let back = view
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.value.as_deref() == Some("^"))
        .nth(index)
        .expect("the definition has a backlink");
    assert!(view.app().press_link(back.id, 0));
}

fn marker_bounds(view: &mut Harness, prefix: &str, marker: &str) -> Rect {
    let paragraph = view
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| {
            node.value
                .as_deref()
                .is_some_and(|value| value.starts_with(prefix))
        })
        .expect("the backlink mounted its paragraph");
    let value = paragraph.value.expect("the referring paragraph has text");
    let range = paragraph
        .links
        .into_iter()
        .find(|link| &value[link.clone()] == marker)
        .expect("the paragraph contains the marker");
    paragraph
        .text_runs
        .iter()
        .filter(|run| run.start < range.end && range.start < run.start + run.text.len())
        .map(|run| run.bounds)
        .reduce(Rect::union)
        .expect("the marker was laid out")
}

fn assert_first_marker(view: &mut Harness, prefix: &str, marker: &str) {
    let bounds = marker_bounds(view, prefix, marker);
    assert!(
        in_view(bounds, MARKER_HEIGHT),
        "the first {marker} in {prefix} should be visible: {bounds:?}"
    );
}

#[test]
fn marker_backlink_tracks_the_first_visible_mention_in_each_view() {
    let source = MarkdownSource::new();
    let spacer = "Spacer.  \n".repeat(48);
    source.push(&format!(
        "$λ[^n]$  \n{spacer}Here[^n].\n\n[^n]: A visible note.\n"
    ));
    let mut plain = view_of(&source, 420.0, MARKER_HEIGHT);
    let mut math = view_with(&source, 420.0, MARKER_HEIGHT, true, false);
    for (view, prefix) in [(&mut plain.0, "$λ¹$"), (&mut math.0, "$λ[^n]$")] {
        for _ in 0..2 {
            select_to_last_note(view);
            press_back(view, 0);
            view.settle();
            assert_first_marker(view, prefix, "¹");
        }
    }
}

#[test]
fn marker_backlink_mounts_a_soft_wrapped_paragraph_and_reveals_its_marker() {
    let source = MarkdownSource::new();
    let filler = "Another block.\n\n".repeat(64);
    let words = "café wraps here ".repeat(100);
    source.push(&format!(
        "Intro.\n\n{filler}Long {words} [^n].\n\n{filler}[^n]: Note.\n"
    ));
    for math in [false, true] {
        let (mut view, _) = view_with(&source, 420.0, MARKER_HEIGHT, math, false);
        select_to_last_note(&mut view);
        assert!(
            !texts(&mut view)
                .iter()
                .any(|text| text.starts_with("Long "))
        );
        press_back(&mut view, 0);
        view.settle();
        assert_first_marker(&mut view, "Long ", "¹");
    }
}

#[test]
fn marker_backlink_reveals_a_late_reference_inside_another_note() {
    let source = MarkdownSource::new();
    let spacer = "    Spacer.  \n".repeat(40);
    source.push(&format!(
        "Intro[^a].\n\n[^a]: Nested [^a].  \n{spacer}    Here[^b].\n\n[^b]: Last.\n"
    ));
    let (mut view, _) = view_of(&source, 420.0, MARKER_HEIGHT);
    select_to_last_note(&mut view);
    press_back(&mut view, 1);
    view.settle();
    assert_first_marker(&mut view, "Nested ", "²");
}

#[test]
fn backlink_reaches_a_reference_in_the_notes_row_after_an_earlier_wheel() {
    TextSystem::bundled_only().install();
    let source = MarkdownSource::new();
    source.push(&format!(
        "Intro[^a].\n\n{}[^a]: Nested [^b].\n\n[^b]: Last.\n",
        "Pad.\n\n".repeat(110)
    ));
    source.finish();
    let content = markdown(&source, MarkdownOptions::default());
    let mut view = Harness::new(420.0, MARKER_HEIGHT, 1.0, move || content);
    view.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    view.frame();
    view.settle();
    wheel_to_note(&mut view);
    wheel_vertical(&mut view, -1000.0);
    press_back(&mut view, 1);
    view.frame();
    view.settle();
    assert_first_marker(&mut view, "Nested ", "²");
}

#[test]
fn keyboard_selection_after_a_marker_backlink_wins_before_mount() {
    let source = MarkdownSource::new();
    let filler = "Another paragraph.\n\n".repeat(80);
    source.push(&format!(
        "Start.\n\n{filler}First[^n].\n\n{filler}[^n]: End.\n"
    ));
    let (mut view, _) = view_of(&source, 420.0, MARKER_HEIGHT);
    select_to_last_note(&mut view);
    press_back(&mut view, 0);
    view.press_key_with(
        Key::Home,
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
    );
    view.settle();
    assert!(
        bounds_of(&mut view, "Start.").is_some_and(|rect| in_view(rect, MARKER_HEIGHT)),
        "the later keyboard selection should reveal the start"
    );
}

#[test]
fn a_second_marker_backlink_supersedes_the_first_before_mount() {
    let source = MarkdownSource::new();
    let filler = "Another paragraph.\n\n".repeat(80);
    source.push(&format!(
        "Oldest[^a].\n\n{filler}Second[^b].\n\n{filler}[^a]: Alpha.\n\n[^b]: Beta.\n"
    ));
    let (mut view, _) = view_of(&source, 420.0, MARKER_HEIGHT);
    select_to_last_note(&mut view);
    press_back(&mut view, 0);
    press_back(&mut view, 1);
    view.settle();
    assert_first_marker(&mut view, "Second", "²");

    select_to_last_note(&mut view);
    assert!(bounds_of(&mut view, "Second².").is_none());
    press_back(&mut view, 1);
    source.clear();
    source.push(&format!(
        "Reused[^a].\n\n{filler}New[^b].\n\n{filler}[^a]: First.\n\n[^b]: New note.\n"
    ));
    view.settle();
    assert!(bounds_of(&mut view, "New².").is_none_or(|rect| !in_view(rect, MARKER_HEIGHT)));
    view.press_key_with(
        Key::Home,
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
    );
    view.settle();
    assert!(bounds_of(&mut view, "Reused¹.").is_some_and(|rect| in_view(rect, MARKER_HEIGHT)));
    select_to_last_note(&mut view);
    press_back(&mut view, 1);
    view.settle();
    assert_first_marker(&mut view, "New²", "²");
}

#[test]
fn a_fixed_view_reveals_the_first_marker_after_an_ordinary_link() {
    let source = MarkdownSource::new();
    let words = "Some words ".repeat(200);
    source.push(&format!(
        "Start [ordinary](/url) [^a]. {words}[^b]. {words}[^b].\n\n[^a]: A.\n\n[^b]: B.\n"
    ));
    TextSystem::bundled_only().install();
    let mut view = Harness::new(420.0, MARKER_HEIGHT, 1.0, move || {
        smudge_widgets::scroll(markdown_blocks(
            &source,
            MarkdownOptions::default().on_link(|_| {}),
        ))
        .height(px(MARKER_HEIGHT))
    });
    view.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    view.settle();
    select_to_last_note(&mut view);
    press_back(&mut view, 1);
    view.settle();
    assert_first_marker(&mut view, "Start ordinary", "²");
}

#[test]
fn a_selection_in_the_mounted_note_supersedes_a_pending_marker_backlink() {
    let source = MarkdownSource::new();
    let filler = "Another paragraph.\n\n".repeat(80);
    source.push(&format!("Start[^n].\n\n{filler}[^n]: End.\n"));
    for advance_frame in [false, true] {
        let (mut view, _) = view_of(&source, 420.0, MARKER_HEIGHT);
        select_to_last_note(&mut view);
        press_back(&mut view, 0);
        if advance_frame {
            view.frame();
        }
        view.press_key_with(
            Key::End,
            Modifiers {
                control: true,
                ..Modifiers::default()
            },
        );
        view.settle();
        assert!(bounds_of(&mut view, "End.").is_some_and(|rect| in_view(rect, MARKER_HEIGHT)));
    }
}

fn scrolling_blocks(source: MarkdownSource, height: f32, options: MarkdownOptions) -> Harness {
    TextSystem::bundled_only().install();
    let mut view = Harness::new(420.0, height, 1.0, move || {
        smudge_widgets::scroll(markdown_blocks(&source, options))
            .height(px(height))
            .width(pct(100.0))
    });
    view.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    view.frame();
    view.settle();
    view
}

#[test]
fn backlink_reveals_both_edges_of_a_marker_in_a_wide_table() {
    for number in [1, 10] {
        let source = MarkdownSource::new();
        let wide = "x".repeat(100);
        let earlier = (1..number).map(|i| format!("[^{i}]")).collect::<String>();
        let definitions = (1..=number)
            .map(|i| format!("[^{i}]: Note {i}.\n\n"))
            .collect::<String>();
        source.push(&format!("| First {earlier} | Second | Third |\n|---|---|---|\n|Hi[^{number}].|{wide}|{wide}|\n\n{definitions}"));
        let mut view = scrolling_blocks(source, MARKER_HEIGHT, MarkdownOptions::default());
        let marker = if number == 1 { "¹" } else { "¹⁰" };
        view.move_to(Point { x: 45.0, y: 24.0 });
        view.event(smudge_core::input::InputEvent::Wheel {
            delta: Point { x: 1200.0, y: 0.0 },
        });
        view.settle();
        assert!(marker_bounds(&mut view, "Hi", marker).x1 <= 0.0);
        press_back(&mut view, number - 1);
        view.settle();
        let bounds = marker_bounds(&mut view, "Hi", marker);
        assert!(
            bounds.x0 >= -0.5 && bounds.x1 <= 420.5,
            "{marker} at {bounds:?}"
        );
    }
}

#[test]
fn virtual_backlink_reaches_a_marker_after_a_fitting_row_grows() {
    resize_after_backlink(
        &format!(
            "Here {} [^n].\n\n[^n]: A visible note.\n",
            "word ".repeat(40)
        ),
        120.0,
        0,
        "¹",
    );
}

#[test]
fn virtual_backlink_reaches_a_marker_after_its_preceding_paragraph_grows() {
    resize_nested_backlink(230.0);
}

#[test]
fn virtual_backlink_reaches_past_the_previous_scroll_limit() {
    resize_nested_backlink(104.0);
}

fn resize_nested_backlink(height: f32) {
    let document = format!(
        "Intro[^a].\n\n[^a]: {}\n\n    Here[^n].\n\n[^n]: Last.\n",
        "word ".repeat(40)
    );
    resize_after_backlink(&document, height, 1, "²");
}

fn resize_after_backlink(document: &str, height: f32, index: usize, marker: &str) {
    for append in [false, true] {
        let source = MarkdownSource::new();
        source.push(document);
        source.finish();
        TextSystem::bundled_only().install();
        let element = markdown(&source, MarkdownOptions::default())
            .width(pct(100.0))
            .height(px(height));
        let mut view = Harness::new(960.0, height, 1.0, move || element);
        view.app()
            .set_clipboard(Box::new(MemoryClipboard::default()));
        view.frame();
        view.settle();
        press_back(&mut view, index);
        view.app().set_viewport(
            smudge_core::geometry::Size {
                width: 125.0,
                height,
            },
            1.0,
        );
        if append {
            view.frame();
            source.push("\nAnother paragraph.\n");
        }
        view.settle();
        let bounds = marker_bounds(&mut view, "Here", marker);
        assert!(in_view(bounds, height), "{marker} at {bounds:?}");
    }
}

#[test]
fn backlink_uses_the_wrapping_width_from_the_activation_frame() {
    let source = MarkdownSource::new();
    let words = "a long soft wrap Δ. ".repeat(120);
    source.push(&format!("Start {words} [^n].\n\n[^n]: Definition.\n"));
    for fixed in [true, false] {
        for already_pending in [false, true] {
            let mut view = if fixed {
                scrolling_blocks(source.clone(), MARKER_HEIGHT, MarkdownOptions::default())
            } else {
                view_of(&source, 420.0, MARKER_HEIGHT).0
            };
            select_to_last_note(&mut view);
            if already_pending {
                press_back(&mut view, 0);
                view.frame();
            }
            view.app().set_viewport(
                smudge_core::geometry::Size {
                    width: 175.0,
                    height: MARKER_HEIGHT,
                },
                1.0,
            );
            press_back(&mut view, 0);
            view.settle();
            assert_first_marker(&mut view, "Start ", "¹");
        }
    }
}

#[test]
fn backlink_reveals_the_digit_ink_beside_a_tall_inline_image() {
    let mut view = tall_image_backlink(25.0);
    assert_digit_ink(&mut view);
    let reference = digit_ink_rows(&mut tall_image_backlink(120.0), 120);
    assert_eq!(digit_ink_rows(&mut view, 25), reference);
}

fn tall_image_backlink(height: f32) -> Harness {
    let source = MarkdownSource::new();
    let space = "Spacer.  \n".repeat(12);
    source.push(&format!(
        "Start.  \n{space}![a](a)[^n].\n\n[^n]: Definition.\n"
    ));
    let mut view = scrolling_blocks(
        source,
        height,
        MarkdownOptions::default().images(|_| {
            smudge_image::load_image_bytes(include_bytes!("fixtures/wide.png").as_slice())
        }),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let (wake, ready) = std::sync::mpsc::channel();
    view.app().set_remote_waker(move || {
        let _ = wake.send(());
    });
    loop {
        view.frame();
        if marker_bounds(&mut view, "Start.", "¹").height() >= 40.0 {
            break;
        }
        ready
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .expect("the image worker delivered its result");
    }
    view.move_to(Point { x: 10.0, y: 10.0 });
    view.event(smudge_core::input::InputEvent::Wheel {
        delta: Point { x: 0.0, y: 5000.0 },
    });
    view.settle();
    press_back(&mut view, 0);
    view.settle();
    view
}

fn assert_digit_ink(view: &mut Harness) {
    let marker = marker_bounds(view, "Start.", "¹");
    let ink_rows = (0..25)
        .filter(|&y| {
            let background = view.pixel(400, y);
            (marker.x0.ceil() as u32..marker.x1.floor() as u32)
                .any(|x| view.pixel(x, y) != background)
        })
        .count();
    assert!(
        ink_rows >= 4,
        "only {ink_rows} rows of digit ink in {marker:?}"
    );
}

#[test]
fn backlink_shows_digit_ink_with_large_line_spacing_in_fixed_blocks() {
    check_spaced_backlink(true);
}

#[test]
fn backlink_shows_digit_ink_with_large_line_spacing_in_virtual_rows() {
    check_spaced_backlink(false);
}

fn check_spaced_backlink(fixed: bool) {
    let mut view = spaced_backlink(fixed, 25.0, 16.0, Some(5.0));
    assert_digit_ink(&mut view);
}

fn spaced_backlink(fixed: bool, height: f32, font_size: f32, leading: Option<f32>) -> Harness {
    use smudge_core::element::IntoElement;

    let source = MarkdownSource::new();
    source.push(&format!(
        "Start.  \n{}Here[^n].\n\n{}[^n]: Definition.\n",
        "Spacer.  \n".repeat(12),
        "Pad.\n\n".repeat(8),
    ));
    source.finish();
    TextSystem::bundled_only().install();
    let mut view = Harness::new(420.0, height, 1.0, move || {
        let body = if fixed {
            markdown_blocks(&source, MarkdownOptions::default())
        } else {
            markdown(&source, MarkdownOptions::default())
        }
        .font_size(font_size);
        let body = if let Some(leading) = leading {
            body.line_height(leading)
        } else {
            body
        };
        if fixed {
            smudge_widgets::scroll(body)
                .height(px(height))
                .width(pct(100.0))
                .into_any()
        } else {
            body.height(px(height)).width(pct(100.0)).into_any()
        }
    });
    view.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    view.frame();
    view.settle();
    view.move_to(Point { x: 10.0, y: 10.0 });
    view.event(smudge_core::input::InputEvent::Wheel {
        delta: Point {
            x: 0.0,
            y: 50_000.0,
        },
    });
    view.settle();
    press_back(&mut view, 0);
    view.settle();
    view
}

fn digit_ink_rows(view: &mut Harness, height: u32) -> usize {
    let marker = marker_bounds(view, "Start.", "¹");
    let mut longest = 0;
    let mut contiguous = 0;
    for y in marker.y0.max(0.0).floor() as u32..height.min(marker.y1.ceil() as u32) {
        let background = view.pixel(400, y);
        if (marker.x0.ceil() as u32..marker.x1.floor() as u32)
            .any(|x| view.pixel(x, y) != background)
        {
            contiguous += 1;
            longest = longest.max(contiguous);
        } else {
            contiguous = 0;
        }
    }
    longest
}

#[test]
fn oversized_font_box_reveals_the_complete_superscript() {
    for fixed in [true, false] {
        for (font_size, height, leading) in [
            (40.0, 20, None),
            (48.0, 25, None),
            (60.0, 30, None),
            (40.0, 20, Some(3.0)),
        ] {
            let ink = |height: u32| {
                let mut view = spaced_backlink(fixed, height as f32, font_size, leading);
                digit_ink_rows(&mut view, height)
            };
            let reference = ink(120);
            assert!(reference >= 18);
            assert_eq!(ink(height), reference, "fixed {fixed}, font {font_size}");
        }
    }
}

fn wrapped_backlink_view() -> (Harness, smudge_core::reactive::RwSignal<f32>) {
    use smudge_widgets::ScrollExt;
    let source = MarkdownSource::new();
    let words = "a long soft wrap Δ. ".repeat(120);
    source.push(&format!("Start {words} [^n].\n\n[^n]: Definition.\n"));
    TextSystem::bundled_only().install();
    let offset = smudge_core::reactive::RwSignal::new(0.0);
    let shown = offset.clone();
    let mut view = Harness::new(420.0, MARKER_HEIGHT, 1.0, move || {
        smudge_widgets::scroll(markdown_blocks(&source, MarkdownOptions::default()))
            .height(px(MARKER_HEIGHT))
            .offset(shown)
    });
    view.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    view.frame();
    view.settle();
    select_to_last_note(&mut view);
    (view, offset)
}

fn narrow(view: &mut Harness) {
    view.app().set_viewport(
        smudge_core::geometry::Size {
            width: 175.0,
            height: MARKER_HEIGHT,
        },
        1.0,
    );
}

#[test]
fn single_backlink_survives_a_resize_before_delivery() {
    use smudge_core::reactive::prelude::*;
    let (mut view, offset) = wrapped_backlink_view();
    press_back(&mut view, 0);
    view.frame();
    let completed = in_view(marker_bounds(&mut view, "Start ", "¹"), MARKER_HEIGHT);
    narrow(&mut view);
    if completed {
        offset.set(0.0);
        view.settle();
        assert!(marker_bounds(&mut view, "Start ", "¹").y0 > MARKER_HEIGHT);
        let start = bounds_of(
            &mut view,
            &format!("Start {} ¹.", "a long soft wrap Δ. ".repeat(120)),
        )
        .unwrap();
        assert!(start.y0.abs() < 20.0, "{start:?}");
    } else {
        view.settle();
        assert_first_marker(&mut view, "Start ", "¹");
    }
}

#[test]
fn backlink_uses_its_own_apps_layout_in_either_frame_order() {
    for peer_first in [true, false] {
        let (mut view, _) = wrapped_backlink_view();
        let mut peer = Harness::new(40.0, 40.0, 1.0, smudge_core::widget::panel);
        peer.settle();
        narrow(&mut view);
        press_back(&mut view, 0);
        if peer_first {
            peer.frame();
        }
        view.frame();
        if !peer_first {
            peer.frame();
        }
        view.settle();
        assert_first_marker(&mut view, "Start ", "¹");
    }
}

#[test]
fn backlink_shows_both_digits_to_the_right_of_a_wide_column() {
    let source = MarkdownSource::new();
    let wide = "x".repeat(100);
    let earlier = (1..10).map(|i| format!("[^{i}]")).collect::<String>();
    let definitions = (1..=10)
        .map(|i| format!("[^{i}]: Note {i}.\n\n"))
        .collect::<String>();
    source.push(&format!("| First {earlier} | Second | Third |\n|---|---|---|\n|{wide}|Hi[^10].|{wide}|\n\n{definitions}"));
    let mut view = scrolling_blocks(source, MARKER_HEIGHT, MarkdownOptions::default());
    assert!(marker_bounds(&mut view, "Hi", "¹⁰").x0 >= 420.0);
    press_back(&mut view, 9);
    view.settle();
    let bounds = marker_bounds(&mut view, "Hi", "¹⁰");
    assert!(bounds.x0 >= -0.5 && bounds.x1 <= 420.5, "{bounds:?}");
    let paragraph = view
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|p| p.value.as_deref() == Some("Hi¹⁰."))
        .unwrap();
    let mut painted = String::new();
    for run in paragraph.text_runs {
        for ((digit, x), width) in run
            .text
            .chars()
            .zip(run.character_positions)
            .zip(run.character_widths)
        {
            if !matches!(digit, '¹' | '⁰') {
                continue;
            }
            let left = run.bounds.x0 + x;
            let right = left + width;
            let ink = (run.bounds.y0.ceil() as u32..run.bounds.y1.floor() as u32)
                .filter(|&y| {
                    (left.ceil() as u32..right.floor() as u32)
                        .any(|x| view.pixel(x, y) != view.pixel(x, run.bounds.y0.ceil() as u32))
                })
                .count();
            assert!(ink >= 3, "{digit} has only {ink} rows of ink");
            painted.push(digit);
        }
    }
    assert_eq!(painted, "¹⁰");
}

#[test]
fn a_single_pending_backlink_uses_the_final_width_after_two_resizes() {
    let (mut view, _) = wrapped_backlink_view();
    view.app().set_viewport(
        smudge_core::geometry::Size {
            width: 300.0,
            height: MARKER_HEIGHT,
        },
        1.0,
    );
    press_back(&mut view, 0);
    view.frame();
    if in_view(marker_bounds(&mut view, "Start ", "¹"), MARKER_HEIGHT) {
        return;
    }
    narrow(&mut view);
    view.settle();
    assert_first_marker(&mut view, "Start ", "¹");
}

#[test]
fn backlink_reaches_a_clipped_paragraph_deep_inside_the_notes_row() {
    let source = MarkdownSource::new();
    let spacer = "    Padding.  \n".repeat(42);
    source.push(&format!("Start[^a].\n\n[^a]: Before.  \n{spacer}\n    Nested[^b].\n\n    After.  \n{spacer}\n[^b]: Last.\n"));
    let (mut view, _) = view_of(&source, 420.0, MARKER_HEIGHT);
    select_to_last_note(&mut view);
    let before = marker_bounds(&mut view, "Nested", "²");
    assert!(before.y1 < 0.0, "{before:?}");
    press_back(&mut view, 1);
    view.settle();
    assert_first_marker(&mut view, "Nested", "²");
}

fn wheel_to_note(view: &mut Harness) {
    view.move_to(Point { x: 45.0, y: 112.0 });
    view.event(smudge_core::input::InputEvent::Wheel {
        delta: Point { x: 0.0, y: 10000.0 },
    });
    view.settle();
}

#[test]
fn backlink_completes_while_the_source_keeps_growing() {
    for chunk in [
        "Appended.\n\n",
        "More words in the open paragraph. ".repeat(8).as_str(),
    ] {
        let source = MarkdownSource::new();
        source.push(&format!(
            "Target [^n].\n\n{}[^n]: Note.\n\n",
            "Padding.\n\n".repeat(36)
        ));
        let mut view = scrolling_blocks(source.clone(), 120.0, MarkdownOptions::default());
        wheel_to_note(&mut view);
        assert!(marker_bounds(&mut view, "Target", "¹").y1 < 0.0);
        press_back(&mut view, 0);
        for frame in 1..=6 {
            source.push(chunk);
            view.frame();
            let marker = marker_bounds(&mut view, "Target", "¹");
            assert!(in_view(marker, 120.0), "frame {frame}: {marker:?}");
        }
        wheel_to_note(&mut view);
        source.push(chunk);
        view.settle();
        assert!(marker_bounds(&mut view, "Target", "¹").y1 < 0.0);
    }
}

#[test]
fn backlink_reaches_a_column_that_grew_while_the_table_was_clipped() {
    check_clipped_table("", 420.0, 36);
}

#[test]
fn visible_backlink_reaches_the_table_after_the_outer_view_scrolls() {
    check_clipped_table(&format!("{}\n\n", "word ".repeat(2640)), 460.0, 7);
}

fn check_clipped_table(prefix: &str, width: f32, padding: usize) {
    use smudge_core::geometry::Size;
    use smudge_image::{LoadState, load_image_bytes};
    use std::{
        cell::RefCell,
        rc::Rc,
        time::{Duration, Instant},
    };

    let source = MarkdownSource::new();
    source.push(&format!(
        "{prefix}| First | Second | Last |\n|---|---|---|\n| ![a](im) | {} | Hi[^n]. |\n\n{}[^n]: Note.\n\n",
        "x".repeat(100), "Padding.\n\n".repeat(padding)
    ));
    TextSystem::bundled_only().install();
    let image = Rc::new(RefCell::new(None));
    let loaded = image.clone();
    let shown = source.clone();
    let mut view = Harness::new(width, 120.0, 2.0, move || {
        let options = MarkdownOptions::default().images(move |_| {
            let source = load_image_bytes(include_bytes!("fixtures/wide.png").as_slice());
            *loaded.borrow_mut() = Some(source.clone());
            source
        });
        smudge_widgets::scroll(markdown_blocks(&shown, options))
            .height(px(120.0))
            .width(pct(100.0))
    });
    view.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    let (wake, ready) = std::sync::mpsc::channel();
    view.app().set_remote_waker(move || {
        let _ = wake.send(());
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        view.frame();
        if image
            .borrow()
            .as_ref()
            .is_some_and(|image| matches!(image.state(), LoadState::Ready(_)))
        {
            break;
        }
        ready
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("the image loader wakes the view before the deadline");
    }
    view.settle();
    if !prefix.is_empty() {
        let y = bounds_of(&mut view, "Hi¹.")
            .expect("the last table cell has a marker")
            .y0;
        wheel_vertical(&mut view, y - 40.0);
        view.settle();
        assert!(in_view(marker_bounds(&mut view, "Hi", "¹"), 120.0));
        wheel_vertical(&mut view, 50000.0);
        view.settle();
    } else {
        wheel_to_note(&mut view);
    }
    assert!(marker_bounds(&mut view, "Hi", "¹").y1 < 0.0);
    press_back(&mut view, 0);
    view.app().set_viewport(
        Size {
            width: 420.0,
            height: 120.0,
        },
        1.0,
    );
    if prefix.is_empty() {
        view.frame();
        source.push("Another reference[^other].\n\n[^other]: Another note.\n\n");
    }
    view.settle();
    let marker = marker_bounds(&mut view, "Hi", "¹");
    assert!(
        in_view(marker, 120.0) && marker.x0 >= -0.5 && marker.x1 <= 420.5,
        "{marker:?}"
    );
    view.move_to(Point {
        x: 100.0,
        y: marker.y0 + marker.height() / 2.0,
    });
    view.event(smudge_core::input::InputEvent::Wheel {
        delta: Point {
            x: -10000.0,
            y: 0.0,
        },
    });
    view.settle();
    assert!(marker_bounds(&mut view, "Hi", "¹").x0 > 420.0);
    wheel_to_note(&mut view);
    assert!(marker_bounds(&mut view, "Hi", "¹").y1 < 0.0);
}

fn wheel_vertical(view: &mut Harness, y: f32) {
    view.move_to(Point { x: 48.0, y: 90.0 });
    view.event(smudge_core::input::InputEvent::Wheel {
        delta: Point { x: 0.0, y },
    });
}

/// Resizing before the backlink's first frame lets the row remount with
/// its height at `initial_width` still in the list's index.
fn activate_unmounted_reference(
    prefix: &str,
    initial_width: f32,
    resize_before_frame: Option<f32>,
) -> Harness {
    let source = MarkdownSource::new();
    source.push(&format!(
        "{prefix}\n\n{}[^n]: Note.\n\n",
        "Padding.\n\n".repeat(180)
    ));
    source.finish();
    let mut view = view_of(&source, initial_width, 120.0).0;
    wheel_vertical(&mut view, 50000.0);
    view.settle();
    assert!(!texts(&mut view).iter().any(|value| value.contains('¹')));
    press_back(&mut view, 0);
    if let Some(width) = resize_before_frame {
        view.app().set_viewport(Size::new(width, 120.0), 1.0);
    }
    view.frame();
    view
}

#[test]
fn visible_backlink_releases_a_marker_on_the_first_line() {
    let mut view =
        activate_unmounted_reference(&format!("Here[^n]. {}", "word ".repeat(220)), 420.0, None);
    assert!(in_view(marker_bounds(&mut view, "Here", "¹"), 120.0));
    wheel_vertical(&mut view, 180.0);
    view.frame();
    assert!(marker_bounds(&mut view, "Here", "¹").y1 < 0.0);
}

#[test]
fn a_backlink_delivered_on_remount_does_not_follow_a_resize() {
    let mut view =
        activate_unmounted_reference(&format!("Start {} [^n].", "word ".repeat(220)), 420.0, None);
    let first = marker_bounds(&mut view, "Start", "¹");
    assert!(in_view(first, 120.0), "{first:?}");
    view.app().set_viewport(Size::new(140.0, 120.0), 1.0);
    view.settle();
    let marker = marker_bounds(&mut view, "Start", "¹");
    assert!(marker.y0 > 120.0, "{marker:?}");
}

fn resize_mounted_reference(prefix: &str, label: &str) {
    for (before, after) in [(420.0, 140.0), (140.0, 420.0)] {
        let mut view = activate_unmounted_reference(prefix, 960.0, Some(before));
        let first = marker_bounds(&mut view, label, "¹");
        assert!(first.y0 > 120.0, "{before} to {after}: {first:?}");
        view.app().set_viewport(Size::new(after, 120.0), 1.0);
        view.settle();
        let marker = marker_bounds(&mut view, label, "¹");
        assert!(in_view(marker, 120.0), "{before} to {after}: {marker:?}");
    }
}

#[test]
fn visible_backlink_tracks_rewrapping_after_mount() {
    resize_mounted_reference(&format!("Start {} [^n].", "word ".repeat(220)), "Start");
}

#[test]
fn visible_backlink_tracks_a_line_below_a_rewrapping_paragraph() {
    resize_mounted_reference(
        &format!("> {}\n>\n> Here[^n].", "word ".repeat(220)),
        "Here",
    );
}

fn reference_after_wrapping_row() -> String {
    format!(
        "{}\n\nStart {} [^n].",
        "words ".repeat(20),
        "word ".repeat(220)
    )
}

#[test]
fn backlink_survives_a_wrapping_row_above_its_target() {
    resize_mounted_reference(&reference_after_wrapping_row(), "Start");
}

#[test]
fn wheel_supersedes_a_backlink_with_a_wrapping_row_above_its_target() {
    let mut view =
        activate_unmounted_reference(&reference_after_wrapping_row(), 960.0, Some(420.0));
    let first = marker_bounds(&mut view, "Start", "¹");
    assert!(first.y0 > 120.0, "{first:?}");
    let paragraph = texts(&mut view)
        .into_iter()
        .find(|text| text.starts_with("Start"))
        .unwrap();
    let before = bounds_of(&mut view, &paragraph).unwrap();
    view.app().set_viewport(Size::new(140.0, 120.0), 1.0);
    wheel_vertical(&mut view, 40.0);
    view.settle();
    let after = bounds_of(&mut view, &paragraph).unwrap();
    assert!(
        (before.y0 - after.y0 - 40.0).abs() < 1.0,
        "{before:?} to {after:?}"
    );
    let marker = marker_bounds(&mut view, "Start", "¹");
    assert!(marker.y0 > 120.0, "{marker:?}");
}

#[test]
fn backlink_survives_a_wrapping_row_above_its_quote() {
    resize_mounted_reference(
        &format!(
            "{}\n\n> {}\n>\n> Here[^n].",
            "words ".repeat(20),
            "word ".repeat(220)
        ),
        "Here",
    );
}

#[test]
fn backlink_survives_a_wrapping_row_above_its_table() {
    resize_mounted_reference(
        &format!(
            "{}\n\n> {}\n>\n> | Header |\n> |---|\n> | Here[^n]. |",
            "words ".repeat(20),
            "word ".repeat(220)
        ),
        "Here",
    );
}

#[test]
fn visible_backlink_expires_when_its_paragraph_unmounts() {
    let mut view = activate_unmounted_reference(
        &format!("Start {} [^n].", "word ".repeat(220)),
        960.0,
        Some(420.0),
    );
    wheel_vertical(&mut view, 50000.0);
    view.settle();
    assert!(
        !texts(&mut view)
            .iter()
            .any(|value| value.starts_with("Start"))
    );
    wheel_vertical(&mut view, -50000.0);
    view.settle();
    let start = view
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| {
            node.value
                .as_deref()
                .is_some_and(|value| value.starts_with("Start"))
        })
        .expect("scrolling to the top mounts the first paragraph")
        .bounds
        .y0;
    assert!((0.0..120.0).contains(&start), "paragraph starts at {start}");
}

#[test]
fn manual_scroll_supersedes_a_backlink_while_its_target_stays_mounted() {
    let mut view = activate_unmounted_reference(
        &format!("Start {} [^n].", "word ".repeat(220)),
        960.0,
        Some(420.0),
    );
    let before = marker_bounds(&mut view, "Start", "¹");
    wheel_vertical(&mut view, 40.0);
    view.settle();
    let after = marker_bounds(&mut view, "Start", "¹");
    assert!(
        (before.y0 - after.y0 - 40.0).abs() < 1.0,
        "{before:?} to {after:?}"
    );
}

#[test]
fn backlink_reaches_a_marker_in_a_note_while_paragraphs_are_appended() {
    let source = MarkdownSource::new();
    source.push(&format!(
        "Start[^a].\n\n[^a]: Here[^b].  \n{}\n[^b]: Last.\n\n",
        "    Padding.  \n".repeat(70)
    ));
    let mut view = scrolling_blocks(source.clone(), MARKER_HEIGHT, MarkdownOptions::default());
    wheel_to_note(&mut view);
    assert!(marker_bounds(&mut view, "Here", "²").y1 < 0.0);
    press_back(&mut view, 1);
    for _ in 0..6 {
        source.push("Appended.\n\n");
        view.frame();
        if in_view(marker_bounds(&mut view, "Here", "²"), MARKER_HEIGHT) {
            break;
        }
    }
    assert_first_marker(&mut view, "Here", "²");
    wheel_to_note(&mut view);
    source.push("Appended.\n\n");
    view.frame();
    assert!(marker_bounds(&mut view, "Here", "²").y1 < 0.0);
}

#[test]
fn backlink_and_focus_before_layout_respect_activation_order() {
    for virtualized in [false, true] {
        for peer_frame in [false, true] {
            for jump_last in [true, false] {
                let source = MarkdownSource::new();
                source.push(&format!(
                    "Start[^n].\n\n{}[^n]: Note.\n\n",
                    "Padding.\n\n".repeat(70)
                ));
                source.finish();
                let mut view = if virtualized {
                    view_of(&source, 420.0, 120.0).0
                } else {
                    scrolling_blocks(source, 120.0, MarkdownOptions::default())
                };
                let mut peer =
                    Harness::new(80.0, 40.0, 1.0, || smudge_core::widget::panel().focusable());
                peer.app()
                    .set_clipboard(Box::new(MemoryClipboard::default()));
                peer.frame();
                wheel_to_note(&mut view);
                let back = view
                    .app()
                    .semantics_nodes()
                    .into_iter()
                    .find(|node| node.value.as_deref() == Some("^"))
                    .unwrap()
                    .id;
                if jump_last {
                    view.press_key(Key::Tab);
                } else {
                    press_back(&mut view, 0);
                }
                if peer_frame {
                    peer.press_key(Key::Tab);
                    peer.frame();
                }
                if jump_last {
                    press_back(&mut view, 0);
                } else {
                    assert!(view.app().request_focus_stop(back, 0));
                }
                view.frame();
                view.settle();
                let rect = if jump_last {
                    marker_bounds(&mut view, "Start", "¹")
                } else {
                    bounds_of(&mut view, "^").unwrap()
                };
                assert!(
                    in_view(rect, 120.0),
                    "virtual {virtualized}, peer {peer_frame}, jump last {jump_last}: {rect:?}"
                );
            }
        }
    }
}

#[test]
fn backlink_survives_a_resize_that_clamps_the_scroll_offset() {
    let source = MarkdownSource::new();
    source.push(&format!(
        "Start {} [^n].\n\n{}[^n]: Note.\n\n",
        "word ".repeat(30),
        "Padding.\n\n".repeat(70)
    ));
    source.finish();
    let mut view = scrolling_blocks(source, 120.0, MarkdownOptions::default());
    wheel_to_note(&mut view);
    press_back(&mut view, 0);
    view.app().set_viewport(Size::new(180.0, 260.0), 1.0);
    view.settle();
    let marker = marker_bounds(&mut view, "Start", "¹");
    assert!(in_view(marker, 260.0), "{marker:?}");
}

fn appending_notes() -> MarkdownSource {
    let source = MarkdownSource::new();
    source.push(&format!(
        "Start[^a].\n\n[^a]: More.  \n{}    Here[^b].\n\n[^b]: Last.\n\n",
        "    Padding.  \n".repeat(8)
    ));
    source
}

#[test]
fn fixed_backlink_reaches_the_marker_on_append_and_releases_it() {
    let source = appending_notes();
    let mut view = scrolling_blocks(source.clone(), 120.0, MarkdownOptions::default());
    wheel_to_note(&mut view);
    press_back(&mut view, 1);
    let appended = "Appended.\n\n".repeat(4);
    source.push(&appended);
    view.frame();
    assert_first_marker(&mut view, "More.", "²");

    source.push(&appended);
    view.settle();
    assert!(marker_bounds(&mut view, "More.", "²").y0 >= 120.0);
}

#[test]
fn backlink_advances_inside_an_appending_virtual_row() {
    use smudge_widgets::virtual_list_keyed;
    use std::rc::Rc;

    for following in [false, true] {
        let source = appending_notes();
        let mut rows = vec![(1u64, source.clone())];
        if following {
            let tail = MarkdownSource::new();
            tail.push(&"Following.\n\n".repeat(20));
            rows.push((2, tail));
        }
        let rows: Rc<[_]> = rows.into();
        TextSystem::bundled_only().install();
        let mut view = Harness::new(420.0, 120.0, 1.0, move || {
            virtual_list_keyed(
                move || rows.clone(),
                |(id, _)| *id,
                64.0,
                |(_, source)| markdown_blocks(source, MarkdownOptions::default()),
            )
            .height(px(120.0))
        });
        view.app()
            .set_clipboard(Box::new(MemoryClipboard::default()));
        view.frame();
        view.settle();
        if following {
            let end = bounds_of(&mut view, "Last.").unwrap().y1;
            wheel_vertical(&mut view, end - 100.0);
            view.settle();
        } else {
            wheel_to_note(&mut view);
        }
        press_back(&mut view, 1);
        let mut reached = false;
        for _ in 0..6 {
            source.push(&"Appended.\n\n".repeat(2));
            view.frame();
            if in_view(marker_bounds(&mut view, "More.", "²"), 120.0) {
                reached = true;
                if following {
                    break;
                }
            }
        }
        if following {
            assert!(reached, "the marker is reachable during appends");
        } else {
            assert!(!reached, "the last row still awaits its published height");
        }
        view.settle();
        assert_first_marker(&mut view, "More.", "²");
    }
}

#[test]
fn stale_backlink_preserves_a_marker_waiting_for_row_height() {
    use smudge_core::element::IntoElement;
    use smudge_core::reactive::{Owner, RwSignal, prelude::*};
    use smudge_widgets::virtual_list_keyed;
    use std::{cell::Cell, rc::Rc};

    TextSystem::bundled_only().install();
    for fixed in [false, true] {
        for stale in [false, true] {
            let source = MarkdownSource::new();
            source.push(&format!(
                "Start[^a].\n\n[^a]: More.  \n{}    Here[^b].\n\n[^b]: Last $x$[^c].\n\n[^c]: End.\n\n",
                "    Padding.  \n".repeat(8)
            ));
            let owner = Rc::new(Cell::new(None));
            let capture = owner.clone();
            let shown = source.clone();
            let height = RwSignal::new(360.0);
            let inner_height = height.clone();
            let mut view = Harness::new(420.0, 120.0, 1.0, move || {
                let options = MarkdownOptions::default().math(move |_, _| {
                    capture.set(Owner::current());
                    None
                });
                virtual_list_keyed(
                    move || Rc::from([1u64]),
                    |id| *id,
                    64.0,
                    move |_| {
                        if fixed {
                            markdown_blocks(&shown, options.clone()).into_any()
                        } else {
                            let inner_height = inner_height.clone();
                            markdown(&shown, options.clone())
                                .height(move || px(inner_height.get()))
                                .into_any()
                        }
                    },
                )
                .height(px(120.0))
            });
            view.app()
                .set_clipboard(Box::new(MemoryClipboard::default()));
            view.frame();
            view.settle();
            wheel_to_note(&mut view);
            owner.take().expect("the stale marker is mounted").cleanup();
            press_back(&mut view, 1);
            source.push(&"Appended.\n\n".repeat(8));
            height.set(680.0);
            view.frame();
            let partial = marker_bounds(&mut view, "More.", "²");
            assert!(!in_view(partial, 120.0), "fixed {fixed}, {partial:?}");
            if stale {
                press_back(&mut view, 2);
            }
            view.settle();
            let marker = marker_bounds(&mut view, "More.", "²");
            assert!(
                in_view(marker, 120.0),
                "fixed {fixed}, stale {stale}, {marker:?}"
            );
        }
    }
}

fn navigation_view(
    source: MarkdownSource,
    virtualized: bool,
    target: smudge_core::element::FocusTarget,
    invalid: smudge_core::element::FocusTarget,
) -> Harness {
    use smudge_core::{element::IntoElement, widget::panel};
    let height = if virtualized { 140.0 } else { 120.0 };
    let mut view = Harness::new(420.0, height, 1.0, move || {
        let button = || {
            panel()
                .height(px(20.0))
                .shrink(0.0)
                .focusable()
                .on_press(|| {})
        };
        let column = panel()
            .column()
            .child(panel().height(px(0.0)).focus_target(&invalid));
        if virtualized {
            column
                .child(markdown(&source, MarkdownOptions::default()).height(px(120.0)))
                .child(button().focus_target(&target))
                .into_any()
        } else {
            smudge_widgets::scroll(
                column
                    .child(button().focus_target(&target))
                    .child(markdown_blocks(&source, MarkdownOptions::default()))
                    .child(button()),
            )
            .into_any()
        }
    });
    view.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    view.frame();
    view.settle();
    view
}

#[test]
fn wheel_pointer_and_queued_focus_compete_with_backlinks_in_event_order() {
    use smudge_core::{element::FocusTarget, widget::panel};

    TextSystem::bundled_only().install();
    let mut peer = Harness::new(80.0, 40.0, 1.0, panel);
    peer.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    peer.frame();
    for virtualized in [false, true] {
        let source = MarkdownSource::new();
        let paragraph = format!("Start {}end", "word ".repeat(220));
        let label = format!("{paragraph} ¹.");
        source.push(&format!(
            "{paragraph} [^n].\n\n{}[^n]: Last.\n\n",
            "Pad.\n\n".repeat(if virtualized { 110 } else { 25 })
        ));
        source.finish();
        if virtualized {
            for delta in [-240.0, -500.0, -1000.0, -2000.0] {
                for peer_frame in [false, true] {
                    let mut view = navigation_view(
                        source.clone(),
                        true,
                        FocusTarget::default(),
                        FocusTarget::default(),
                    );
                    wheel_to_note(&mut view);
                    wheel_vertical(&mut view, delta);
                    if peer_frame {
                        peer.frame();
                    }
                    press_back(&mut view, 0);
                    view.frame();
                    view.settle();
                    assert!(in_view(marker_bounds(&mut view, "Start ", "¹"), 120.0));
                }
            }
        }
        for gesture in ["wheel", "pointer", "focus", "missed wheel", "invalid focus"] {
            for peer_frame in [false, true] {
                for jump_last in [false, true] {
                    let focus = FocusTarget::default();
                    let invalid = FocusTarget::default();
                    let mut view = navigation_view(
                        source.clone(),
                        virtualized,
                        focus.clone(),
                        invalid.clone(),
                    );
                    let top = bounds_of(&mut view, &label).unwrap().y0;
                    wheel_to_note(&mut view);
                    let initial = bounds_of(&mut view, "^").unwrap().y0;
                    for (index, jump) in [!jump_last, jump_last].into_iter().enumerate() {
                        if index == 1 && peer_frame {
                            peer.frame();
                        }
                        if jump {
                            press_back(&mut view, 0);
                            continue;
                        }
                        match gesture {
                            "focus" if peer_frame => invalid.request_focus(Some(&focus)),
                            "focus" => focus.request_focus(None),
                            "invalid focus" => invalid.request_focus(None),
                            "wheel" => wheel_vertical(&mut view, -40.0),
                            "pointer" => view.click(Point {
                                x: 48.0,
                                y: if virtualized { 130.0 } else { 110.0 },
                            }),
                            "missed wheel" => {
                                view.move_to(Point { x: -50.0, y: -50.0 });
                                view.event(smudge_core::input::InputEvent::Wheel {
                                    delta: Point { x: 0.0, y: -40.0 },
                                });
                            }
                            _ => unreachable!(),
                        }
                    }
                    view.frame();
                    view.settle();
                    let correct =
                        if jump_last || matches!(gesture, "missed wheel" | "invalid focus") {
                            in_view(marker_bounds(&mut view, "Start ", "¹"), 120.0)
                        } else if gesture == "focus" && !virtualized {
                            bounds_of(&mut view, &label).unwrap().y0 == top
                        } else {
                            let expected = initial + if gesture == "wheel" { 40.0 } else { 0.0 };
                            bounds_of(&mut view, "^")
                                .is_some_and(|rect| (rect.y0 - expected).abs() < 1.0)
                        };
                    assert!(
                        correct,
                        "virtual {virtualized}, {gesture}, peer {peer_frame}, jump last {jump_last}"
                    );
                }
            }
        }
    }
}

#[test]
fn backlink_reveals_the_full_italic_superscript() {
    use smudge_core::element::IntoElement;

    for fixed in [true, false] {
        for size in [40.0, 60.0] {
            let source = MarkdownSource::new();
            let definitions = (1..=7)
                .map(|i| format!("[^{i}]: Note {i}.\n\n"))
                .collect::<String>();
            source.push(&format!(
                "| First | Middle | Last |\n|---|---|---|\n|[^1][^2][^3][^4][^5][^6]|{}|Hi [^7] end|\n\n{definitions}",
                "x".repeat(100)
            ));
            source.finish();
            TextSystem::bundled_only().install();
            let mut view = Harness::new(420.0, 180.0, 1.0, move || {
                let opts = MarkdownOptions::default();
                if fixed {
                    smudge_widgets::scroll(
                        markdown_blocks(&source, opts).font_size(size).italic(true),
                    )
                    .height(px(180.0))
                    .width(pct(100.0))
                    .into_any()
                } else {
                    markdown(&source, opts)
                        .font_size(size)
                        .italic(true)
                        .height(px(180.0))
                        .width(pct(100.0))
                        .into_any()
                }
            });
            view.app()
                .set_clipboard(Box::new(MemoryClipboard::default()));
            view.frame();
            view.settle();
            wheel_vertical(&mut view, 50000.0);
            view.settle();
            let last = view
                .app()
                .semantics_nodes()
                .into_iter()
                .rfind(|node| node.value.as_deref() == Some("^"))
                .unwrap();
            assert!(view.app().press_link(last.id, 0));
            view.settle();
            let columns = |view: &mut Harness, marker: Rect| {
                let background = (marker.y0 + 0.1 * size).floor() as u32;
                (marker.x0.ceil() as u32..420.min(marker.x1.ceil() as u32 + 6))
                    .filter(|&x| {
                        (marker.y0.ceil() as u32..=(marker.y0 + 0.39 * size).floor() as u32)
                            .any(|y| view.pixel(x, y) != view.pixel(x, background))
                    })
                    .count()
            };
            let marker = marker_bounds(&mut view, "Hi", "⁷");
            let shown = columns(&mut view, marker);
            view.move_to(Point {
                x: 380.0,
                y: marker.y0 + marker.height() / 2.0,
            });
            view.event(smudge_core::input::InputEvent::Wheel {
                delta: Point { x: 60.0, y: 0.0 },
            });
            view.settle();
            let inside = marker_bounds(&mut view, "Hi", "⁷");
            assert!(inside.x1 < 414.0 && inside.x0 >= 0.0, "{inside:?}");
            let full = columns(&mut view, inside);
            assert!(full > 0);
            assert_eq!(shown, full, "fixed {fixed}, size {size}, marker {marker:?}");
        }
    }
}

#[test]
fn hiding_a_document_after_a_burst_of_backlinks_preserves_the_first_frame_jump() {
    use smudge_core::reactive::{RwSignal, prelude::*};

    TextSystem::bundled_only().install();
    let mut peer = settled_peer();
    for fixed in [true, false] {
        let source = MarkdownSource::new();
        source.push(&format!("Start[^n]. {}\n\n[^n]: End.", "word ".repeat(600)));
        source.finish();
        let hidden = RwSignal::new(false);
        let mut view =
            scrolling_documents(source.clone(), source, fixed, fixed, false, hidden.clone());
        let mut expected = None;
        for (presses, peer_first) in [(0, false), (100, false), (100, true)] {
            hidden.set(false);
            view.settle();
            for y in [60.0, 180.0] {
                scroll_document_to_end(&mut view, y);
            }
            let nodes = view.app().semantics_nodes();
            let second_marker = nodes
                .iter()
                .filter(|node| {
                    node.value
                        .as_deref()
                        .is_some_and(|text| text.starts_with("Start¹"))
                })
                .nth(1)
                .expect("both views have a mounted marker")
                .id;
            let links: Vec<_> = nodes
                .into_iter()
                .filter(|node| node.value.as_deref() == Some("^"))
                .map(|node| node.id)
                .collect();
            assert_eq!(links.len(), 2);
            assert!(marker_bounds(&mut view, "Start", "¹").y1 < 0.0);
            assert!(view.app().press_link(links[0], 0));
            for _ in 0..presses {
                assert!(view.app().press_link(links[1], 0));
            }
            hidden.set(true);
            if peer_first {
                peer.frame();
            }
            view.frame();
            assert!(view.app().node_details(second_marker).unwrap().hidden);
            let marker = marker_bounds(&mut view, "Start", "¹");
            assert!(
                in_view(marker, 120.0),
                "fixed {fixed}, {presses} presses, {marker:?}"
            );
            assert_eq!(marker, *expected.get_or_insert(marker));
            view.settle();
            assert_eq!(marker_bounds(&mut view, "Start", "¹"), marker);
        }
    }
}

#[test]
fn only_the_latest_live_document_prepares_its_backlink() {
    TextSystem::bundled_only().install();
    for (fixed_first, fixed_second) in [(false, false), (false, true), (true, false), (true, true)]
    {
        for (action, peer_frame) in [
            ("clear", false),
            ("keep", false),
            ("hide", false),
            ("move marker", true),
            ("close math", true),
            ("close math", false),
            ("move marker", false),
        ] {
            let math = matches!(action, "close math" | "move marker");
            let first = MarkdownSource::new();
            let second = MarkdownSource::new();
            for (source, label) in [(&first, "Start"), (&second, "Other")] {
                if label == "Other" && math {
                    source.push(&format!("[^n]: Other.\n\n{}$x[^n]", "Pad.\n\n".repeat(80)));
                    continue;
                }
                source.push(&format!(
                    "{label}[^n].\n\n{}[^n]: End.\n",
                    "Pad.\n\n".repeat(80)
                ));
                source.finish();
            }
            let hidden = smudge_core::reactive::RwSignal::new(false);
            let mut view = scrolling_documents(
                first,
                second.clone(),
                fixed_first,
                fixed_second,
                math,
                hidden.clone(),
            );
            for y in [60.0, 180.0] {
                scroll_document_to_end(&mut view, y);
            }
            press_back(&mut view, 0);
            press_back(&mut view, 1);
            if peer_frame {
                Harness::new(1.0, 1.0, 1.0, smudge_core::widget::panel).frame();
            }
            if action == "hide" {
                use smudge_core::reactive::prelude::*;
                hidden.set(true);
            } else if action == "clear" {
                second.clear();
            } else if action == "close math" {
                second.push("$");
            } else if action == "move marker" {
                second.push(&format!(
                    "$\n\n{}New[^n].\n\n{}",
                    "Pad.\n\n".repeat(80),
                    "Tail.\n\n".repeat(80)
                ));
            }
            view.frame();
            view.settle();
            assert_eq!(
                bounds_of(&mut view, "Start¹.").is_some_and(|r| in_view(r, 120.0)),
                matches!(action, "clear" | "close math" | "hide"),
                "fixed {fixed_first}/{fixed_second}, action {action}"
            );
            if matches!(action, "keep" | "move marker") {
                let label = if math { "New¹." } else { "Other¹." };
                let other = bounds_of(&mut view, label).unwrap();
                assert!(other.y0 >= 119.5 && other.y1 <= 240.5, "{other:?}");
            }
        }
    }
}

fn scrolling_documents(
    first: MarkdownSource,
    second: MarkdownSource,
    fixed_first: bool,
    fixed_second: bool,
    math: bool,
    hidden: smudge_core::reactive::RwSignal<bool>,
) -> Harness {
    let mut view = Harness::new(420.0, 240.0, 1.0, move || {
        use smudge_core::element::IntoElement;
        let document = |source: &MarkdownSource,
                        fixed,
                        math,
                        hidden: smudge_core::reactive::RwSignal<bool>| {
            use smudge_core::reactive::prelude::*;
            let hidden = move || hidden.get();
            let options = if math {
                MarkdownOptions::default().math(|_, _| None)
            } else {
                Default::default()
            };
            if fixed {
                smudge_widgets::scroll(markdown_blocks(source, options))
                    .height(px(120.0))
                    .hidden(hidden)
                    .into_any()
            } else {
                markdown(source, options)
                    .height(px(120.0))
                    .hidden(hidden)
                    .into_any()
            }
        };
        smudge_core::widget::panel()
            .column()
            .child(document(
                &first,
                fixed_first,
                false,
                smudge_core::reactive::RwSignal::new(false),
            ))
            .child(document(&second, fixed_second, math, hidden))
    });
    view.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    view.frame();
    view
}

fn scroll_document_to_end(view: &mut Harness, y: f32) {
    view.move_to(Point { x: 42.0, y });
    view.event(smudge_core::input::InputEvent::Wheel {
        delta: Point { x: 0.0, y: 10000.0 },
    });
    view.settle();
}

fn link_id(view: &mut Harness, label: &str) -> smudge_core::tree::WidgetId {
    view.app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some(label) && !node.links.is_empty())
        .expect("the rendered paragraph has a link")
        .id
}

fn press_cleared_link(label: &str) {
    for fixed in [false, true] {
        for repopulated in [false, true] {
            let source = MarkdownSource::new();
            source.push("A[^n].\n\n[^n]: Original.\n");
            source.finish();
            let mut view = if fixed {
                scrolling_blocks(source.clone(), MARKER_HEIGHT, Default::default())
            } else {
                view_of(&source, 420.0, MARKER_HEIGHT).0
            };
            let old = link_id(&mut view, label);
            source.clear();
            if !repopulated {
                assert!(view.app().press_link(old, 0));
            }
            source.push("Start.\n\n");
            source.push(&"Pad.\n\n".repeat(60));
            source.push("New[^z].\n\n[^z]: Replacement.\n");
            source.finish();
            if repopulated {
                assert!(view.app().press_link(old, 0));
            }
            view.settle();
            let start = bounds_of(&mut view, "Start.");
            assert!(
                start.is_some_and(|rect| in_view(rect, MARKER_HEIGHT)),
                "{label}, fixed {fixed}, repopulated {repopulated}, Start bounds {start:?}"
            );
        }
    }
}

#[test]
fn stale_backlink_cannot_scroll_the_replacement() {
    press_cleared_link("^");
}

#[test]
fn stale_reference_cannot_scroll_the_replacement() {
    press_cleared_link("A¹.");
}

#[test]
fn stale_backlink_preserves_a_live_jump() {
    press_stale_link_after_live_action(false);
}

#[test]
fn stale_reference_preserves_a_selection_and_its_pending_reveal() {
    press_stale_link_after_live_action(true);
}

fn press_stale_link_after_live_action(selection: bool) {
    TextSystem::bundled_only().install();
    let live = MarkdownSource::new();
    live.push(&format!(
        "Live[^n].\n\n{}[^n]: End.\n",
        "Pad.\n\n".repeat(60)
    ));
    live.finish();
    let reused = MarkdownSource::new();
    reused.push("A[^n].\n\n[^n]: Original.\n");
    reused.finish();
    let mut view = scrolling_documents(
        live,
        reused.clone(),
        selection,
        true,
        false,
        smudge_core::reactive::RwSignal::new(false),
    );
    let mut clipboard = MemoryClipboard::default();
    view.app().set_clipboard(Box::new(clipboard.clone()));
    view.settle();
    let first = bounds_of(&mut view, "Live¹.").expect("the live reference is visible");
    view.click(Point {
        x: first.x0 + 1.0,
        y: (first.y0 + first.y1) / 2.0,
    });
    view.settle();
    let old = link_id(&mut view, if selection { "A¹." } else { "^" });
    reused.clear();
    reused.push(&format!(
        "Fresh[^z].\n\n{}[^z]: Replacement.\n",
        "Pad.\n\n".repeat(60)
    ));
    reused.finish();
    if selection {
        view.press_key_with(
            Key::End,
            Modifiers {
                control: true,
                shift: true,
                ..Modifiers::default()
            },
        );
    } else {
        let link = link_id(&mut view, "Live¹.");
        assert!(view.app().press_link(link, 0));
    }
    assert!(view.app().press_link(old, 0));
    view.settle();
    let end = bounds_of(&mut view, "End.");
    assert!(
        end.is_some_and(|rect| rect.y0 >= -0.5 && rect.y0 < MARKER_HEIGHT),
        "the live document should reveal its end, selection {selection}, bounds {end:?}"
    );
    if selection {
        command_key(&mut view, "c");
        let copied = clipboard.get().expect("the selection can still be copied");
        assert!(copied.starts_with("Live¹.") && copied.ends_with("End."));
    }
    let fresh = link_id(&mut view, "Fresh¹.");
    assert!(bounds_of(&mut view, "Replacement.").is_some_and(|rect| rect.y0 >= 240.0));
    assert!(view.app().press_link(fresh, 0));
    view.settle();
    let note = bounds_of(&mut view, "Replacement.").expect("the fresh link reveals its note");
    assert!((120.0..240.0).contains(&note.y0), "{note:?}");
    press_back(&mut view, 1);
    view.settle();
    let marker = marker_bounds(&mut view, "Fresh", "¹");
    assert!(marker.y0 >= 119.5 && marker.y1 <= 240.5, "{marker:?}");
}

#[test]
fn sibling_reference_and_backlink_follow_activation_order() {
    TextSystem::bundled_only().install();
    let document = |label, note| {
        let source = MarkdownSource::new();
        source.push(&format!(
            "{label}[^n].\n\n{}[^n]: {note}.",
            "Pad.\n\n".repeat(80)
        ));
        source.finish();
        source
    };
    for (fixed_first, fixed_second) in [(true, true), (false, false), (true, false), (false, true)]
    {
        for (backlink_last, peer_frame) in
            [(true, false), (false, false), (true, true), (false, true)]
        {
            let mut view = scrolling_documents(
                document("Start", "End"),
                document("Other", "Second"),
                fixed_first,
                fixed_second,
                false,
                smudge_core::reactive::RwSignal::new(false),
            );
            scroll_document_to_end(&mut view, 180.0);
            let nodes = view.app().semantics_nodes();
            let link = |label, top: f32| {
                nodes
                    .iter()
                    .find(|node| {
                        node.value.as_deref() == Some(label)
                            && node.bounds.y0 >= top - 0.5
                            && node.bounds.y1 <= top + 120.5
                    })
                    .expect("the link is visible in its document")
                    .id
            };
            let reference = link("Start¹.", 0.0);
            let back = link("^", 120.0);
            let (first, last) = if backlink_last {
                (reference, back)
            } else {
                (back, reference)
            };
            assert!(view.app().press_link(first, 0));
            if peer_frame {
                Harness::new(1.0, 1.0, 1.0, smudge_core::widget::panel).frame();
            }
            assert!(view.app().press_link(last, 0));
            view.settle();
            for _ in 0..2 {
                let other = bounds_of(&mut view, "Other¹.");
                assert_eq!(
                    other.is_some_and(|r| r.y0 >= 119.5 && r.y1 <= 240.5),
                    backlink_last,
                    "fixed {fixed_first}/{fixed_second}, peer {peer_frame}, other {other:?}"
                );
                let end = bounds_of(&mut view, "End.");
                assert_eq!(
                    end.is_some_and(|r| (-0.5..=119.5).contains(&r.y0)),
                    !backlink_last,
                    "fixed {fixed_first}/{fixed_second}, peer {peer_frame}, end {end:?}"
                );
                view.frame();
            }
        }
    }
}

fn sibling_documents_at_end(label: &str) -> (Harness, MemoryClipboard, Point) {
    TextSystem::bundled_only().install();
    let first = MarkdownSource::new();
    first.push(&format!(
        "Start[^n].\n\n{}[^n]: Last.\n",
        "Pad.\n\n".repeat(40)
    ));
    let second = MarkdownSource::new();
    second.push("Second document.\n");
    let mut view = Harness::new(420.0, 160.0, 1.0, move || {
        smudge_widgets::scroll(
            smudge_core::widget::panel()
                .column()
                .child(markdown_blocks(&first, Default::default()))
                .child(markdown_blocks(&second, Default::default())),
        )
    });
    let clipboard = MemoryClipboard::default();
    view.app().set_clipboard(Box::new(clipboard.clone()));
    view.frame();
    wheel_to_note(&mut view);
    let row = view
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| node.value.as_deref() == Some(label) && in_view(node.bounds, 160.0))
        .expect("the selection starts in a visible paragraph");
    let start = Point {
        x: row.bounds.x0 + 2.0,
        y: row.bounds.y0 + row.bounds.height() / 2.0,
    };
    (view, clipboard, start)
}

fn settled_peer() -> Harness {
    let mut peer = Harness::new(1.0, 1.0, 1.0, smudge_core::widget::panel);
    peer.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    peer.settle();
    peer
}

#[test]
fn a_repeated_backlink_supersedes_navigation_between_presses() {
    let (mut view, _, start) = sibling_documents_at_end("Second document.");
    let mut peer = settled_peer();
    let back = link_id(&mut view, "^");
    for gesture in ["focus", "wheel", "selection"] {
        wheel_to_note(&mut view);
        view.click(start);
        view.settle();
        assert!(view.app().press_link(back, 0));
        peer.frame();
        match gesture {
            "focus" => assert!(view.app().request_focus_stop(back, 0)),
            "wheel" => wheel_vertical(&mut view, -40.0),
            _ => view.press_key_with(
                Key::ArrowRight,
                Modifiers {
                    shift: true,
                    ..Default::default()
                },
            ),
        }
        assert!(view.app().press_link(back, 0));
        view.settle();
        assert!(
            in_view(marker_bounds(&mut view, "Start", "¹"), 160.0),
            "{gesture}"
        );
    }
}

#[test]
fn sibling_selection_and_backlinks_follow_gesture_order() {
    for jump_last in [false, true] {
        selection_with_backlink(jump_last, false);
    }
}

#[test]
fn an_unhandled_escape_preserves_the_backlink() {
    selection_with_backlink(false, true);
}

fn selection_with_backlink(jump_last: bool, escape: bool) {
    let label = if escape { "Pad." } else { "Second document." };
    let (mut view, mut clipboard, start) = sibling_documents_at_end(label);
    view.click(start);
    view.settle();
    if !jump_last {
        press_back(&mut view, 0);
    }
    if escape {
        view.press_key(Key::Escape);
    } else {
        view.press_key_with(
            Key::Character("a".into()),
            Modifiers {
                control: !cfg!(target_os = "macos"),
                meta: cfg!(target_os = "macos"),
                ..Default::default()
            },
        );
    }
    if jump_last {
        press_back(&mut view, 0);
    }
    view.frame();
    view.settle();
    if !escape {
        command_key(&mut view, "c");
        assert_eq!(clipboard.get().as_deref(), Some("Second document."));
    }
    let marker = marker_bounds(&mut view, "Start", "¹");
    assert_eq!(in_view(marker, 160.0), escape || jump_last, "{marker:?}");
}

#[test]
fn dragging_in_a_sibling_supersedes_only_the_same_apps_backlink() {
    for same_app in [true, false] {
        let (mut view, mut clipboard, start) = sibling_documents_at_end("Second document.");
        let mut peer = (!same_app).then(|| sibling_documents_at_end("Second document.").0);
        view.button_down(start);
        press_back(peer.as_mut().unwrap_or(&mut view), 0);
        let end = Point { x: 390.0, ..start };
        view.move_to(end);
        view.button_up(end);
        view.settle();
        command_key(&mut view, "c");
        assert_eq!(clipboard.get().as_deref(), Some("Second document."));
        let target = peer.as_mut().unwrap_or(&mut view);
        target.settle();
        assert_eq!(
            in_view(marker_bounds(target, "Start", "¹"), 160.0),
            !same_app
        );
    }
}

#[test]
fn delayed_caret_and_backlink_follow_their_gesture_order() {
    for jump_last in [true, false] {
        for peer in [false, true] {
            let (mut view, mut clipboard, start) = sibling_documents_at_end("Second document.");
            view.click(start);
            view.settle();
            if !jump_last {
                press_back(&mut view, 0);
            }
            if peer && !jump_last {
                Harness::new(1.0, 1.0, 1.0, smudge_core::widget::panel).frame();
            }
            view.press_key_with(
                Key::ArrowRight,
                Modifiers {
                    shift: true,
                    ..Default::default()
                },
            );
            if jump_last {
                if peer {
                    Harness::new(1.0, 1.0, 1.0, smudge_core::widget::panel).frame();
                }
                press_back(&mut view, 0);
            }
            view.settle();
            command_key(&mut view, "c");
            assert_eq!(clipboard.get().as_deref(), Some("S"));
            let marker = marker_bounds(&mut view, "Start", "¹");
            assert_eq!(in_view(marker, 160.0), jump_last, "{marker:?}, peer {peer}");
        }
    }
}

#[test]
fn resizing_a_following_view_releases_the_end_for_a_backlink_above_it() {
    use smudge_core::reactive::{RwSignal, prelude::*};
    use smudge_widgets::ScrollExt;

    let source = MarkdownSource::new();
    source.push(&format!(
        "{}Here[^n]. {}\n\n[^n]: End.\n",
        "word ".repeat(40),
        "later ".repeat(40)
    ));
    source.finish();
    TextSystem::bundled_only().install();
    let following = RwSignal::new(true);
    let follow = following.clone();
    let mut view = Harness::new(1200.0, 160.0, 1.0, move || {
        smudge_widgets::scroll(markdown_blocks(&source, MarkdownOptions::default()))
            .follow_end(follow)
    });
    view.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    view.frame();
    view.settle();
    press_back(&mut view, 0);
    view.app().set_viewport(Size::new(140.0, 160.0), 1.0);
    view.frame();
    let marker = marker_bounds(&mut view, "word ", "¹");
    assert!(in_view(marker, 160.0), "{marker:?}");
    assert!(!following.get());
}

#[test]
fn fixed_backlink_reaches_its_marker_in_the_resize_frame() {
    for (words, pads, before, after, height) in [
        (100, 80, 960.0, 190.0, 120.0),
        (40, 0, 1200.0, 140.0, 160.0),
    ] {
        let source = MarkdownSource::new();
        source.push(&format!(
            "{}Here[^n].\n\n{}[^n]: End.\n",
            "word ".repeat(words),
            "Pad.\n\n".repeat(pads)
        ));
        source.finish();
        let mut view = scrolling_blocks(source, height, MarkdownOptions::default());
        view.app().set_viewport(Size::new(before, height), 1.0);
        view.settle();

        press_back(&mut view, 0);
        view.app().set_viewport(Size::new(after, height), 1.0);
        view.frame();
        let marker = marker_bounds(&mut view, "word ", "¹");
        assert!(in_view(marker, height), "{words} words: {marker:?}");
        assert!((marker.y1 - height).abs() < 1.0, "{marker:?}");
    }
}

#[test]
fn fixed_backlink_uses_the_width_set_by_a_layout_handler() {
    use smudge_core::reactive::{RwSignal, prelude::*};

    let source = MarkdownSource::new();
    source.push(&format!(
        "{}Start[^n].\n\n{}[^n]: End.\n",
        "word ".repeat(100),
        "Pad.\n\n".repeat(80)
    ));
    source.finish();
    TextSystem::bundled_only().install();
    let width = RwSignal::new(960.0);
    let read = width.clone();
    let mut view = Harness::new(960.0, 120.0, 1.0, move || {
        smudge_core::widget::panel()
            .on_layout(move |rect| width.set(if rect.width() < 960.0 { 190.0 } else { 960.0 }))
            .child(
                smudge_widgets::scroll(markdown_blocks(&source, MarkdownOptions::default()))
                    .height(px(120.0))
                    .width(move || px(read.get())),
            )
    });
    view.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    view.frame();
    view.settle();

    press_back(&mut view, 0);
    view.app().set_viewport(Size::new(450.0, 120.0), 1.0);
    view.frame();
    let marker = marker_bounds(&mut view, "word ", "¹");
    assert!(in_view(marker, 120.0), "{marker:?}");
    assert!((marker.y0 - 101.37).abs() < 1.0, "{marker:?}");
}

#[test]
fn a_withdrawn_link_preserves_the_earlier_action_in_its_view() {
    for fixed in [true, false] {
        for forward in [false, true] {
            for close_first in [false, true] {
                for peer in [false, true] {
                    let (source, mut view, backs) = unfinished_math_view(fixed, "");
                    let second = if forward {
                        link_id(&mut view, "$x²")
                    } else {
                        backs[1]
                    };
                    assert!(view.app().press_link(backs[0], 0));
                    if close_first {
                        source.push("$");
                    }
                    assert!(view.app().press_link(second, 0));
                    if peer {
                        Harness::new(1.0, 1.0, 1.0, smudge_core::widget::panel).frame();
                    }
                    if !close_first {
                        source.push("$");
                    }
                    view.frame();
                    view.settle();
                    assert_first_marker(&mut view, "Start", "¹");
                }
            }
        }
    }
}

fn unfinished_math_view(
    fixed: bool,
    prefix: &str,
) -> (MarkdownSource, Harness, [smudge_core::tree::WidgetId; 2]) {
    let source = MarkdownSource::new();
    source.push(prefix);
    source.push("Start[^a].\n\n[^a]: Original.\n\n[^b]: Other.\n\n");
    source.push(&"Pad.\n\n".repeat(60));
    source.push("$x[^b]");
    let mut view = if fixed {
        scrolling_blocks(
            source.clone(),
            MARKER_HEIGHT,
            MarkdownOptions::default().math(|_, _| None),
        )
    } else {
        view_with(&source, 420.0, MARKER_HEIGHT, true, false).0
    };
    scroll_document_to_end(&mut view, 60.0);
    let mut backs: Vec<_> = view
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.value.as_deref() == Some("^"))
        .collect();
    backs.sort_by(|a, b| a.bounds.y0.total_cmp(&b.bounds.y0));
    assert_eq!(backs.len(), 2);
    (source, view, [backs[0].id, backs[1].id])
}

#[test]
fn a_withdrawn_link_preserves_the_intervening_keyboard_selection() {
    for fixed in [true, false] {
        let (source, mut view, backs) =
            unfinished_math_view(fixed, &format!("Opening.\n\n{}", "Pad.\n\n".repeat(12)));
        let mut clipboard = MemoryClipboard::default();
        view.app().set_clipboard(Box::new(clipboard.clone()));
        let note = bounds_of(&mut view, "Original.").unwrap();
        view.click(Point {
            x: note.x0 + 4.0,
            y: (note.y0 + note.y1) / 2.0,
        });
        view.settle();
        assert!(view.app().press_link(backs[0], 0));
        view.press_key_with(
            Key::Home,
            Modifiers {
                control: true,
                shift: true,
                ..Default::default()
            },
        );
        source.push("$");
        assert!(view.app().press_link(backs[1], 0));
        view.frame();
        view.settle();
        assert!(bounds_of(&mut view, "Opening.").is_some_and(|rect| in_view(rect, MARKER_HEIGHT)));
        command_key(&mut view, "c");
        assert!(
            clipboard
                .get()
                .is_some_and(|text| text.starts_with("Opening.") && text.contains("Start¹."))
        );
    }
}

#[test]
fn the_later_live_backlink_reveals_its_relocated_marker() {
    for fixed in [false, true] {
        let (source, mut view, backs) = unfinished_math_view(fixed, "");
        assert!(view.app().press_link(backs[0], 0));
        assert!(view.app().press_link(backs[1], 0));
        let pad = "Pad.\n\n".repeat(60);
        source.push(&format!("$\n\n{pad}Moved[^b].\n\n{pad}"));
        view.settle();
        assert_first_marker(&mut view, "Moved", "²");
        scroll_document_to_end(&mut view, 60.0);
        assert!(!bounds_of(&mut view, "Moved².").is_some_and(|r| in_view(r, MARKER_HEIGHT)));
        press_back(&mut view, 0);
        view.settle();
        assert_first_marker(&mut view, "Start", "¹");
    }
}

fn pending_math_backlinks(fixed: bool, mounted: bool) -> (MarkdownSource, Harness, Owner, Owner) {
    use std::{cell::Cell, rc::Rc};

    let source = MarkdownSource::new();
    source.push("Start[^a].\n\n[^a]: Original.\n\n[^b]: Other.\n\n");
    source.push(&"Pad.\n\n".repeat(60));
    source.push("> $w$ $x[^b]");
    let shown = source.clone();
    let owner = Rc::new(Cell::new(None));
    let capture = owner.clone();
    let marker = Rc::new(Cell::new(None));
    let capture_marker = marker.clone();
    TextSystem::bundled_only().install();
    let mut view = Harness::new(420.0, MARKER_HEIGHT, 1.0, move || {
        capture.set(Owner::current());
        let options = MarkdownOptions::default().math(move |_, _| {
            capture_marker.set(Owner::current());
            None
        });
        footnote_document(&shown, options, fixed)
    });
    view.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    view.frame();
    scroll_document_to_end(&mut view, 60.0);
    if !mounted {
        wheel_vertical(&mut view, -10000.0);
    }
    (
        source,
        view,
        owner.take().expect("the document has a mounted owner"),
        marker
            .take()
            .expect("the unfinished paragraph rendered its formula"),
    )
}

#[test]
fn rejecting_navigation_relocates_the_pending_backlink() {
    for (fixed, mounted) in [(true, true), (false, true), (false, false)] {
        let pad = "Pad.\n\n".repeat(60);
        let words = "word ".repeat(600);
        for (edit, paragraph) in [
            (format!("$\n\n{pad}Moved[^b].\n\n{pad}"), "Moved"),
            (format!("$ {words}Moved[^b].\n\n{pad}"), "$w$"),
            (format!("$\n>\n> Next {words}Moved[^b].\n\n{pad}"), "Next"),
        ] {
            let (source, mut view, owner, marker) = pending_math_backlinks(fixed, mounted);
            press_back(&mut view, 0);
            press_back(&mut view, 1);
            owner.with(|| {
                RevealOrder::now().prepare(None, move || {
                    assert_eq!(marker.with(Owner::current).is_some(), mounted);
                    source.push(&edit);
                    false
                })
            });
            view.settle();
            assert_first_marker(&mut view, paragraph, "²");
        }
    }
}

#[test]
fn repeated_backlinks_compete_at_each_press_after_withdrawal() {
    use std::{cell::Cell, rc::Rc};

    for fixed in [true, false] {
        for clear in [false, true] {
            for accept in [false, true] {
                let (source, mut view, owner, _) = pending_math_backlinks(fixed, true);
                press_back(&mut view, 0);
                press_back(&mut view, 1);
                let restored = source.clone();
                let intervened = Rc::new(Cell::new(false));
                let ran = intervened.clone();
                let pad = "Pad.\n\n".repeat(120);
                owner.with(|| {
                    RevealOrder::now().prepare(None, move || {
                        ran.set(true);
                        restored.push(&format!("\n\n{pad}Moved[^b].\n\n{pad}"));
                        accept
                    })
                });
                press_back(&mut view, 1);
                owner.with(|| {
                    RevealOrder::now().prepare(None, move || {
                        if clear {
                            source.clear();
                            source.push(&format!(
                                "[^a]: First.\n\n[^b]: Other.\n\n{}Replacement[^a].\n",
                                "Gap.\n\n".repeat(120)
                            ));
                        } else {
                            source.push("$");
                        }
                        false
                    })
                });
                view.settle();
                assert!(intervened.get());
                if clear || accept {
                    let first = if clear { "Replacement¹." } else { "Start¹." };
                    assert!(
                        !bounds_of(&mut view, first).is_some_and(|r| in_view(r, MARKER_HEIGHT))
                    );
                    assert!(
                        !bounds_of(&mut view, "Moved².").is_some_and(|r| in_view(r, MARKER_HEIGHT)),
                        "fixed {fixed}, clear {clear}, accept {accept}"
                    );
                } else {
                    assert_first_marker(&mut view, "Moved", "²");
                }
            }
        }
    }
}

#[test]
fn offscreen_selection_and_a_sibling_backlink_scroll_only_the_winner() {
    TextSystem::bundled_only().install();
    for shift in [false, true] {
        for backlink_last in [true, false] {
            let first = MarkdownSource::new();
            first.push(&format!("First.\n\n{}Last.", "Pad.\n\n".repeat(80)));
            first.finish();
            let second = MarkdownSource::new();
            second.push(&format!(
                "Other[^n].\n\n{}[^n]: Note.",
                "Pad.\n\n".repeat(80)
            ));
            second.finish();
            let mut view = scrolling_documents(
                first,
                second,
                false,
                false,
                false,
                smudge_core::reactive::RwSignal::new(false),
            );
            let mut clipboard = MemoryClipboard::default();
            view.app().set_clipboard(Box::new(clipboard.clone()));
            scroll_document_to_end(&mut view, 180.0);
            let start = bounds_of(&mut view, "First.").unwrap();
            view.click(Point {
                x: start.x0 + 1.0,
                y: (start.y0 + start.y1) * 0.5,
            });
            view.settle();
            let focus = view.app().focused();
            let back = link_id(&mut view, "^");
            if !backlink_last {
                assert!(view.app().press_link(back, 0));
            }
            view.press_key_with(
                Key::End,
                Modifiers {
                    control: true,
                    shift,
                    ..Default::default()
                },
            );
            if backlink_last {
                assert!(view.app().press_link(back, 0));
            }
            view.settle();
            assert_eq!(
                bounds_of(&mut view, "First.").is_some_and(|r| in_view(r, 120.0)),
                backlink_last
            );
            assert_eq!(
                bounds_of(&mut view, "Last.").is_some_and(|r| in_view(r, 120.0)),
                !backlink_last
            );
            assert_eq!(
                bounds_of(&mut view, "Other¹.").is_some_and(|r| r.y0 >= 119.5 && r.y1 <= 240.5),
                backlink_last
            );
            assert_eq!(view.app().focused(), focus);
            if shift {
                command_key(&mut view, "c");
                let copied = clipboard.get().unwrap();
                assert!(copied.starts_with("First.") && copied.ends_with("Last."));
            }
        }
    }
}

#[test]
fn settled_geometry_caret_uses_the_width_at_delivery() {
    for fixed in [false, true] {
        let source = MarkdownSource::new();
        source.push(&format!("Start {}target.", "word ".repeat(150)));
        source.finish();
        let mut view = if fixed {
            scrolling_blocks(source, MARKER_HEIGHT, MarkdownOptions::default())
        } else {
            view_of(&source, 750.0, MARKER_HEIGHT).0
        };
        view.app()
            .set_viewport(Size::new(750.0, MARKER_HEIGHT), 1.0);
        view.settle();
        view.click(Point { x: 8.0, y: 10.0 });
        view.settle();
        view.press_key_with(
            Key::End,
            Modifiers {
                control: true,
                shift: true,
                ..Default::default()
            },
        );
        view.app()
            .set_viewport(Size::new(220.0, MARKER_HEIGHT), 1.0);
        view.frame();
        view.settle();
        let bounds = view
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|n| n.value.as_deref().is_some_and(|v| v.starts_with("Start ")))
            .unwrap()
            .text_runs
            .last()
            .unwrap()
            .bounds;
        assert!(in_view(bounds, MARKER_HEIGHT), "fixed {fixed}: {bounds:?}");
    }
}

#[test]
fn settled_geometry_backlink_tracks_reflow_from_its_scroll_handler() {
    use smudge_core::reactive::{RwSignal, prelude::*};
    use smudge_core::style::Overflow;
    use smudge_core::widget::panel;

    for narrow in [true, false] {
        TextSystem::bundled_only().install();
        let source = MarkdownSource::new();
        source.push(&format!(
            "Start {}target[^n].\n\n{}[^n]: End.\n",
            "word ".repeat(150),
            "Pad.\n\n".repeat(10)
        ));
        source.finish();
        let changed = RwSignal::new(false);
        let width = changed.clone();
        let height = changed.clone();
        let mut view = Harness::new(750.0, MARKER_HEIGHT, 1.0, move || {
            panel().child(
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .height(px(MARKER_HEIGHT))
                    .width(move || px(if narrow && width.get() { 220.0 } else { 750.0 }))
                    .on_reveal(move |_| changed.set(true))
                    .child(
                        panel()
                            .height(move || px(if !narrow && height.get() { 320.0 } else { 20.0 }))
                            .shrink(0.0),
                    )
                    .child(markdown_blocks(&source, MarkdownOptions::default()).shrink(0.0)),
            )
        });
        view.app()
            .set_clipboard(Box::new(MemoryClipboard::default()));
        view.frame();
        view.settle();
        press_back(&mut view, 0);
        view.frame();
        let marker = marker_bounds(&mut view, "Start ", "¹");
        assert!(
            (marker.y0 - 101.37).abs() < 1.0,
            "narrow {narrow}: {marker:?}"
        );
    }
}

#[test]
fn withdrawing_a_destination_during_mount_restores_ordinary_replacement() {
    for forward in [false, true] {
        change_source_during_mount(forward, MountChange::Clear, false);
        change_source_during_mount(forward, MountChange::CloseMath, false);
    }
}

#[test]
fn moving_a_reference_during_mount_preserves_ordinary_replacement() {
    for forward in [false, true] {
        change_source_during_mount(forward, MountChange::MoveReference, false);
    }
}

#[test]
fn a_passively_mounted_reference_cannot_claim_a_jump_to_its_old_row() {
    change_source_during_mount(false, MountChange::MoveReference, true);
}

#[test]
fn a_backlink_can_still_claim_a_marker_that_moves_within_its_row() {
    change_source_during_mount(false, MountChange::MoveWithinRow, false);
}

#[test]
fn a_staged_backlink_follows_its_marker_into_another_table_cell() {
    let mut view = edit_staged_table(" | ", false);
    let marker = marker_bounds(&mut view, "Again ", "¹");
    assert!(
        in_view(marker, 120.0) && marker.x0 >= -0.5 && marker.x1 <= 340.5,
        "{marker:?}"
    );
}

#[test]
fn a_staged_backlink_yields_to_focus_as_its_marker_changes_cell() {
    let mut view = edit_staged_table(" | ", true);
    assert!(view.app().focused().is_some());
    let marker = marker_bounds(&mut view, "Again ", "¹");
    assert!(marker.y0 >= 120.0 && marker.x0 >= 340.0, "{marker:?}");
}

#[test]
fn a_staged_backlink_retires_when_its_marker_leaves_the_table() {
    let mut view = edit_staged_table(" |\n\nGap.\n\nGap.\n\n", false);
    let marker = marker_bounds(&mut view, "Again ", "¹");
    assert!(marker.y0 >= 120.0, "{marker:?}");
}

fn edit_staged_table(separator: &'static str, focus: bool) -> Harness {
    use smudge_core::element::FocusTarget;
    use smudge_core::reactive::{RwSignal, prelude::*};
    use smudge_core::widget::panel;
    use std::{cell::Cell, rc::Rc};

    let source = MarkdownSource::new();
    source.push("[^n]: Note.\n\n");
    source.push(&"Pad.\n\n".repeat(80));
    source.push("| First | Second |\n|---|---|\n| $x$ $y[^n]");
    let armed = Rc::new(Cell::new(false));
    let on_mount = armed.clone();
    TextSystem::bundled_only().install();
    let mut view = Harness::new(340.0, 240.0, 1.0, move || {
        let resized = RwSignal::new(false);
        let resize = resized.clone();
        let sibling = FocusTarget::default();
        let options = MarkdownOptions::default().math(move |_, _| {
            if on_mount.replace(false) {
                resize.set(true);
            }
            None
        });
        panel()
            .column()
            .child(markdown(&source, options).height(px(120.0)).shrink(0.0))
            .child(
                panel()
                    .focusable()
                    .focus_target(&sibling)
                    .height(move || px(if resized.get() { 30.0 } else { 10.0 }))
                    .on_layout(move |rect| {
                        if rect.height() > 20.0 {
                            if focus {
                                sibling.request_focus(None);
                            }
                            source
                                .push(&format!("${separator}Again {}[^n]. |", "word ".repeat(220)));
                        }
                    }),
            )
    });
    view.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    view.frame();
    view.settle();
    scroll_document_to_end(&mut view, 60.0);
    let back = link_id(&mut view, "^");
    armed.set(true);
    wheel_vertical(&mut view, -10000.0);
    assert!(view.app().press_link(back, 0));
    view.settle();
    assert!(!armed.get());
    view
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MountChange {
    Clear,
    CloseMath,
    MoveReference,
    MoveWithinRow,
}

fn change_source_during_mount(forward: bool, change: MountChange, resize: bool) {
    use smudge_core::reactive::{RwSignal, prelude::*};
    use smudge_core::style::Overflow;
    use smudge_core::widget::panel;
    use std::{cell::Cell, rc::Rc};

    let source = MarkdownSource::new();
    let unfinished = change != MountChange::Clear;
    if unfinished {
        source.push("[^n]: Note $x$.\n\n");
        source.push(&"Pad.\n\n".repeat(80));
        source.push("$x$ $y[^n]");
    } else {
        source.push(if forward {
            "Here[^n].\n\n"
        } else {
            "$x$ here[^n].\n\n"
        });
        source.push(&"Pad.\n\n".repeat(80));
        source.push("[^n]: Note $x$.\n");
        source.finish();
    }
    let appended = source.clone();
    let armed = Rc::new(Cell::new(false));
    let on_mount = armed.clone();
    let visible = RwSignal::new(None);
    let first = visible.clone();
    let hidden = RwSignal::new(None);
    let last = hidden.clone();
    let offset = Rc::new(Cell::new(0.0));
    let write = offset.clone();
    TextSystem::bundled_only().install();
    let mut view = Harness::new(420.0, 240.0, 1.0, move || {
        let replace = source.clone();
        let options = MarkdownOptions::default().math(move |_, _| {
            if on_mount.replace(false) {
                match change {
                    MountChange::Clear => {
                        replace.clear();
                        replace.push("After.\n");
                        replace.finish();
                    }
                    MountChange::CloseMath => replace.push("$"),
                    MountChange::MoveReference if forward => replace.push("$\n\nAgain[^n]."),
                    MountChange::MoveReference => replace.push(&format!(
                        "$\n\n{}Again {}[^n].",
                        "Gap.\n\n".repeat(24),
                        "word ".repeat(900)
                    )),
                    MountChange::MoveWithinRow => {
                        replace.push(&format!("$ {}[^n].", "word ".repeat(900)))
                    }
                }
            }
            None
        });
        panel()
            .column()
            .child(markdown(&source, options).height(pct(50.0)))
            .child(
                panel()
                    .column()
                    .height(px(120.0))
                    .overflow(Overflow::Scroll)
                    .on_reveal(move |p| write.set(p.y))
                    .child(
                        panel()
                            .height(px(700.0))
                            .shrink(0.0)
                            .reveal(move || first.get()),
                    )
                    .child(panel().hidden(true).reveal(move || last.get())),
            )
    });
    view.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    view.frame();
    view.settle();
    if !forward || unfinished {
        scroll_document_to_end(&mut view, 60.0);
    }
    armed.set(true);
    let link = link_id(
        &mut view,
        if !forward {
            "^"
        } else if unfinished {
            "$x$ $y¹"
        } else {
            "Here¹."
        },
    );
    if unfinished {
        wheel_vertical(&mut view, -10000.0);
    }
    assert!(view.app().press_link(link, 0));
    view.settle();
    assert!(!armed.get());
    if change == MountChange::CloseMath {
        assert!(!texts(&mut view).iter().any(|text| text == "^"));
        appended.push(&format!("\n\nAgain {}[^n].", "word ".repeat(900)));
        view.settle();
        let destination = if forward {
            bounds_of(&mut view, "Note $x$.").expect("the new reference restores the definition")
        } else {
            marker_bounds(&mut view, "Again ", "¹")
        };
        assert!(destination.y0 >= 120.0, "{destination:?}");
    }
    if change == MountChange::MoveWithinRow {
        assert!(in_view(marker_bounds(&mut view, "$x$", "¹"), 120.0));
    }
    if change == MountChange::MoveReference && forward {
        let note = bounds_of(&mut view, "Note $x$.");
        assert!(
            note.is_some_and(|r| (-0.5..=119.5).contains(&r.y0)),
            "{note:?}"
        );
    }
    if change == MountChange::MoveReference && !forward {
        assert!(!texts(&mut view).iter().any(|s| s.starts_with("Again ")));
        if resize {
            view.app().set_viewport(Size::new(420.0, 2000.0), 1.0);
            view.settle();
            let marker = marker_bounds(&mut view, "Again ", "¹");
            assert!(marker.y0 >= 1000.0, "{marker:?}");
        }
    }
    let rect = Some(Rect::new(0.0, 680.0, 8.0, 700.0));
    visible.set(rect);
    hidden.set(rect);
    view.frame();
    assert_eq!(offset.get(), 0.0, "forward {forward}, {change:?}");
}

#[test]
fn mounted_backlink_requires_a_live_marker_when_the_frame_accepts_it() {
    TextSystem::bundled_only().install();
    let mut peer = settled_peer();
    for fixed in [true, false] {
        for same_view in [false, true] {
            for cleanup in ["before press", "after press", "live", "after frame"] {
                mounted_backlink_frame(fixed, same_view, cleanup, false, None);
                mounted_backlink_frame(fixed, same_view, cleanup, true, None);
                mounted_backlink_frame(fixed, same_view, cleanup, true, Some(&mut peer));
            }
        }
    }
}

fn mounted_backlink_frame(
    fixed: bool,
    same_view: bool,
    cleanup: &str,
    burst: bool,
    mut peer: Option<&mut Harness>,
) {
    use smudge_core::reactive::Owner;
    use std::{cell::RefCell, rc::Rc};

    let first = MarkdownSource::new();
    let second = if same_view {
        first.clone()
    } else {
        MarkdownSource::new()
    };
    first.push("Start[^a].\n\n");
    if same_view {
        first.push(&"Gap.\n\n".repeat(12));
    }
    second.push("[^b]: Second note.\n\n");
    for n in 0..16 {
        second.push(&format!("[^dead{n}]: Extra note {n}.\n\n"));
    }
    if fixed {
        second.push("Other $x$[^b].\n\n");
        second.push(&"Pad.\n\n".repeat(60));
    } else {
        second.push(&format!("> Other $x$[^b]. {}\n>\n", "word ".repeat(600)));
    }
    for n in 0..16 {
        let prefix = if fixed { "" } else { "> " };
        second.push(&format!("{prefix}Marker ${n}$[^dead{n}].\n{prefix}\n"));
    }
    second.push("\n");
    if !same_view {
        first.push(&"Pad.\n\n".repeat(60));
    }
    first.push("[^a]: First note.\n\n");
    first.finish();
    second.finish();
    let captured = Rc::new(RefCell::new(std::collections::HashMap::new()));
    let write = Rc::clone(&captured);
    let height = if same_view { 120.0 } else { 240.0 };
    let mut view = Harness::new(420.0, height, 1.0, move || {
        let options = MarkdownOptions::default().math(move |tex, _| {
            write.borrow_mut().insert(
                tex.to_owned(),
                Owner::current().expect("the marker has a mounted owner"),
            );
            None
        });
        let mut panel = smudge_core::widget::panel().column();
        if !same_view {
            panel = panel.child(footnote_document(&first, MarkdownOptions::default(), fixed));
        }
        panel.child(footnote_document(&second, options, fixed))
    });
    view.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    view.frame();
    view.settle();
    scroll_document_to_end(&mut view, 60.0);
    if !fixed && same_view {
        scroll_document_to_end(&mut view, 60.0);
    }
    if !same_view {
        scroll_document_to_end(&mut view, 180.0);
    }
    let digit = if same_view { "²" } else { "¹" };
    let before = marker_bounds(&mut view, "Other", digit);
    assert!(
        before.y1 < height - 120.0,
        "fixed {fixed}, same view {same_view}, {before:?}"
    );
    let owners = captured.take();
    assert_eq!(owners.len(), 17);
    let clean = || {
        for owner in owners.values() {
            owner.cleanup();
        }
    };
    if cleanup == "before press" {
        clean();
    }
    press_back(&mut view, 0);
    let links: Vec<_> = view
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.value.as_deref() == Some("^"))
        .map(|node| node.id)
        .collect();
    assert_eq!(links.len(), 18);
    if burst {
        for &link in &links[2..] {
            for target in [link, links[1]] {
                if let Some(peer) = &mut peer {
                    peer.frame();
                }
                assert!(view.app().press_link(target, 0));
            }
        }
    } else {
        assert!(view.app().press_link(links[1], 0));
    }
    if cleanup == "after press" {
        clean();
    }
    view.frame();
    let rounds = view.app().stats().flush_rounds;
    assert!(
        rounds < 16,
        "{rounds} rounds, fixed {fixed}, same view {same_view}, {cleanup}, burst {burst}"
    );
    let earlier = matches!(cleanup, "before press" | "after press");
    let check_destination = |view: &mut Harness| {
        assert_eq!(
            bounds_of(view, "Start¹.").is_some_and(|r| in_view(r, 120.0)),
            earlier,
            "fixed {fixed}, same view {same_view}, {cleanup}"
        );
        if earlier {
            assert_first_marker(view, "Start", "¹");
            if !same_view {
                assert_eq!(marker_bounds(view, "Other", digit), before);
            }
        } else {
            let marker = marker_bounds(view, "Other", digit);
            assert!(
                marker.y0 >= height - 120.5 && marker.y1 <= height + 0.5,
                "{marker:?}"
            );
        }
    };
    check_destination(&mut view);
    if cleanup == "after frame" {
        clean();
    }
    view.settle();
    check_destination(&mut view);
}

#[test]
fn backlinks_to_different_markers_in_one_paragraph_keep_press_order() {
    TextSystem::bundled_only().install();
    for fixed in [false, true] {
        for last in [0, 1] {
            let source = MarkdownSource::new();
            source.push(&format!(
                "[^a]: First.\n\n[^b]: Second.\n\nStart[^a]. {} Later[^b]. {}",
                "word ".repeat(300),
                "word ".repeat(300)
            ));
            source.finish();
            let mut view = Harness::new(420.0, 120.0, 1.0, move || {
                footnote_document(&source, MarkdownOptions::default(), fixed)
            });
            view.app()
                .set_clipboard(Box::new(MemoryClipboard::default()));
            view.frame();
            view.settle();
            scroll_document_to_end(&mut view, 60.0);
            for digit in ["¹", "²"] {
                assert!(marker_bounds(&mut view, "Start", digit).y1 < 0.0);
            }
            press_back(&mut view, 1 - last);
            press_back(&mut view, last);
            view.settle();
            for (index, digit) in ["¹", "²"].into_iter().enumerate() {
                assert_eq!(
                    in_view(marker_bounds(&mut view, "Start", digit), 120.0),
                    index == last
                );
            }
        }
    }
}

#[test]
fn withdrawn_definitions_preserve_an_earlier_forward_jump() {
    use smudge_core::reactive::RwSignal;

    TextSystem::bundled_only().install();
    for fixed in [false, true] {
        let first = MarkdownSource::new();
        first.push(&format!(
            "Start[^a].\n\n{}[^a]: First note.\n",
            "Gap.\n\n".repeat(60)
        ));
        first.finish();
        let second = MarkdownSource::new();
        for n in 0..16 {
            second.push(&format!("[^n{n}]: Note {n}.\n\n"));
        }
        let references: String = (0..16).map(|n| format!("[^n{n}]")).collect();
        second.push(&format!("$x{references}"));

        let mut view = scrolling_documents(
            first,
            second.clone(),
            fixed,
            fixed,
            true,
            RwSignal::new(false),
        );
        scroll_document_to_end(&mut view, 180.0);
        let live = link_id(&mut view, "Start¹.");
        let withdrawn = view
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.links.len() == 16)
            .unwrap();
        assert!(bounds_of(&mut view, "First note.").is_none_or(|r| r.y0 >= 120.0));
        assert!(view.app().press_link(live, 0));
        for n in 0..16 {
            assert!(view.app().press_link(withdrawn.id, n));
            assert!(view.app().press_link(withdrawn.id, 0));
        }
        second.push("$");
        view.frame();
        view.settle();
        let end = bounds_of(&mut view, "First note.");
        assert!(
            end.is_some_and(|r| (-0.5..=119.5).contains(&r.y0)),
            "fixed {fixed}, {end:?}"
        );
        assert!(!texts(&mut view).iter().any(|text| text == "Note 0."));
    }
}

#[test]
fn a_live_definition_accepts_a_jump_after_its_referring_marker_is_cleaned() {
    use smudge_core::reactive::Owner;
    use std::{cell::RefCell, rc::Rc};

    TextSystem::bundled_only().install();
    for fixed in [true, false] {
        let source = MarkdownSource::new();
        source.push("Start $x$[^n].  \n");
        source.push(&"Line  \n".repeat(55));
        source.push("\n[^n]: End.\n");
        source.finish();
        let captured = Rc::new(RefCell::new(None));
        let write = Rc::clone(&captured);
        let mut view = Harness::new(420.0, 120.0, 1.0, move || {
            let options = MarkdownOptions::default().math(move |_, _| {
                *write.borrow_mut() = Owner::current();
                None
            });
            footnote_document(&source, options, fixed)
        });
        view.app()
            .set_clipboard(Box::new(MemoryClipboard::default()));
        view.frame();
        view.settle();
        let note = bounds_of(&mut view, "End.").expect("the definition is mounted");
        assert!(note.y0 >= 120.0);
        let link = view
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|n| n.value.as_deref().is_some_and(|v| v.starts_with("Start")))
            .unwrap();
        assert!(view.app().press_link(link.id, 0));
        captured.take().unwrap().cleanup();
        view.settle();
        let note = bounds_of(&mut view, "End.").unwrap();
        assert!((-0.5..120.0).contains(&note.y0), "fixed {fixed}, {note:?}");
    }
}

fn footnote_document(
    source: &MarkdownSource,
    options: MarkdownOptions,
    fixed: bool,
) -> smudge_core::element::AnyElement {
    use smudge_core::element::IntoElement;
    if fixed {
        smudge_widgets::scroll(markdown_blocks(source, options))
            .height(px(120.0))
            .into_any()
    } else {
        markdown(source, options).height(px(120.0)).into_any()
    }
}

#[test]
fn mounted_footnote_and_measured_target_follow_press_order_across_mounts() {
    use smudge_core::element::{RevealOrder, show};
    use smudge_core::reactive::{RwSignal, prelude::*};
    use smudge_core::style::Overflow;
    use smudge_core::widget::{Panel, panel};
    use std::{cell::Cell, rc::Rc};

    TextSystem::bundled_only().install();
    for forward in [false, true] {
        for mounted in [false, true] {
            for footnote_last in [true, false] {
                let source = MarkdownSource::new();
                source.push(&format!(
                    "Start[^n]. {}\n\n[^n]: End.\n",
                    "word ".repeat(600)
                ));
                source.finish();
                let order = RwSignal::new(None);
                let read = order.clone();
                let visible = RwSignal::new(mounted);
                let shown = visible.clone();
                let offset = Rc::new(Cell::new(0.0));
                let write = offset.clone();
                let mut view = Harness::new(420.0, 240.0, 1.0, move || {
                    panel()
                        .column()
                        .child(markdown(&source, MarkdownOptions::default()).height(px(120.0)))
                        .child(
                            panel()
                                .column()
                                .height(px(120.0))
                                .overflow(Overflow::Scroll)
                                .on_reveal(move |p| write.set(p.y))
                                .child(
                                    show(
                                        move || shown.get(),
                                        move || {
                                            let read = read.clone();
                                            panel().height(px(500.0)).shrink(0.0).reveal_measured(
                                                move || {
                                                    Some((read.get()?, |_: &Panel, _| {
                                                        Some(Rect::new(0.0, 480.0, 8.0, 500.0))
                                                    }))
                                                },
                                            )
                                        },
                                    )
                                    .shrink(0.0),
                                ),
                        )
                });
                view.app()
                    .set_clipboard(Box::new(MemoryClipboard::default()));
                view.frame();
                view.settle();
                if !forward {
                    scroll_document_to_end(&mut view, 60.0);
                }
                let destination = |view: &mut Harness| {
                    if forward {
                        bounds_of(view, "End.").expect("the notes row is mounted")
                    } else {
                        marker_bounds(view, "Start", "¹")
                    }
                };
                assert!(!in_view(destination(&mut view), 120.0));
                let prefix = if forward { "Start" } else { "^" };
                let link = view
                    .app()
                    .semantics_nodes()
                    .into_iter()
                    .find(|node| {
                        node.value
                            .as_deref()
                            .is_some_and(|text| text.starts_with(prefix))
                    })
                    .expect("the pressed link is mounted");
                if footnote_last {
                    order.set(Some(RevealOrder::now()));
                }
                assert!(view.app().press_link(link.id, 0));
                if !footnote_last {
                    order.set(Some(RevealOrder::now()));
                }
                view.frame();
                if !mounted {
                    assert!(in_view(destination(&mut view), 120.0));
                    visible.set(true);
                }
                view.settle();
                let expected_offset = if footnote_last { 0.0 } else { 380.0 };
                assert_eq!(
                    offset.get(),
                    expected_offset,
                    "forward {forward}, mounted {mounted}, footnote last {footnote_last}"
                );
                assert_eq!(
                    in_view(destination(&mut view), 120.0),
                    !mounted || footnote_last
                );
            }
        }
    }
}

#[test]
fn repeated_backlinks_preserve_a_centered_marker_in_a_tall_paragraph() {
    for fixed in [true, false] {
        let source = MarkdownSource::new();
        source.push(&format!(
            "Start  \n{}Here[^n].  \n{}End.\n\n[^n]: Note.\n",
            "Before.  \n".repeat(24),
            "After.  \n".repeat(8),
        ));
        let mut view = if fixed {
            scrolling_blocks(source, 120.0, MarkdownOptions::default())
        } else {
            view_of(&source, 420.0, 120.0).0
        };
        let initial = marker_bounds(&mut view, "Start", "¹");
        wheel_vertical(&mut view, (initial.y0 + initial.y1) * 0.5 - 60.0);
        view.settle();
        let centered = marker_bounds(&mut view, "Start", "¹");
        assert!(centered.y0 > 45.0 && centered.y1 < 75.0, "{centered:?}");
        for _ in 0..2 {
            press_back(&mut view, 0);
            view.settle();
            assert_eq!(
                marker_bounds(&mut view, "Start", "¹"),
                centered,
                "fixed {fixed}"
            );
        }
    }
}

#[test]
fn a_mounted_backlink_leaves_follow_end_only_when_it_scrolls_up() {
    use smudge_core::reactive::{RwSignal, prelude::*};

    let source = MarkdownSource::new();
    source.push(&format!(
        "First[^a].  \n{}Last[^b].\n\n[^a]: A.\n\n[^b]: B.\n",
        "More.  \n".repeat(48)
    ));
    let follow = RwSignal::new(true);
    let following = follow.clone();
    TextSystem::bundled_only().install();
    let mut view = Harness::new(420.0, 120.0, 1.0, move || {
        markdown(&source, MarkdownOptions::default().follow_end(following)).height(px(120.0))
    });
    view.app()
        .set_clipboard(Box::new(MemoryClipboard::default()));
    view.frame();
    view.settle();
    let last = marker_bounds(&mut view, "First", "²");
    assert!(in_view(last, 120.0), "{last:?}");
    press_back(&mut view, 1);
    view.settle();
    assert_eq!(marker_bounds(&mut view, "First", "²"), last);
    assert!(follow.get());

    press_back(&mut view, 0);
    view.settle();
    assert_first_marker(&mut view, "First", "¹");
    assert!(!follow.get());
}

#[test]
fn forward_links_reveal_the_notes_row_in_virtual_views_and_the_origin_in_fixed_views() {
    const HEIGHT: f32 = 120.0;
    for fixed in [false, true] {
        let source = MarkdownSource::new();
        source.push(&format!(
            "Read[^a] and [^b].  \n{}\n\n[^a]: First.\n\n[^b]: Second.\n",
            "More.  \n".repeat(24),
        ));
        let mut view = if fixed {
            scrolling_blocks(source, HEIGHT, MarkdownOptions::default())
        } else {
            view_of(&source, 420.0, HEIGHT).0
        };
        let first = bounds_of(&mut view, "First.").expect("the notes are mounted");
        assert!(first.y0 > HEIGHT);
        let reference = view
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.links.len() == 2)
            .expect("the paragraph has both references")
            .id;
        assert!(view.app().press_link(reference, 0));
        view.settle();
        let first = bounds_of(&mut view, "First.").unwrap();
        if fixed {
            assert!((first.y0 - (HEIGHT - 1.0)).abs() <= 0.5, "{first:?}");
        } else {
            assert!(in_view(first, HEIGHT), "{first:?}");
            assert!(in_view(bounds_of(&mut view, "Second.").unwrap(), HEIGHT));
        }
    }
}
