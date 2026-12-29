//! Behavior tests for the frame pipeline.
//!
//! Every test drives the same `App::frame` a window does, so what it observes
//! is what a running application shows.

use std::cell::Cell;
use std::rc::Rc;

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::element::{Element, Value, show};
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect, Size};
use smudge_core::paint::{DisplayItem, PaintOp};
use smudge_core::reactive::{RwSignal, prelude::*, signal_local};
use smudge_core::style::{Edges, Length, px};
use smudge_core::theme::LengthValue;
use smudge_core::tree::Dirty;
use smudge_core::widget::{AvailableSpace, MeasureInput, PaintCx, Panel, Widget, panel};

/// The viewport every test lays its tree out for, at a scale of one.
const VIEWPORT: Size = Size {
    width: 200.0,
    height: 100.0,
};

/// A configuration for the test viewport.
fn config(repaint: RepaintMode) -> AppConfig {
    AppConfig {
        viewport: VIEWPORT,
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint,
    }
}

/// The frame's observable result, copied out so the app can be read afterwards.
struct Frame {
    /// Whether the frame repaints the whole surface.
    full: bool,
    /// The physical damage rectangles.
    damage: Vec<PixelRect>,
    /// The display list items in paint order.
    items: Vec<DisplayItem>,
}

/// Runs one frame and copies its output out of the app.
fn frame(app: &mut App) -> Frame {
    let output = app.frame();
    Frame {
        full: output.full,
        damage: output.damage.to_vec(),
        items: output.list.items().to_vec(),
    }
}

/// The damage rectangle covering the whole test surface.
fn full_surface() -> PixelRect {
    PixelRect {
        x: 0,
        y: 0,
        width: 200,
        height: 100,
    }
}

/// A filled rectangle operation.
fn fill(rect: Rect, color: Color) -> PaintOp {
    PaintOp::FillRect {
        rect,
        radius: Corners::ZERO,
        brush: color.into(),
    }
}

/// A root with a background and two smaller boxes, so every node paints one
/// rectangle.
fn scene() -> Element<Panel> {
    panel()
        .background(Color::rgb(200, 200, 200))
        .child(
            panel()
                .width(px(50.0))
                .height(px(20.0))
                .background(Color::BLACK),
        )
        .child(
            panel()
                .width(px(30.0))
                .height(px(10.0))
                .background(Color::WHITE),
        )
}

/// A widget that paints a fixed mark at its origin whatever its size, the way
/// text paints from the top left of its node.
struct Mark;

impl Widget for Mark {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        out.push(fill(
            Rect::new(cx.rect.x0, cx.rect.y0, cx.rect.x0 + 30.0, cx.rect.y0 + 10.0),
            Color::rgb(0, 0, 255),
        ));
    }
}

/// A widget that writes a signal from its bind function, which is one of the
/// two places user code runs while queued updates are applied.
struct Writer(Rc<dyn Fn(u32)>);

