//! Selection gestures across pressable content and editable descendants.

use std::cell::Cell;
use std::rc::Rc;

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::element::{Element, IntoElement};
use smudge_core::geometry::{Color, Point};
use smudge_core::input::{Key, Modifiers};
use smudge_core::reactive::RwSignal;
use smudge_core::style::px;
use smudge_core::widget::{Panel, panel};
use smudge_core::window::Cursor;
use smudge_test::Harness;
use smudge_text::{SelectableExt, TextSystem, label, selection_scope, text_area, text_input};

const ROW: f32 = 30.0;
const FIRST: Point = Point { x: 0.1, y: 10.0 };
const SECOND: Point = Point { x: 290.0, y: 40.0 };

fn text(key: &u32) -> String {
    ["First", "Second"][*key as usize].to_owned()
}

fn scene(build: impl FnOnce() -> Element<Panel> + 'static) -> (Harness, MemoryClipboard) {
    TextSystem::bundled_only().install();
    let mut harness = Harness::new(300.0, 150.0, 1.0, move || panel().column().child(build()));
    let clipboard = MemoryClipboard::default();
    harness.app().set_clipboard(Box::new(clipboard.clone()));
    harness.frame();
    (harness, clipboard)
}

fn copy(harness: &mut Harness, clipboard: &mut MemoryClipboard) -> Option<String> {
    harness.frame();
    harness.press_key_with(
        Key::Character("c".into()),
        Modifiers {
            control: !cfg!(target_os = "macos"),
            meta: cfg!(target_os = "macos"),
            ..Modifiers::default()
        },
    );
    clipboard.get()
}

fn select(harness: &mut Harness) {
    harness.button_down(FIRST);
    harness.move_to(SECOND);
    harness.button_up(SECOND);
}

#[test]
fn a_hover_style_does_not_stop_a_double_click_from_selecting_a_word() {
    let (mut harness, mut clipboard) = scene(|| {
        selection_scope(
            || Rc::from([0u32]),
            text,
            || {
                panel()
                    .column()
                    .hover(|p| p.background(Color::BLACK))
                    .child(label(text(&0)).height(px(ROW)).selectable(0u32))
            },
        )
    });
    harness.click(FIRST);
    harness.click(FIRST);
    assert_eq!(copy(&mut harness, &mut clipboard).as_deref(), Some("First"));
}

#[test]
fn a_pressable_gap_anchors_the_selection_to_the_nearest_block() {
    let (mut harness, mut clipboard) = scene(|| {
        selection_scope(
            || Rc::from([0, 1]),
            text,
            || {
                panel()
                    .column()
                    .child(label(text(&0)).height(px(ROW)).selectable(0u32))
                    .child(panel().height(px(ROW)).on_press(|| {}))
                    .child(label(text(&1)).height(px(ROW)).selectable(1u32))
            },
        )
    });
    harness.button_down(Point { x: 0.1, y: 33.0 });
    let end = Point { x: 290.0, y: 70.0 };
    harness.move_to(end);
    harness.button_up(end);
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("First\nSecond")
    );
}

fn editor_copy(use_area: bool) {
    let (mut harness, mut clipboard) = scene(move || {
        selection_scope(
            || Rc::from([0, 1]),
            text,
            move || {
                let value = RwSignal::new("Editor".to_owned());
                let field = if use_area {
                    text_area(value).height(px(ROW)).into_any()
                } else {
                    text_input(value).height(px(ROW)).into_any()
                };
                panel()
                    .column()
                    .child(label(text(&0)).height(px(ROW)).selectable(0u32))
                    .child(label(text(&1)).height(px(ROW)).selectable(1u32))
                    .child(field)
            },
        )
    });
    select(&mut harness);
    let first = Point { x: 1.0, y: 70.0 };
    let end = Point { x: 280.0, y: 70.0 };
    harness.button_down(first);
    harness.move_to(end);
    harness.button_up(end);
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("Editor")
    );
    harness.advance(std::time::Duration::from_millis(900));
    harness.click(first);
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("First\nSecond")
    );
}

