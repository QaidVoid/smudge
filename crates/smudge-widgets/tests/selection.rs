//! Whole-frame behavior of a selection scope over labels, in a plain column,
//! in a scroll view and in a keyed virtual list, driven through the headless
//! harness with the bundled fonts.
//!
//! These tests live with the widgets because they need the scroll view and
//! the virtual list, which depend on the text crate.

use std::rc::Rc;
use std::time::Duration;

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::element::{AnyElement, IntoElement, show};
use smudge_core::geometry::{Point, Size};
use smudge_core::input::{InputEvent, Key, Modifiers};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_test::Harness;
use smudge_text::{
    LabelExt, SelectableExt, Span, SpanStyle, TextSystem, label, rich_text, selection_scope,
    text_area,
};
use smudge_widgets::{ScrollExt, button, column, scroll, virtual_list_keyed};

/// The height of every block, in logical pixels.
const ROW: f32 = 24.0;

/// The text of the block of `key`.
fn text(key: u32) -> String {
    format!("line {key} of the transcript")
}

/// The modifiers of the copy shortcut on this platform.
fn command() -> Modifiers {
    Modifiers {
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    }
}

/// Copies the selection with the shortcut and returns what the clipboard
/// holds.
fn copy(harness: &mut Harness, clipboard: &mut MemoryClipboard) -> Option<String> {
    harness.press_key_with(Key::Character(String::from("c")), command());
    harness.frame();
    clipboard.get()
}

/// The point at `x` on the block of the visible row `row`, counted from the
/// top of the window.
fn on_row(row: u32, x: f32) -> Point {
    Point {
        x,
        y: row as f32 * ROW + ROW / 2.0,
    }
}

/// Builds a scope over `count` labels in a plain column, with a memory
/// clipboard installed.
fn column_of(count: u32) -> (Harness, MemoryClipboard) {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        selection_scope(
            move || (0..count).collect(),
            |key: &u32| text(*key),
            move || {
                column().children(
                    (0..count).map(|key| label(text(key)).height(px(ROW)).selectable(key)),
                )
            },
        )
    });
    let clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    (harness, clipboard)
}

#[test]
fn a_drag_from_one_block_to_another_selects_and_copies_the_blocks_between() {
    let (mut harness, mut clipboard) = column_of(5);

    harness.button_down(on_row(1, 1.0));
    harness.move_to(on_row(2, 200.0));
    harness.move_to(on_row(3, 390.0));
    harness.button_up(on_row(3, 390.0));
    harness.frame();
    harness.assert_matches_full_repaint();

    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some(format!("{}\n{}\n{}", text(1), text(2), text(3)).as_str()),
    );
}

#[test]
fn a_drag_up_selects_the_same_text_as_a_drag_down() {
    let (mut harness, mut clipboard) = column_of(5);

    harness.button_down(on_row(3, 390.0));
    harness.move_to(on_row(1, 1.0));
    harness.button_up(on_row(1, 1.0));
    harness.frame();

    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some(format!("{}\n{}\n{}", text(1), text(2), text(3)).as_str()),
    );
}

#[test]
fn a_double_click_selects_the_word_under_the_pointer() {
    let (mut harness, mut clipboard) = column_of(3);

    harness.click(on_row(0, 2.0));
    harness.click(on_row(0, 2.0));
    harness.frame();

    assert_eq!(copy(&mut harness, &mut clipboard).as_deref(), Some("line"));
}

#[test]
fn a_press_beside_the_blocks_clears_the_selection() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        selection_scope(
            || (0..2u32).collect(),
            |key: &u32| text(*key),
            || {
                column()
                    .child(label(text(0)).height(px(ROW)).selectable(0u32))
                    .child(label(text(1)).height(px(ROW)).selectable(1u32))
                    .child(column().height(px(200.0)))
            },
        )
    });
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();

    harness.button_down(on_row(0, 1.0));
    harness.button_up(on_row(1, 390.0));
    harness.frame();
    clipboard.set(String::from("before"));
    harness.click(Point { x: 50.0, y: 250.0 });
    harness.frame();

    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("before"),
        "nothing was selected to copy"
    );
}

#[test]
fn a_text_area_drag_still_scrolls_the_view_around_it() {
    TextSystem::bundled_only().install();
    let offset = RwSignal::new(0.0f32);
    let bound = offset.clone();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        panel().child(
            scroll(
                column()
                    .child(text_area(RwSignal::new(String::from("Editable text"))).height(px(60.0)))
                    .child(panel().height(px(500.0)).shrink(0.0)),
            )
            .offset(bound)
            .width(px(400.0))
            .height(px(120.0)),
        )
    });
    harness.frame();
    harness.settle();
    harness.button_down(Point { x: 10.0, y: 15.0 });
    harness.move_to(Point { x: 100.0, y: 170.0 });
    for _ in 0..10 {
        harness.advance(Duration::from_millis(16));
    }
    assert!(
        offset.get() > 0.0,
        "the scroll view still hears the held drag: {}",
        harness.layout_dump()
    );
}