impl Widget for Writer {
    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

/// The key of the value a [`Writer`] is bound to.
struct WriterKey;

/// Builds an app whose two slots mount in turn and each one's build closure
/// flips the flag the other one reads, so the queue never settles.
fn cycling_app() -> App {
    let (flag, set_flag) = signal_local(true);
    let first_read = flag.clone();
    let first_write = set_flag.clone();
    let second_write = set_flag.clone();
    App::new(config(RepaintMode::Damage), move || {
        panel()
            .child(show(
                move || first_read.get(),
                move || {
                    first_write.set(false);
                    panel()
                },
            ))
            .child(show(
                move || !flag.get(),
                move || {
                    second_write.set(true);
                    panel()
                },
            ))
    })
}

#[test]
fn the_first_frame_is_full_and_lists_every_visible_box() {
    let mut app = App::new(config(RepaintMode::Damage), scene);

    let first = frame(&mut app);

    assert!(first.full, "the first frame repaints the whole surface");
    assert_eq!(first.damage, vec![full_surface()]);
    assert_eq!(
        first.items.len(),
        3,
        "the root and both boxes paint one operation each"
    );
    assert!(app.stats().layout_ran, "the first frame lays the tree out");
    assert_eq!(app.stats().nodes_painted, 3);
    assert_eq!(app.stats().damage_rects, 1);
    assert_eq!(app.stats().damage_pixels, 200 * 100);
}

#[test]
fn a_second_frame_with_no_changes_does_nothing() {
    let mut app = App::new(config(RepaintMode::Damage), scene);
    frame(&mut app);

    let second = frame(&mut app);

    assert!(!second.full);
    assert!(
        second.damage.is_empty(),
        "nothing changed, so nothing repaints, got {:?}",
        second.damage
    );
    assert!(!app.stats().layout_ran, "a clean tree does not relayout");
    assert_eq!(app.stats().nodes_painted, 0, "a clean tree paints nothing");
    assert_eq!(app.stats().damage_rects, 0);
    assert_eq!(app.stats().flush_rounds, 1, "one flush found no work");
}

#[test]
fn a_background_binding_repaints_one_box() {
    let (color, set_color) = signal_local(Color::BLACK);
    let mut app = App::new(config(RepaintMode::Damage), move || {
        panel().background(Color::WHITE).child(
            panel()
                .width(px(50.0))
                .height(px(20.0))
                .background(move || color.get().into()),
        )
    });
    frame(&mut app);

    set_color.set(Color::rgb(255, 0, 0));
    let changed = frame(&mut app);

    assert_eq!(
        changed.damage,
        vec![PixelRect {
            x: 0,
            y: 0,
            width: 50,
            height: 20,
        }],
        "the changed box repaints exactly its own rectangle"
    );
    assert_eq!(app.stats().nodes_painted, 1, "one box repaints");
    assert!(!app.stats().layout_ran, "a color change does not relayout");
}

#[test]
fn a_repaint_in_place_adds_its_rectangle_once() {
    let (color, set_color) = signal_local(Color::BLACK);
    let mut app = App::new(config(RepaintMode::Damage), move || {
        panel().child(
            panel()
                .width(px(50.0))
                .height(px(20.0))
                .background(move || color.get().into()),
        )
    });
    frame(&mut app);

    set_color.set(Color::rgb(255, 0, 0));
    frame(&mut app);

    assert_eq!(
        app.stats().damage_pixels_before_merge,
        50 * 20,
        "the old and new bounds are the same rectangle, so the merge sees it once"
    );
}

#[test]
fn full_repaint_mode_damages_the_whole_surface_and_lists_the_same_items() {
    let mut damage_mode = App::new(config(RepaintMode::Damage), scene);
    let mut full_mode = App::new(config(RepaintMode::Full), scene);

    let damage_first = frame(&mut damage_mode);
    let full_first = frame(&mut full_mode);
    assert_eq!(
        full_first.items, damage_first.items,
        "the display list does not depend on the repaint mode"
    );

    let damage_second = frame(&mut damage_mode);
    let full_second = frame(&mut full_mode);

    assert!(
        damage_second.damage.is_empty(),
        "damage mode repaints nothing when nothing changed"
    );
    assert!(
        full_second.full,
        "full mode reports a full frame on every frame"
    );
    assert_eq!(full_second.damage, vec![full_surface()]);
    assert_eq!(
        full_second.items, damage_second.items,
        "both modes build the same list"
    );
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "did not settle")]
fn a_binding_cycle_stops_at_the_round_cap() {
    cycling_app().frame();
}

#[cfg(not(debug_assertions))]
#[test]
fn a_binding_cycle_stops_at_the_round_cap() {
    let mut app = cycling_app();

    app.frame();

    assert_eq!(
        app.stats().flush_rounds,
        16,
        "the frame stops after the round cap instead of running forever"
    );
}

/// A release build stops at the round cap instead, as
/// `a_binding_cycle_stops_at_the_round_cap` shows for the mounting route.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "did not settle")]
fn a_bind_function_that_writes_its_own_signal_hits_the_round_cap() {
    let (value, set_value) = signal_local(0u32);
    let mut app = App::new(config(RepaintMode::Damage), move || {
        let set = Rc::new(move |next: u32| set_value.set(next));
        panel().child(Element::new(Writer(set)).bind(
            WriterKey,
            move || value.get(),
            |writer, seen| {
                (writer.0)(seen.wrapping_add(1));
                Dirty::Paint
            },
        ))
    });

    app.frame();
}

#[cfg(not(debug_assertions))]
#[test]
fn a_binding_that_writes_what_it_reads_stops_after_sixteen_runs() {
    let (shade, set_shade) = signal_local(0u8);
    let read = shade.clone();
    let mut app = App::new(config(RepaintMode::Damage), move || {
        panel().background(move || {
            let value = read.get();
            set_shade.set(value + 1);
            Color::rgb(value, 0, 0).into()
        })
    });
    assert_eq!(shade.get(), 1);

    app.frame();

    assert_eq!(shade.get(), 17);
    assert!(app.stats().flush_rounds < 16);
    assert!(!app.needs_frame());
}

/// A release build drops the extra run instead, as
/// `a_binding_that_writes_what_it_reads_stops_after_sixteen_runs` shows.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "part of a cycle")]
fn a_binding_that_writes_what_it_reads_panics_in_debug_builds() {
    let (shade, set_shade) = signal_local(0u8);
    let mut app = App::new(config(RepaintMode::Damage), move || {
        panel().background(move || {
            let value = shade.get();
            set_shade.set(value.wrapping_add(1));
            Color::rgb(value, 0, 0).into()
        })
    });

    app.frame();
}

/// A release build drops the extra run instead.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "part of a cycle")]
fn two_bindings_that_write_each_others_signals_panic_in_debug_builds() {
    let (left, set_left) = signal_local(0u8);
    let (right, set_right) = signal_local(0u8);
    let mut app = App::new(config(RepaintMode::Damage), move || {
        panel()
            .background(move || {
                let value = left.get();
                set_right.set(value.wrapping_add(1));
                Color::rgb(value, 0, 0).into()
            })
            .child(panel().background(move || {
                let value = right.get();
                set_left.set(value.wrapping_add(1));
                Color::rgb(0, value, 0).into()
            }))
    });

    app.frame();
}

