//! Selection gestures across pressable content and editable descendants.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::clipboard::{Clipboard, MemoryClipboard};
use smudge_core::element::{Element, IntoElement, RevealOrder};
use smudge_core::geometry::{Color, Point};
use smudge_core::input::{InputEvent, Key, Modifiers, Pointer, PointerButton};
use smudge_core::reactive::RwSignal;
use smudge_core::style::{WritingDirection, px};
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

fn check_select_all_after_tab_wrap(shift: bool) {
    use smudge_core::reactive::prelude::*;
    use smudge_core::style::Overflow;

    let offset = RwSignal::new(Point::default());
    let read = offset.clone();
    let reveal = offset.clone();
    let (mut view, mut clipboard) = scene(move || {
        panel()
            .column()
            .width(px(180.0))
            .height(px(100.0))
            .overflow(Overflow::Scroll)
            .scroll_offset(move || read.get())
            .on_reveal(move |point| reveal.set(point))
            .child(
                selection_scope(
                    || Rc::from([0u32]),
                    text,
                    || label("First").height(px(ROW)).selectable(0u32),
                )
                .height(px(ROW))
                .shrink(0.0),
            )
            .child(panel().height(px(500.0 - ROW)).shrink(0.0))
    });
    view.press_key(Key::Tab);
    view.settle();
    let bounds = |view: &mut Harness| {
        view.app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.value.as_deref() == Some("First"))
            .expect("the selectable label stays mounted while scrolled out of view")
            .bounds
    };
    let visible = bounds(&mut view);
    assert_eq!((visible.y0, visible.y1), (0.0, ROW));
    offset.set(Point { x: 0.0, y: 200.0 });
    view.settle();
    assert!(bounds(&mut view).y1 < 0.0);

    view.press_key_with(
        Key::Tab,
        Modifiers {
            shift,
            ..Default::default()
        },
    );
    view.press_key_with(
        Key::Character("a".into()),
        Modifiers {
            control: !cfg!(target_os = "macos"),
            meta: cfg!(target_os = "macos"),
            ..Default::default()
        },
    );
    assert_eq!(copy(&mut view, &mut clipboard).as_deref(), Some("First"));
    assert_eq!(bounds(&mut view), visible, "first frame");
    view.settle();
    assert_eq!(bounds(&mut view), visible, "after settlement");
    assert_eq!(offset.get().y, 0.0);
}

#[test]
fn select_all_preserves_the_tab_wrap_reveal() {
    check_select_all_after_tab_wrap(false);
}