#[test]
fn a_drag_from_a_pressable_row_scrolls_and_extends_the_selection_past_the_edge() {
    TextSystem::bundled_only().install();
    let offset = RwSignal::new(0.0f32);
    let bound = offset.clone();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        let bound = bound.clone();
        selection_scope(
            || (0..40u32).collect(),
            |key: &u32| text(*key),
            move || {
                scroll(column().children((0..40u32).map(|key| {
                    column()
                        .on_press(|| {})
                        .child(label(text(key)).height(px(ROW)).selectable(key))
                })))
                .offset(bound.clone())
                .height(px(5.0 * ROW))
            },
        )
    });
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    harness.settle();

    harness.button_down(on_row(0, 1.0));
    harness.move_to(on_row(1, 200.0));
    harness.move_to(Point { x: 200.0, y: 250.0 });
    for _ in 0..30 {
        harness.advance(Duration::from_millis(16));
    }
    harness.assert_matches_full_repaint();
    let scrolled = offset.get();
    assert!(
        scrolled > 2.0 * ROW,
        "the view scrolled under the held drag"
    );

    harness.move_to(on_row(2, 200.0));
    for _ in 0..5 {
        harness.advance(Duration::from_millis(16));
    }
    let returned = offset.get();
    assert_eq!(returned, scrolled, "the pointer came back, so it stopped");

    harness.move_to(Point { x: 200.0, y: 250.0 });
    harness.advance(Duration::from_millis(16));
    harness.button_up(Point { x: 200.0, y: 250.0 });
    let released = offset.get();
    for _ in 0..5 {
        harness.advance(Duration::from_millis(16));
    }
    assert_eq!(offset.get(), released, "the release stopped the scroll");

    let copied = copy(&mut harness, &mut clipboard).unwrap_or_default();
    let lines = copied.lines().count();
    assert!(
        lines > 6,
        "the selection followed the rows that scrolled past the edge: {copied:?}"
    );
    assert!(copied.starts_with(&text(0)), "from where the press began");
}

#[test]
fn a_selection_survives_its_blocks_leaving_a_virtual_list_and_coming_back() {
    TextSystem::bundled_only().install();
    let items: Rc<[u32]> = (0..200).collect();
    let keys = Rc::clone(&items);
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        let items = Rc::clone(&items);
        let keys = Rc::clone(&keys);
        selection_scope(
            move || Rc::clone(&keys),
            |key: &u32| text(*key),
            move || {
                let items = Rc::clone(&items);
                virtual_list_keyed(
                    move || Rc::clone(&items),
                    |key| *key,
                    ROW,
                    |key| label(text(*key)).height(px(ROW)).selectable(*key),
                )
                .height(px(10.0 * ROW))
            },
        )
    });
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    harness.settle();
    let unselected = harness.pixel(4, (2.0 * ROW + ROW / 2.0) as u32);

    harness.button_down(on_row(1, 1.0));
    harness.move_to(on_row(3, 390.0));
    harness.button_up(on_row(3, 390.0));
    harness.frame();
    let highlighted = harness.pixel(4, (2.0 * ROW + ROW / 2.0) as u32);
    assert_ne!(highlighted, unselected, "the selected row is highlighted");

    // Far enough down that the selected rows unmount.
    for _ in 0..10 {
        harness.event(InputEvent::Wheel {
            delta: Point { x: 0.0, y: 400.0 },
        });
        harness.frame();
    }
    harness.settle();
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some(format!("{}\n{}\n{}", text(1), text(2), text(3)).as_str()),
        "copy reads the blocks that are not mounted"
    );
    let gone: Vec<String> = (1..=3).map(text).collect();
    assert!(
        selected_parts(&mut harness)
            .iter()
            .all(|(shown, _)| !gone.contains(shown)),
        "a block that is not mounted has no node for a reader"
    );

    for _ in 0..12 {
        harness.event(InputEvent::Wheel {
            delta: Point { x: 0.0, y: -400.0 },
        });
        harness.frame();
    }
    harness.settle();
    assert_eq!(
        harness.pixel(4, (2.0 * ROW + ROW / 2.0) as u32),
        highlighted,
        "the block that mounted again shows its part of the selection"
    );
    let back: Vec<Option<(usize, usize)>> = selected_parts(&mut harness)
        .into_iter()
        .filter(|(shown, _)| (1..=3).any(|key| text(key) == *shown))
        .map(|(_, part)| part)
        .collect();
    assert_eq!(
        back,
        (1..=3)
            .map(|key| Some((0, text(key).len())))
            .collect::<Vec<_>>(),
        "the blocks that mounted again tell a reader their parts"
    );
    harness.assert_matches_full_repaint();
}

/// Builds a scope over three paragraphs whose texts are those of the first
/// three blocks, the middle one a link that counts its clicks.
fn paragraphs(clicks: RwSignal<u32>) -> (Harness, MemoryClipboard) {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        let clicks = clicks.clone();
        selection_scope(
            || (0..3u32).collect(),
            |key: &u32| text(*key),
            move || {
                let clicks = clicks.clone();
                column()
                    .child(
                        rich_text(Rc::from([Span::new(text(0), SpanStyle::default())]))
                            .height(px(ROW))
                            .selectable(0u32),
                    )
                    .child(
                        rich_text(Rc::from([Span::link(text(1), move || {
                            clicks.update(|count| *count += 1)
                        })]))
                        .height(px(ROW))
                        .selectable(1u32),
                    )
                    .child(
                        rich_text(Rc::from([Span::new(text(2), SpanStyle::default())]))
                            .height(px(ROW))
                            .selectable(2u32),
                    )
                    .child(column().height(px(100.0)))
            },
        )
    });
    let clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    (harness, clipboard)
}