#[test]
fn a_binding_that_corrects_what_it_reads_settles() {
    let (shade, set_shade) = signal_local(0u8);
    let set_in_binding = set_shade.clone();
    let mut app = App::new(config(RepaintMode::Damage), move || {
        panel().background(move || {
            let value = shade.get();
            if value > 100 {
                set_in_binding.set(100);
            }
            Color::rgb(value, 0, 0).into()
        })
    });
    frame(&mut app);

    set_shade.set(250);
    let clamped = frame(&mut app);

    assert_eq!(
        clamped.items,
        vec![DisplayItem::Op(fill(
            Rect::new(0.0, 0.0, 200.0, 100.0),
            Color::rgb(100, 0, 0)
        ))],
        "a write that stops changing the value ends the binding's runs"
    );
}

#[test]
fn bindings_see_the_context_the_build_closure_provides() {
    #[derive(Clone)]
    struct Accent(Color);

    let mut app = App::new(config(RepaintMode::Damage), || {
        provide_context(Accent(Color::BLACK));
        panel().background(|| {
            use_context::<Accent>()
                .map_or(Color::WHITE, |accent| accent.0)
                .into()
        })
    });

    let first = frame(&mut app);

    assert_eq!(
        first.items,
        vec![DisplayItem::Op(fill(
            Rect::new(0.0, 0.0, 200.0, 100.0),
            Color::BLACK
        ))],
        "the binding reads the accent provided while the tree was built"
    );
}

#[test]
fn set_viewport_forces_a_full_frame_and_relayout() {
    let mut app = App::new(config(RepaintMode::Damage), scene);
    frame(&mut app);

    app.set_viewport(
        Size {
            width: 320.0,
            height: 240.0,
        },
        1.0,
    );
    let resized = frame(&mut app);

    assert!(resized.full, "a viewport change repaints everything");
    assert_eq!(
        resized.damage,
        vec![PixelRect {
            x: 0,
            y: 0,
            width: 320,
            height: 240,
        }]
    );
    assert!(app.stats().layout_ran, "the root is laid out again");
    assert_eq!(app.surface_size(), (320, 240));
}

#[test]
fn set_repaint_mode_forces_a_full_frame() {
    let mut app = App::new(config(RepaintMode::Damage), scene);
    frame(&mut app);

    app.set_repaint_mode(RepaintMode::Full);
    let changed = frame(&mut app);

    assert!(
        changed.full,
        "switching the mode repaints the whole surface"
    );
    assert_eq!(changed.damage, vec![full_surface()]);
}

#[test]
fn a_hidden_node_contributes_no_items() {
    let (hidden, set_hidden) = signal_local(false);
    let mut app = App::new(config(RepaintMode::Damage), move || {
        panel().background(Color::WHITE).child(
            Element::new(Mark)
                .width(px(30.0))
                .height(px(10.0))
                .hidden(move || hidden.get()),
        )
    });
    let visible = frame(&mut app);
    assert_eq!(
        visible.items.len(),
        2,
        "the mark paints while it is visible"
    );

    set_hidden.set(true);
    let hidden = frame(&mut app);

    assert_eq!(
        hidden.items,
        vec![DisplayItem::Op(fill(
            Rect::new(0.0, 0.0, 200.0, 100.0),
            Color::WHITE
        ))],
        "the hidden mark contributes no operation, even though its widget \
         would paint at the window origin"
    );
}

#[test]
fn a_clipping_parent_wraps_its_children_in_a_clip() {
    let mut app = App::new(config(RepaintMode::Damage), || {
        panel().background(Color::WHITE).child(
            panel()
                .width(px(80.0))
                .height(px(40.0))
                .clip(true)
                .background(Color::BLACK)
                .child(
                    panel()
                        .width(px(200.0))
                        .height(px(200.0))
                        .shrink(0.0)
                        .background(Color::WHITE),
                ),
        )
    });

    let first = frame(&mut app);

    assert_eq!(
        first.items,
        vec![
            DisplayItem::Op(fill(Rect::new(0.0, 0.0, 200.0, 100.0), Color::WHITE)),
            DisplayItem::Op(fill(Rect::new(0.0, 0.0, 80.0, 40.0), Color::BLACK)),
            DisplayItem::PushClip(Rect::new(0.0, 0.0, 80.0, 40.0)),
            DisplayItem::Op(fill(Rect::new(0.0, 0.0, 200.0, 200.0), Color::WHITE)),
            DisplayItem::PopClip,
        ],
        "the clipping parent puts a clip around its child's operation"
    );
}