#[test]
fn select_all_preserves_the_reverse_tab_wrap_reveal() {
    check_select_all_after_tab_wrap(true);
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
fn clicks_that_arrive_late_are_as_far_apart_as_they_were() {
    for (apart, late, selected) in [(100, 700, Some("First")), (500, 0, None)] {
        let (mut harness, mut clipboard) = scene(|| {
            selection_scope(
                || Rc::from([0u32]),
                text,
                || {
                    panel()
                        .column()
                        .child(label(text(&0)).height(px(ROW)).selectable(0u32))
                },
            )
        });
        let begun = harness.app().now();
        for (time, wait) in [(begun, late), (begun + Duration::from_millis(apart), 0)] {
            let button = PointerButton::Primary;
            let pointer = Pointer::MOUSE.with_time(time);
            harness.event(InputEvent::PointerDown {
                position: FIRST,
                button,
                pointer,
            });
            harness.event(InputEvent::PointerUp {
                position: FIRST,
                button,
                pointer,
            });
            harness.advance(Duration::from_millis(wait));
        }
        let copied = copy(&mut harness, &mut clipboard);
        assert_eq!(copied.as_deref(), selected, "{apart} ms apart");
    }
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

#[test]
fn a_run_reveal_uses_the_wrapped_line_after_an_inline_image() {
    use smudge_core::geometry::Size;
    use smudge_core::image::Image;
    use smudge_core::reactive::prelude::*;
    use smudge_text::{InlineImage, RichText, SelectableExt, Span, rich_text};

    let description = "画像".repeat(40);
    let marker_start = description.len();
    let target = RwSignal::new(Some((1, marker_start)));
    let pending = target.clone();
    let observed = Rc::new(Cell::new(None));
    let observed_in_view = Rc::clone(&observed);
    let (mut view, _) = scene(move || {
        let pixel = Image::from_premultiplied_rgba(1, 1, vec![255; 4]).unwrap();
        let text = rich_text(Rc::from([
            Span::image(
                description,
                InlineImage::new(
                    pixel.clone(),
                    Size {
                        width: 12.0,
                        height: 12.0,
                    },
                ),
            ),
            Span::image(
                "",
                InlineImage::new(
                    pixel,
                    Size {
                        width: 300.0,
                        height: 18.0,
                    },
                ),
            ),
            Span::link("¹⁰", || {}),
            Span::new(" αβ word".repeat(40), Default::default()),
        ]));
        panel()
            .column()
            .child(text.selectable(0).reveal_measured(move || {
                let (_, offset) = pending.get()?;
                let query = RichText::text_run_bounds(move || Some(offset));
                let found = Rc::clone(&observed_in_view);
                Some((RevealOrder::now(), move |text: &RichText, height| {
                    let rect = query(text, height)?;
                    found.set(Some((offset, rect)));
                    Some(rect)
                }))
            }))
    });
    view.settle();
    let paragraph = view
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|node| !node.text_runs.is_empty())
        .unwrap();
    let marker = paragraph
        .text_runs
        .iter()
        .find(|run| run.text == "¹⁰")
        .expect("the marker has its own run");
    assert!(marker.bounds.y0 >= paragraph.bounds.y0 + 18.0);
    let (offset, rect) = observed
        .get()
        .expect("first layout resolved the pending reveal");
    assert_eq!(offset, marker_start);
    assert!((rect.width() - marker.bounds.width()).abs() <= 0.5);
    assert!((rect.y0 + paragraph.bounds.y0 - marker.bounds.y0).abs() <= 0.5);
    let first = marker;
    let wrap = paragraph
        .text_runs
        .iter()
        .find(|run| run.bounds.y0 > first.bounds.y1)
        .unwrap();
    target.set(Some((2, wrap.start)));
    view.settle();
    let (offset, rect) = observed.get().unwrap();
    assert_eq!(offset, wrap.start);
    let top = rect.y0 + paragraph.bounds.y0;
    assert!(
        (top - wrap.bounds.y0).abs() <= 0.5,
        "run at {top} should reveal {:?}",
        wrap.bounds
    );

    for (activation, byte) in [(3, usize::MAX), (4, 1), (5, marker_start - 1)] {
        observed.set(None);
        target.set(Some((activation, byte)));
        view.settle();
        assert!(observed.get().is_none(), "byte {byte} has no painted text");
    }
    target.set(Some((6, marker_start)));
    view.frame();
    drop(view);
    assert_eq!(
        Rc::strong_count(&observed),
        1,
        "unmount releases the reveal callback"
    );
}

#[test]
fn a_mounted_reveal_uses_the_spans_from_its_activation_frame() {
    use smudge_core::reactive::prelude::*;
    use smudge_text::{RichText, SelectableExt, Span, rich_text};
    let expanded = RwSignal::new(false);
    let show = expanded.clone();
    let pending = RwSignal::new(None);
    let target = pending.clone();
    let observed = Rc::new(Cell::new(None));
    let found = observed.clone();
    let (mut view, _) = scene(move || {
        let text = rich_text(move || {
            Rc::from([
                Span::new(
                    if show.get() { "line\n" } else { "line " }.repeat(5),
                    Default::default(),
                ),
                Span::link("¹", || {}),
            ])
        });
        panel().child(text.selectable(0).reveal_measured(move || {
            let byte = target.get()?;
            let query = RichText::text_run_bounds(move || Some(byte));
            let found = Rc::clone(&found);
            Some((RevealOrder::now(), move |text: &RichText, height| {
                let rect = query(text, height)?;
                found.set(Some(rect));
                Some(rect)
            }))
        }))
    });
    expanded.set(true);
    pending.set(Some("line\n".len() * 5));
    view.settle();
    let paragraph = view
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|p| !p.links.is_empty())
        .unwrap();
    let marker = paragraph.text_runs.iter().find(|r| r.text == "¹").unwrap();
    let rect = observed.get().unwrap();
    assert!(
        (rect.y0 + paragraph.bounds.y0 - marker.bounds.y0).abs() < 0.5,
        "resolved {rect:?}, marker {:?}",
        marker.bounds
    );
}