#[test]
fn a_drag_across_rich_text_selects_and_copies_it() {
    let (mut harness, mut clipboard) = paragraphs(RwSignal::new(0));

    harness.button_down(on_row(0, 1.0));
    harness.move_to(on_row(2, 390.0));
    harness.button_up(on_row(2, 390.0));
    harness.frame();
    harness.assert_matches_full_repaint();

    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some(format!("{}\n{}\n{}", text(0), text(1), text(2)).as_str()),
    );
    let parts: Vec<Option<(usize, usize)>> = selected_parts(&mut harness)
        .into_iter()
        .map(|(_, part)| part)
        .collect();
    assert_eq!(
        parts,
        (0..3)
            .map(|key| Some((0, text(key).len())))
            .collect::<Vec<_>>(),
        "each paragraph tells a reader it is selected whole"
    );
}

#[test]
fn a_link_drag_selects_and_releasing_back_on_the_link_does_not_activate_it() {
    let clicks = RwSignal::new(0u32);
    let (mut harness, mut clipboard) = paragraphs(clicks.clone());
    let link = on_row(1, 1.0);
    harness.button_down(link);
    harness.move_to(on_row(2, 390.0));
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some(format!("{}\n{}", text(1), text(2)).as_str()),
    );
    harness.move_to(link);
    harness.button_up(link);
    assert_eq!(clicks.get(), 0);

    harness.click(link);
    assert_eq!(clicks.get(), 1);
}

#[test]
fn a_window_focus_loss_cancels_an_armed_link_without_activating_it() {
    let clicks = RwSignal::new(0u32);
    let (mut harness, _) = paragraphs(clicks.clone());
    let link = on_row(1, 1.0);
    harness.button_down(link);
    harness.event(InputEvent::WindowFocus(false));
    assert_eq!(clicks.get(), 0);
    harness.event(InputEvent::WindowFocus(true));
    harness.button_up(link);
    assert_eq!(clicks.get(), 0);
    harness.click(link);
    assert_eq!(clicks.get(), 1);
}

fn draggable_scope() -> (Harness, MemoryClipboard, RwSignal<Option<u32>>) {
    TextSystem::bundled_only().install();
    let drops = RwSignal::new(None::<u32>);
    let dropped = drops.clone();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        selection_scope(
            || Rc::from([0u32, 1]),
            |key| text(*key),
            move || {
                let dropped = dropped.clone();
                column()
                    .child(
                        column()
                            .drag_source(|| 72u32)
                            .child(label(text(0)).height(px(ROW)).selectable(0u32)),
                    )
                    .child(
                        column()
                            .drop_target(
                                |_payload: &u32| true,
                                move |payload, _| dropped.set(Some(payload)),
                            )
                            .child(label(text(1)).height(px(ROW)).selectable(1u32)),
                    )
            },
        )
    });
    let mut clipboard = MemoryClipboard::default();
    clipboard.set(String::from("before"));
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    (harness, clipboard, drops)
}

#[test]
fn a_draggable_row_drops_its_payload_without_starting_a_selection() {
    let (mut harness, mut clipboard, drops) = draggable_scope();
    harness.button_down(on_row(0, 1.0));
    harness.move_to(on_row(1, 390.0));
    harness.button_up(on_row(1, 390.0));
    assert_eq!(drops.get(), Some(72));
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("before")
    );
}

#[test]
fn escape_ends_the_draggable_press_without_letting_selection_take_it_over() {
    let (mut harness, mut clipboard, drops) = draggable_scope();
    harness.button_down(on_row(0, 1.0));
    harness.move_to(on_row(1, 150.0));
    harness.press_key(Key::Escape);
    harness.move_to(on_row(1, 390.0));
    harness.button_up(on_row(1, 390.0));
    assert_eq!(drops.get(), None);
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("before")
    );
}

#[test]
fn a_click_on_a_button_preserves_the_scope_selection() {
    TextSystem::bundled_only().install();
    let clicks = RwSignal::new(0u32);
    let clicked = clicks.clone();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        panel().column().child(selection_scope(
            || Rc::from([0u32]),
            |key| text(*key),
            move || {
                let clicked = clicked.clone();
                column()
                    .child(label(text(0)).height(px(ROW)).selectable(0u32))
                    .child(
                        button("Action")
                            .height(px(ROW))
                            .on_press(move || clicked.update(|n| *n += 1)),
                    )
            },
        ))
    });
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    harness.button_down(on_row(0, 1.0));
    harness.move_to(on_row(0, 390.0));
    harness.button_up(on_row(0, 390.0));
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some(text(0).as_str())
    );
    clipboard.set(String::from("before"));
    harness.click(on_row(1, 10.0));
    assert_eq!(clicks.get(), 1);
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some(text(0).as_str())
    );
}