#[test]
fn the_tick_callback_runs_once_per_frame() {
    let ticks = Rc::new(Cell::new(0u32));
    let counter = Rc::clone(&ticks);
    let mut app = App::new(config(RepaintMode::Damage), panel);
    assert!(!app.has_tick(), "no tick is set yet");

    app.set_tick(move |_now| counter.set(counter.get() + 1));
    assert!(app.has_tick());

    frame(&mut app);
    frame(&mut app);

    assert_eq!(ticks.get(), 2, "the tick runs at the start of each frame");
}

/// A hook that a build registers runs on the round the window runs after
/// that remount, and a later remount drops it with its owner.
#[cfg(all(feature = "hot-reload", target_os = "linux"))]
#[test]
fn a_hook_registered_in_a_build_runs_on_the_remount_round() {
    use smudge_core::hot::on_hot_patch;

    let runs = Rc::new(Cell::new(0u32));
    let count = Rc::clone(&runs);
    let mut app = App::new(config(RepaintMode::Damage), panel);

    app.remount(|| {
        on_hot_patch(move || count.set(count.get() + 1));
        panel()
    });
    app.run_hot_patch_hooks();
    assert_eq!(runs.get(), 1, "the hook of the new build ran once");

    app.remount(panel);
    app.run_hot_patch_hooks();
    assert_eq!(runs.get(), 1, "the replaced build's hook did not run again");
}

#[test]
fn a_timer_created_in_the_configure_scope_survives_a_remount() {
    use std::time::Duration;

    use smudge_core::timer::{VirtualClock, every};
    use web_time::Instant;

    let beats = Rc::new(Cell::new(0u32));
    let clock = VirtualClock::new(Instant::now());
    let mut app = App::with_clock(config(RepaintMode::Damage), clock.clone().into(), panel);

    // The configure scope of the window: under the root owner, and the
    // handle detaches, so the timer outlives the scope.
    app.configure(|_| {
        let beats = Rc::clone(&beats);
        every(Duration::from_millis(250), move || {
            beats.set(beats.get() + 1);
        })
        .detach();
    });

    clock.advance(Duration::from_millis(250));
    app.frame();
    assert_eq!(beats.get(), 1, "the detached timer fired");

    app.remount(panel);
    clock.advance(Duration::from_millis(250));
    app.frame();
    assert_eq!(beats.get(), 2, "the timer outlived the remount");
}

#[test]
fn a_scaled_viewport_reports_physical_pixels() {
    let mut app = App::new(config(RepaintMode::Damage), panel);
    app.set_viewport(
        Size {
            width: 100.0,
            height: 50.0,
        },
        2.0,
    );

    assert_eq!(app.surface_size(), (200, 100));

    let first = frame(&mut app);
    assert_eq!(
        first.damage,
        vec![PixelRect {
            x: 0,
            y: 0,
            width: 200,
            height: 100,
        }],
        "damage leaves the app in physical pixels"
    );
}

#[test]
fn a_write_the_frame_applies_asks_for_no_further_frame() {
    let clock = smudge_core::timer::VirtualClock::new(web_time::Instant::now());
    let (dark, set_dark) = signal_local(false);
    let set_from_timer = set_dark.clone();
    let mut app = App::with_clock(
        config(RepaintMode::Damage),
        clock.clone().into(),
        move || {
            smudge_core::timer::after(std::time::Duration::from_millis(10), move || {
                set_from_timer.set(true)
            });
            panel().child(
                panel()
                    .width(px(20.0))
                    .height(px(20.0))
                    .background(move || {
                        if dark.get() {
                            Color::BLACK
                        } else {
                            Color::WHITE
                        }
                        .into()
                    }),
            )
        },
    );
    let wakes = Rc::new(Cell::new(0u32));
    app.set_wake_callback({
        let wakes = Rc::clone(&wakes);
        move || wakes.set(wakes.get() + 1)
    });
    app.frame();

    clock.advance(std::time::Duration::from_millis(10));
    app.frame();
    assert_eq!(
        app.stats().nodes_painted,
        1,
        "the timer's write was painted"
    );
    assert_eq!(
        wakes.get(),
        0,
        "the frame ran what the timer woke, so it asks for no other frame"
    );

    set_dark.set(false);
    assert_eq!(wakes.get(), 1, "a write between frames still asks for one");
}

/// A view at (10, 20), 60 by 40, that clips and scrolls, holding one box in
/// the flow and one out of it.
fn scrolled_scene(offset: impl Into<Value<Point>> + 'static) -> Element<Panel> {
    panel().column().child(
        panel()
            .width(px(60.0))
            .height(px(40.0))
            .clip(true)
            .scroll_offset(offset)
            .background(Color::rgb(200, 200, 200))
            .child(
                panel()
                    .width(px(30.0))
                    .height(px(20.0))
                    .background(Color::BLACK),
            )
            .child(
                panel()
                    .width(px(10.0))
                    .height(px(10.0))
                    .background(Color::rgb(0, 0, 255))
                    .absolute()
                    .inset(Edges {
                        top: Length::px(2.0),
                        left: Length::px(2.0),
                        right: Length::Auto,
                        bottom: Length::Auto,
                    }),
            ),
    )
}