#[test]
fn a_reveal_reads_updated_spans_even_when_the_paragraph_keeps_its_size() {
    use smudge_core::reactive::prelude::*;
    use smudge_text::{RichText, Span, rich_text};
    let wide = RwSignal::new(false);
    let prefix = wide.clone();
    let requested = RwSignal::new(false);
    let trigger = requested.clone();
    let found = Rc::new(Cell::new(None));
    let observed = Rc::clone(&found);
    let (mut view, _) = scene(move || {
        panel().child(
            rich_text(move || {
                Rc::from([
                    Span::new(if prefix.get() { "WWW" } else { "iii" }, Default::default()),
                    Span::link("¹", || {}),
                ])
            })
            .width(px(140.0))
            .reveal_measured(move || {
                let query = RichText::text_run_bounds(move || Some(3));
                let found = Rc::clone(&observed);
                trigger
                    .get()
                    .then_some((RevealOrder::now(), move |text: &RichText, height| {
                        let rect = query(text, height)?;
                        found.set(Some(rect));
                        Some(rect)
                    }))
            }),
        )
    });
    let paragraph = |view: &mut Harness| {
        view.app()
            .semantics_nodes()
            .into_iter()
            .find(|node| !node.links.is_empty())
            .unwrap()
    };
    let before = paragraph(&mut view);
    requested.set(true);
    wide.set(true);
    view.frame();
    let after = paragraph(&mut view);
    assert_eq!(before.bounds, after.bounds);
    let marker = |p: &smudge_core::semantics::SemanticsNode| {
        p.text_runs.iter().find(|r| r.text == "¹").unwrap().bounds
    };
    assert!(marker(&after).x0 > marker(&before).x1);
    assert!((after.bounds.x0 + found.get().unwrap().x0 - marker(&after).x0).abs() < 0.5);
}

#[test]
fn removing_the_requesting_row_releases_its_cancellation_callback() {
    use smudge_core::{element::show, reactive::prelude::*};
    use smudge_text::begin_selection_scope_reveal;

    let visible = RwSignal::new(true);
    let shown = visible.clone();
    let calls = Rc::new(Cell::new(0));
    let weak = Rc::downgrade(&calls);
    let (mut view, _) = scene(move || {
        selection_scope(
            || Rc::from([0u32]),
            text,
            move || {
                let shown = shown.clone();
                let weak = weak.clone();
                panel()
                    .column()
                    .child(show(
                        move || shown.get(),
                        move || {
                            let calls = weak.upgrade().unwrap();
                            let cancel: Rc<dyn Fn()> = Rc::new(move || calls.set(calls.get() + 1));
                            panel()
                                .height(px(ROW))
                                .accessible_label("Jump")
                                .role(smudge_core::semantics::Role::Button)
                                .on_press(move || {
                                    begin_selection_scope_reveal::<u32>(&cancel);
                                })
                        },
                    ))
                    .child(label(text(&0)).height(px(ROW)).selectable(0u32))
            },
        )
    });
    let row = view
        .app()
        .semantics_nodes()
        .into_iter()
        .find(|n| n.label.as_deref() == Some("Jump"))
        .unwrap();
    assert!(view.app().press(row.id));
    visible.set(false);
    view.frame();
    let refs_after_removal = Rc::strong_count(&calls);
    view.click(FIRST);
    assert_eq!((refs_after_removal, calls.get()), (1, 0));
}