#[test]
fn trimming_the_first_blocks_keeps_the_rest_of_the_selection() {
    TextSystem::bundled_only().install();
    let first = RwSignal::new(0u32);
    let bound = first.clone();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        let keys = bound.clone();
        let rows = bound.clone();
        selection_scope(
            move || (keys.get()..6).collect(),
            |key: &u32| text(*key),
            move || {
                let rows = rows.clone();
                smudge_core::element::for_each(
                    move || (rows.get()..6).collect::<Vec<u32>>(),
                    |key| *key,
                    |key| label(text(key)).height(px(ROW)).selectable(key),
                )
                .column()
            },
        )
    });
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();

    harness.button_down(on_row(1, 1.0));
    harness.move_to(on_row(3, 390.0));
    harness.button_up(on_row(3, 390.0));
    harness.frame();
    // The two oldest lines go, the start's among them.
    first.set(2);
    harness.frame();

    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some(format!("{}\n{}", text(2), text(3)).as_str()),
    );
}

#[test]
fn a_block_mounted_again_under_its_key_keeps_its_highlight() {
    TextSystem::bundled_only().install();
    let streaming = RwSignal::new(true);
    let bound = streaming.clone();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        let first = bound.clone();
        let second = bound.clone();
        selection_scope(
            || (0..2u32).collect(),
            |key: &u32| text(*key),
            move || {
                let first = first.clone();
                let second = second.clone();
                column()
                    .child(
                        // The replacement's slot comes first, so it mounts its
                        // block before the old block's cleanup runs.
                        show(
                            move || !second.get(),
                            || label(text(0)).height(px(ROW)).selectable(0u32),
                        )
                        .column(),
                    )
                    .child(
                        show(
                            move || first.get(),
                            || label(text(0)).height(px(ROW)).selectable(0u32),
                        )
                        .column(),
                    )
                    .child(label(text(1)).height(px(ROW)).selectable(1u32))
            },
        )
    });
    harness.frame();
    // The finished block replaces the streaming one under the same key.
    streaming.set(false);
    harness.frame();
    let unselected = harness.pixel(4, (ROW / 2.0) as u32);

    harness.button_down(on_row(0, 1.0));
    harness.move_to(on_row(1, 390.0));
    harness.button_up(on_row(1, 390.0));
    harness.frame();

    assert_ne!(
        harness.pixel(4, (ROW / 2.0) as u32),
        unselected,
        "the block that replaced the old one under its key is highlighted"
    );
    harness.assert_matches_full_repaint();
}

#[test]
fn a_truncated_block_paints_its_highlight_inside_itself() {
    TextSystem::bundled_only().install();
    let long = "a long line ".repeat(20);
    let shown = long.clone();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        let shown = shown.clone();
        let read = shown.clone();
        selection_scope(
            || (0..2u32).collect(),
            move |key: &u32| if *key == 0 { read.clone() } else { text(*key) },
            move || {
                column()
                    .child(
                        label(shown.clone())
                            .max_lines(Some(1))
                            .height(px(ROW))
                            .selectable(0u32),
                    )
                    .child(column().height(px(ROW)))
                    .child(label(text(1)).height(px(ROW)).selectable(1u32))
            },
        )
    });
    harness.frame();
    let gap = (300u32, (ROW * 1.5) as u32);
    let before = harness.pixel(gap.0, gap.1);

    harness.button_down(on_row(0, 1.0));
    harness.move_to(on_row(2, 390.0));
    harness.button_up(on_row(2, 390.0));
    harness.frame();

    assert_eq!(
        harness.pixel(gap.0, gap.1),
        before,
        "the hidden lines of the truncated block painted no highlight below it"
    );
}

#[test]
fn a_line_appended_during_an_upward_drag_keeps_the_drag_on_its_own_end() {
    TextSystem::bundled_only().install();
    let count = RwSignal::new(5u32);
    let bound = count.clone();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        let keys = bound.clone();
        let rows = bound.clone();
        selection_scope(
            move || (0..keys.get()).collect(),
            |key: &u32| text(*key),
            move || {
                let rows = rows.clone();
                smudge_core::element::for_each(
                    move || (0..rows.get()).collect::<Vec<u32>>(),
                    |key| *key,
                    |key| label(text(key)).height(px(ROW)).selectable(key),
                )
                .column()
            },
        )
    });
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();

    harness.button_down(on_row(3, 390.0));
    harness.move_to(on_row(1, 1.0));
    // A line arrives at the end of the log while the drag is held.
    count.set(6);
    harness.frame();
    harness.move_to(on_row(2, 1.0));
    harness.button_up(on_row(2, 1.0));
    harness.frame();

    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some(format!("{}\n{}", text(2), text(3)).as_str()),
        "the drag kept the press point and moved its own end"
    );
}

/// Presses `key` with Shift, and with the word modifier of this platform
/// when `word` is set.
fn shift(harness: &mut Harness, key: Key, word: bool) {
    let mut modifiers = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    if word {
        if cfg!(target_os = "macos") {
            modifiers.alt = true;
        } else {
            modifiers.control = true;
        }
    }
    harness.press_key_with(key, modifiers);
    harness.frame();
}

#[test]
fn shift_and_the_arrows_extend_a_selection_across_a_block_edge() {
    let (mut harness, mut clipboard) = column_of(4);

    // A click at the end of the second block puts both ends there.
    harness.click(on_row(1, 390.0));
    harness.frame();
    shift(&mut harness, Key::ArrowRight, false);
    for _ in 0..4 {
        shift(&mut harness, Key::ArrowRight, false);
    }
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("\nline"),
        "the first step crossed into the next block, the rest took characters"
    );

    shift(&mut harness, Key::ArrowRight, true);
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("\nline "),
        "a word step went on to the next word's start"
    );
}