#[test]
fn text_input_drag_keeps_editor_copy_and_an_empty_selection_falls_back() {
    editor_copy(false);
}

#[test]
fn text_area_drag_keeps_editor_copy_and_an_empty_selection_falls_back() {
    editor_copy(true);
}

#[test]
fn a_plain_pressable_row_clicks_below_slop_but_a_drag_selects_without_clicking() {
    let presses = Rc::new(Cell::new(0));
    let row_presses = presses.clone();
    let (mut harness, mut clipboard) = scene(move || {
        selection_scope(
            || Rc::from([0, 1]),
            text,
            move || {
                let row_presses = row_presses.clone();
                panel()
                    .column()
                    .child(
                        panel()
                            .column()
                            .on_press(move || row_presses.set(row_presses.get() + 1))
                            .child(label(text(&0)).height(px(ROW)).selectable(0u32)),
                    )
                    .child(label(text(&1)).height(px(ROW)).selectable(1u32))
            },
        )
    });
    clipboard.set("before".to_owned());
    harness.button_down(FIRST);
    let jitter = Point {
        x: FIRST.x + 3.0,
        y: FIRST.y,
    };
    harness.move_to(jitter);
    harness.button_up(jitter);
    assert_eq!(presses.get(), 1);
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("before")
    );

    harness.button_down(FIRST);
    harness.move_to(SECOND);
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("First\nSecond")
    );
    harness.move_to(FIRST);
    harness.button_up(FIRST);
    assert_eq!(presses.get(), 1);
}

#[test]
fn a_gap_next_to_a_nested_scope_anchors_only_to_the_outer_scopes_blocks() {
    let (mut harness, mut clipboard) = scene(|| {
        selection_scope(
            || Rc::from([0, 1]),
            text,
            || {
                panel()
                    .column()
                    .child(label(text(&0)).height(px(ROW)).selectable(0u32))
                    .child(panel().height(px(ROW)).on_press(|| {}))
                    .child(selection_scope(
                        || Rc::from([0u32]),
                        |_| "Nested".to_owned(),
                        || {
                            label("Nested")
                                .height(px(ROW))
                                .selectable(0u32)
                                .on_press(|| {})
                        },
                    ))
                    .child(label(text(&1)).height(px(ROW)).selectable(1u32))
            },
        )
    });
    let outer_end = Point { x: 290.0, y: 100.0 };
    harness.button_down(Point { x: 0.1, y: 58.0 });
    harness.move_to(outer_end);
    harness.button_up(outer_end);
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("First\nSecond")
    );

    clipboard.set("before".to_owned());
    harness.button_down(Point { x: 0.1, y: 70.0 });
    harness.move_to(Point { x: 290.0, y: 70.0 });
    harness.move_to(outer_end);
    harness.button_up(outer_end);
    assert_eq!(
        copy(&mut harness, &mut clipboard).as_deref(),
        Some("Nested")
    );
}

#[test]
fn the_pointer_shows_the_text_cursor_over_a_scope_but_not_its_buttons() {
    let (mut harness, _) = scene(|| {
        selection_scope(
            || Rc::from([0u32]),
            text,
            || {
                panel()
                    .column()
                    .child(label("First").height(px(ROW)).selectable(0u32))
                    .child(
                        panel()
                            .width(px(80.0))
                            .height(px(ROW))
                            .cursor(Cursor::Pointer)
                            .on_press(|| {}),
                    )
            },
        )
    });

    harness.move_to(FIRST);
    harness.frame();
    assert_eq!(harness.app().cursor(), Cursor::Text, "over the text");

    harness.move_to(Point {
        x: 10.0,
        y: ROW + 10.0,
    });
    harness.frame();
    assert_eq!(
        harness.app().cursor(),
        Cursor::Pointer,
        "a button keeps its own cursor"
    );
}