/// The index of the first item equal to `wanted`.
fn position_of(items: &[DisplayItem], wanted: &DisplayItem) -> usize {
    items
        .iter()
        .position(|item| item == wanted)
        .expect("the item is in the list")
}

#[test]
fn a_scrolled_view_lists_its_content_under_an_offset_scope() {
    let mut app = App::new(config(RepaintMode::Damage), || {
        scrolled_scene(Point { x: 0.0, y: 8.0 })
    });
    let first = frame(&mut app);

    // Paint order: the view, then the view's clip around both children, with
    // the offset scope around the flowing child alone.
    let view = position_of(
        &first.items,
        &DisplayItem::Op(fill(
            Rect::new(0.0, 0.0, 60.0, 40.0),
            Color::rgb(200, 200, 200),
        )),
    );
    assert_eq!(
        first.items[view + 1],
        DisplayItem::PushClip(Rect::new(0.0, 0.0, 60.0, 40.0)),
        "the view clips its children inside its border"
    );
    assert_eq!(
        first.items[view + 2],
        DisplayItem::PushOffset(Point { x: 0.0, y: -8.0 }),
        "the flowing child is drawn under minus the scroll offset"
    );
    assert_eq!(
        first.items[view + 3],
        DisplayItem::Op(fill(Rect::new(0.0, 0.0, 30.0, 20.0), Color::BLACK)),
        "the flowing child's operations are in paint coordinates, so a \
         scroll leaves them alone"
    );
    assert_eq!(first.items[view + 4], DisplayItem::PopOffset);
    assert_eq!(
        first.items[view + 5],
        DisplayItem::Op(fill(Rect::new(2.0, 2.0, 12.0, 12.0), Color::rgb(0, 0, 255))),
        "the absolutely positioned child is outside the scope, in window coordinates"
    );
    assert_eq!(first.items[view + 6], DisplayItem::PopClip);
}

#[test]
fn a_scroll_frame_repaints_no_node_but_rebuilds_the_list() {
    let offset = RwSignal::new(Point { x: 0.0, y: 0.0 });
    let read = offset.clone();
    let mut app = App::new(config(RepaintMode::Damage), move || {
        scrolled_scene(move || read.get())
    });
    frame(&mut app);

    offset.set(Point { x: 0.0, y: 10.0 });
    let scrolled = frame(&mut app);

    assert_eq!(
        app.stats().nodes_painted,
        0,
        "a scroll repaints no node at all"
    );
    assert!(
        !scrolled.damage.is_empty(),
        "the scroll still damages where the content moved"
    );
    assert!(
        scrolled
            .items
            .contains(&DisplayItem::PushOffset(Point { x: 0.0, y: -10.0 })),
        "the list carries the new offset, so renderers move the content"
    );
}

#[cfg(not(debug_assertions))]
#[test]
fn ordinary_reveal_follows_the_last_layout_write_across_the_round_limit() {
    use smudge_core::style::Overflow;

    let height = RwSignal::new(120.0);
    let read = height.clone();
    let write = height.clone();
    let request = RwSignal::new(None);
    let target = request.clone();
    let offset = Rc::new(Cell::new(0.0));
    let scrolled = offset.clone();
    let mut config = config(RepaintMode::Damage);
    config.viewport.height = 120.0;
    let mut app = App::new(config, || {
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(move |p| scrolled.set(p.y))
            .child(
                panel()
                    .height(move || px(read.get()))
                    .shrink(0.0)
                    .on_layout(move |r| {
                        if (121.0..145.0).contains(&r.height()) {
                            write.set(r.height() + 1.0);
                        }
                    }),
            )
            .child(
                panel()
                    .height(px(10.0))
                    .shrink(0.0)
                    .reveal(move || target.get()),
            )
    });
    app.frame();
    height.set(121.0);
    request.set(Some(Rect::new(0.0, 0.0, 10.0, 10.0)));
    app.frame();
    assert_eq!(app.stats().flush_rounds, 16);
    for _ in 0..8 {
        app.frame();
        if app.stats().flush_rounds < 16 {
            break;
        }
    }
    assert_eq!(height.get(), 145.0);
    assert_eq!(offset.get(), 35.0);
    assert!(!app.needs_frame());
}