#[test]
fn shift_and_down_takes_the_rest_of_a_block_and_crosses_lines() {
    let (mut harness, mut clipboard) = column_of(4);

    harness.click(on_row(1, 1.0));
    harness.frame();
    // The first step down reaches the end of the block's last line, the
    // second crosses into the next block, and End takes its line.
    shift(&mut harness, Key::ArrowDown, false);
    shift(&mut harness, Key::ArrowDown, false);
    shift(&mut harness, Key::End, false);

    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some(format!("{}\n{}", text(1), text(2)).as_str()),
    );
}

#[test]
fn escape_clears_and_the_arrows_without_a_selection_select_nothing() {
    let (mut harness, mut clipboard) = column_of(3);

    harness.button_down(on_row(0, 1.0));
    harness.button_up(on_row(1, 390.0));
    harness.frame();
    harness.press_key(Key::Escape);
    harness.frame();
    clipboard.set(String::from("before"));
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("before"),
        "escape cleared the selection"
    );

    shift(&mut harness, Key::ArrowDown, false);
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("before"),
        "with no selection the arrows select nothing"
    );
}

#[test]
fn select_all_copies_the_blocks_a_virtual_list_has_not_mounted() {
    TextSystem::bundled_only().install();
    let items: Rc<[u32]> = (0..200).collect();
    let keys = Rc::clone(&items);
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        let items = Rc::clone(&items);
        let keys = Rc::clone(&keys);
        selection_scope(
            move || Rc::clone(&keys),
            |key: &u32| text(*key),
            move || {
                let items = Rc::clone(&items);
                virtual_list_keyed(
                    move || Rc::clone(&items),
                    |key| *key,
                    ROW,
                    |key| label(text(*key)).height(px(ROW)).selectable(*key),
                )
                .height(px(10.0 * ROW))
            },
        )
    });
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    harness.settle();

    harness.click(on_row(0, 1.0));
    harness.press_key_with(Key::Character(String::from("a")), command());
    harness.frame();

    let copied = copy(&mut harness, &mut clipboard).unwrap_or_default();
    assert_eq!(copied.lines().count(), 200, "every block, mounted or not");
    assert!(copied.ends_with(&text(199)));
}

#[test]
fn a_keyboard_extension_past_a_view_s_edge_scrolls_it() {
    TextSystem::bundled_only().install();
    let offset = RwSignal::new(0.0f32);
    let bound = offset.clone();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        let bound = bound.clone();
        selection_scope(
            || (0..40u32).collect(),
            |key: &u32| text(*key),
            move || {
                scroll(column().children(
                    (0..40u32).map(|key| label(text(key)).height(px(ROW)).selectable(key)),
                ))
                .offset(bound.clone())
                .height(px(5.0 * ROW))
            },
        )
    });
    harness.frame();
    harness.settle();

    harness.click(on_row(0, 1.0));
    harness.frame();
    // Two steps per block: to the end of its line, then into the next.
    for _ in 0..20 {
        shift(&mut harness, Key::ArrowDown, false);
    }
    harness.settle();

    // The tenth block's caret ends at its bottom edge, and the view moved
    // only as far as it takes to show that edge.
    let caret_bottom = 10.0 * ROW + 18.634;
    assert!(
        (offset.get() - (caret_bottom - 5.0 * ROW)).abs() < 6.0,
        "the view moved just far enough to show the moving end, offset {}",
        offset.get()
    );
    harness.assert_matches_full_repaint();
}

/// Builds a scope over `texts`, one label per key, each `width` pixels wide
/// so long texts wrap, with a memory clipboard installed.
fn blocks_of(texts: &'static [&'static str], width: f32) -> (Harness, MemoryClipboard) {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        selection_scope(
            move || (0..texts.len() as u32).collect(),
            move |key: &u32| String::from(texts[*key as usize]),
            move || {
                column().children(
                    (0..texts.len() as u32)
                        .map(|key| label(texts[key as usize]).width(px(width)).selectable(key)),
                )
            },
        )
    });
    let clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    (harness, clipboard)
}

#[test]
fn end_home_and_down_keep_to_the_lines_of_a_wrapped_block() {
    static TEXTS: &[&str] = &["aaaa bbbb cccc dddd eeee", "next"];
    let (mut harness, mut clipboard) = blocks_of(TEXTS, 60.0);

    harness.click(Point { x: 1.0, y: 8.0 });
    harness.frame();
    shift(&mut harness, Key::End, false);
    let first_line = copy(&mut harness, &mut clipboard).unwrap_or_default();
    assert!(
        first_line.starts_with("aaaa") && !first_line.contains("bbbb"),
        "End took the first visual line alone: {first_line:?}"
    );

    shift(&mut harness, Key::Home, false);
    clipboard.set(String::from("collapsed"));
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("collapsed"),
        "Home went back to the start of that same line"
    );

    shift(&mut harness, Key::End, false);
    shift(&mut harness, Key::ArrowDown, false);
    let two_lines = copy(&mut harness, &mut clipboard).unwrap_or_default();
    assert!(
        two_lines.contains("bbbb") && !two_lines.contains("cccc"),
        "Down from the first line's end reached the second line: {two_lines:?}"
    );
}