#[test]
fn a_late_mounted_caret_keeps_its_order_through_row_paint() {
    use smudge_core::element::show;
    use smudge_core::geometry::Rect;
    use smudge_core::reactive::prelude::*;
    use smudge_core::style::Overflow;
    use smudge_text::{
        Span, rich_text, selectable_rich_text_with_reveal, selection_scope_revealing,
    };

    for kind in ["label", "rich", "explicit"] {
        for jump_last in [true, false] {
            let mount = RwSignal::new(false);
            let visible = mount.clone();
            let jump = RwSignal::new(None);
            let measured = jump.clone();
            let spacer = RwSignal::new(500.0);
            let preceding = spacer.clone();
            let offset = Rc::new(Cell::new(0.0));
            let write = offset.clone();
            let (mut view, mut clipboard) = scene(move || {
                selection_scope_revealing(
                    || Rc::from([0u32, 1]),
                    text,
                    |_| true,
                    None,
                    move || {
                        let write = write.clone();
                        let visible = visible.clone();
                        let measured = measured.clone();
                        let preceding = preceding.clone();
                        panel()
                            .column()
                            .height(px(90.0))
                            .overflow(Overflow::Scroll)
                            .on_reveal(move |p| write.set(p.y))
                            .child(label("First").height(px(ROW)).shrink(0.0).selectable(0u32))
                            .child(
                                panel()
                                    .height(move || px(preceding.get()))
                                    .shrink(0.0)
                                    .reveal_measured(move || {
                                        Some((measured.get()?, |_: &Panel, _| {
                                            Some(Rect::new(0.0, 190.0, 1.0, 200.0))
                                        }))
                                    }),
                            )
                            .child(
                                show(
                                    move || visible.get(),
                                    move || {
                                        let rich = || {
                                            rich_text(Rc::from([Span::new(
                                                "Second",
                                                Default::default(),
                                            )]))
                                        };
                                        let target = match kind {
                                            "label" => label("Second").selectable(1u32).into_any(),
                                            "rich" => rich().selectable(1u32).into_any(),
                                            _ => selectable_rich_text_with_reveal(
                                                rich(),
                                                1u32,
                                                || Some(Rect::new(0.0, 260.0, 1.0, 270.0)),
                                            )
                                            .into_any(),
                                        };
                                        panel().height(px(300.0)).shrink(0.0).child(target)
                                    },
                                )
                                .shrink(0.0),
                            )
                    },
                )
            });
            view.click(FIRST);
            view.settle();
            if !jump_last {
                jump.set(Some(RevealOrder::now()));
            }
            view.press_key_with(
                Key::End,
                Modifiers {
                    control: true,
                    shift: true,
                    ..Modifiers::default()
                },
            );
            if jump_last {
                jump.set(Some(RevealOrder::now()));
            }
            view.settle();
            let before_mount = offset.get();
            mount.set(true);
            view.frame();
            let first_paint = offset.get();
            spacer.set(560.0);
            view.settle();
            if kind != "explicit" && !jump_last {
                assert_eq!(
                    offset.get(),
                    first_paint,
                    "a delivered {kind} caret replayed"
                );
            }
            assert_eq!(
                copy(&mut view, &mut clipboard).as_deref(),
                Some("First\nSecond")
            );
            if kind == "explicit" {
                assert!(
                    offset.get() >= 700.0,
                    "explicit rectangle: {}",
                    offset.get()
                );
            } else if jump_last {
                assert_eq!(before_mount, 140.0);
                assert_eq!(offset.get(), before_mount, "{kind} caret replayed");
            } else {
                assert!(offset.get() > 440.0, "{kind} caret: {}", offset.get());
            }
        }
    }
}