#[cfg(not(debug_assertions))]
#[test]
fn ordinary_reveal_scrolls_before_paint_at_the_round_limit() {
    use smudge_core::style::Overflow;

    for mixed in [false, true] {
        let count = RwSignal::new(0);
        let read = count.clone();
        let write = count.clone();
        let target = count.clone();
        let measured = count.clone();
        let offset = Rc::new(Cell::new(0.0));
        let scrolled = offset.clone();
        let mut config = config(RepaintMode::Damage);
        config.viewport.height = 120.0;
        let mut app = App::new(config, || {
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |p| scrolled.set(p.y))
                .child(
                    Element::new(Writer(Rc::new(move |n| write.set(n))))
                        .height(px(700.0))
                        .shrink(0.0)
                        .bind(
                            WriterKey,
                            move || read.get(),
                            |writer, n| {
                                if (1..16).contains(&n) {
                                    (writer.0)(n + 1);
                                }
                                Dirty::Paint
                            },
                        )
                        .reveal(move || {
                            (target.get() == 16).then_some(Rect::new(0.0, 680.0, 8.0, 700.0))
                        })
                        .reveal_measured(move || {
                            (mixed && measured.get() == 16).then(|| {
                                (smudge_core::element::RevealOrder::now(), |_: &Writer, _| {
                                    None
                                })
                            })
                        }),
                )
        });
        app.frame();
        count.set(1);
        app.frame();
        assert_eq!(app.stats().flush_rounds, 16);
        assert_eq!(offset.get(), if mixed { 0.0 } else { 580.0 });
        app.frame();
        assert_eq!(offset.get(), 580.0);
    }
}

#[test]
fn a_late_rejection_settles_focus_before_delivering_the_live_fallback() {
    use smudge_core::element::{FocusTarget, RevealOrder};
    use smudge_core::reactive::Owner;

    for end in 1..=15 {
        let count = RwSignal::new(0);
        let read = count.clone();
        let write = count.clone();
        let owner = Cell::new(None);
        let target = FocusTarget::default();
        let mut app = App::new(config(RepaintMode::Damage), || {
            owner.set(Owner::current());
            let writer = Writer(Rc::new(move |n| {
                if (1..end).contains(&n) {
                    write.set(n + 1);
                }
            }));
            panel()
                .child(panel().hidden(true).focusable().focus_target(&target))
                .child(Element::new(writer).bind(
                    WriterKey,
                    move || read.get(),
                    |writer, n| {
                        (writer.0)(n);
                        Dirty::Paint
                    },
                ))
        });
        app.frame();
        let called = Rc::new(Cell::new(false));
        let live = called.clone();
        count.set(1);
        owner.take().unwrap().with(|| {
            RevealOrder::now().prepare(None, move || {
                live.set(true);
                true
            });
            RevealOrder::now().prepare(None, move || {
                target.request_focus(None);
                false
            });
        });
        app.frame();
        assert!(called.get(), "fallback was skipped with end={end}");
        assert!(!app.stats().layout_ran);
        assert!(!app.needs_frame());
    }
}

#[cfg(not(debug_assertions))]
#[test]
fn a_rejection_that_replaces_itself_yields_and_wakes_at_the_round_limit() {
    use smudge_core::element::RevealOrder;

    fn submit(calls: Rc<Cell<u32>>) {
        RevealOrder::now().prepare(None, move || {
            calls.set(calls.get() + 1);
            if calls.get() < 20 {
                submit(calls.clone());
            }
            false
        });
    }

    let calls = Rc::new(Cell::new(0));
    let mut app = App::new(config(RepaintMode::Damage), || {
        submit(calls.clone());
        panel()
    });
    let wakes = Rc::new(Cell::new(0));
    let wake = wakes.clone();
    app.set_wake_callback(move || wake.set(wake.get() + 1));
    app.frame();
    assert_eq!(app.stats().flush_rounds, 16);
    assert!((1..20).contains(&calls.get()));
    assert_eq!(wakes.get(), 1);
    assert!(app.needs_frame());
    for _ in 0..20 {
        if !app.needs_frame() {
            break;
        }
        app.frame();
    }
    assert_eq!(calls.get(), 20);
    assert!(!app.needs_frame());
}

#[test]
fn a_layout_submitted_reveal_batch_drains_before_paint() {
    use smudge_core::element::{FocusTarget, RevealOrder};
    use smudge_core::reactive::Owner;

    let height = RwSignal::new(10.0);
    let read = height.clone();
    let hidden = FocusTarget::default();
    let calls = Rc::new(Cell::new(0));
    let rejected = calls.clone();
    let fallback = RwSignal::new(false);
    let accepted = fallback.clone();
    let owner = Cell::new(None);
    let mut app = App::new(config(RepaintMode::Damage), || {
        owner.set(Owner::current());
        panel()
            .column()
            .child(panel().hidden(true).focusable().focus_target(&hidden))
            .child(
                panel()
                    .height(move || px(read.get()))
                    .on_layout(move |rect| {
                        if rect.height() > 15.0 {
                            let accepted = accepted.clone();
                            RevealOrder::now().prepare(None, move || {
                                accepted.set(true);
                                true
                            });
                            for _ in 0..100 {
                                let hidden = hidden.clone();
                                let rejected = rejected.clone();
                                RevealOrder::now().prepare(None, move || {
                                    rejected.set(rejected.get() + 1);
                                    hidden.request_focus(None);
                                    false
                                });
                            }
                        }
                    }),
            )
            .background(move || {
                if fallback.get() {
                    Color::BLACK
                } else {
                    Color::WHITE
                }
                .into()
            })
    });
    app.frame();
    owner.take().unwrap().with(|| {
        RevealOrder::now().prepare(None, move || {
            height.set(25.0);
            false
        })
    });
    let output = app.frame();
    assert_eq!(calls.get(), 100);
    assert!(output.list.items().iter().any(|item| matches!(item,
        DisplayItem::Op(PaintOp::FillRect { brush: smudge_core::brush::Brush::Solid(color), .. }) if *color == Color::BLACK)));
    assert!(!app.needs_frame());
}