#[test]
fn left_through_a_right_to_left_block_crosses_into_the_block_after_it() {
    static TEXTS: &[&str] = &["abc", "\u{5d0}\u{5d1}\u{5d2}", "xyz"];
    let (mut harness, mut clipboard) = blocks_of(TEXTS, 300.0);

    harness.click(Point { x: 290.0, y: 8.0 });
    harness.frame();
    // Into the right-to-left block, through its three letters, which Left
    // walks forward, and on into the block after it.
    shift(&mut harness, Key::ArrowRight, false);
    for _ in 0..4 {
        shift(&mut harness, Key::ArrowLeft, false);
    }

    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("\n\u{5d0}\u{5d1}\u{5d2}\n"),
    );
}

#[test]
fn crossing_back_to_where_the_selection_began_selects_nothing() {
    let (mut harness, mut clipboard) = column_of(3);

    harness.click(on_row(0, 390.0));
    harness.frame();
    shift(&mut harness, Key::ArrowRight, false);
    shift(&mut harness, Key::ArrowLeft, false);
    clipboard.set(String::from("kept"));

    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("kept"),
        "the copy did not overwrite the clipboard with nothing"
    );
}

#[test]
fn shift_and_ctrl_with_home_or_end_reach_the_whole_scope_s_ends() {
    let (mut harness, mut clipboard) = column_of(4);

    harness.click(on_row(1, 1.0));
    harness.frame();
    let ends = Modifiers {
        shift: true,
        control: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::End, ends);
    harness.frame();
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some(format!("{}\n{}\n{}", text(1), text(2), text(3)).as_str()),
    );
    harness.press_key_with(Key::Home, ends);
    harness.frame();
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some(format!("{}\n", text(0)).as_str()),
        "the moving end went to the scope's start, before the press point at the second block's start"
    );
}

#[test]
fn the_keyboard_extends_a_selection_through_rich_text() {
    let (mut harness, mut clipboard) = paragraphs(RwSignal::new(0));

    harness.click(on_row(0, 390.0));
    harness.frame();
    shift(&mut harness, Key::ArrowRight, false);
    shift(&mut harness, Key::ArrowRight, true);

    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("\nline "),
        "a word step went on to the next word's start"
    );
}

#[test]
fn left_runs_through_a_wrapped_right_to_left_block_into_the_next() {
    static TEXTS: &[&str] = &[
        "abc",
        "\u{5d0}\u{5d1}\u{5d2}\u{5d3} \u{5d4}\u{5d5}\u{5d6}\u{5d7} \u{5d8}\u{5d9}\u{5da}\u{5db}",
        "xyz",
    ];
    let (mut harness, mut clipboard) = blocks_of(TEXTS, 40.0);

    // The end of the first block, then into the wrapped block.
    harness.click(Point { x: 39.0, y: 8.0 });
    harness.frame();
    shift(&mut harness, Key::ArrowRight, false);
    let whole = format!("\n{}\n", TEXTS[1]);
    let mut reached = false;
    for _ in 0..40 {
        shift(&mut harness, Key::ArrowLeft, false);
        if copy(&mut harness, &mut clipboard).as_deref() == Some(whole.as_str()) {
            reached = true;
            break;
        }
    }
    assert!(
        reached,
        "Left ran through every line of the block into the next"
    );
}

#[test]
fn a_word_step_back_from_a_block_s_end_stops_at_a_one_letter_word() {
    static TEXTS: &[&str] = &["a b", "xyz"];
    let (mut harness, mut clipboard) = blocks_of(TEXTS, 300.0);

    // The start of the second block, then back across into the first.
    harness.click(Point { x: 1.0, y: 26.0 });
    harness.frame();
    shift(&mut harness, Key::ArrowLeft, false);
    shift(&mut harness, Key::ArrowLeft, true);

    assert_eq!(copy(&mut harness, &mut clipboard).as_deref(), Some("b\n"));
}

/// A selectable block of `text(key)` with `padding` around its text: a
/// rich text paragraph when `rich` is set, a label otherwise.
fn padded_block(key: u32, rich: bool, padding: Size) -> AnyElement {
    if rich {
        rich_text(Rc::from([Span::new(text(key), SpanStyle::default())]))
            .padding_xy(padding)
            .selectable(key)
            .into_any()
    } else {
        label(text(key))
            .padding_xy(padding)
            .selectable(key)
            .into_any()
    }
}