#[test]
fn mounted_carets_use_the_rewrapped_line_before_paint() {
    use smudge_core::geometry::Size;
    use smudge_core::style::Overflow;
    use smudge_text::{Span, rich_text};

    for rich in [false, true] {
        let paragraph = format!("Start {}target.", "word ".repeat(150));
        let source = paragraph.clone();
        let (mut view, mut clipboard) = scene(move || {
            selection_scope(
                || Rc::from([0u32]),
                move |_| source.clone(),
                move || {
                    let text = if rich {
                        rich_text(Rc::from([Span::new(paragraph.clone(), Default::default())]))
                            .selectable(0u32)
                            .shrink(0.0)
                            .into_any()
                    } else {
                        label(paragraph.clone())
                            .selectable(0u32)
                            .shrink(0.0)
                            .into_any()
                    };
                    panel()
                        .column()
                        .height(px(120.0))
                        .overflow(Overflow::Scroll)
                        .on_reveal(|_| {})
                        .child(text)
                },
            )
        });
        view.app().set_viewport(Size::new(750.0, 120.0), 1.0);
        view.settle();
        view.click(FIRST);
        view.settle();
        view.press_key_with(
            Key::End,
            Modifiers {
                control: true,
                shift: true,
                ..Default::default()
            },
        );
        view.app().set_viewport(Size::new(220.0, 120.0), 1.0);
        view.frame();
        let last = view
            .app()
            .semantics_nodes()
            .into_iter()
            .find(|node| {
                node.value
                    .as_deref()
                    .is_some_and(|v| v.starts_with("Start "))
            })
            .unwrap()
            .text_runs
            .last()
            .unwrap()
            .bounds;
        assert!((last.y1 - 120.0).abs() < 1.0, "rich {rich}: {last:?}");
        assert_eq!(
            copy(&mut view, &mut clipboard),
            Some(format!("Start {}target.", "word ".repeat(150)))
        );
    }
}

/// Reveals a caret in a row whose text sits at the far right edge, because it
/// starts there or because it is aligned to the end.
fn check_caret_reveal(rich: bool, remeasure: bool, direction: WritingDirection) {
    use smudge_core::element::show;
    use smudge_core::reactive::prelude::*;
    use smudge_core::style::{Edges, Overflow, TextAlign};
    use smudge_text::{Span, rich_text, selection_scope_revealing};

    let align = match direction {
        WritingDirection::LeftToRight => TextAlign::End,
        WritingDirection::RightToLeft => TextAlign::Start,
    };
    const VIEWPORT: f32 = 160.0;
    let mounted = RwSignal::new(remeasure);
    let visible = mounted.clone();
    let weight = RwSignal::new(400u16);
    let font = weight.clone();
    let offset = Rc::new(Cell::new(0.0));
    let scrolled = offset.clone();
    let (mut view, mut clipboard) = scene(move || {
        selection_scope_revealing(
            || Rc::from([0u32, 1]),
            text,
            move |key| {
                mounted.set(*key == 1);
                true
            },
            None,
            move || {
                let font = font.clone();
                let visible = visible.clone();
                let scrolled = scrolled.clone();
                panel()
                    .column()
                    .width(px(VIEWPORT))
                    .overflow(Overflow::Scroll)
                    .on_reveal(move |point| scrolled.set(point.x))
                    .child(label("First").selectable(0u32))
                    .child(
                        show(
                            move || visible.get(),
                            move || {
                                if rich {
                                    rich_text(Rc::from([Span::new("Second", Default::default())]))
                                        .selectable(1u32)
                                        .into_any()
                                } else {
                                    label("Second").selectable(1u32).into_any()
                                }
                            },
                        )
                        .column()
                        .width(px(600.0))
                        .padding_edges(Edges {
                            left: if remeasure { 200.0 } else { 8.0 },
                            ..Edges::all(8.0)
                        })
                        .font_weight(move || font.get())
                        .text_align(align)
                        .writing_direction(direction),
                    )
            },
        )
    });
    view.settle();
    let target = |view: &mut Harness| {
        view.app()
            .semantics_nodes()
            .into_iter()
            .find(|node| node.text_runs.iter().any(|run| run.text == "Second"))
    };
    let before = target(&mut view);
    assert_eq!(before.is_some(), remeasure);
    if let Some(row) = &before {
        assert!(
            row.bounds.x0 > VIEWPORT,
            "the mounted row starts fully clipped"
        );
    }
    view.click(FIRST);
    view.press_key_with(
        Key::End,
        Modifiers {
            control: true,
            shift: true,
            ..Default::default()
        },
    );
    if remeasure {
        weight.set(700);
    }
    view.settle();
    let row = target(&mut view).expect("the keyboard gesture mounts the second row");
    if let Some(before) = before {
        assert_eq!(row.bounds.width(), before.bounds.width());
        assert_eq!(row.bounds.height(), before.bounds.height());
    }
    let end = row
        .text_runs
        .last()
        .expect("the second row has a text run")
        .bounds
        .x1;
    assert!(
        (0.0..=VIEWPORT).contains(&end),
        "caret at {end}, scroll offset {}",
        offset.get()
    );
    assert!(
        offset.get() > VIEWPORT,
        "offset {}, row {:?}, end {end}",
        offset.get(),
        row.bounds
    );
    assert_eq!(
        copy(&mut view, &mut clipboard).as_deref(),
        Some("First\nSecond")
    );
}