#[test]
fn layout_replacing_a_rejected_reveal_obeys_the_round_cap() {
    use smudge_core::element::RevealOrder;

    let height = RwSignal::new(10.0);
    let read = height.clone();
    let calls = Rc::new(Cell::new(0));
    let seen = calls.clone();
    let mut app = App::new(config(RepaintMode::Damage), || {
        panel().column().child(
            panel()
                .shrink(0.0)
                .height(move || px(read.get()))
                .on_layout(move |_| {
                    let seen = seen.clone();
                    let write = height.clone();
                    RevealOrder::now().prepare(None, move || {
                        seen.set(seen.get() + 1);
                        if seen.get() < 100 {
                            write.set(10.0 + seen.get() as f32);
                        }
                        false
                    });
                }),
        )
    });
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.frame();
    }));
    assert!((1..100).contains(&calls.get()));
    if cfg!(debug_assertions) {
        let panic = result.expect_err("a self-replacing reveal reaches the round cap");
        assert!(
            panic
                .downcast_ref::<String>()
                .is_some_and(|s| s.contains("did not settle"))
        );
    } else {
        result.unwrap();
        assert!(app.needs_frame());
        for _ in 0..100 {
            if !app.needs_frame() {
                break;
            }
            app.frame();
        }
        assert_eq!(calls.get(), 100);
        assert!(!app.needs_frame());
    }
}

#[test]
fn rejected_routes_drain_their_reserved_queries_before_paint() {
    use smudge_core::element::RevealOrder;
    use smudge_core::reactive::Owner;

    let owner = Cell::new(None);
    let request = RwSignal::new(None);
    let read = request.clone();
    let queries = Rc::new(Cell::new(0));
    let seen = queries.clone();
    let mut app = App::new(config(RepaintMode::Damage), || {
        owner.set(Owner::current());
        panel().reveal_measured(move || {
            let order = read.get()?;
            let seen = seen.clone();
            Some((order, move |_: &Panel, _| {
                seen.set(seen.get() + 1);
                None
            }))
        })
    });
    app.frame();
    let live = Rc::new(Cell::new(false));
    let accepted = live.clone();
    owner.take().unwrap().with(|| {
        RevealOrder::now().prepare(None, move || {
            accepted.set(true);
            true
        });
        for _ in 0..100 {
            let order = RevealOrder::now();
            let request = request.clone();
            RevealOrder::now().prepare(None, move || {
                request.set(Some(order.clone()));
                false
            });
        }
    });
    app.frame();
    assert_eq!(queries.get(), 100);
    assert!(live.get());
    assert!(!app.stats().layout_ran);
    assert!(!app.needs_frame());
}

#[cfg(not(debug_assertions))]
#[test]
fn a_measured_query_that_posts_a_fresh_activation_obeys_the_round_limit() {
    use smudge_core::element::RevealOrder;

    let count = RwSignal::new(0);
    let updates = count.clone();
    let mut app = App::new(config(RepaintMode::Damage), || {
        panel().reveal_measured(move || {
            let n = updates.get();
            let next = updates.clone();
            (n < 20).then(|| {
                (RevealOrder::now(), move |_: &Panel, _| {
                    next.set(n + 1);
                    None
                })
            })
        })
    });
    app.frame();
    assert_eq!(app.stats().flush_rounds, 16);
    assert!((1..20).contains(&count.get()));
    assert!(app.needs_frame());
    for _ in 0..20 {
        if !app.needs_frame() {
            break;
        }
        app.frame();
    }
    assert_eq!(count.get(), 20);
    assert!(!app.needs_frame());
}

/// A widget of a size of its own, which vouches for its measure.
struct Sized {
    /// What it shows, which the size alone does not tell.
    shade: u8,
    size: Size,
}

/// The key of the binding that changes a [`Sized`].
struct SizedKey;

impl Widget for Sized {
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        let width = match input.available_width {
            AvailableSpace::Definite(width) => self.size.width.min(width),
            _ => self.size.width,
        };
        Some(Size::new(width, self.size.height))
    }

    fn layout_mark_keeps_size_if_measure_does(&self) -> bool {
        true
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        out.push(fill(cx.rect, Color::rgb(self.shade, 0, 0)));
    }
}