#[test]
fn keyboard_selection_reveals_off_window_rows_in_a_custom_list() {
    use smudge_core::element::for_each;
    use smudge_core::geometry::Rect;
    use smudge_core::reactive::prelude::*;
    use smudge_core::style::Overflow;
    use smudge_text::selection_scope_revealing;

    const COUNT: u32 = 36;
    let first = RwSignal::new(0u32);
    let offset = RwSignal::new(0.0f32);
    let mount_log = Rc::new(std::cell::RefCell::new(Vec::new()));
    let traced = Rc::clone(&mount_log);
    let following = RwSignal::new(true);
    let follows = following.clone();
    let mut harness = Harness::new(260.0, 90.0, 1.0, move || {
        let mount = first.clone();
        let scroll = offset.clone();
        selection_scope_revealing(
            || (0..COUNT).collect::<Vec<_>>().into(),
            |key: &u32| format!("Custom row {key:02}"),
            move |key: &u32| {
                traced.borrow_mut().push(*key);
                let at = (*key).min(COUNT - 3);
                mount.set(at);
                scroll.set(ROW * at as f32);
                true
            },
            Some(follows),
            move || {
                let before = first.clone();
                let active = first.clone();
                let after = first.clone();
                let read = offset.clone();
                let write = offset.clone();
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .height(px(90.0))
                    .scroll_offset(move || Point {
                        x: 0.0,
                        y: read.get(),
                    })
                    .on_reveal(move |point| write.set(point.y))
                    .child(
                        panel()
                            .height(move || px(ROW * before.get() as f32))
                            .shrink(0.0),
                    )
                    .child(
                        for_each(
                            move || {
                                let start = active.get();
                                (start..start + 3).collect::<Vec<_>>()
                            },
                            |key| *key,
                            move |key| {
                                panel()
                                    .height(px(ROW))
                                    .shrink(0.0)
                                    .child(label(format!("Custom row {key:02}")).selectable(key))
                            },
                        )
                        .column()
                        .shrink(0.0),
                    )
                    .child(
                        panel()
                            .height(move || px(ROW * (COUNT - 3 - after.get()) as f32))
                            .shrink(0.0),
                    )
            },
        )
    });
    let find = |harness: &mut Harness, text: &str| -> Option<Rect> {
        harness
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.value.as_deref() == Some(text))
            .map(|node| node.bounds)
    };

    harness.settle();
    assert!(find(&mut harness, "Custom row 35").is_none());
    harness.click(Point { x: 6.0, y: 13.0 });
    assert!(harness.app().focused().is_some(), "click focuses the scope");
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    assert!(following.get());
    harness.press_key_with(Key::ArrowRight, shift);
    harness.settle();
    assert!(
        !following.get(),
        "visible keyboard selection interrupts following"
    );
    assert!(
        mount_log.borrow().is_empty(),
        "the visible row did not need a jump"
    );
    for _ in 0..12 {
        if find(&mut harness, "Custom row 03").is_some() {
            break;
        }
        harness.press_key_with(Key::ArrowDown, shift);
        harness.settle();
    }
    let crossed = find(&mut harness, "Custom row 03").unwrap_or_else(|| {
        panic!(
            "Shift+Down mounts the next row, after requests {:?}",
            mount_log.borrow()
        )
    });
    assert!((0.0..90.0).contains(&crossed.y0));

    following.set(true);
    harness.press_key_with(
        Key::Character("a".into()),
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
    );
    harness.settle();
    assert!(
        !following.get(),
        "Select All pauses the live tail without scrolling"
    );
    assert!(find(&mut harness, "Custom row 35").is_none());

    let whole = Modifiers {
        control: true,
        shift: true,
        ..Modifiers::default()
    };
    harness.press_key_with(Key::End, whole);
    harness.settle();
    let last = find(&mut harness, "Custom row 35").expect("the end mounts the last row");
    assert!((0.0..90.0).contains(&last.y0));
    harness.press_key_with(Key::Home, whole);
    harness.settle();
    let first = find(&mut harness, "Custom row 00").expect("the start remounts the first row");
    assert!((0.0..90.0).contains(&first.y0));
}