#[test]
fn keyboard_reveals_the_unmounted_rtl_label_caret() {
    check_caret_reveal(false, false, WritingDirection::RightToLeft);
}

#[test]
fn keyboard_reveals_the_unmounted_rtl_rich_text_caret() {
    check_caret_reveal(true, false, WritingDirection::RightToLeft);
}

#[test]
fn keyboard_reveals_the_remeasured_rtl_caret() {
    for rich in [true, false] {
        check_caret_reveal(rich, true, WritingDirection::RightToLeft);
    }
}

#[test]
fn keyboard_reveals_the_caret_of_text_aligned_to_the_end() {
    for rich in [true, false] {
        for remeasure in [true, false] {
            check_caret_reveal(rich, remeasure, WritingDirection::LeftToRight);
        }
    }
}

#[test]
fn a_waiting_caret_preserves_the_newest_live_rectangle_until_its_row_mounts() {
    use smudge_core::element::show;
    use smudge_core::geometry::Rect;
    use smudge_core::reactive::prelude::*;
    use smudge_core::style::Overflow;
    use smudge_text::{SelectionKeys, selection_scope_appending_revealing};

    let (mut peer, _) = scene(panel);
    for case in [
        "accepted",
        "hidden rectangle only",
        "rejected",
        "cancelled",
        "delivered",
        "withdrawn",
        "hidden",
    ] {
        let mounted = RwSignal::new(false);
        let shown = mounted.clone();
        let keys = RwSignal::new(SelectionKeys::new(vec![0u32, 1]));
        let order = keys.clone();
        let scope_hidden = RwSignal::new(false);
        let hide = scope_hidden.clone();
        let live = RwSignal::new(None);
        let read_live = live.clone();
        let hidden = RwSignal::new(None);
        let read_hidden = hidden.clone();
        let offset = RwSignal::new(0.0);
        let write = offset.clone();
        let calls = Rc::new(Cell::new(0));
        let count = calls.clone();
        let (mut view, _) = scene(move || {
            selection_scope_appending_revealing(
                move || order.get(),
                text,
                move |key| {
                    assert_eq!(*key, 1);
                    count.set(count.get() + 1);
                    case != "rejected"
                },
                None,
                move || {
                    let shown = shown.clone();
                    let read = write.clone();
                    let write = write.clone();
                    let live = read_live.clone();
                    let hidden = read_hidden.clone();
                    panel()
                        .column()
                        .height(px(90.0))
                        .overflow(Overflow::Scroll)
                        .scroll_offset(move || Point {
                            x: 0.0,
                            y: read.get(),
                        })
                        .on_reveal(move |p| write.set(p.y))
                        .child(label("First").height(px(ROW)).shrink(0.0).selectable(0u32))
                        .child(
                            panel()
                                .height(px(500.0))
                                .shrink(0.0)
                                .reveal(move || live.get()),
                        )
                        .child(panel().hidden(true).reveal(move || hidden.get()))
                        .child(
                            show(move || shown.get(), || label("Second").selectable(1u32))
                                .shrink(0.0),
                        )
                },
            )
            .hidden(move || hide.get())
        });
        view.click(FIRST);
        view.settle();
        view.press_key_with(
            Key::End,
            Modifiers {
                control: true,
                shift: true,
                ..Default::default()
            },
        );
        view.settle();
        assert_eq!(calls.get(), 1, "{case}");
        match case {
            "cancelled" => view.press_key(Key::Escape),
            "delivered" => mounted.set(true),
            "hidden" => scope_hidden.set(true),
            "withdrawn" => keys.set(SelectionKeys::new(vec![0])),
            _ => {}
        }
        view.settle();
        if case == "delivered" {
            assert!(offset.get() > 440.0);
            mounted.set(false);
            offset.set(0.0);
        }
        scope_hidden.set(false);
        view.settle();
        if case != "hidden rectangle only" {
            live.set(Some(Rect::new(0.0, 190.0, 1.0, 200.0)));
        }
        hidden.set(Some(Rect::new(0.0, 0.0, 1.0, 1.0)));
        peer.frame();
        view.settle();
        let expected = if case == "accepted" { 140.0 } else { 0.0 };
        assert_eq!(offset.get(), expected, "{case} before mount");
        if case == "withdrawn" {
            keys.set(SelectionKeys::new(vec![0, 1]));
        }
        mounted.set(true);
        view.settle();
        if case == "hidden rectangle only" {
            assert!(
                offset.get() > 440.0,
                "the earlier caret should still reveal"
            );
        } else {
            assert_eq!(offset.get(), expected, "{case} after mount");
        }
    }
}