/// An app with a [`Sized`] above a box, and what changes the widget and the
/// margin around it.
fn sized_app() -> (App, RwSignal<(u8, Size)>, RwSignal<f32>) {
    let content = RwSignal::new((0, Size::new(30.0, 10.0)));
    let margin = RwSignal::new(0.0);
    let (read, left) = (content.clone(), margin.clone());
    let app = App::new(config(RepaintMode::Damage), move || {
        let sized = Element::new(Sized {
            shade: 0,
            size: Size::default(),
        });
        let sized = sized.bind(
            SizedKey,
            move || read.get(),
            |sized, (shade, size)| {
                (sized.shade, sized.size) = (shade, size);
                Dirty::Layout
            },
        );
        let sized = sized.margin(move || LengthValue::from(px(left.get())));
        panel()
            .column()
            .child(sized)
            .child(panel().height(px(10.0)).background(Color::BLACK))
    });
    (app, content, margin)
}

/// The rectangles of the nodes below the root.
fn below_root(app: &App) -> Vec<Rect> {
    let mut rects = Vec::new();
    app.visit_nodes(|depth, _, rect| rects.extend((depth > 0).then_some(rect)));
    rects
}

#[test]
fn a_layout_mark_with_the_same_measure_only_repaints() {
    let (mut app, content, _) = sized_app();
    app.frame();
    content.set((9, Size::new(30.0, 10.0)));
    let shown = frame(&mut app);
    assert!(!app.stats().layout_ran);
    assert_eq!(app.stats().nodes_painted, 1);
    assert!(shown.items.iter().any(|item| matches!(
        item,
        DisplayItem::Op(PaintOp::FillRect { brush: smudge_core::brush::Brush::Solid(color), .. }) if *color == Color::rgb(9, 0, 0)
    )));

    content.set((9, Size::new(30.0, 25.0)));
    app.frame();
    assert!(app.stats().layout_ran);
    assert_eq!(below_root(&app)[1].y0, 25.0);
    content.set((8, Size::new(30.0, 25.0)));
    app.frame();
    assert!(!app.stats().layout_ran);
}

/// A widget that says nothing about its measure, which never changes.
struct Steady;

impl Widget for Steady {
    fn measure(&mut self, _input: MeasureInput) -> Option<Size> {
        Some(Size::new(30.0, 10.0))
    }

    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

#[test]
fn a_layout_mark_of_a_widget_that_does_not_vouch_lays_out() {
    let (value, set_value) = signal_local(0);
    let mut app = App::new(config(RepaintMode::Damage), move || {
        let steady = Element::new(Steady);
        panel()
            .column()
            .child(steady.bind(SizedKey, move || value.get(), |_, _| Dirty::Layout))
    });
    app.frame();
    set_value.set(1);
    app.frame();
    assert!(app.stats().layout_ran);
}

#[test]
fn a_style_that_changes_with_the_same_measure_lays_out() {
    let (mut app, content, margin) = sized_app();
    app.frame();
    content.set((9, Size::new(30.0, 10.0)));
    margin.set(12.0);
    app.frame();
    assert!(app.stats().layout_ran);
    assert_eq!(below_root(&app)[0].x0, 12.0);
}

#[test]
fn a_layout_mark_after_a_forgotten_measure_lays_out() {
    let (mut app, content, _) = sized_app();
    app.frame();
    for width in 0..17 {
        app.set_viewport(Size::new(100.0 + width as f32, 100.0), 1.0);
        app.frame();
    }
    content.set((9, Size::new(30.0, 10.0)));
    app.frame();
    assert!(app.stats().layout_ran, "not every answer can be compared");
    content.set((8, Size::new(30.0, 10.0)));
    app.frame();
    assert!(!app.stats().layout_ran, "the layout asked again");
}

#[test]
fn a_view_follows_its_end_again_with_a_text_that_keeps_its_size() {
    let content = RwSignal::new((0, Size::new(30.0, 300.0)));
    let follows = RwSignal::new(false);
    let (read, signal) = (content.clone(), follows.clone());
    let mut app = App::new(config(RepaintMode::Damage), move || {
        let sized = Element::new(Sized {
            shade: 0,
            size: Size::default(),
        });
        let sized = sized.bind(
            SizedKey,
            move || read.get(),
            |sized, (shade, size)| {
                (sized.shade, sized.size) = (shade, size);
                Dirty::Layout
            },
        );
        panel()
            .column()
            .clip(true)
            .follow(signal)
            .child(sized.shrink(0.0))
    });
    app.frame();
    follows.set(true);
    content.set((9, Size::new(30.0, 300.0)));
    app.frame();
    assert_eq!(below_root(&app)[0].y1, 100.0);
}

#[test]
fn a_view_that_begins_to_follow_shows_its_end_without_any_other_change() {
    let follows = RwSignal::new(false);
    let signal = follows.clone();
    let mut app = App::new(config(RepaintMode::Damage), move || {
        let tall = panel().height(px(300.0)).shrink(0.0);
        panel().column().clip(true).follow(signal).child(tall)
    });
    app.frame();
    assert_eq!(below_root(&app)[0].y1, 300.0);
    follows.set(true);
    app.frame();
    assert!(!app.stats().layout_ran);
    assert_eq!(below_root(&app)[0].y1, 100.0);
}