#[test]
fn a_drag_over_a_padded_block_selects_the_text_drawn_under_it() {
    for rich in [false, true] {
        TextSystem::bundled_only().install();
        let mut harness = Harness::new(400.0, 120.0, 1.0, move || {
            selection_scope(
                || Rc::from([0_u32]),
                |key: &u32| text(*key),
                move || {
                    column().child(padded_block(
                        0,
                        rich,
                        Size {
                            width: 40.0,
                            height: 20.0,
                        },
                    ))
                },
            )
        });
        let mut clipboard = MemoryClipboard::default();
        harness.app().set_clipboard(Box::new(clipboard.clone()));
        harness.frame();

        let ink = harness.ink_bounds().expect("the block draws its text");
        let middle = (ink.y0 + ink.y1) / 2.0;
        // Just above the last glyph's ink, inside the line, where only the
        // selection paints.
        let above_end = (ink.x1 as u32 - 2, ink.y0 as u32 - 1);
        let clear = harness.pixel(above_end.0, above_end.1);
        harness.button_down(Point {
            x: ink.x0,
            y: middle,
        });
        harness.move_to(Point {
            x: ink.x1,
            y: middle,
        });
        harness.button_up(Point {
            x: ink.x1,
            y: middle,
        });
        harness.frame();

        assert_eq!(
            copy(&mut harness, &mut clipboard),
            Some(text(0)),
            "a drag from the first drawn glyph to the last selects the whole \
             text of the {} block",
            if rich { "rich" } else { "label" }
        );
        let highlighted = harness.ink_bounds().expect("the selection is drawn");
        // A pixel of slack for the antialiased edge of the highlight.
        assert!(
            highlighted.x0 >= 39.0 && highlighted.y0 >= 19.0,
            "the selection is drawn inside the padding, at {highlighted:?}"
        );
        assert_ne!(
            harness.pixel(above_end.0, above_end.1),
            clear,
            "the selection is drawn under the text it selected"
        );
    }
}

#[test]
fn the_keyboard_reveals_the_moving_end_below_the_padding_of_a_block_out_of_view() {
    for rich in [false, true] {
        TextSystem::bundled_only().install();
        let offset = RwSignal::new(0.0_f32);
        let read = offset.clone();
        let mut harness = Harness::new(400.0, 100.0, 1.0, move || {
            let offset = offset.clone();
            selection_scope(
                || Rc::from([0_u32, 1]),
                |key: &u32| text(*key),
                move || {
                    scroll(
                        column()
                            .child(label(text(0)).height(px(120.0)).selectable(0_u32))
                            .child(padded_block(
                                1,
                                rich,
                                Size {
                                    width: 0.0,
                                    height: 150.0,
                                },
                            )),
                    )
                    .offset(offset.clone())
                    .height(px(100.0))
                },
            )
        });
        harness.frame();

        // The second block starts below the view, so it has never painted.
        harness.click(Point { x: 390.0, y: 9.0 });
        harness.frame();
        shift(&mut harness, Key::ArrowRight, false);
        harness.frame();
        harness.frame();

        // The end moved to the start of the second block's text, 150 pixels
        // into the block, which starts at 120: from 270 to about 288 in the
        // content, past the bottom of the 100 pixel view.
        assert!(
            read.get() >= 180.0,
            "the view scrolled to the caret below the padding of the {} \
             block, to {}",
            if rich { "rich" } else { "label" },
            read.get()
        );
    }
}

#[test]
fn a_list_that_fills_a_scope_scrolls_inside_the_scope_s_height() {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(400.0, 300.0, 1.0, || {
        selection_scope(
            || (0..1_000_u32).collect(),
            |key: &u32| text(*key),
            || {
                virtual_list_keyed(
                    || (0..1_000_u32).collect(),
                    |key| *key,
                    ROW,
                    |key| label(text(*key)).height(px(ROW)).selectable(*key),
                )
                .grow(1.0)
            },
        )
        .height(px(300.0))
    });
    harness.frame();
    harness.settle();
    let mut mounted = 0;
    harness.app().visit_nodes(|_, name, _| {
        if name.ends_with("Label") {
            mounted += 1;
        }
    });
    assert!(
        mounted < 100,
        "the list grew to its content and mounted {mounted} of its 1,000 rows"
    );
}

/// Builds a scope over one rich text block that shows `shown`, with a
/// memory clipboard installed.
fn shown_in_one_block(shown: RwSignal<String>) -> (Harness, MemoryClipboard) {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        let read = shown.clone();
        let built = shown.clone();
        selection_scope(
            || Rc::from([0u32]),
            move |_: &u32| read.get(),
            move || {
                let built = built.clone();
                column().child(
                    rich_text(move || Rc::from([Span::new(built.get(), SpanStyle::default())]))
                        .height(px(ROW))
                        .selectable(0u32),
                )
            },
        )
    });
    let clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    (harness, clipboard)
}

#[test]
fn a_keyboard_selection_contracts_after_its_block_s_text_shrinks() {
    let shown = RwSignal::new(String::from("abcdef"));
    let (mut harness, mut clipboard) = shown_in_one_block(shown.clone());

    harness.click(on_row(0, 1.0));
    harness.frame();
    shift(&mut harness, Key::End, false);
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("abcdef")
    );

    shown.set(String::from("abc"));
    harness.frame();
    shift(&mut harness, Key::ArrowLeft, false);
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("ab"),
        "the step left went from the end of the shorter text"
    );
}

#[test]
fn an_anchor_past_a_shrunk_text_moves_to_its_end() {
    let shown = RwSignal::new(String::from("abcdefgh"));
    let (mut harness, mut clipboard) = shown_in_one_block(shown.clone());

    harness.click(on_row(0, 390.0));
    harness.frame();
    shift(&mut harness, Key::ArrowLeft, false);
    assert_eq!(copy(&mut harness, &mut clipboard).as_deref(), Some("h"));

    shown.set(String::from("abcdef"));
    harness.frame();
    shift(&mut harness, Key::ArrowLeft, false);
    assert_eq!(copy(&mut harness, &mut clipboard).as_deref(), Some("f"));
    shift(&mut harness, Key::ArrowRight, false);
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("f"),
        "the step back to the anchor left nothing selected, so copy kept the clipboard"
    );

    shown.set(String::from("abcdefzz"));
    harness.frame();
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("f"),
        "text that arrives after the anchor is not selected"
    );
}