#[test]
fn select_all_in_an_empty_sibling_scope_preserves_a_pending_measured_reveal() {
    use smudge_core::geometry::Rect;
    use smudge_core::reactive::prelude::*;

    let cases: &[(&[&str], Option<&str>)] = &[
        (&[""], None),
        (&["First"], Some("First")),
        (&["", ""], Some("\n")),
    ];
    for &(labels, selected) in cases {
        let request = RwSignal::new(None);
        let pending = request.clone();
        let measured = Rc::new(Cell::new(false));
        let called = measured.clone();
        let (mut view, mut clipboard) = scene(move || {
            panel()
                .column()
                .on_key(|event| {
                    assert!(
                        !event.pressed || !matches!(&event.key, Key::Character(key) if key == "a"),
                        "Select All bubbled past the scope"
                    );
                    smudge_core::input::Handled::No
                })
                .child(smudge_text::selection_scope_revealing(
                    move || (0..labels.len()).collect(),
                    move |key: &usize| labels[*key].to_owned(),
                    |_| false,
                    None,
                    move || {
                        panel().column().children(
                            labels.iter().enumerate().map(|(key, &content)| {
                                label(content).height(px(ROW)).selectable(key)
                            }),
                        )
                    },
                ))
                .child(selection_scope(
                    || Rc::from([1u32]),
                    text,
                    move || {
                        let called = called.clone();
                        let pending = pending.clone();
                        label("Second")
                            .height(px(ROW))
                            .selectable(1u32)
                            .reveal_measured(move || {
                                let called = called.clone();
                                Some((pending.get()?, move |_: &smudge_text::Label, _| {
                                    called.set(true);
                                    Some(Rect::new(0.0, 0.0, 1.0, 1.0))
                                }))
                            })
                    },
                ))
        });
        view.click(FIRST);
        view.settle();
        assert!(view.app().focused().is_some());
        let whole = Modifiers {
            control: true,
            ..Default::default()
        };
        view.press_key_with(Key::Home, whole);
        view.settle();
        request.set(Some(RevealOrder::now()));
        view.press_key_with(
            Key::Character("a".into()),
            Modifiers {
                control: !cfg!(target_os = "macos"),
                meta: cfg!(target_os = "macos"),
                ..Default::default()
            },
        );
        view.settle();
        assert_eq!(measured.get(), selected.is_none(), "{labels:?}");
        assert_eq!(copy(&mut view, &mut clipboard).as_deref(), selected);
        if selected.is_none() {
            measured.set(false);
            request.set(Some(RevealOrder::now()));
            view.press_key_with(Key::Home, whole);
            view.settle();
            assert!(
                !measured.get(),
                "explicit caret navigation supersedes the jump"
            );
        }
    }
}