#[test]
fn a_whole_scope_move_after_the_text_shrinks_keeps_the_anchor_inside_it() {
    let shown = RwSignal::new(String::from("abcdefgh"));
    let (mut harness, mut clipboard) = shown_in_one_block(shown.clone());

    harness.click(on_row(0, 390.0));
    harness.frame();
    shown.set(String::from("abcdef"));
    harness.frame();
    harness.press_key_with(
        Key::Home,
        Modifiers {
            shift: true,
            control: !cfg!(target_os = "macos"),
            meta: cfg!(target_os = "macos"),
            ..Modifiers::default()
        },
    );
    harness.frame();
    shown.set(String::from("abcdefZ"));
    harness.frame();
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("abcdef"),
        "the anchor stayed at the end of the shorter text"
    );
}

#[test]
fn a_step_that_cannot_move_after_the_text_shrinks_clears_the_highlight() {
    let shown = RwSignal::new(String::from("abcdefg"));
    let (mut harness, _) = shown_in_one_block(shown.clone());
    harness.click(on_row(0, 390.0));
    harness.frame();
    shift(&mut harness, Key::ArrowLeft, false);
    shown.set(String::from("abcdef"));
    harness.frame();
    shift(&mut harness, Key::ArrowRight, false);
    shown.set(String::from("abcdefZ"));
    harness.frame();

    let unselected = RwSignal::new(String::from("abcdefg"));
    let (mut expected, _) = shown_in_one_block(unselected.clone());
    expected.click(on_row(0, 390.0));
    expected.frame();
    unselected.set(String::from("abcdefZ"));
    expected.frame();
    harness.assert_matches(&expected);
}

#[test]
fn copying_ends_that_meet_at_a_block_s_end_keeps_the_clipboard() {
    TextSystem::bundled_only().install();
    let keys: RwSignal<Rc<[u32]>> = RwSignal::new(Rc::from([0u32, 1]));
    let read = keys.clone();
    let mut harness = Harness::new(400.0, 300.0, 1.0, move || {
        let read = read.clone();
        selection_scope(
            move || read.get(),
            |key: &u32| text(*key),
            move || {
                column()
                    .children([0u32, 1].map(|key| label(text(key)).height(px(ROW)).selectable(key)))
            },
        )
    });
    let mut clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();

    harness.click(on_row(0, 390.0));
    harness.frame();
    shift(&mut harness, Key::ArrowRight, false);
    keys.set(Rc::from([0u32]));
    harness.frame();
    clipboard.set(String::from("kept"));
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("kept"),
        "the end carried to the end of the first block selects nothing there"
    );
}

/// Each label's text and the part of the selection it reports, top to
/// bottom.
fn selected_parts(harness: &mut Harness) -> Vec<(String, Option<(usize, usize)>)> {
    harness
        .app()
        .semantics_nodes()
        .into_iter()
        .filter(|node| node.role == smudge_core::semantics::Role::Label)
        .map(|node| {
            let text = node.value.unwrap_or_default();
            let part = node
                .text_selection
                .map(|selection| (selection.anchor.byte, selection.focus.byte));
            (text, part)
        })
        .collect()
}

#[test]
fn each_block_reports_its_part_of_the_selection_to_a_reader() {
    let (mut harness, _) = column_of(4);
    harness.button_down(on_row(1, 1.0));
    harness.move_to(on_row(2, 40.0));
    harness.button_up(on_row(2, 40.0));
    harness.frame();

    let parts = selected_parts(&mut harness);
    assert_eq!(
        parts[0].1, None,
        "the block above the selection has no part of it"
    );
    assert_eq!(
        parts[1].1,
        Some((0, text(1).len())),
        "the first block is selected whole"
    );
    let (start, end) = parts[2]
        .1
        .expect("the second block holds the selection's end");
    assert_eq!(start, 0);
    assert!(
        end > 0 && end < text(2).len(),
        "the selection ends inside it: {end}"
    );
    assert_eq!(parts[3].1, None);

    harness.app().take_a11y_changes();
    harness.click(on_row(3, 390.0));
    harness.frame();
    let changes = harness.app().take_a11y_changes();
    assert!(
        changes.reset || changes.changed.len() >= 2,
        "the blocks that lose the selection tell a reader"
    );
    assert!(
        selected_parts(&mut harness)
            .iter()
            .all(|(_, part)| part.is_none())
    );
}

#[test]
fn a_selection_that_starts_past_a_block_s_end_leaves_that_block_out() {
    let (mut harness, _) = column_of(4);
    harness.button_down(on_row(1, 390.0));
    harness.move_to(on_row(2, 40.0));
    harness.button_up(on_row(2, 40.0));
    harness.frame();
    let parts = selected_parts(&mut harness);
    assert_eq!(
        parts[1].1, None,
        "the selection holds none of the first block"
    );
    assert!(parts[2].1.is_some());
}
