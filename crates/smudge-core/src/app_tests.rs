use super::*;
use crate::element::{Element, RevealOrder};
#[cfg(feature = "devtools")]
use crate::geometry::Corners;
use crate::paint::PaintOp;
#[cfg(feature = "devtools")]
use crate::paint::{DisplayItem, External, ExternalId};
use crate::reactive::{RwSignal, prelude::*};
use crate::widget::{MeasureInput, PaintCx, Widget, panel};
use std::cell::Cell;

fn config(scale: f32) -> AppConfig {
    AppConfig {
        viewport: Size {
            width: 48.0,
            height: 24.0,
        },
        scale,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    }
}

struct ScaleProbe(Rc<RefCell<Vec<f32>>>);

impl Widget for ScaleProbe {
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        self.0.borrow_mut().push(input.scale);
        Some(Size {
            width: 12.0,
            height: 8.0,
        })
    }

    fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
}

#[cfg(feature = "devtools")]
#[test]
fn devtools_can_replay_external_content_from_before_a_remount() {
    struct View(u64);

    impl Widget for View {
        fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
            out.push(PaintOp::External {
                rect: cx.rect,
                radius: Corners::ZERO,
                id: cx.register_external(Rc::new(External::new(7, self.0, None, None))),
            });
        }
    }

    fn registration(list: &DisplayList) -> ExternalId {
        let [DisplayItem::Op(PaintOp::External { id, .. })] = list.items() else {
            panic!("the view paints one external operation");
        };
        *id
    }

    let mut app = App::new(config(1.0), || Element::new(View(1)));
    let frame = app.frame();
    let old = registration(frame.list);
    assert_eq!(
        frame.externals.get(old).map(|content| content.generation),
        Some(1)
    );
    let snapshot = frame.externals.clone();

    app.remount(|| Element::new(View(2)));
    app.remount(|| Element::new(View(3)));
    assert_eq!(registration(app.display_list()), old);
    assert_eq!(
        app.externals().get(old).map(|content| content.generation),
        Some(1)
    );

    let frame = app.frame();
    let new = registration(frame.list);
    assert_eq!(
        frame.externals.get(new).map(|content| content.generation),
        Some(3)
    );
    assert!(app.externals().get(old).is_none());
    assert_eq!(
        app.externals().get(new).map(|content| content.generation),
        Some(3)
    );
    assert_eq!(snapshot.get(old).map(|content| content.generation), Some(1));
}

#[test]
fn an_invalid_initial_scale_is_normalized_before_build() {
    for scale in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let seen = Cell::new(0.0);
        let mut app = App::new(config(scale), || {
            seen.set(crate::window::scale());
            panel()
        });
        assert_eq!(seen.get(), 1.0);
        assert_eq!(app.surface_size(), (48, 24));
        assert_eq!(app.frame().scale, 1.0);
    }
}

#[test]
fn invalid_viewport_scales_keep_the_layout_window_and_output_in_step() {
    let measured = Rc::new(RefCell::new(Vec::new()));
    let observed = Rc::new(RefCell::new(Vec::new()));
    let mut app = App::new(config(2.0), {
        let probe = ScaleProbe(Rc::clone(&measured));
        let seen = Rc::clone(&observed);
        move || {
            Element::new(probe).hidden(move || {
                seen.borrow_mut().push(crate::window::scale());
                false
            })
        }
    });
    app.frame();
    assert_eq!(&*observed.borrow(), &[2.0]);
    for (index, invalid) in [f32::NAN, 0.0].into_iter().enumerate() {
        measured.borrow_mut().clear();
        let width = 50 + index as u32;
        app.set_viewport(
            Size {
                width: width as f32,
                height: 23.0,
            },
            invalid,
        );
        let scale = app.frame().scale;
        assert!(app.stats().layout_ran);
        assert!(!measured.borrow().is_empty());
        assert!(measured.borrow().iter().all(|&scale| scale == 2.0));
        assert_eq!(&*observed.borrow(), &[2.0]);
        assert_eq!(scale, 2.0);
        assert_eq!(app.surface_size(), (2 * width, 46));
    }
}

/// Builds an app whose 40 pixel tall view scrolls a column: a spacer whose
/// height `above` sets, then a 10 pixel row whose `on_layout` calls are
/// recorded, then filler. The view's offset reads `offset`, and the row
/// hides while `hidden` reads `true`.
fn laid_out_row(
    above: RwSignal<f32>,
    offset: RwSignal<f32>,
    hidden: RwSignal<bool>,
) -> (App, Rc<RefCell<Vec<Rect>>>) {
    use crate::style::{Overflow, px};
    let calls = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&calls);
    let view = move || {
        let above = above.clone();
        let offset = offset.clone();
        let hidden = hidden.clone();
        let record = Rc::clone(&record);
        panel()
            .column()
            .height(px(40.0))
            .overflow(Overflow::Scroll)
            .scroll_offset(move || Point {
                x: 0.0,
                y: offset.get(),
            })
            .child(panel().height(move || px(above.get())).shrink(0.0))
            .child(
                panel()
                    .height(px(10.0))
                    .shrink(0.0)
                    .hidden(move || hidden.get())
                    .on_layout(move |rect| record.borrow_mut().push(rect)),
            )
            .child(panel().height(px(200.0)).shrink(0.0))
    };
    (App::new(config(1.0), view), calls)
}

#[test]
fn a_layout_handler_hears_where_its_node_lands_in_the_content() {
    let above = RwSignal::new(30.0);
    let (mut app, calls) = laid_out_row(above, RwSignal::new(0.0), RwSignal::new(false));
    app.frame();
    app.frame();
    assert_eq!(*calls.borrow(), [Rect::new(0.0, 30.0, 48.0, 40.0)]);
}

#[test]
fn scrolling_runs_no_layout_handler() {
    let offset = RwSignal::new(0.0);
    let (mut app, calls) = laid_out_row(RwSignal::new(30.0), offset.clone(), RwSignal::new(false));
    app.frame();
    offset.set(50.0);
    app.frame();
    assert_eq!(calls.borrow().len(), 1, "a scroll moves no content");
}

#[test]
fn growing_a_node_above_runs_the_layout_handler_with_the_new_place() {
    let above = RwSignal::new(30.0);
    let (mut app, calls) = laid_out_row(above.clone(), RwSignal::new(0.0), RwSignal::new(false));
    app.frame();
    above.set(70.0);
    app.frame();
    assert_eq!(
        calls.borrow().last(),
        Some(&Rect::new(0.0, 70.0, 48.0, 80.0))
    );
    assert_eq!(calls.borrow().len(), 2);
}

#[test]
fn hiding_a_node_runs_its_layout_handler_with_an_empty_rectangle() {
    let hidden = RwSignal::new(false);
    let (mut app, calls) = laid_out_row(RwSignal::new(30.0), RwSignal::new(0.0), hidden.clone());
    app.frame();
    hidden.set(true);
    app.frame();
    assert_eq!(calls.borrow().last(), Some(&Rect::default()));
}

#[test]
fn a_layout_handler_updates_paint_on_the_same_frame() {
    use crate::geometry::Rect;
    use crate::paint::DisplayItem;
    use crate::style::px;

    let above = RwSignal::new(0.0);
    let top = RwSignal::new(0.0);
    let mut app = App::new(config(1.0), {
        let above = above.clone();
        let top = top.clone();
        move || {
            let layout_top = top.clone();
            let paint_top = top.clone();
            let above = above.clone();
            panel()
                .column()
                .child(panel().height(move || px(above.get())).shrink(0.0))
                .child(
                    panel()
                        .height(px(6.0))
                        .shrink(0.0)
                        .on_layout(move |rect| layout_top.set(rect.y0))
                        .background(move || {
                            if paint_top.get() > 5.0 {
                                Color::rgb(13, 21, 34)
                            } else {
                                Color::rgb(55, 89, 144)
                            }
                            .into()
                        }),
                )
        }
    });
    app.frame();
    above.set(9.0);
    let output = app.frame();
    assert!(
        output.list.items().iter().any(|item| matches!(item,
            DisplayItem::Op(PaintOp::FillRect { rect, color, .. })
                if *rect == Rect::new(0.0, 9.0, 48.0, 15.0) && *color == Color::rgb(13, 21, 34)
        )),
        "the first frame uses both the new geometry and its on-layout paint style"
    );
}

#[test]
fn a_layout_write_cycle_obeys_the_frame_round_cap() {
    use crate::style::px;

    let height = RwSignal::new(8.0);
    let mut app = App::new(config(1.0), move || {
        let height_in_layout = height.clone();
        let height_in_handler = height.clone();
        panel().column().child(
            panel()
                .height(move || px(height_in_layout.get()))
                .shrink(0.0)
                .on_layout(move |rect| {
                    height_in_handler.set(if rect.height() > 10.0 { 8.0 } else { 16.0 });
                }),
        )
    });
    let wakes = Rc::new(Cell::new(0));
    app.set_wake_callback({
        let wakes = Rc::clone(&wakes);
        move || wakes.set(wakes.get() + 1)
    });
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.frame();
    }));
    if cfg!(debug_assertions) {
        let panic = stopped.expect_err("a layout-write cycle reaches the debug round cap");
        assert!(
            panic
                .downcast_ref::<String>()
                .is_some_and(|message| message.contains("did not settle"))
        );
    } else {
        stopped.expect("the release frame returns at its round cap");
        assert_eq!(app.stats().flush_rounds, 16);
        assert_eq!(wakes.get(), 1, "capped work wakes one later frame");
    }
}

#[test]
fn widget_hooks_follow_tree_order_and_report_content_only_changes() {
    use crate::geometry::Rect;
    use crate::style::px;

    type GeometryCalls = Rc<RefCell<Vec<(&'static str, Rect, Rect)>>>;
    struct LayoutProbe(&'static str, GeometryCalls);
    impl Widget for LayoutProbe {
        fn laid_out(&mut self, rect: Rect, content: Rect) {
            self.1.borrow_mut().push((self.0, rect, content));
        }

        fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
    }

    let padding = RwSignal::new(0.0);
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut app = App::new(config(1.0), {
        let events = Rc::clone(&events);
        let padding = padding.clone();
        move || {
            let after_widget = Rc::clone(&events);
            let padding = padding.clone();
            Element::new(LayoutProbe("parent", Rc::clone(&events)))
                .width(px(48.0))
                .height(px(24.0))
                .padding(move || px(padding.get()).into())
                .on_layout(move |rect| {
                    after_widget.borrow_mut().push(("app", rect, rect));
                })
                .child(
                    Element::new(LayoutProbe("child", Rc::clone(&events)))
                        .width(px(8.0))
                        .height(px(8.0)),
                )
        }
    });
    app.frame();
    assert_eq!(
        events
            .borrow()
            .iter()
            .map(|event| event.0)
            .collect::<Vec<_>>(),
        ["parent", "app", "child"],
        "the app handler does not replace the widget hook"
    );

    events.borrow_mut().clear();
    padding.set(3.0);
    app.frame();
    assert_eq!(
        &*events.borrow(),
        &[
            (
                "parent",
                Rect::new(0.0, 0.0, 48.0, 24.0),
                Rect::new(3.0, 3.0, 45.0, 21.0)
            ),
            (
                "child",
                Rect::new(3.0, 3.0, 11.0, 11.0),
                Rect::new(3.0, 3.0, 11.0, 11.0)
            ),
        ],
        "content-only changes notify the widget, not the existing rect handler"
    );
}

#[test]
fn layout_updates_publish_semantics_even_if_the_widget_is_animating() {
    use crate::semantics::{Role, Semantics};
    use crate::style::px;
    use crate::tree::Dirty;

    struct ReportedHeight(f32);
    struct HeightKey;
    impl Widget for ReportedHeight {
        fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}

        fn animating(&self, _cx: &PaintCx<'_>) -> bool {
            true
        }

        fn semantics(&self) -> Option<Semantics> {
            let mut semantics = Semantics::new(Role::Label);
            semantics.value = Some(self.0.to_string());
            Some(semantics)
        }
    }

    let sibling_height = RwSignal::new(6.0);
    let report = RwSignal::new(0.0);
    let mut app = App::new(config(1.0), {
        let size = sibling_height.clone();
        move || {
            let read = report.clone();
            let write = report.clone();
            let size = size.clone();
            panel()
                .column()
                .child(
                    Element::new(ReportedHeight(0.0))
                        .height(px(8.0))
                        .shrink(0.0)
                        .bind(
                            HeightKey,
                            move || read.get(),
                            |widget, height| {
                                widget.0 = height;
                                Dirty::Paint
                            },
                        ),
                )
                .child(
                    panel()
                        .height(move || px(size.get()))
                        .shrink(0.0)
                        .on_layout(move |rect| write.set(rect.height())),
                )
        }
    });
    app.frame();
    let initial = app
        .semantics_nodes()
        .into_iter()
        .find(|node| node.role == Role::Label)
        .expect("the moving widget is projected");
    assert_eq!(initial.value.as_deref(), Some("6"));
    let _ = app.take_a11y_changes();

    sibling_height.set(12.0);
    app.frame();
    let changed = app.take_a11y_changes();
    assert!(
        changed.changed.contains(&initial.id),
        "same-frame layout updates publish incremental semantics"
    );
    let current = app
        .semantics_nodes()
        .into_iter()
        .find(|node| node.id == initial.id)
        .unwrap();
    assert_eq!(current.value.as_deref(), Some("12"));
}

#[test]
fn a_reveal_uses_the_geometry_after_layout_writes_settle() {
    use crate::geometry::Rect;
    use crate::style::{Overflow, px};

    let trigger_height = RwSignal::new(4.0);
    let space_height = RwSignal::new(12.0);
    let request = RwSignal::new(None::<Rect>);
    let offset = RwSignal::new(Point::default());
    let mut app = App::new(config(1.0), {
        let trigger_height = trigger_height.clone();
        let request = request.clone();
        let offset = offset.clone();
        move || {
            let trigger = trigger_height.clone();
            let measured = space_height.clone();
            let space = space_height.clone();
            let target = request.clone();
            let revealed = offset.clone();
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |point| revealed.set(point))
                .child(
                    panel()
                        .height(move || px(trigger.get()))
                        .shrink(0.0)
                        .on_layout(move |rect| {
                            measured.set(if rect.height() > 5.0 { 64.0 } else { 12.0 });
                        }),
                )
                .child(panel().height(move || px(space.get())).shrink(0.0))
                .child(
                    panel()
                        .height(px(8.0))
                        .shrink(0.0)
                        .focusable()
                        .reveal(move || target.get()),
                )
        }
    });
    app.frame();
    trigger_height.set(6.0);
    request.set(Some(Rect::new(0.0, 0.0, 40.0, 8.0)));
    app.frame();
    assert_eq!(
        offset.get().y,
        54.0,
        "the first frame reveals the target after its preceding row grows"
    );
}

#[test]
fn focus_and_explicit_reveals_do_not_repeat_when_scroll_only_writes_back() {
    use crate::geometry::Rect;
    use crate::style::{Overflow, px};

    let offset = RwSignal::new(Point::default());
    let mut app = App::new(config(1.0), {
        let offset = offset.clone();
        move || {
            let read = offset.clone();
            let write = offset.clone();
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .scroll_offset(move || read.get())
                .on_reveal(move |point| write.set(point))
                .child(panel().height(px(12.0)).shrink(0.0).focusable().autofocus())
                .child(panel().height(px(260.0)).shrink(0.0))
                .child(
                    panel()
                        .height(px(8.0))
                        .shrink(0.0)
                        .focusable()
                        .reveal(|| Some(Rect::new(0.0, 0.0, 40.0, 8.0))),
                )
        }
    });
    app.frame();
    assert_eq!(
        offset.get().y,
        256.0,
        "the explicit reveal prevails without replaying the earlier focus reveal"
    );
}

#[test]
fn a_nearest_reveal_survives_the_remount_preview_until_the_first_frame() {
    use crate::geometry::Rect;
    use crate::style::{Overflow, px};

    let mut app = App::new(config(1.0), panel);
    app.frame();
    let offset = RwSignal::new(Point::default());
    let space_height = RwSignal::new(0.0);
    let written = offset.clone();
    app.remount(move || {
        let space = space_height.clone();
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(move |point| written.set(point))
            .child(
                panel()
                    .height(px(6.0))
                    .shrink(0.0)
                    .on_layout(move |_| space_height.set(80.0)),
            )
            .child(panel().height(move || px(space.get())).shrink(0.0))
            .child(
                panel()
                    .height(px(8.0))
                    .shrink(0.0)
                    .reveal_in_nearest_view(|| Some(Rect::new(0.0, 0.0, 40.0, 8.0))),
            )
    });
    app.frame();
    assert_eq!(
        offset.get().y,
        70.0,
        "remount must keep the nearest reveal for the presented geometry"
    );
}

#[test]
fn file_hover_query_tracks_mounted_handlers_not_drop_only_targets() {
    let mut app = App::new(config(1.0), || panel().on_file_drop(|_, _| {}));
    app.frame();
    assert!(!app.wants_file_hover());
    app.remount(|| panel().child(panel().on_file_hover(|_| {})));
    app.frame();
    assert!(app.wants_file_hover());
    app.remount(panel);
    app.frame();
    assert!(!app.wants_file_hover());
}

#[test]
fn a_measured_reveal_reads_the_clipped_widgets_settled_layout() {
    use crate::geometry::Rect;
    use crate::style::{Overflow, px};
    struct Target(f32);
    impl Widget for Target {
        fn laid_out(&mut self, _: Rect, content: Rect) {
            self.0 = content.height();
        }
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
    }

    let height = RwSignal::new(8.0);
    let extent = RwSignal::new(42.0);
    let requested = RwSignal::new(false);
    let offset = RwSignal::new(Point::default());
    let mut app = App::new(config(1.0), {
        let available = extent.clone();
        let height = height.clone();
        let requested = requested.clone();
        let offset = offset.clone();
        move || {
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |p| offset.set(p))
                .child(panel().height(px(60.0)).shrink(0.0))
                .child(
                    panel()
                        .height(move || px(available.get()))
                        .shrink(0.0)
                        .clip(true)
                        .child(
                            Element::new(Target(0.0))
                                .height(move || px(height.get()))
                                .shrink(0.0)
                                .reveal_measured(move || {
                                    requested.get().then_some((
                                        RevealOrder::now(),
                                        |target: &Target, _| {
                                            Some(Rect::new(0.0, target.0 - 1.0, 1.0, target.0))
                                        },
                                    ))
                                }),
                        ),
                )
        }
    });
    app.frame();
    height.set(42.0);
    requested.set(true);
    app.frame();
    if app.needs_frame() {
        app.frame();
    }
    assert_eq!(offset.get().y, 78.0);

    height.set(92.0);
    requested.set(true);
    app.frame();
    assert!(app.needs_frame());
    extent.set(92.0);
    requested.set(false);
    app.frame();
    assert_eq!(
        offset.get().y,
        78.0,
        "withdrawing the request keeps the scroll position"
    );

    requested.set(true);
    app.frame();
    assert_eq!(
        offset.get().y,
        128.0,
        "settled geometry is available in the activation frame"
    );
    assert!(!app.needs_frame());
}

#[test]
fn remount_releases_a_measured_reveal_before_the_next_frame() {
    use crate::geometry::Rect;
    use crate::style::{Overflow, px};

    let mut counts = Vec::new();
    for queued in [false, true] {
        let token = Rc::new(());
        let held = Rc::downgrade(&token);
        let request = RwSignal::new(false);
        let active = request.clone();
        let reveal = request.clone();
        let mut config = config(1.0);
        config.viewport.height = 120.0;
        let mut app = App::new(config.clone(), move || {
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(|_| {})
                .child(
                    panel()
                        .height(move || px(if active.get() { 120.0 } else { 100.0 }))
                        .shrink(0.0)
                        .reveal_measured(move || {
                            if !reveal.get() {
                                return None;
                            }
                            let held = held.upgrade()?;
                            Some((RevealOrder::now(), move |_: &crate::widget::Panel, _| {
                                let _ = &held;
                                Some(Rect::new(0.0, 280.0, 4.0, 290.0))
                            }))
                        }),
                )
        });
        app.frame();
        request.set(true);
        if queued {
            App::new(config, panel).frame();
        } else {
            app.frame();
        }
        assert!(queued || app.needs_frame());
        app.remount(panel);
        counts.push(Rc::strong_count(&token));
    }
    assert_eq!(counts, [1, 1]);
}

#[test]
fn a_rejected_measured_scroll_returns_to_idle() {
    use crate::geometry::Rect;
    use crate::style::{Overflow, px};

    for (alternate_axes, reflow) in [(false, false), (true, false), (true, true)] {
        let requested = RwSignal::new(false);
        let active = requested.clone();
        let attempts = Rc::new(Cell::new(0));
        let observed = attempts.clone();
        let mut app = App::new(config(1.0), move || {
            let reset = RwSignal::new(Point::default());
            let offset = reset.clone();
            let spacer = RwSignal::new(0.0);
            let height = spacer.clone();
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .scroll_offset(move || offset.get())
                .on_reveal(move |wanted| {
                    observed.set(observed.get() + 1);
                    let accepted = if !alternate_axes {
                        Point::default()
                    } else if observed.get() % 2 == 1 {
                        Point {
                            x: wanted.x,
                            y: 0.0,
                        }
                    } else {
                        Point {
                            x: 0.0,
                            y: wanted.y,
                        }
                    };
                    if reflow {
                        spacer.set((observed.get() % 2) as f32);
                    }
                    reset.set(accepted);
                })
                .child(panel().height(move || px(height.get())).shrink(0.0))
                .child(
                    panel()
                        .width(px(if alternate_axes { 300.0 } else { 48.0 }))
                        .height(px(300.0))
                        .shrink(0.0)
                        .reveal_measured(move || {
                            active.get().then_some((
                                RevealOrder::now(),
                                move |_: &crate::widget::Panel, _| {
                                    let x = if alternate_axes { 280.0 } else { 0.0 };
                                    Some(Rect::new(x, 280.0, x + 4.0, 290.0))
                                },
                            ))
                        }),
                )
        });
        app.frame();
        let wakes = Rc::new(Cell::new(0));
        app.set_wake_callback({
            let wakes = wakes.clone();
            move || wakes.set(wakes.get() + 1)
        });
        requested.set(true);
        for _ in 0..if alternate_axes { 3 } else { 2 } {
            assert_eq!(wakes.replace(0), 1, "each attempt needs a redraw wake");
            app.frame();
        }
        assert_eq!(wakes.get(), 0, "a rejected request must stop waking");
        assert!(!app.needs_frame());
        assert_eq!(attempts.get(), if alternate_axes { 3 } else { 2 });
    }
}

#[test]
fn unrelated_reflow_does_not_repeat_a_rejected_scroll() {
    use crate::style::{Overflow, px};

    let request = RwSignal::new(None);
    let offset = RwSignal::new(Point::default());
    let read = offset.clone();
    let attempts = RwSignal::new(0usize);
    let count = attempts.clone();
    let height = attempts.clone();
    let mut app = App::new(scroll_config(), || {
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .scroll_offset(move || read.get())
            .on_reveal(move |_| {
                offset.set(Point::default());
                count.update(|n| *n += 1);
            })
            .child(measured_panel(request.clone()))
            .child(
                panel()
                    .shrink(0.0)
                    .height(move || px(10.0 + (height.get() % 2) as f32)),
            )
    });
    app.frame();
    request.set(Some(RevealOrder::now()));
    app.frame();
    app.frame();
    assert_eq!(attempts.get(), 2);
    assert!(!app.needs_frame());
}

#[test]
fn a_measured_reveal_can_scroll_past_the_previous_extent_once_it_grows() {
    use crate::geometry::Rect;
    use crate::style::{Overflow, px};

    for previous_limit in [0.0, 12.0] {
        let requested = RwSignal::new(false);
        let extent = RwSignal::new(24.0 + previous_limit);
        let offset = RwSignal::new(Point::default());
        let mut app = App::new(config(1.0), {
            let active = requested.clone();
            let height = extent.clone();
            let read = offset.clone();
            let write = offset.clone();
            move || {
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .scroll_offset(move || read.get())
                    .on_reveal(move |point| write.set(point))
                    .child(
                        panel()
                            .height(move || px(height.get()))
                            .shrink(0.0)
                            .reveal_measured(move || {
                                active.get().then_some((
                                    RevealOrder::now(),
                                    |_: &crate::widget::Panel, _| {
                                        Some(Rect::new(0.0, 68.0, 4.0, 72.0))
                                    },
                                ))
                            }),
                    )
            }
        });
        app.frame();
        requested.set(true);
        app.frame();
        assert_eq!(offset.get().y, previous_limit);
        assert!(app.needs_frame());

        extent.set(80.0);
        app.frame();
        assert_eq!(offset.get().y, 48.0);
        assert!(!app.needs_frame());

        offset.set(Point::default());
        app.frame();
        assert_eq!(offset.get().y, 0.0);
    }
}

#[test]
fn an_older_nearest_reveal_allows_the_measured_retry_to_finish() {
    check_nearest_during_retry(true, None);
}

#[test]
fn a_newer_nearest_reveal_supersedes_the_measured_retry() {
    check_nearest_during_retry(false, None);
}

#[test]
fn bound_scrolls_before_an_older_nearest_reveal_cancel_the_measured_retry() {
    for offset in [Point { x: 0.0, y: 75.0 }, Point { x: 20.0, y: 100.0 }] {
        check_nearest_during_retry(true, Some(offset));
    }
}

fn check_nearest_during_retry(older: bool, user_scroll: Option<Point>) {
    use crate::style::{Overflow, px};

    let marker_bottom = if user_scroll.is_some_and(|p| p.y < 100.0) {
        200.0
    } else {
        8.0
    };
    let visible = RwSignal::new(false);
    let shown = visible.clone();
    let nearest = RwSignal::new(older);
    let enabled = nearest.clone();
    let measured = RwSignal::new(None);
    let request = measured.clone();
    let height = RwSignal::new(200.0);
    let extent = height.clone();
    let offset = RwSignal::new(Point::default());
    let bound = offset.clone();
    let write = offset.clone();
    let calls = Rc::new(RefCell::new(Vec::new()));
    let recorded = calls.clone();
    let mut app = App::new(
        AppConfig {
            viewport: Size::new(180.0, 100.0),
            ..config(1.0)
        },
        || {
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .scroll_offset(move || bound.get())
                .on_reveal(move |p| {
                    recorded.borrow_mut().push(p);
                    write.set(p);
                })
                .child(
                    panel()
                        .height(px(10.0))
                        .shrink(0.0)
                        .hidden(move || !shown.get())
                        .reveal_in_nearest_view(move || {
                            enabled.get().then_some(Rect::new(
                                0.0,
                                marker_bottom - 8.0,
                                5.0,
                                marker_bottom,
                            ))
                        }),
                )
                .child(
                    panel()
                        .width(px(300.0))
                        .height(move || px(extent.get()))
                        .shrink(0.0)
                        .reveal_measured(move || {
                            Some((request.get()?, |_: &crate::widget::Panel, _| {
                                Some(Rect::new(0.0, 330.0, 10.0, 340.0))
                            }))
                        }),
                )
        },
    );
    app.frame();
    measured.set(Some(RevealOrder::now()));
    app.frame();
    assert_eq!(calls.take(), [Point { x: 0.0, y: 100.0 }]);
    assert!(app.needs_frame());

    if let Some(p) = user_scroll {
        offset.set(p);
    }
    height.set(400.0);
    visible.set(true);
    if !older {
        nearest.set(true);
    }
    app.frame();
    let mut expected = vec![Point {
        x: 0.0,
        y: (marker_bottom - 100.0).max(0.0),
    }];
    if older && user_scroll.is_none() {
        expected.push(Point { x: 0.0, y: 250.0 });
    }
    assert_eq!(calls.take(), expected);
    assert_eq!(offset.get(), *expected.last().unwrap());
    assert!(!app.needs_frame());
}

#[test]
fn a_bound_scroll_offset_supersedes_a_pending_measured_reveal() {
    use crate::geometry::Rect;
    use crate::style::{Overflow, px};

    let offset = RwSignal::new(Point::default());
    let read = offset.clone();
    let write = offset.clone();
    let mut app = App::new(config(1.0), move || {
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .scroll_offset(move || read.get())
            .on_reveal(move |point| write.set(point))
            .child(panel().height(px(40.0)).shrink(0.0).reveal_measured(|| {
                Some((RevealOrder::now(), |_: &crate::widget::Panel, _| {
                    Some(Rect::new(0.0, 68.0, 4.0, 72.0))
                }))
            }))
    });
    app.frame();
    assert!(app.needs_frame());
    offset.set(Point { x: 0.0, y: 4.0 });
    app.frame();
    assert_eq!(offset.get().y, 4.0);
    assert!(!app.needs_frame());
}

#[test]
fn a_measured_scroll_retries_when_a_binding_learns_the_new_extent() {
    use crate::geometry::Rect;
    use crate::style::{Overflow, px};

    for (target, expected) in [
        (Rect::new(80.0, 0.0, 84.0, 4.0), Point { x: 36.0, y: 0.0 }),
        (Rect::new(0.0, 68.0, 4.0, 72.0), Point { x: 0.0, y: 48.0 }),
    ] {
        let requested = RwSignal::new(false);
        let extent = RwSignal::new(config(1.0).viewport);
        let published = Rc::new(Cell::new(false));
        let offset = RwSignal::new(Point::default());
        let mut app = App::new(config(1.0), {
            let active = requested.clone();
            let width = extent.clone();
            let height = extent.clone();
            let published = published.clone();
            let read = offset.clone();
            let write = offset.clone();
            move || {
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .scroll_offset(move || read.get())
                    .on_reveal(move |point| {
                        write.set(if published.get() {
                            point
                        } else {
                            Point::default()
                        })
                    })
                    .child(
                        panel()
                            .width(move || px(width.get().width))
                            .height(move || px(height.get().height))
                            .shrink(0.0)
                            .reveal_measured(move || {
                                active.get().then_some((
                                    RevealOrder::now(),
                                    move |_: &crate::widget::Panel, _| Some(target),
                                ))
                            }),
                    )
            }
        });
        app.frame();
        requested.set(true);
        app.frame();
        extent.set(Size::new(120.0, 96.0));
        app.frame();
        assert_eq!(offset.get(), Point::default());
        assert!(app.needs_frame());
        published.set(true);
        app.frame();
        assert_eq!(offset.get(), expected);
        assert!(!app.needs_frame());
    }
}

fn growing_reveal_view(
    requested: &RwSignal<bool>,
    nearest: &RwSignal<Option<Rect>>,
) -> (App, RwSignal<Point>) {
    use crate::geometry::Rect;
    use crate::style::{Overflow, px};

    let nearest = nearest.clone();
    let offset = RwSignal::new(Point::default());
    let extent = RwSignal::new(100.0);
    let mut app = App::new(
        AppConfig {
            viewport: Size::new(420.0, 120.0),
            ..config(1.0)
        },
        {
            let height = extent.clone();
            let active = requested.clone();
            let written = offset.clone();
            move || {
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .on_reveal(move |point| written.set(point))
                    .child(
                        panel()
                            .height(px(20.0))
                            .shrink(0.0)
                            .focusable()
                            .reveal_in_nearest_view(move || nearest.get()),
                    )
                    .child(
                        panel()
                            .height(move || px(height.get()))
                            .shrink(0.0)
                            .reveal_measured(move || {
                                active.get().then_some((
                                    RevealOrder::now(),
                                    |_: &crate::widget::Panel, _| {
                                        Some(Rect::new(0.0, 1170.0, 4.0, 1190.0))
                                    },
                                ))
                            }),
                    )
            }
        },
    );
    app.frame();
    grow_after_one_frame(&mut app, extent, 1200.0);
    (app, offset)
}

fn grow_after_one_frame(app: &mut App, extent: RwSignal<f32>, full: f32) {
    let mut frames = 0;
    app.set_tick(move |_| {
        frames += 1;
        if frames == 2 {
            extent.set(full);
        }
    });
}

fn tab(app: &mut App) {
    press_tab(app, false);
}

fn press_tab(app: &mut App, shift: bool) {
    use crate::input::{Key, KeyEvent, Modifiers};
    app.handle_event(InputEvent::Key(KeyEvent {
        key: Key::Tab,
        pressed: true,
        repeat: false,
        modifiers: Modifiers {
            shift,
            ..Default::default()
        },
        text: None,
    }));
}

#[test]
fn keyboard_focus_supersedes_a_carried_measured_reveal() {
    let requested = RwSignal::new(false);
    let (mut app, offset) = growing_reveal_view(&requested, &RwSignal::new(None));
    requested.set(true);
    app.frame();
    assert!(app.needs_frame());
    assert_eq!(offset.get().y, 0.0);
    tab(&mut app);
    app.frame();
    assert!(app.focused().is_some());
    assert_eq!(offset.get().y, 0.0, "the focused first child stays visible");
    assert!(!app.needs_frame());
}

#[test]
fn nearest_navigation_supersedes_a_carried_measured_reveal() {
    let requested = RwSignal::new(false);
    let nearest = RwSignal::new(None);
    let (mut app, offset) = growing_reveal_view(&requested, &nearest);
    requested.set(true);
    app.frame();
    nearest.set(Some(Rect::new(0.0, 0.0, 4.0, 10.0)));
    app.frame();
    assert_eq!(offset.get().y, 0.0);
    assert!(!app.needs_frame());
}

#[test]
fn a_fresh_measured_reveal_after_tab_reaches_its_target_on_redraw() {
    let requested = RwSignal::new(false);
    let (mut app, offset) = growing_reveal_view(&requested, &RwSignal::new(None));
    let wakes = Rc::new(Cell::new(0));
    app.set_wake_callback({
        let wakes = wakes.clone();
        move || wakes.set(wakes.get() + 1)
    });
    tab(&mut app);
    requested.set(true);
    wakes.set(0);
    app.frame();
    assert_eq!(offset.get().y, 0.0);
    assert_eq!(wakes.replace(0), 1, "the retry wakes the event loop");
    app.frame();
    assert_eq!(offset.get().y, 1090.0);
    assert_eq!(wakes.get(), 0);
    assert!(!app.needs_frame());
}

#[test]
fn paint_writes_after_a_measured_retry_wake_one_more_frame() {
    use crate::style::{Overflow, px};

    struct Report(RwSignal<bool>);
    impl Widget for Report {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {
            self.0.set(false);
            self.0.set(true);
        }
    }

    let requested = RwSignal::new(false);
    let active = requested.clone();
    let extent = RwSignal::new(24.0);
    let height = extent.clone();
    let painted = RwSignal::new(false);
    let report = painted.clone();
    let mut app = App::new(config(1.0), move || {
        let read = report.clone();
        let revealed = RwSignal::new(false);
        let shown = revealed.clone();
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(move |_| revealed.set(true))
            .background(move || {
                if read.get() {
                    Color::BLACK.into()
                } else {
                    Color::WHITE.into()
                }
            })
            .child(
                panel()
                    .column()
                    .height(move || px(height.get()))
                    .shrink(0.0)
                    .reveal_measured(move || {
                        active
                            .get()
                            .then_some((RevealOrder::now(), |_: &crate::widget::Panel, _| {
                                Some(Rect::new(0.0, 96.0, 4.0, 100.0))
                            }))
                    })
                    .child(panel().grow(1.0))
                    .child(
                        Element::new(Report(report))
                            .height(px(4.0))
                            .shrink(0.0)
                            .hidden(move || !shown.get()),
                    ),
            )
    });
    app.frame();
    grow_after_one_frame(&mut app, extent, 100.0);
    let wakes = Rc::new(Cell::new(0));
    app.set_wake_callback({
        let wakes = wakes.clone();
        move || wakes.set(wakes.get() + 1)
    });
    requested.set(true);
    wakes.set(0);
    app.frame();
    assert!(!painted.get());
    assert_eq!(wakes.replace(0), 1);
    app.frame();
    assert!(painted.get());
    assert_eq!(wakes.replace(0), 1, "both paint writes share one redraw");
    app.frame();
    assert_eq!(wakes.get(), 0);
    assert!(!app.needs_frame());
}

#[test]
fn keyboard_focus_supersedes_a_queued_measured_reveal() {
    let requested = RwSignal::new(false);
    let (mut app, offset) = growing_reveal_view(&requested, &RwSignal::new(None));
    requested.set(true);
    App::new(config(1.0), panel).frame();
    tab(&mut app);
    app.frame();
    assert!(!app.needs_frame());
    assert!(app.focused().is_some());
    assert_eq!(offset.get().y, 0.0, "the focused first child stays visible");
}

#[test]
fn horizontal_clamping_preserves_a_vertical_reveal_until_the_reader_scrolls() {
    use crate::style::{Overflow, px};

    for reader_scroll in [false, true] {
        let active = RwSignal::new(false);
        let extent = RwSignal::new(24.0);
        let offset = RwSignal::new(Point { x: 120.0, y: 0.0 });
        let mut app = App::new(config(1.0), {
            let width = active.clone();
            let height = extent.clone();
            let request = active.clone();
            let read = offset.clone();
            let write = offset.clone();
            move || {
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .scroll_offset(move || read.get())
                    .on_reveal(move |point| write.set(point))
                    .child(
                        panel()
                            .width(move || px(if width.get() { 100.0 } else { 200.0 }))
                            .height(move || px(height.get()))
                            .shrink(0.0)
                            .reveal_measured(move || {
                                request.get().then(|| {
                                    (RevealOrder::now(), |_: &crate::widget::Panel, _| {
                                        Some(Rect::new(80.0, 160.0, 84.0, 164.0))
                                    })
                                })
                            }),
                    )
            }
        });
        app.frame();
        active.set(true);
        app.frame();
        assert!(app.needs_frame());
        extent.set(200.0);
        let y = if reader_scroll { 6.0 } else { 0.0 };
        offset.set(Point { x: 52.0, y });
        app.frame();
        assert_eq!(
            offset.get(),
            Point {
                x: 52.0,
                y: if reader_scroll { y } else { 140.0 }
            }
        );
        assert!(!app.needs_frame());
    }
}

#[test]
fn a_measured_reveal_from_an_input_handler_follows_its_gesture() {
    use crate::input::{Handled, Key, KeyEvent, PointerButton};
    use crate::style::{Overflow, px};

    let position = Point { x: 2.0, y: 2.0 };
    for event in [
        None,
        Some(InputEvent::Key(KeyEvent {
            key: Key::Tab,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
            text: None,
        })),
        Some(InputEvent::PointerDown {
            position,
            button: PointerButton::Primary,
        }),
        Some(InputEvent::Wheel {
            delta: Point { x: 0.0, y: 1.0 },
        }),
    ] {
        let from_focus = event.is_none();
        let from_key = matches!(event, Some(InputEvent::Key(_)));
        let offset = RwSignal::new(Point::default());
        let write = offset.clone();
        let mut app = App::new(config(1.0), move || {
            let activation = RwSignal::new(None);
            let read = activation.clone();
            let jump = move || activation.set(Some(RevealOrder::now()));
            let key = jump.clone();
            let button = jump.clone();
            let wheel = jump.clone();
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |p| write.set(p))
                .on_key_capture(move |_| {
                    if from_key {
                        key();
                    }
                    Handled::No
                })
                .child(
                    panel()
                        .focusable()
                        .height(px(8.0))
                        .shrink(0.0)
                        .on_press(|| {})
                        .on_button_down(move |_| {
                            button();
                            Handled::No
                        })
                        .on_wheel(move |_| {
                            wheel();
                            Handled::Yes
                        })
                        .on_focus(move |focused| {
                            if focused && from_focus {
                                jump();
                            }
                        }),
                )
                .child(
                    panel()
                        .height(px(96.0))
                        .shrink(0.0)
                        .reveal_measured(move || {
                            Some((read.get()?, |_: &crate::widget::Panel, _| {
                                Some(Rect::new(0.0, 90.0, 4.0, 96.0))
                            }))
                        }),
                )
        });
        app.frame();
        if let Some(event) = event {
            app.handle_event(InputEvent::PointerMoved { position });
            app.handle_event(event);
        } else {
            tab(&mut app);
        }
        app.frame();
        assert_eq!(
            offset.get().y,
            80.0,
            "focus handler {from_focus}, key handler {from_key}"
        );
    }
}

fn measured_panel(request: RwSignal<Option<RevealOrder>>) -> Element<crate::widget::Panel> {
    panel()
        .height(crate::style::px(800.0))
        .shrink(0.0)
        .reveal_measured(move || {
            Some((request.get()?, |_: &crate::widget::Panel, _| {
                Some(Rect::new(0.0, 780.0, 8.0, 800.0))
            }))
        })
}

fn scroll_config() -> AppConfig {
    AppConfig {
        viewport: Size {
            width: 420.0,
            height: 120.0,
        },
        ..config(1.0)
    }
}

#[test]
fn clearing_focus_in_a_trap_competes_with_a_measured_reveal_in_event_order() {
    for queued in [false, true] {
        for jump in ["before clear", "after clear", "on blur"] {
            let request = RwSignal::new(None);
            let blur = request.clone();
            let offset = Rc::new(Cell::new(0.0));
            let write = offset.clone();
            let trap = crate::element::FocusTarget::default();
            let mut app = App::new(scroll_config(), || {
                panel()
                    .column()
                    .focus_target(&trap)
                    .trap_focus()
                    .overflow(crate::style::Overflow::Scroll)
                    .on_reveal(move |point| write.set(point.y))
                    .child(
                        panel()
                            .focusable()
                            .autofocus()
                            .height(crate::style::px(20.0))
                            .shrink(0.0)
                            .on_focus(move |focused| {
                                if !focused && jump == "on blur" {
                                    blur.set(Some(RevealOrder::now()));
                                }
                            })
                            .on_key(|_| {
                                crate::element::clear_focus();
                                crate::input::Handled::Yes
                            }),
                    )
                    .child(measured_panel(request.clone()))
            });
            app.frame();
            let trap = trap.mounted().expect("the trap is mounted").0;
            assert!(app.focused().is_some() && app.focused() != Some(trap));
            if jump == "before clear" {
                request.set(Some(RevealOrder::now()));
            }
            if queued {
                tab(&mut app);
            } else {
                app.clear_focus();
            }
            if jump == "after clear" {
                request.set(Some(RevealOrder::now()));
            }
            app.frame();
            assert_eq!(app.focused(), Some(trap));
            assert_eq!(
                offset.get(),
                if jump == "before clear" { 0.0 } else { 700.0 },
                "queued {queued}, jump {jump}"
            );
        }
    }
}

#[test]
fn queued_focus_when_competes_in_binding_order() {
    for (focus_first, disabled) in [(true, false), (false, false), (false, true)] {
        let request = RwSignal::new(None);
        let wanted = RwSignal::new(false);
        let read = wanted.clone();
        let blocked = RwSignal::new(false);
        let read_disabled = blocked.clone();
        let notified = Rc::new(Cell::new(false));
        let on_focus = notified.clone();
        let offset = Rc::new(Cell::new(0.0));
        let write = offset.clone();
        let mut app = App::new(scroll_config(), || {
            panel()
                .column()
                .overflow(crate::style::Overflow::Scroll)
                .on_reveal(move |point| write.set(point.y))
                .child(
                    panel()
                        .height(crate::style::px(20.0))
                        .shrink(0.0)
                        .focusable()
                        .disabled(move || read_disabled.get())
                        .on_focus(move |focused| on_focus.set(focused))
                        .focus_when(move || read.get()),
                )
                .child(measured_panel(request.clone()))
        });
        app.frame();
        if focus_first {
            wanted.set(true);
        } else {
            request.set(Some(RevealOrder::now()));
        }
        App::new(scroll_config(), panel).frame();
        if focus_first {
            request.set(Some(RevealOrder::now()));
        } else {
            blocked.set(disabled);
            wanted.set(true);
        }
        app.frame();
        assert_eq!(app.focused().is_some(), !disabled);
        assert_eq!(notified.get(), !disabled);
        assert_eq!(
            offset.get(),
            if focus_first || disabled { 700.0 } else { 0.0 }
        );
    }
}

#[test]
fn queued_nearest_reveal_requires_a_live_destination() {
    check_navigation_destination("nearest");
}

#[test]
fn queued_focus_when_requires_a_live_destination() {
    check_navigation_destination("focus when");
}

#[test]
fn tab_requires_a_live_destination() {
    check_navigation_destination("tab");
}

fn check_navigation_destination(navigation: &str) {
    use crate::style::{Overflow, px};

    for clean in [false, true] {
        let request = RwSignal::new(None);
        let wanted = RwSignal::new(false);
        let read = wanted.clone();
        let owner = Rc::new(RefCell::new(None));
        let capture = owner.clone();
        let scrolls = Rc::new(RefCell::new(Vec::new()));
        let record = scrolls.clone();
        let mut app = App::new(scroll_config(), || {
            let destination = panel().height(px(20.0)).shrink(0.0).on_layout(move |_| {
                capture.replace(Owner::current());
            });
            let destination = match navigation {
                "focus when" => destination.focusable().focus_when(move || read.get()),
                "tab" => destination.focusable(),
                "nearest" => destination.reveal_in_nearest_view(move || {
                    read.get().then_some(Rect::new(0.0, 0.0, 8.0, 20.0))
                }),
                _ => unreachable!(),
            };
            panel()
                .focusable()
                .autofocus()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |point| record.borrow_mut().push(point.y))
                .child(measured_panel(request.clone()))
                .child(destination)
        });
        app.frame();
        let initial_focus = app.focused().unwrap();
        request.set(Some(RevealOrder::now()));
        wanted.set(true);
        App::new(scroll_config(), panel).frame();
        if clean {
            owner.take().unwrap().cleanup();
        }
        if navigation == "tab" {
            tab(&mut app);
        }
        app.frame();
        assert_eq!(*scrolls.borrow(), [if clean { 680.0 } else { 700.0 }]);
        assert_eq!(
            app.focused().unwrap() == initial_focus,
            clean || navigation == "nearest"
        );
        assert!(!app.needs_frame());
    }
}

#[test]
fn queued_focus_target_and_fallback_require_live_stops() {
    use crate::element::FocusTarget;
    use crate::style::{Overflow, px};

    for primary_live in [false, true] {
        for fallback_live in [false, true] {
            let request = RwSignal::new(None);
            let primary = FocusTarget::default();
            let fallback = FocusTarget::default();
            let owners = [Cell::new(None), Cell::new(None)].map(Rc::new);
            let stop = |target: &FocusTarget, index: usize| {
                let capture = owners[index].clone();
                panel().focus_target(target).shrink(0.0).child(
                    panel().focusable().height(px(20.0)).on_layout(move |_| {
                        capture.set(Owner::current());
                    }),
                )
            };
            let scrolls = Rc::new(RefCell::new(Vec::new()));
            let record = scrolls.clone();
            let mut app = App::new(scroll_config(), || {
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .on_reveal(move |point| record.borrow_mut().push(point.y))
                    .child(measured_panel(request.clone()))
                    .child(stop(&primary, 0))
                    .child(stop(&fallback, 1))
            });
            app.frame();
            request.set(Some(RevealOrder::now()));
            primary.request_focus(Some(&fallback));
            for (owner, live) in owners.iter().zip([primary_live, fallback_live]) {
                if !live {
                    owner.take().unwrap().cleanup();
                }
            }
            app.frame();
            let expected = if primary_live {
                700.0
            } else if fallback_live {
                720.0
            } else {
                680.0
            };
            assert_eq!(*scrolls.borrow(), [expected]);
            assert_eq!(app.focused().is_some(), primary_live || fallback_live);
        }
    }
}

#[test]
fn cleaned_ordered_rectangle_preserves_replacement_and_selection() {
    use crate::element::GestureOrder;
    use crate::style::{Overflow, px};

    for caret in [false, true] {
        for clean in [false, true] {
            let earlier = RwSignal::new(None);
            let read = earlier.clone();
            let later = RwSignal::new(None);
            let rect = later.clone();
            let app_owner = Cell::new(None);
            let owner = Rc::new(Cell::new(None));
            let capture = owner.clone();
            let scrolls = Rc::new(RefCell::new(Vec::new()));
            let record = scrolls.clone();
            let mut app = App::new(scroll_config(), || {
                app_owner.set(Owner::current());
                let first = if caret {
                    measured_panel(read)
                } else {
                    panel()
                        .height(px(800.0))
                        .shrink(0.0)
                        .reveal(move || read.get().map(|_| Rect::new(0.0, 780.0, 8.0, 800.0)))
                };
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .on_reveal(move |point| record.borrow_mut().push(point.y))
                    .child(first)
                    .child(
                        panel()
                            .height(px(20.0))
                            .shrink(0.0)
                            .on_layout(move |_| {
                                capture.set(Owner::current());
                            })
                            .reveal_ordered(move || {
                                Some((rect.get()?, || Some(Rect::new(0.0, 0.0, 8.0, 20.0))))
                            }),
                    )
            });
            app.frame();
            earlier.set(Some(RevealOrder::now()));
            App::new(scroll_config(), panel).frame();
            let order = caret.then(|| {
                app_owner
                    .take()
                    .unwrap()
                    .with(GestureOrder::selection_changed)
            });
            later.set(Some(order));
            App::new(scroll_config(), panel).frame();
            if clean {
                owner.take().unwrap().cleanup();
            }
            app.frame();
            if clean {
                assert!(scrolls.borrow().is_empty());
            } else {
                assert_eq!(*scrolls.borrow(), [700.0]);
            }
        }
    }
}

#[test]
fn tab_without_a_destination_preserves_a_measured_reveal() {
    let request = RwSignal::new(None);
    let offset = Rc::new(Cell::new(0.0));
    let write = offset.clone();
    let mut app = App::new(scroll_config(), || {
        panel()
            .column()
            .overflow(crate::style::Overflow::Scroll)
            .on_reveal(move |point| write.set(point.y))
            .child(measured_panel(request.clone()))
    });
    app.frame();
    request.set(Some(RevealOrder::now()));
    tab(&mut app);
    app.frame();
    assert_eq!(app.focused(), None);
    assert_eq!(offset.get(), 680.0);
}

#[test]
fn a_handled_wheel_preserves_the_wrapped_focus_reveal() {
    for shift in [false, true] {
        check_wrapped_focus_after_wheel(shift, false);
    }
}

#[test]
fn a_handled_wheel_cancels_a_prepared_jump_without_revealing_the_wrapped_focus() {
    for shift in [false, true] {
        check_wrapped_focus_after_wheel(shift, true);
    }
}

fn check_wrapped_focus_after_wheel(shift: bool, prepared: bool) {
    use crate::input::{Handled, Modifiers};
    use crate::style::{Overflow, px};

    let request = RwSignal::new(None);
    let offset = RwSignal::new(Point::default());
    let read = offset.clone();
    let wheel = offset.clone();
    let reveal = offset.clone();
    let mut app = App::new(
        AppConfig {
            viewport: Size::new(100.0, 100.0),
            ..config(1.0)
        },
        || {
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .scroll_offset(move || read.get())
                .on_reveal(move |p| reveal.set(p))
                .on_wheel(move |delta| {
                    wheel.update(|p| p.y += delta.y);
                    Handled::Yes
                })
                .child(panel().height(px(20.0)).shrink(0.0).focusable())
                .child(if prepared {
                    measured_panel(request.clone())
                } else {
                    panel().height(px(480.0)).shrink(0.0)
                })
        },
    );
    app.frame();
    tab(&mut app);
    app.frame();
    let focused = app.focused().unwrap();
    offset.set(Point { x: 0.0, y: 200.0 });
    app.frame();
    let jump = RevealOrder::now();
    if prepared {
        app.root().with(|| jump.prepare(None, || true));
        app.frame();
    }
    app.handle_event(InputEvent::PointerMoved {
        position: Point { x: 5.0, y: 5.0 },
    });
    press_tab(&mut app, shift);
    app.handle_event(InputEvent::ModifiersChanged(Modifiers::default()));
    app.handle_event(InputEvent::Wheel {
        delta: Point { x: 0.0, y: 40.0 },
    });
    assert_eq!(offset.get().y, 240.0);
    app.frame();
    let expected = if prepared { 240.0 } else { 0.0 };
    assert_eq!(offset.get().y, expected, "shift {shift}");
    assert_eq!(app.focused(), Some(focused));
    if prepared {
        request.set(Some(jump));
        app.frame();
        assert_eq!(offset.get().y, expected);
    }
}

#[test]
fn settled_geometry_tab_wrapping_to_the_same_stop_preserves_the_request() {
    for shift in [false, true] {
        for case in ["measured", "reject", "hidden", "live"] {
            let fixed = RwSignal::new(None);
            let read_fixed = fixed.clone();
            let request = RwSignal::new(None);
            let offset = Rc::new(Cell::new(0.0));
            let write = offset.clone();
            let mounted = RwSignal::new(true);
            let visible = mounted.clone();
            let unmount = mounted.clone();
            let position = RwSignal::new(Point::default());
            let read = position.clone();
            let destination = request.clone();
            let mut app = App::new(scroll_config(), || {
                panel()
                    .column()
                    .overflow(crate::style::Overflow::Scroll)
                    .scroll_offset(move || read.get())
                    .on_reveal(move |point| {
                        write.set(point.y);
                        if point.y == 0.0 {
                            unmount.set(false);
                        }
                    })
                    .child(
                        panel()
                            .height(crate::style::px(0.0))
                            .hidden(case == "hidden")
                            .reveal(move || read_fixed.get()),
                    )
                    .child(
                        panel()
                            .height(crate::style::px(20.0))
                            .shrink(0.0)
                            .focusable(),
                    )
                    .child(
                        crate::element::show(
                            move || visible.get(),
                            move || measured_panel(destination.clone()),
                        )
                        .shrink(0.0),
                    )
            });
            app.frame();
            tab(&mut app);
            app.frame();
            let focused = app.focused().unwrap();
            position.set(Point { x: 0.0, y: 80.0 });
            app.frame();
            if matches!(case, "hidden" | "live") {
                fixed.set(Some(Rect::new(0.0, 400.0, 8.0, 420.0)));
            }
            if case != "measured" {
                app.root
                    .owner
                    .with(|| RevealOrder::now().prepare(None, || false));
            } else {
                request.set(Some(RevealOrder::now()));
            }
            press_tab(&mut app, shift);
            app.frame();
            assert_eq!(app.focused(), Some(focused));
            assert_eq!(
                mounted.get(),
                matches!(case, "measured" | "live"),
                "{case} shift {shift}"
            );
            assert_eq!(
                offset.get(),
                match case {
                    "measured" => 700.0,
                    "live" => 300.0,
                    _ => 0.0,
                },
                "{case} shift {shift}"
            );
            tab(&mut app);
            app.frame();
            assert_eq!(offset.get(), 0.0, "a standalone Tab reveals the focus");
        }
    }
}

#[test]
fn a_measured_activation_is_delivered_only_once_across_mounts() {
    use crate::style::Overflow;

    for stage in [
        "delivered",
        "queued preparation",
        "accepted preparation",
        "queued query",
    ] {
        let request = RwSignal::new(None);
        let read = request.clone();
        let offset = Rc::new(Cell::new(0.0));
        let write = offset.clone();
        let build = move || {
            let read = read.clone();
            let write = write.clone();
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |point| write.set(point.y))
                .child(measured_panel(read))
        };
        let mut app = if stage.ends_with("preparation") {
            let order = RevealOrder::now();
            request.set(Some(order.clone()));
            let mut app = App::new(scroll_config(), move || {
                order.prepare(None, move || {
                    assert_eq!(stage, "accepted preparation");
                    true
                });
                panel()
            });
            if stage == "accepted preparation" {
                app.frame();
            }
            app
        } else {
            let mut app = App::new(scroll_config(), build.clone());
            app.frame();
            request.set(Some(RevealOrder::now()));
            if stage == "queued query" {
                App::new(scroll_config(), panel).frame();
            } else {
                app.frame();
                app.frame();
                assert!(!app.needs_frame());
                assert_eq!(offset.get(), 680.0);
            }
            app
        };
        offset.set(0.0);
        app.remount(build);
        app.frame();
        app.frame();
        assert!(!app.needs_frame());
        assert_eq!(offset.get(), 0.0, "{stage}");
        request.set(Some(RevealOrder::now()));
        app.frame();
        assert_eq!(offset.get(), 680.0);
    }
}

#[test]
fn reveal_preparation_releases_its_initiating_owner() {
    let child = RefCell::new(None);
    let mut app = App::new(config(1.0), || {
        child.replace(Some(Owner::current().unwrap().child()));
        panel()
    });
    app.frame();
    let cleaned = Rc::new(Cell::new(false));
    let cleanup = cleaned.clone();
    let called = Rc::new(Cell::new(false));
    let callback = called.clone();
    let child = child.take().unwrap();
    child.with(|| {
        Owner::on_cleanup(move || cleanup.set(true));
        RevealOrder::now().prepare(None, move || {
            callback.set(true);
            true
        });
    });
    drop(child);
    assert!(
        cleaned.get(),
        "dropping the last handle must clean the scope before the frame"
    );
    app.frame();
    assert!(!called.get());
    assert_eq!(Rc::strong_count(&called), 1);
}

#[test]
fn deferred_reveal_preparation_runs_only_in_a_live_owner() {
    for drop_on_focus in [false, true] {
        let holder = Rc::new(RefCell::new(None));
        let on_focus = holder.clone();
        let target = crate::element::FocusTarget::default();
        let mut app = App::new(config(1.0), || {
            holder.replace(Some(Owner::current().unwrap().child()));
            panel()
                .focusable()
                .focus_target(&target)
                .on_focus(move |focused| {
                    if focused && drop_on_focus {
                        on_focus.take();
                    }
                })
        });
        app.frame();
        target.request_focus(None);
        let called = Rc::new(Cell::new(false));
        let callback = called.clone();
        let cleaned = Rc::new(Cell::new(false));
        let cleanup = cleaned.clone();
        let release = Rc::downgrade(&holder);
        holder.borrow().as_ref().unwrap().with(|| {
            RevealOrder::now().prepare(None, move || {
                callback.set(true);
                let on_drop = cleanup.clone();
                Owner::on_cleanup(move || on_drop.set(true));
                release.upgrade().unwrap().take();
                assert!(cleanup.get(), "the callback retained its owner");
                true
            });
        });
        app.frame();
        assert!(app.focused().is_some());
        assert_eq!(called.get(), !drop_on_focus);
        assert_eq!(cleaned.get(), !drop_on_focus);
        assert_eq!(Rc::strong_count(&called), 1);
    }
}

#[test]
fn stale_reveal_preparation_preserves_an_earlier_live_request() {
    let child = RefCell::new(None);
    let live = Rc::new(Cell::new(false));
    let prepared = live.clone();
    let mut app = App::new(config(1.0), || {
        let owner = Owner::current().unwrap();
        RevealOrder::now().prepare(None, move || {
            prepared.set(true);
            true
        });
        let stale = owner.child();
        stale.with(|| {
            RevealOrder::now().prepare(None, || panic!("dropped owner prepared a reveal"))
        });
        child.replace(Some(stale));
        panel()
    });
    child.take();
    app.frame();
    assert!(live.get());
}

#[test]
fn discarded_preparations_preserve_an_independent_measured_activation() {
    for peer_first in [false, true] {
        for discarded in [1, 2] {
            let owner = RefCell::new(None);
            let request = RwSignal::new(None);
            let offset = Rc::new(Cell::new(0.0));
            let write = offset.clone();
            let mut app = App::new(scroll_config(), || {
                owner.replace(Owner::current());
                panel()
                    .column()
                    .overflow(crate::style::Overflow::Scroll)
                    .on_reveal(move |point| write.set(point.y))
                    .child(measured_panel(request.clone()))
            });
            app.frame();
            request.set(Some(RevealOrder::now()));
            if peer_first {
                App::new(scroll_config(), panel).frame();
            }
            let mut retired = Vec::new();
            for _ in 0..discarded {
                let child = owner.borrow().as_ref().unwrap().child();
                let order = RevealOrder::now();
                child.with(|| order.prepare(None, || panic!("dead preparation ran")));
                retired.push(order);
            }
            app.frame();
            assert_eq!(
                offset.get(),
                680.0,
                "peer {peer_first}, discarded {discarded}"
            );
            for order in retired {
                offset.set(0.0);
                app.remount(|| {
                    panel()
                        .column()
                        .overflow(crate::style::Overflow::Scroll)
                        .on_reveal({
                            let write = offset.clone();
                            move |point| write.set(point.y)
                        })
                        .child(measured_panel(RwSignal::new(Some(order))))
                });
                app.frame();
                assert_eq!(offset.get(), 0.0, "retired activation replayed");
            }
        }
    }
}

#[test]
fn measured_reveals_use_the_smaller_of_nested_scroll_heights() {
    for inner in [60.0_f32, 180.0] {
        let seen = Rc::new(Cell::new(None));
        let capture = seen.clone();
        let mut app = App::new(scroll_config(), || {
            panel()
                .column()
                .overflow(crate::style::Overflow::Scroll)
                .on_reveal(|_| {})
                .child(
                    panel()
                        .column()
                        .height(crate::style::px(inner))
                        .shrink(0.0)
                        .overflow(crate::style::Overflow::Scroll)
                        .on_reveal(|_| {})
                        .child(
                            panel()
                                .height(crate::style::px(300.0))
                                .shrink(0.0)
                                .reveal_measured(move || {
                                    let capture = capture.clone();
                                    Some((
                                        RevealOrder::now(),
                                        move |_: &crate::widget::Panel, height| {
                                            capture.set(Some(height));
                                            None
                                        },
                                    ))
                                }),
                        ),
                )
        });
        app.frame();
        assert_eq!(seen.get(), Some(inner.min(120.0)));
    }
}

#[test]
fn losing_the_preparing_owner_during_focus_keeps_the_live_reveal() {
    let request = RwSignal::new(None);
    let holder = Rc::new(RefCell::new(None));
    let release = holder.clone();
    let focus = crate::element::FocusTarget::default();
    let offset = Rc::new(Cell::new(0.0));
    let write = offset.clone();
    let mut app = App::new(scroll_config(), || {
        holder.replace(Some(Owner::current().unwrap().child()));
        panel()
            .column()
            .overflow(crate::style::Overflow::Scroll)
            .on_reveal(move |point| write.set(point.y))
            .focusable()
            .focus_target(&focus)
            .on_focus(move |focused| {
                if focused {
                    release.take();
                }
            })
            .child(measured_panel(request.clone()))
    });
    app.frame();
    focus.request_focus(None);
    request.set(Some(RevealOrder::now()));
    holder
        .borrow()
        .as_ref()
        .unwrap()
        .with(|| RevealOrder::now().prepare(None, || panic!("dead preparation ran")));
    app.frame();
    assert!(holder.borrow().is_none());
    assert_eq!(offset.get(), 680.0);
}

fn reveal_destination(
    target: Element<crate::widget::Panel>,
    action: &str,
    blocked: RwSignal<bool>,
) -> Element<crate::widget::Panel> {
    use crate::animation::Spring;
    match action {
        "exit" => target.exit(Spring::SMOOTH),
        "exit ancestor" => panel().exit(Spring::SMOOTH).child(target),
        "disable" => target.disabled(move || blocked.get()),
        "disable ancestor" => panel().disabled(move || blocked.get()).child(target),
        "hide ancestor" | "show ancestor" => panel().hidden(move || blocked.get()).child(target),
        _ => target,
    }
}

#[test]
fn latest_live_measured_binding_wins_the_update_batch() {
    use crate::element::show;
    use crate::style::{Overflow, px};
    use crate::widget::Panel;

    for peer in ["never", "after first", "after both"] {
        for (action, expected) in [
            ("withdraw", 680.0),
            ("remove", 680.0),
            ("exit", 680.0),
            ("exit ancestor", 680.0),
            ("hide ancestor", 680.0),
            ("show ancestor", 1180.0),
            ("disable", 680.0),
            ("disable ancestor", 1180.0),
            ("replace", 1180.0),
            ("change bounds", 1080.0),
            ("missing bounds", 680.0),
            ("older order", 680.0),
            ("replace then withdraw", 680.0),
            ("keep", 1180.0),
            ("renew first", 680.0),
            ("withdraw both", 0.0),
        ] {
            let first = RwSignal::new(None);
            let second = RwSignal::new(None);
            let mounted = RwSignal::new(true);
            let visible = mounted.clone();
            let blocked = RwSignal::new(action == "show ancestor");
            let change = blocked.clone();
            let read = second.clone();
            let queried = Rc::new(Cell::new(0));
            let calls = queried.clone();
            let offset = Rc::new(Cell::new(0.0));
            let write = offset.clone();
            let mut app = App::new(scroll_config(), || {
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .on_reveal(move |point| write.set(point.y))
                    .child(measured_panel(first.clone()))
                    .child(
                        show(
                            move || visible.get(),
                            move || {
                                let read = read.clone();
                                let calls = calls.clone();
                                let target = panel().height(px(500.0)).shrink(0.0).reveal_measured(
                                    move || {
                                        let (order, bottom) = read.get()?;
                                        let calls = calls.clone();
                                        Some((order, move |_: &Panel, _| {
                                            calls.set(calls.get() + 1);
                                            if bottom == 0.0 {
                                                return None;
                                            }
                                            Some(Rect::new(0.0, bottom - 20.0, 8.0, bottom))
                                        }))
                                    },
                                );
                                reveal_destination(target, action, blocked.clone())
                            },
                        )
                        .shrink(0.0),
                    )
            });
            app.frame();
            let earlier = RevealOrder::now();
            first.set(Some(RevealOrder::now()));
            if peer == "after first" {
                App::new(scroll_config(), panel).frame();
            }
            let later = RevealOrder::now();
            second.set(Some((later.clone(), 500.0)));
            if peer == "after both" {
                App::new(scroll_config(), panel).frame();
            }
            match action {
                "withdraw" => second.set(None),
                "remove" | "exit" | "exit ancestor" => mounted.set(false),
                "hide ancestor" | "disable" | "disable ancestor" => change.set(true),
                "show ancestor" => change.set(false),
                "replace" => second.set(Some((RevealOrder::now(), 500.0))),
                "change bounds" => second.set(Some((later.clone(), 400.0))),
                "missing bounds" => second.set(Some((later.clone(), 0.0))),
                "older order" => second.set(Some((earlier, 500.0))),
                "replace then withdraw" => {
                    second.set(Some((RevealOrder::now(), 500.0)));
                    if peer == "after both" {
                        App::new(scroll_config(), panel).frame();
                    }
                    second.set(None);
                }
                "renew first" => first.set(Some(RevealOrder::now())),
                "withdraw both" => {
                    first.set(None);
                    second.set(None);
                }
                "keep" => {}
                _ => unreachable!(),
            }
            app.frame();
            if action == "show ancestor" {
                app.frame();
            }
            assert_eq!(offset.get(), expected, "peer {peer}, {action}");
            assert_eq!(
                queried.get(),
                usize::from(expected > 680.0 || action == "missing bounds")
            );
            if action == "missing bounds" {
                second.set(Some((later, 500.0)));
                app.frame();
                assert_eq!(queried.get(), 1);
                assert_eq!(offset.get(), expected);
            }
            if action == "remove" {
                mounted.set(true);
                app.frame();
                assert!(
                    queried.get() == 0,
                    "the removed activation replayed after mount"
                );
            }
        }
    }
}

#[test]
fn remount_delivers_an_ordinary_rectangle_in_its_preview() {
    use crate::style::{Overflow, px};

    let offset = Rc::new(Cell::new(0.0));
    let write = offset.clone();
    let mut app = App::new(scroll_config(), || {
        RevealOrder::now().prepare(None, || true);
        panel()
    });
    app.frame();
    app.remount(|| {
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(move |point| write.set(point.y))
            .child(
                panel()
                    .height(px(800.0))
                    .shrink(0.0)
                    .reveal(|| Some(Rect::new(0.0, 780.0, 8.0, 800.0))),
            )
    });
    assert_eq!(offset.get(), 680.0);
}

#[test]
fn remount_keeps_a_preparation_pending_until_its_competitor_settles() {
    let offset = Rc::new(Cell::new(0.0));
    let write = offset.clone();
    let mut app = App::new(scroll_config(), panel);
    app.remount(|| {
        RevealOrder::now().prepare(None, || panic!("an older preparation won during remount"));
        panel()
            .column()
            .overflow(crate::style::Overflow::Scroll)
            .on_reveal(move |point| write.set(point.y))
            .child(measured_panel(RwSignal::new(Some(RevealOrder::now()))))
    });
    app.frame();
    assert_eq!(offset.get(), 680.0);
}

#[test]
fn replacing_a_remount_preview_retires_its_owners_preparation() {
    let order = RevealOrder::now();
    let token = Rc::new(());
    let held = token.clone();
    let offset = Rc::new(Cell::new(0.0));
    let write = offset.clone();
    let mut app = App::new(scroll_config(), panel);
    app.remount(|| {
        order.prepare(None, move || {
            let _ = &held;
            true
        });
        panel()
    });
    app.remount(|| {
        panel()
            .column()
            .overflow(crate::style::Overflow::Scroll)
            .on_reveal(move |point| write.set(point.y))
            .child(measured_panel(RwSignal::new(Some(order))))
    });
    assert_eq!(Rc::strong_count(&token), 1);
    app.frame();
    assert_eq!(offset.get(), 0.0);
}

#[test]
fn cleanup_withdraws_the_newer_measured_reveal_before_acceptance() {
    use crate::element::show;
    use crate::style::{Overflow, px};

    for peer_first in [false, true] {
        for withdraw in [false, true] {
            let first = RwSignal::new(None);
            let second = RwSignal::new(None);
            let read = second.clone();
            let cancel = second.clone();
            let mounted = RwSignal::new(true);
            let visible = mounted.clone();
            let offset = Rc::new(Cell::new(0.0));
            let write = offset.clone();
            let mut app = App::new(scroll_config(), || {
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .on_reveal(move |point| write.set(point.y))
                    .child(measured_panel(first.clone()))
                    .child(
                        panel()
                            .height(px(500.0))
                            .shrink(0.0)
                            .reveal_measured(move || {
                                Some((read.get()?, |_: &crate::widget::Panel, _| {
                                    Some(Rect::new(0.0, 480.0, 8.0, 500.0))
                                }))
                            }),
                    )
                    .child(show(
                        move || visible.get(),
                        move || {
                            let cancel = cancel.clone();
                            Owner::on_cleanup(move || {
                                if withdraw {
                                    cancel.set(None);
                                }
                            });
                            panel()
                        },
                    ))
            });
            app.frame();
            first.set(Some(RevealOrder::now()));
            second.set(Some(RevealOrder::now()));
            mounted.set(false);
            if peer_first {
                App::new(scroll_config(), panel).frame();
            }
            app.frame();
            assert_eq!(offset.get(), if withdraw { 680.0 } else { 1180.0 });
        }
    }
}

#[test]
fn cleanup_withdraws_the_newer_preparation_before_acceptance() {
    use crate::element::show;

    for peer_first in [false, true] {
        let mounted = RwSignal::new(true);
        let visible = mounted.clone();
        let live = RwSignal::new(true);
        let cancel = live.clone();
        let first_owner = RefCell::new(None);
        let second_owner = Rc::new(RefCell::new(None));
        let save = second_owner.clone();
        let mut app = App::new(scroll_config(), || {
            first_owner.replace(Owner::current());
            panel()
                .child(show(
                    move || visible.get(),
                    move || {
                        let cancel = cancel.clone();
                        Owner::on_cleanup(move || cancel.set(false));
                        panel()
                    },
                ))
                .child(show(
                    move || live.get(),
                    move || {
                        save.replace(Owner::current());
                        panel()
                    },
                ))
        });
        app.frame();
        let chosen = Rc::new(Cell::new(0));
        let first = chosen.clone();
        first_owner.take().unwrap().with(|| {
            RevealOrder::now().prepare(None, move || {
                first.set(1);
                true
            });
        });
        let second = chosen.clone();
        second_owner.take().unwrap().with(|| {
            RevealOrder::now().prepare(None, move || {
                second.set(2);
                true
            });
        });
        mounted.set(false);
        if peer_first {
            App::new(scroll_config(), panel).frame();
        }
        app.frame();
        assert_eq!(chosen.get(), 1);
    }
}

#[test]
fn removed_last_rectangle_preserves_a_live_rectangle_in_measured_competition() {
    use crate::element::show;
    use crate::style::{Overflow, px};

    for compete in [false, true] {
        let measured = RwSignal::new(None);
        let fixed = RwSignal::new(None);
        let read = fixed.clone();
        let last = RwSignal::new(None);
        let removed = last.clone();
        let mounted = RwSignal::new(true);
        let visible = mounted.clone();
        let offset = Rc::new(Cell::new(0.0));
        let write = offset.clone();
        let mut app = App::new(scroll_config(), || {
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |point| write.set(point.y))
                .child(measured_panel(measured.clone()))
                .child(
                    panel()
                        .height(px(500.0))
                        .shrink(0.0)
                        .reveal(move || read.get()),
                )
                .child(show(
                    move || visible.get(),
                    move || {
                        let removed = removed.clone();
                        panel().reveal(move || removed.get())
                    },
                ))
        });
        app.frame();
        if compete {
            measured.set(Some(RevealOrder::now()));
        }
        fixed.set(Some(Rect::new(0.0, 480.0, 8.0, 500.0)));
        last.set(Some(Rect::new(0.0, 0.0, 8.0, 20.0)));
        App::new(scroll_config(), panel).frame();
        mounted.set(false);
        app.frame();
        assert_eq!(offset.get(), if compete { 1180.0 } else { 0.0 });
    }
}

#[test]
fn ordinary_rectangle_is_delivered_when_focus_shows_its_panel() {
    use crate::element::FocusTarget;
    use crate::style::{Overflow, px};

    let target = FocusTarget::default();
    let hidden = RwSignal::new(true);
    let visible = hidden.clone();
    let measured = RwSignal::new(None);
    let requested = RwSignal::new(None);
    let read = requested.clone();
    let offset = Rc::new(Cell::new(0.0));
    let write = offset.clone();
    let mut app = App::new(scroll_config(), || {
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(move |point| write.set(point.y))
            .child(
                panel()
                    .height(px(20.0))
                    .shrink(0.0)
                    .focusable()
                    .focus_target(&target)
                    .on_focus(move |focused| {
                        if focused {
                            visible.set(false);
                        }
                    }),
            )
            .child(panel().height(px(780.0)).shrink(0.0))
            .child(
                panel()
                    .height(px(500.0))
                    .shrink(0.0)
                    .hidden(move || hidden.get())
                    .reveal(move || read.get()),
            )
            .child(measured_panel(measured.clone()))
    });
    app.frame();
    target.request_focus(None);
    let earlier = RevealOrder::now();
    requested.set(Some(Rect::new(0.0, 480.0, 8.0, 500.0)));
    app.frame();
    assert_eq!(offset.get(), 1180.0);
    measured.set(Some(earlier));
    app.frame();
    assert_eq!(
        offset.get(),
        1180.0,
        "an earlier activation arrived after delivery"
    );
}

#[test]
fn only_a_live_fixed_target_supersedes_a_measured_reveal() {
    use crate::element::show;
    use crate::style::{Overflow, px};

    for peer in [false, true] {
        for prepare in [false, true] {
            for action in [
                "remove",
                "exit",
                "exit ancestor",
                "hide ancestor",
                "show ancestor",
                "disable",
                "disable ancestor",
                "keep",
            ] {
                let owner = RefCell::new(None);
                let measured = RwSignal::new(None);
                let fixed = RwSignal::new(None);
                let read = fixed.clone();
                let mounted = RwSignal::new(true);
                let visible = mounted.clone();
                let blocked = RwSignal::new(action == "show ancestor");
                let change = blocked.clone();
                let offset = Rc::new(Cell::new(0.0));
                let write = offset.clone();
                let mut app = App::new(scroll_config(), || {
                    owner.replace(Owner::current());
                    panel()
                        .column()
                        .overflow(Overflow::Scroll)
                        .on_reveal(move |point| write.set(point.y))
                        .child(measured_panel(measured.clone()))
                        .child(
                            show(
                                move || visible.get(),
                                move || {
                                    let read = read.clone();
                                    let target = panel()
                                        .height(px(500.0))
                                        .shrink(0.0)
                                        .reveal(move || read.get());
                                    reveal_destination(target, action, blocked.clone())
                                },
                            )
                            .shrink(0.0),
                        )
                });
                app.frame();
                let order = RevealOrder::now();
                if prepare {
                    owner.borrow().as_ref().unwrap().with(|| {
                        let deliver = order.clone();
                        order.prepare(None, move || {
                            measured.set(Some(deliver.clone()));
                            true
                        });
                    });
                } else {
                    measured.set(Some(order));
                }
                fixed.set(Some(Rect::new(0.0, 480.0, 8.0, 500.0)));
                if peer {
                    App::new(scroll_config(), panel).frame();
                }
                match action {
                    "remove" | "exit" | "exit ancestor" => mounted.set(false),
                    "hide ancestor" | "disable" | "disable ancestor" => change.set(true),
                    "show ancestor" => change.set(false),
                    _ if peer => fixed.set(None),
                    _ => {}
                }
                app.frame();
                assert_eq!(
                    offset.get(),
                    if matches!(action, "keep" | "show ancestor" | "disable ancestor") {
                        1180.0
                    } else {
                        680.0
                    },
                    "action {action}, peer {peer}, prepare {prepare}"
                );
            }
        }
    }
}

#[test]
fn a_staged_caret_is_superseded_before_its_app_delivers_it() {
    use crate::element::GestureOrder;
    use crate::style::{Overflow, px};

    let owner = RefCell::new(None);
    let caret = RwSignal::new(None);
    let rect = caret.clone();
    let offset = Rc::new(Cell::new(0.0));
    let write = offset.clone();
    let mut app = App::new(scroll_config(), || {
        owner.replace(Owner::current());
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(move |p| write.set(p.y))
            .child(
                panel()
                    .height(px(800.0))
                    .shrink(0.0)
                    .reveal_ordered(move || {
                        rect.get().map(|(rect, order)| (order, move || Some(rect)))
                    }),
            )
    });
    app.frame();
    let owner = owner.take().unwrap();
    owner.with(|| {
        caret.set(Some((
            Rect::new(0.0, 780.0, 8.0, 800.0),
            Some(GestureOrder::selection_changed()),
        )));
    });
    App::new(scroll_config(), panel).frame();
    owner.with(GestureOrder::selection_changed);
    app.frame();
    assert_eq!(offset.get(), 0.0);
}

#[test]
fn queued_focus_and_an_ordered_caret_follow_activation_order() {
    use crate::element::{FocusTarget, GestureOrder};
    use crate::style::{Overflow, px};

    for focus_time in [
        "before caret",
        "after caret",
        "during delivery",
        "selection on focus",
    ] {
        let owner = RefCell::new(None);
        let target = FocusTarget::default();
        let during_delivery = target.clone();
        let caret = RwSignal::new(None);
        let rect = caret.clone();
        let offset = Rc::new(Cell::new(0.0));
        let write = offset.clone();
        let reveals = Rc::new(Cell::new(0));
        let calls = reveals.clone();
        let mut app = App::new(scroll_config(), || {
            owner.replace(Owner::current());
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |p| {
                    calls.set(calls.get() + 1);
                    write.set(p.y);
                    if p.y > 0.0 && focus_time == "during delivery" {
                        during_delivery.request_focus(None);
                    }
                })
                .child(
                    panel()
                        .height(px(20.0))
                        .shrink(0.0)
                        .focusable()
                        .focus_target(&target)
                        .on_focus(move |focused| {
                            if focused && focus_time == "selection on focus" {
                                GestureOrder::selection_changed();
                            }
                        }),
                )
                .child(
                    panel()
                        .height(px(780.0))
                        .shrink(0.0)
                        .reveal_ordered(move || {
                            rect.get().map(|(rect, order)| (order, move || Some(rect)))
                        }),
                )
        });
        app.frame();
        if matches!(focus_time, "before caret" | "selection on focus") {
            target.request_focus(None);
        }
        owner.take().unwrap().with(|| {
            caret.set(Some((
                Rect::new(0.0, 760.0, 8.0, 780.0),
                Some(GestureOrder::selection_changed()),
            )));
        });
        if focus_time == "after caret" {
            target.request_focus(None);
        }
        app.frame();
        assert!(app.focused().is_some());
        if focus_time == "selection on focus" {
            assert_eq!(reveals.get(), 0, "stale caret reached the scroll handler");
        }
        assert_eq!(
            offset.get(),
            if focus_time == "before caret" {
                680.0
            } else {
                0.0
            }
        );
    }
}

#[test]
fn deferred_preparation_waits_for_navigation_from_a_handler() {
    use crate::element::{FocusTarget, GestureOrder};
    use crate::style::{Overflow, px};

    for nearest in [false, true] {
        for navigate_flag in [false, true] {
            let owner = RefCell::new(None);
            let target = FocusTarget::default();
            let request = RwSignal::new(None);
            let rect = request.clone();
            let called = Rc::new(Cell::new(false));
            let observed = called.clone();
            let navigate = move || {
                if navigate_flag {
                    GestureOrder::selection_changed();
                }
            };
            let mut app = App::new(scroll_config(), || {
                owner.replace(Owner::current());
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .on_reveal(move |_| {
                        if nearest {
                            navigate();
                        }
                    })
                    .child(
                        panel()
                            .focusable()
                            .focus_target(&target)
                            .on_focus(move |focused| {
                                if focused {
                                    navigate();
                                }
                            }),
                    )
                    .child(
                        panel()
                            .height(px(800.0))
                            .shrink(0.0)
                            .reveal_in_nearest_view(move || rect.get()),
                    )
            });
            app.frame();
            if nearest {
                request.set(Some(Rect::new(0.0, 780.0, 8.0, 800.0)));
                App::new(scroll_config(), panel).frame();
            } else {
                target.request_focus(None);
            }
            owner.take().unwrap().with(|| {
                RevealOrder::now().prepare(None, move || {
                    observed.set(true);
                    true
                })
            });
            app.frame();
            assert_eq!(called.get(), !navigate_flag, "nearest {nearest}");
        }
    }
}

#[test]
fn expired_preparations_restore_ordinary_rectangle_replacement() {
    use crate::style::{Overflow, px};

    for ending in [
        "disabled",
        "withdrawn",
        "released",
        "rejected",
        "hidden destination",
    ] {
        let owner = RefCell::new(None);
        let measured = RwSignal::new(None);
        let request = measured.clone();
        let shown = RwSignal::new(None);
        let visible = shown.clone();
        let last = RwSignal::new(None);
        let hidden = last.clone();
        let offset = Rc::new(Cell::new(0.0));
        let write = offset.clone();
        let order = RevealOrder::now();
        let mut app = App::new(scroll_config(), || {
            let child = Owner::current().unwrap().child();
            let submit = measured.clone();
            let delivery = order.clone();
            child.with(|| {
                order.prepare(None, move || {
                    if ending == "disabled" {
                        submit.set(Some(delivery.clone()));
                    }
                    true
                })
            });
            owner.replace(Some(child));
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |p| write.set(p.y))
                .child(
                    measured_panel(request)
                        .disabled(ending == "disabled")
                        .hidden(ending == "hidden destination"),
                )
                .child(
                    panel()
                        .height(px(200.0))
                        .shrink(0.0)
                        .reveal(move || visible.get()),
                )
                .child(panel().hidden(true).reveal(move || hidden.get()))
        });
        app.frame();
        if ending == "released" || ending == "rejected" {
            owner.take();
        } else if ending == "hidden destination" {
            measured.set(Some(order.clone()));
        } else if ending == "withdrawn" {
            measured.set(Some(order.clone()));
            App::new(scroll_config(), panel).frame();
            measured.set(None);
        }
        shown.set(Some(Rect::new(0.0, 180.0, 8.0, 200.0)));
        last.set(Some(Rect::new(0.0, 0.0, 8.0, 20.0)));
        if ending == "rejected" {
            App::new(scroll_config(), panel).frame();
            app.root
                .owner
                .with(|| RevealOrder::now().prepare(None, || false));
        }
        app.frame();
        assert_eq!(offset.get(), 0.0, "{ending}");
        measured.set(Some(order));
        app.frame();
        assert_eq!(offset.get(), 0.0, "expired {ending} activation replayed");
    }
}

#[test]
fn removing_or_exiting_a_preparing_view_preserves_the_earlier_jump() {
    use crate::animation::Spring;
    use crate::element::{FocusTarget, show};

    for exit in [true, false] {
        let view = FocusTarget::default();
        let mounted = view.clone();
        let owner = RefCell::new(None);
        let shown = RwSignal::new(true);
        let visible = shown.clone();
        let called = Rc::new(Cell::new(false));
        let earlier = called.clone();
        let mut app = App::new(scroll_config(), || {
            owner.replace(Owner::current());
            show(
                move || visible.get(),
                move || {
                    let ancestor = panel().child(panel().focus_target(&mounted));
                    if exit {
                        ancestor.exit(Spring::SMOOTH)
                    } else {
                        ancestor
                    }
                },
            )
        });
        app.frame();
        owner.take().unwrap().with(|| {
            RevealOrder::now().prepare(None, move || {
                earlier.set(true);
                true
            });
            RevealOrder::now()
                .prepare(Some(&view), || panic!("a withdrawn view prepared a reveal"));
        });
        shown.set(false);
        app.frame();
        assert!(called.get());
    }
}

#[test]
fn a_carried_reveal_resumes_after_deferred_navigation_loses_its_targets() {
    use crate::element::FocusTarget;
    use crate::style::{Overflow, px};

    let owner = RefCell::new(None);
    let hidden = FocusTarget::default();
    let extent = RwSignal::new(120.0);
    let available = extent.clone();
    let offset = Rc::new(Cell::new(0.0));
    let write = offset.clone();
    let mut app = App::new(scroll_config(), || {
        owner.replace(Owner::current());
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(move |p| write.set(p.y))
            .child(panel().hidden(true).focusable().focus_target(&hidden))
            .child(
                panel()
                    .height(move || px(available.get()))
                    .shrink(0.0)
                    .reveal_measured(|| {
                        Some((RevealOrder::now(), |_: &crate::widget::Panel, _| {
                            Some(Rect::new(0.0, 780.0, 8.0, 800.0))
                        }))
                    }),
            )
    });
    app.frame();
    assert!(app.needs_frame());
    hidden.request_focus(None);
    owner.take().unwrap().with(|| {
        RevealOrder::now().prepare(Some(&hidden), || panic!("hidden view prepared a reveal"))
    });
    extent.set(800.0);
    app.frame();
    assert_eq!(offset.get(), 680.0);
    assert!(!app.needs_frame());
}

#[test]
fn a_clamped_delivery_finishes_when_its_preparing_owner_is_released() {
    use crate::style::{Overflow, px};

    let owner = Rc::new(RefCell::new(None));
    let release = owner.clone();
    let request = RwSignal::new(None);
    let read = request.clone();
    let offset = Rc::new(Cell::new(0.0));
    let write = offset.clone();
    let mut app = App::new(scroll_config(), || {
        owner.replace(Some(Owner::current().unwrap().child()));
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(move |p| {
                write.set(p.y);
                release.take();
            })
            .child(measured_panel(read).height(px(144.0)))
    });
    app.frame();
    let order = RevealOrder::now();
    let delivery = order.clone();
    owner.borrow().as_ref().unwrap().with(|| {
        order.prepare(None, move || {
            request.set(Some(delivery.clone()));
            true
        })
    });
    app.frame();
    assert_eq!(offset.get(), 24.0);
    assert!(owner.borrow().is_none());
    assert!(!app.needs_frame());
}

#[test]
fn direct_focus_scroll_settles_before_preparations_compete() {
    use crate::element::FocusTarget;
    use crate::style::{Overflow, px};

    for hide in [false, true] {
        let owner = RefCell::new(None);
        let button = FocusTarget::default();
        let view = FocusTarget::default();
        let hidden = RwSignal::new(false);
        let read = hidden.clone();
        let mut app = App::new(scroll_config(), || {
            owner.replace(Owner::current());
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |_| hidden.set(hide))
                .child(
                    panel()
                        .hidden(move || read.get())
                        .child(panel().focus_target(&view)),
                )
                .child(panel().height(px(780.0)).shrink(0.0))
                .child(
                    panel()
                        .height(px(20.0))
                        .shrink(0.0)
                        .focusable()
                        .focus_target(&button),
                )
        });
        app.frame();
        assert!(app.request_focus(button.mounted().unwrap().0));
        let chosen = Rc::new(Cell::new(0));
        let first = chosen.clone();
        let second = chosen.clone();
        owner.take().unwrap().with(|| {
            RevealOrder::now().prepare(None, move || {
                first.set(1);
                true
            });
            RevealOrder::now().prepare(Some(&view), move || {
                second.set(2);
                true
            });
        });
        app.frame();
        assert_eq!(chosen.get(), if hide { 1 } else { 2 });
    }
}

#[test]
fn focus_from_a_rejected_preparation_competes_before_fallback() {
    use crate::element::FocusTarget;

    for (hidden, burst) in [(false, 20), (true, 20), (true, 100)] {
        let target = FocusTarget::default();
        let owner = RefCell::new(None);
        let mut app = App::new(scroll_config(), || {
            owner.replace(Owner::current());
            panel().focusable().hidden(hidden).focus_target(&target)
        });
        app.frame();
        let called = Rc::new(Cell::new(false));
        let first = called.clone();
        let rejected = Rc::new(Cell::new(0));
        let wakes = Rc::new(Cell::new(0));
        let wake = wakes.clone();
        app.set_wake_callback(move || wake.set(wake.get() + 1));
        owner.take().unwrap().with(|| {
            RevealOrder::now().prepare(None, move || {
                first.set(true);
                true
            });
            for _ in 0..burst {
                let target = target.clone();
                let count = rejected.clone();
                RevealOrder::now().prepare(None, move || {
                    count.set(count.get() + 1);
                    target.request_focus(None);
                    false
                });
            }
        });
        wakes.set(0);
        app.frame();
        if hidden {
            assert!(!app.stats().layout_ran);
        }
        assert_eq!(rejected.get(), if hidden { burst } else { 1 });
        assert_eq!(called.get(), hidden);
        assert_eq!(wakes.get(), 0);
        assert_eq!(app.focused().is_some(), !hidden);
        assert!(!app.needs_frame());
    }
}

#[test]
fn hidden_fixed_rectangles_yield_to_the_live_fallback_in_one_frame() {
    use crate::element::FocusTarget;

    let requests: Vec<_> = (0..100).map(|_| RwSignal::new(None)).collect();
    let hidden = FocusTarget::default();
    let mut app = App::new(scroll_config(), || {
        let mut root = panel().child(panel().hidden(true).focusable().focus_target(&hidden));
        for request in &requests {
            let request = request.clone();
            root = root.child(panel().hidden(true).reveal(move || request.get()));
        }
        root
    });
    app.frame();
    let rejected = Rc::new(Cell::new(0));
    let fallback = Rc::new(Cell::new(false));
    app.root.owner.with(|| {
        for request in &requests {
            request.set(Some(Rect::new(0.0, 0.0, 8.0, 20.0)));
        }
        let accepted = fallback.clone();
        RevealOrder::now().prepare(None, move || {
            accepted.set(true);
            true
        });
        for _ in 0..100 {
            let count = rejected.clone();
            let target = hidden.clone();
            RevealOrder::now().prepare(None, move || {
                count.set(count.get() + 1);
                target.request_focus(None);
                false
            });
        }
    });
    app.frame();
    assert_eq!(rejected.get(), 100);
    assert!(fallback.get());
    assert!(!app.stats().layout_ran);
    assert!(!app.needs_frame());
    assert!(app.tree.fixed_candidate_checks <= requests.len());
}

#[test]
fn a_fixed_target_made_eligible_by_a_rejected_preparation_wins_before_fallback() {
    use crate::style::{Overflow, px};

    for layout_hidden in [true, false] {
        let blocked = RwSignal::new(true);
        let read = blocked.clone();
        let request = RwSignal::new(None);
        let rect = request.clone();
        let offset = Rc::new(Cell::new(0.0));
        let write = offset.clone();
        let mut app = App::new(scroll_config(), || {
            let target = panel()
                .height(px(800.0))
                .shrink(0.0)
                .reveal(move || rect.get());
            let target = if layout_hidden {
                target.hidden(move || read.get())
            } else {
                target.disabled(move || read.get())
            };
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |p| write.set(p.y))
                .child(target)
        });
        app.frame();
        app.root.owner.with(|| {
            request.set(Some(Rect::new(0.0, 780.0, 8.0, 800.0)));
            RevealOrder::now().prepare(None, || panic!("live rectangle lost to fallback"));
            RevealOrder::now().prepare(None, move || {
                blocked.set(false);
                false
            });
        });
        app.frame();
        assert_eq!(offset.get(), 680.0);
        assert!(!app.needs_frame());
    }
}

#[test]
fn yielding_measured_requests_and_preparations_keep_gesture_order() {
    use crate::element::FocusTarget;

    for mixed in [false, true] {
        let visible = FocusTarget::default();
        let hidden = FocusTarget::default();
        let mut app = App::new(scroll_config(), || {
            panel()
                .focus_target(&visible)
                .child(panel().hidden(true).focusable().focus_target(&hidden))
        });
        app.frame();
        let id = visible.mounted().unwrap().0;
        let remaining = Rc::new(Cell::new(100));
        let owner = app.root.owner.clone();
        let fallback = Rc::new(Cell::new(false));
        let accepted = fallback.clone();
        owner.with(|| {
            RevealOrder::now().prepare(None, move || {
                accepted.set(true);
                true
            })
        });
        let mut orders: Vec<_> = (1..=100).map(|i| (i, RevealOrder::now())).collect();
        orders.rotate_left(37);
        for (i, order) in orders {
            let remaining = remaining.clone();
            let target = hidden.clone();
            let reject = move || {
                assert_eq!(remaining.replace(i - 1), i);
                target.request_focus(None);
            };
            if mixed && i % 2 == 0 {
                owner.with(|| {
                    order.prepare(None, move || {
                        reject();
                        false
                    })
                });
            } else {
                app.tree.request_measured_reveal(
                    id,
                    order,
                    Box::new(move |_, _| {
                        reject();
                        None
                    }),
                );
            }
        }
        app.frame();
        assert_eq!(remaining.get(), 0);
        assert!(fallback.get());
        assert!(!app.needs_frame());
    }
}

#[test]
fn an_accepted_preparation_expires_while_its_view_is_hidden() {
    use crate::element::FocusTarget;
    use crate::style::Overflow;

    let owner = RefCell::new(None);
    let view = FocusTarget::default();
    let hidden = RwSignal::new(false);
    let read = hidden.clone();
    let request = RwSignal::new(None);
    let offset = Rc::new(Cell::new(0.0));
    let write = offset.clone();
    let mut app = App::new(scroll_config(), || {
        owner.replace(Owner::current());
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(move |p| write.set(p.y))
            .child(
                panel()
                    .hidden(move || read.get())
                    .child(panel().focus_target(&view)),
            )
            .child(measured_panel(request.clone()))
    });
    app.frame();
    let order = RevealOrder::now();
    owner
        .take()
        .unwrap()
        .with(|| order.prepare(Some(&view), || true));
    app.frame();
    hidden.set(true);
    app.frame();
    assert!(!app.needs_frame());
    hidden.set(false);
    app.frame();
    request.set(Some(order));
    app.frame();
    assert_eq!(offset.get(), 0.0);
}

#[test]
fn measured_reveal_uses_content_growth_from_a_layout_handler() {
    use crate::style::{Overflow, px};

    let trigger = RwSignal::new(10.0);
    let content = RwSignal::new(10.0);
    let changed = trigger.clone();
    let read = content.clone();
    let offset = Rc::new(Cell::new(0.0));
    let write = offset.clone();
    let request = RwSignal::new(None);
    let mut app = App::new(scroll_config(), || {
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(move |p| write.set(p.y))
            .child(
                panel()
                    .height(move || px(changed.get()))
                    .shrink(0.0)
                    .on_layout(move |r| content.set(r.height() * 2.0)),
            )
            .child(panel().height(move || px(read.get())).shrink(0.0))
            .child(measured_panel(request.clone()))
    });
    app.frame();
    trigger.set(50.0);
    request.set(Some(RevealOrder::now()));
    app.frame();
    assert_eq!(offset.get(), 830.0);
}

#[test]
fn layout_from_caret_delivery_preserves_the_newer_navigation() {
    use crate::element::{FocusTarget, GestureOrder};
    use crate::style::{Overflow, px};

    let owner = RefCell::new(None);
    let focus = FocusTarget::default();
    let caret = RwSignal::new(None);
    let read = caret.clone();
    let height = RwSignal::new(10.0);
    let size = height.clone();
    let offset = Rc::new(Cell::new(0.0));
    let write = offset.clone();
    let mut app = App::new(scroll_config(), || {
        owner.replace(Owner::current());
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(move |p| {
                write.set(p.y);
                height.set(20.0);
            })
            .child(
                panel()
                    .height(px(20.0))
                    .shrink(0.0)
                    .focusable()
                    .focus_target(&focus),
            )
            .child(
                panel()
                    .height(px(780.0))
                    .shrink(0.0)
                    .reveal_ordered(move || {
                        read.get().map(|(rect, order)| (order, move || Some(rect)))
                    }),
            )
            .child(panel().height(move || px(size.get())).shrink(0.0))
    });
    app.frame();
    focus.request_focus(None);
    owner.take().unwrap().with(|| {
        caret.set(Some((
            Rect::new(0.0, 760.0, 8.0, 780.0),
            Some(GestureOrder::selection_changed()),
        )));
    });
    app.frame();
    assert_eq!(offset.get(), 680.0);
}

#[test]
fn a_rejected_preparation_leaves_the_measured_destination_available() {
    use crate::element::FocusTarget;
    use crate::style::Overflow;

    for hidden in [false, true] {
        let target = FocusTarget::default();
        let owner = RefCell::new(None);
        let request = RwSignal::new(None);
        let offset = Rc::new(Cell::new(0.0));
        let write = offset.clone();
        let mut app = App::new(scroll_config(), || {
            owner.replace(Owner::current());
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |p| write.set(p.y))
                .child(panel().focus_target(&target).hidden(hidden).focusable())
                .child(measured_panel(request.clone()))
        });
        app.frame();
        request.set(Some(RevealOrder::now()));
        owner.take().unwrap().with(|| {
            RevealOrder::now().prepare(None, move || {
                target.request_focus(None);
                false
            });
        });
        app.frame();
        assert_eq!(offset.get(), if hidden { 680.0 } else { 0.0 });
    }
}

#[test]
fn a_prepared_jump_keeps_a_growing_pinned_row_until_paint() {
    use crate::style::{Overflow, px};

    let owner = RefCell::new(None);
    struct ReportingRow(Rc<Cell<f32>>);

    impl Widget for ReportingRow {
        fn indexed_row_height(&self) -> Option<f32> {
            Some(self.0.get())
        }

        fn paint(&self, cx: &PaintCx<'_>, _: &mut Vec<PaintOp>) {
            self.0.set(cx.rect.height());
        }
    }

    let published = Rc::new(Cell::new(0.0));
    let height = RwSignal::new(200.0);
    let read = height.clone();
    let request = RwSignal::new(None);
    let offset = Rc::new(Cell::new(0.0));
    let write = offset.clone();
    let mut app = App::new(scroll_config(), || {
        owner.replace(Owner::current());
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(move |p| write.set(p.y))
            .child(
                panel()
                    .column()
                    .shrink(0.0)
                    .pin_child(|| Some((0, 0.0)))
                    .child(panel().height(px(0.0)))
                    .child(
                        Element::new(ReportingRow(published.clone()))
                            .column()
                            .shrink(0.0)
                            .child(measured_panel(request.clone()).height(move || px(read.get()))),
                    ),
            )
    });
    app.frame();
    assert_eq!(published.get(), 200.0);
    height.set(800.0);
    owner.take().unwrap().with(|| {
        let order = RevealOrder::now();
        let delivery = order.clone();
        order.prepare(None, move || {
            request.set(Some(delivery.clone()));
            true
        });
    });
    app.frame();
    assert_eq!(published.get(), 800.0);
    assert_eq!(offset.get(), 80.0);
    assert!(app.needs_frame());
    app.frame();
    assert_eq!(offset.get(), 680.0);
    assert!(!app.needs_frame());
}

mod reveal_boundary {
    use super::*;
    use crate::element::{FocusTarget, GestureOrder, Placement};
    use crate::style::{Overflow, WritingDirection, px};

    #[test]
    fn releasing_the_preparing_owner_preserves_the_live_destination() {
        let owner = Rc::new(RefCell::new(None));
        let release = owner.clone();
        let request = RwSignal::new(None);
        let offset = Rc::new(Cell::new(0.0));
        let write = offset.clone();
        let mut app = App::new(scroll_config(), || {
            owner.replace(Some(Owner::current().unwrap().child()));
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |p| write.set(p.y))
                .child(measured_panel(request.clone()))
        });
        app.frame();
        request.set(Some(RevealOrder::now()));
        owner.borrow().as_ref().unwrap().with(|| {
            RevealOrder::now().prepare(None, move || {
                release.take();
                true
            })
        });
        app.frame();
        assert_eq!(offset.get(), 680.0);
    }

    #[test]
    fn released_origins_preserve_ordinary_reveal_timing() {
        for stage in ["accepted", "queued", "submitted", "retry"] {
            for hide in [false, true] {
                let owner = Rc::new(RefCell::new(None));
                let request = RwSignal::new(None);
                let rect = request.clone();
                let measured = RwSignal::new(None);
                let destination = measured.clone();
                let spacer = RwSignal::new(20.0);
                let height = spacer.clone();
                let hidden = RwSignal::new(false);
                let read = hidden.clone();
                let offset = Rc::new(Cell::new(0.0));
                let write = offset.clone();
                let mut app = App::new(scroll_config(), || {
                    owner.replace(Some(Owner::current().unwrap().child()));
                    panel()
                        .column()
                        .overflow(Overflow::Scroll)
                        .on_reveal(move |p| {
                            write.set(p.y);
                            spacer.set(220.0);
                        })
                        .child(panel().height(px(0.0)).reveal_measured(move || {
                            Some((destination.get()?, |_: &crate::widget::Panel, _| {
                                Some(Rect::new(0.0, -20.0, 2.0, -10.0))
                            }))
                        }))
                        .child(panel().height(move || px(height.get())).shrink(0.0))
                        .child(
                            panel()
                                .height(px(700.0))
                                .shrink(0.0)
                                .hidden(move || read.get())
                                .reveal(move || rect.get()),
                        )
                        .on_layout(move |r| {
                            if hide && r.width() == 400.0 {
                                hidden.set(true);
                            }
                        })
                });
                app.frame();
                let order = RevealOrder::now();
                owner
                    .borrow()
                    .as_ref()
                    .unwrap()
                    .with(|| order.prepare(None, || true));
                if stage != "queued" {
                    app.frame();
                }
                if matches!(stage, "submitted" | "retry") {
                    measured.set(Some(order));
                    if stage == "retry" {
                        app.frame();
                        assert!(app.needs_frame());
                    }
                }
                let release = owner.clone();
                app.queue.push(Box::new(move |_| {
                    release.take();
                }));
                request.set(Some(Rect::new(0.0, 680.0, 8.0, 700.0)));
                app.set_viewport(
                    Size {
                        width: 400.0,
                        height: 120.0,
                    },
                    1.0,
                );
                app.frame();
                assert_eq!(
                    offset.get(),
                    if hide { 600.0 } else { 800.0 },
                    "{stage}, hide {hide}"
                );
            }
        }
    }

    #[test]
    fn stale_ordered_carets_preserve_ordinary_reflow() {
        for source in ["unclaimed", "superseded", "removed"] {
            let owner = RefCell::new(None);
            let caret = RwSignal::new(None);
            let read = caret.clone();
            let shown = RwSignal::new(true);
            let mounted = shown.clone();
            let rect = RwSignal::new(None);
            let request = rect.clone();
            let spacer = RwSignal::new(20.0);
            let height = spacer.clone();
            let offset = Rc::new(Cell::new(0.0));
            let write = offset.clone();
            let mut app = App::new(scroll_config(), || {
                owner.replace(Owner::current());
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .on_reveal(move |p| {
                        write.set(p.y);
                        spacer.set(220.0);
                    })
                    .child(panel().height(move || px(height.get())).shrink(0.0))
                    .child(
                        panel()
                            .height(px(700.0))
                            .shrink(0.0)
                            .reveal(move || request.get()),
                    )
                    .child(crate::element::show(
                        move || mounted.get(),
                        move || {
                            let read = read.clone();
                            panel().reveal_ordered(move || {
                                read.get().map(|(rect, order)| (order, move || Some(rect)))
                            })
                        },
                    ))
            });
            app.frame();
            let owner = owner.take().unwrap();
            let gesture = if source == "unclaimed" {
                GestureOrder::selection_changed()
            } else {
                owner.with(GestureOrder::selection_changed)
            };
            caret.set(Some((Rect::new(0.0, 0.0, 8.0, 8.0), Some(gesture))));
            App::new(scroll_config(), panel).frame();
            if source == "superseded" {
                owner.with(GestureOrder::selection_changed);
            } else if source == "removed" {
                shown.set(false);
            }
            rect.set(Some(Rect::new(0.0, 680.0, 8.0, 700.0)));
            app.frame();
            assert_eq!(offset.get(), 800.0, "{source}");
        }
    }

    struct IndexedHost;

    impl Widget for IndexedHost {
        fn paint(&self, _: &PaintCx<'_>, _: &mut Vec<PaintOp>) {}
        fn focus_stops(&self) -> usize {
            1
        }
        fn stop_rect(&self, _: usize) -> Option<Rect> {
            Some(Rect::new(0.0, 0.0, 8.0, 8.0))
        }
    }

    #[test]
    fn scrolling_an_overlay_host_delivers_its_layout_before_paint() {
        for source in ["caret", "measured", "focus", "competing focus"] {
            let ys = Rc::new(RefCell::new(Vec::new()));
            let record = ys.clone();
            let caret = RwSignal::new(None);
            let read = caret.clone();
            let measured = RwSignal::new(None);
            let query = measured.clone();
            let owner = RefCell::new(None);
            let focus = FocusTarget::default();
            let offset = Rc::new(Cell::new(0.0));
            let write = offset.clone();
            let mut app = App::new(scroll_config(), || {
                owner.replace(Owner::current());
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .on_reveal(move |p| write.set(p.y))
                    .child(panel().height(px(720.0)).shrink(0.0))
                    .child(
                        Element::new(IndexedHost)
                            .height(px(20.0))
                            .shrink(0.0)
                            .focus_target(&focus)
                            .focusable()
                            .reveal_ordered(move || {
                                read.get().map(|(rect, order)| (order, move || Some(rect)))
                            })
                            .reveal_measured(move || {
                                Some((query.get()?, |_: &IndexedHost, _| {
                                    Some(Rect::new(0.0, 0.0, 8.0, 8.0))
                                }))
                            })
                            .overlay(RwSignal::new(true), Placement::Below, move || {
                                let record = record.clone();
                                panel()
                                    .width(px(30.0))
                                    .height(px(10.0))
                                    .on_layout(move |r| record.borrow_mut().push(r.y0))
                            }),
                    )
                    .child(panel().height(px(100.0)).shrink(0.0))
            });
            app.frame();
            match source {
                "caret" => owner.take().unwrap().with(|| {
                    caret.set(Some((
                        Rect::new(0.0, 0.0, 8.0, 8.0),
                        Some(GestureOrder::selection_changed()),
                    )))
                }),
                "measured" => measured.set(Some(RevealOrder::now())),
                _ => {
                    assert!(app.request_focus_stop(focus.mounted().unwrap().0, 0));
                    if source == "competing focus" {
                        measured.set(Some(RevealOrder::now()));
                    }
                }
            }
            app.frame();
            assert_eq!(offset.get(), 608.0, "{source}");
            if source == "focus" {
                assert_eq!(*ys.borrow(), [110.0]);
            } else {
                assert_eq!(*ys.borrow(), [110.0, 102.0], "{source}");
            }
            assert!(!app.needs_frame());
            app.frame();
            assert_eq!(ys.borrow().len(), 2);
        }
    }

    #[test]
    fn resizing_and_clamping_preserves_the_other_axis_of_a_measured_reveal() {
        for (vertical, rtl) in [(false, false), (false, true), (true, false)] {
            for clamp in [true, false] {
                let point = |along, across| {
                    if vertical {
                        Point {
                            x: across,
                            y: along,
                        }
                    } else {
                        Point {
                            x: along,
                            y: across,
                        }
                    }
                };
                let viewport = |length| {
                    if vertical {
                        Size {
                            width: 120.0,
                            height: length,
                        }
                    } else {
                        Size {
                            width: length,
                            height: 120.0,
                        }
                    }
                };
                let sign = if rtl { -1.0 } else { 1.0 };
                let extent = RwSignal::new(120.0);
                let width = extent.clone();
                let height = extent.clone();
                let offset = RwSignal::new(point(sign * 200.0, 0.0));
                let read = offset.clone();
                let write = offset.clone();
                let mut app = App::new(
                    AppConfig {
                        viewport: viewport(200.0),
                        ..scroll_config()
                    },
                    || {
                        panel()
                            .column()
                            .overflow(Overflow::Scroll)
                            .writing_direction(if rtl {
                                WritingDirection::RightToLeft
                            } else {
                                WritingDirection::LeftToRight
                            })
                            .scroll_offset(move || read.get())
                            .on_reveal(move |p| write.set(p))
                            .child(
                                panel()
                                    .width(move || px(if vertical { width.get() } else { 400.0 }))
                                    .height(move || px(if vertical { 400.0 } else { height.get() }))
                                    .shrink(0.0)
                                    .reveal_measured(move || {
                                        Some((
                                            RevealOrder::now(),
                                            move |_: &crate::widget::Panel, _| {
                                                Some(if vertical {
                                                    Rect::new(580.0, 250.0, 600.0, 258.0)
                                                } else if rtl {
                                                    Rect::new(142.0, 580.0, 150.0, 600.0)
                                                } else {
                                                    Rect::new(250.0, 580.0, 258.0, 600.0)
                                                })
                                            },
                                        ))
                                    }),
                            )
                    },
                );
                app.frame();
                assert!(app.needs_frame());
                app.set_viewport(viewport(300.0), 1.0);
                extent.set(600.0);
                let applied = sign * if clamp { 100.0 } else { 90.0 };
                offset.set(point(applied, 0.0));
                app.frame();
                assert_eq!(
                    offset.get(),
                    point(applied, if clamp { 480.0 } else { 0.0 }),
                    "vertical {vertical}, rtl {rtl}, clamp {clamp}"
                );
                assert!(!app.needs_frame());
            }
        }
    }
}

#[test]
fn the_winning_ordinary_reveal_tracks_reflow_until_the_frame_settles() {
    use crate::element::GestureOrder;
    use crate::style::{Overflow, px};

    for (competitor, newer) in [
        ("ordinary only", false),
        ("prepared", false),
        ("reject", false),
        ("reject", true),
        ("accept", false),
        ("accept", true),
        ("measured", false),
        ("measured", true),
    ] {
        for after_scroll in ["grow", "navigate", "remove"] {
            let owner = RefCell::new(None);
            let ordinary = RwSignal::new(None);
            let rect = ordinary.clone();
            let measured = RwSignal::new(None);
            let destination = measured.clone();
            let spacer = RwSignal::new(20.0);
            let height = spacer.clone();
            let grow = spacer.clone();
            let mounted = RwSignal::new(true);
            let shown = mounted.clone();
            let offset = Rc::new(Cell::new(0.0));
            let write = offset.clone();
            let mut app = App::new(scroll_config(), || {
                owner.replace(Owner::current());
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .on_reveal(move |p| {
                        write.set(p.y);
                        grow.set(220.0);
                        if after_scroll == "remove" {
                            mounted.set(false);
                        }
                        if after_scroll == "navigate" {
                            GestureOrder::selection_changed();
                        }
                    })
                    .child(panel().height(px(0.0)).reveal_measured(move || {
                        Some((destination.get()?, |_: &crate::widget::Panel, _| {
                            Some(Rect::new(0.0, 0.0, 2.0, 2.0))
                        }))
                    }))
                    .child(panel().height(move || px(height.get())).shrink(0.0))
                    .child(crate::element::show(
                        move || shown.get(),
                        move || {
                            let rect = rect.clone();
                            panel()
                                .height(px(700.0))
                                .shrink(0.0)
                                .reveal(move || rect.get())
                        },
                    ))
            });
            app.frame();
            let owner = owner.take().unwrap();
            let compete = || {
                if competitor == "ordinary only" {
                    return None;
                }
                let order = RevealOrder::now();
                if competitor == "measured" {
                    measured.set(Some(order));
                    None
                } else {
                    owner.with(|| {
                        order.prepare(None, move || matches!(competitor, "accept" | "prepared"))
                    });
                    Some(order)
                }
            };
            let _earlier = (!newer).then(compete);
            if competitor == "prepared" {
                app.frame();
            }
            ordinary.set(Some(Rect::new(0.0, 680.0, 8.0, 700.0)));
            App::new(scroll_config(), panel).frame();
            let _later = newer.then(compete);
            app.frame();
            let expected = if newer && matches!(competitor, "accept" | "measured") {
                0.0
            } else if after_scroll == "grow"
                || (after_scroll == "navigate" && competitor == "ordinary only")
            {
                800.0
            } else {
                600.0
            };
            assert_eq!(
                offset.get(),
                expected,
                "{competitor}, newer {newer}, {after_scroll}"
            );
            spacer.set(320.0);
            app.frame();
            assert_eq!(offset.get(), expected);
        }
    }
}

#[test]
fn ordered_caret_tracks_reflow_while_its_gesture_is_current() {
    use crate::element::GestureOrder;
    use crate::style::{Overflow, px};

    for navigate in [false, true] {
        let owner = RefCell::new(None);
        let caret = RwSignal::new(None);
        let request = caret.clone();
        let spacer = RwSignal::new(20.0);
        let height = spacer.clone();
        let grow = spacer.clone();
        let offset = Rc::new(Cell::new(0.0));
        let write = offset.clone();
        let mut app = App::new(scroll_config(), || {
            owner.replace(Owner::current());
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |p| {
                    write.set(p.y);
                    grow.set(220.0);
                    if navigate {
                        GestureOrder::selection_changed();
                    }
                })
                .child(panel().height(move || px(height.get())).shrink(0.0))
                .child(
                    panel()
                        .height(px(700.0))
                        .shrink(0.0)
                        .reveal_ordered(move || {
                            request
                                .get()
                                .map(|(rect, order)| (order, move || Some(rect)))
                        }),
                )
        });
        app.frame();
        let gesture = owner.take().unwrap().with(GestureOrder::selection_changed);
        caret.set(Some((Rect::new(0.0, 680.0, 8.0, 700.0), Some(gesture))));
        app.frame();
        let expected = if navigate { 600.0 } else { 800.0 };
        assert_eq!(offset.get(), expected);
        spacer.set(320.0);
        app.frame();
        assert_eq!(offset.get(), expected);
    }
}

#[test]
fn dropping_a_hidden_preparation_settles_focus_before_fallback() {
    use crate::element::FocusTarget;

    for navigate in [false, true] {
        let hidden = FocusTarget::default();
        let target = FocusTarget::default();
        let owner = RefCell::new(None);
        let mut app = App::new(scroll_config(), || {
            owner.replace(Owner::current());
            panel()
                .child(panel().hidden(true).focus_target(&hidden))
                .child(panel().focusable().focus_target(&target))
        });
        app.frame();
        let called = Rc::new(Cell::new(false));
        let first = called.clone();
        owner.take().unwrap().with(|| {
            RevealOrder::now().prepare(None, move || {
                first.set(true);
                true
            });
            let child = Owner::current().unwrap().child();
            child.with(|| {
                Owner::on_cleanup(move || {
                    if navigate {
                        target.request_focus(None);
                    }
                })
            });
            RevealOrder::now().prepare(Some(&hidden), move || {
                let _ = &child;
                panic!("hidden preparation ran")
            });
        });
        app.frame();
        assert_eq!(called.get(), !navigate);
        assert_eq!(app.focused().is_some(), navigate);
    }
}

#[test]
fn a_partial_scroll_checks_the_destination_after_reflow() {
    use crate::style::{Overflow, px};

    for update in ["unchanged", "query height", "binding"] {
        let request = RwSignal::new(None);
        let read = request.clone();
        let grown = RwSignal::new(false);
        let rebound = grown.clone();
        let after_success = grown.clone();
        let calls = Rc::new(Cell::new(0));
        let queried = calls.clone();
        let viewport = grown.clone();
        let target = grown.clone();
        let offset = Rc::new(Cell::new(0.0));
        let write = offset.clone();
        let mut config = scroll_config();
        config.viewport.height = 400.0;
        let mut app = App::new(config, || {
            panel().column().child(
                panel()
                    .column()
                    .height(move || px(if viewport.get() { 250.0 } else { 120.0 }))
                    .overflow(Overflow::Scroll)
                    .on_reveal(move |p| {
                        write.set(p.y);
                        grown.set(true);
                    })
                    .child(panel().height(px(20.0)).shrink(0.0))
                    .child(
                        panel()
                            .height(move || px(if target.get() { 1100.0 } else { 700.0 }))
                            .shrink(0.0)
                            .reveal_measured(move || {
                                let queried = queried.clone();
                                let changed = update == "binding" && rebound.get();
                                Some((read.get()?, move |_: &crate::widget::Panel, h| {
                                    queried.set(queried.get() + 1);
                                    let bottom =
                                        if changed || (update == "query height" && h == 250.0) {
                                            1050.0
                                        } else {
                                            800.0
                                        };
                                    Some(Rect::new(0.0, bottom - 20.0, 8.0, bottom))
                                }))
                            }),
                    ),
            )
        });
        app.frame();
        request.set(Some(RevealOrder::now()));
        app.frame();

        assert_eq!(
            offset.get(),
            if update == "unchanged" { 600.0 } else { 820.0 }
        );
        assert!(!app.needs_frame());
        let delivered = calls.get();
        after_success.set(false);
        app.frame();
        assert_eq!(calls.get(), delivered);
        assert!(!app.needs_frame());
    }
}

#[test]
fn fixed_submissions_from_one_element_replace_in_gesture_order() {
    use crate::element::GestureOrder;
    use crate::style::{Overflow, px};

    for later_caret in [false, true] {
        let request = RwSignal::new(None);
        let read = request.clone();
        let offset = Rc::new(Cell::new(0.0));
        let write = offset.clone();
        let mut app = App::new(scroll_config(), || {
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |p| write.set(p.y))
                .child(
                    panel()
                        .height(px(700.0))
                        .shrink(0.0)
                        .reveal_ordered(move || {
                            read.get().map(|(rect, order)| (order, move || Some(rect)))
                        }),
                )
        });
        app.frame();
        let earlier = GestureOrder::selection_changed();
        let rect = Rect::new(0.0, 680.0, 8.0, 700.0);
        request.set(Some((rect, None)));
        App::new(scroll_config(), panel).frame();
        let stale = if later_caret {
            GestureOrder::selection_changed()
        } else {
            earlier
        };
        request.set(Some((rect, Some(stale))));
        app.frame();
        assert_eq!(offset.get(), if later_caret { 0.0 } else { 580.0 });
    }
}

#[test]
fn focus_from_a_missing_measured_destination_precedes_fallback() {
    use crate::element::FocusTarget;
    use crate::style::Overflow;

    let first = RwSignal::new(None);
    let second = RwSignal::new(None);
    let read = second.clone();
    let target = FocusTarget::default();
    let focus = target.clone();
    let calls = Rc::new(Cell::new(0));
    let count = calls.clone();
    let mut app = App::new(scroll_config(), || {
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(|_| panic!("older scroll ran"))
            .child(panel().focusable().focus_target(&target))
            .child(measured_panel(first.clone()))
            .child(panel().reveal_measured(move || {
                let focus = focus.clone();
                let count = count.clone();
                Some((read.get()?, move |_: &crate::widget::Panel, _| {
                    count.set(count.get() + 1);
                    focus.request_focus(None);
                    None
                }))
            }))
    });
    app.frame();
    first.set(Some(RevealOrder::now()));
    let order = RevealOrder::now();
    second.set(Some(order.clone()));
    app.frame();
    assert_eq!(app.focused(), Some(target.mounted().unwrap().0));
    second.set(None);
    app.frame();
    second.set(Some(order));
    app.frame();
    assert_eq!(calls.get(), 1);
}

#[test]
fn dropping_a_delivered_query_settles_focus_before_paint() {
    use crate::element::FocusTarget;
    let target = FocusTarget::default();
    let focus = target.clone();
    let request = RwSignal::new(None);
    let read = request.clone();
    let mut app = App::new(scroll_config(), || {
        let child = Owner::current().unwrap().child();
        child.with(|| Owner::on_cleanup(move || focus.request_focus(None)));
        let capture = RefCell::new(Some(child));
        panel()
            .focusable()
            .focus_target(&target)
            .reveal_measured(move || {
                let order = read.get()?;
                let child = capture.take()?;
                Some((order, move |_: &crate::widget::Panel, _| {
                    let _ = &child;
                    Some(Rect::new(0.0, 0.0, 8.0, 8.0))
                }))
            })
    });
    app.frame();
    request.set(Some(RevealOrder::now()));
    app.frame();
    assert_eq!(app.focused(), Some(target.mounted().unwrap().0));
    assert!(!app.needs_frame());
}

#[test]
fn opposing_scroll_writes_in_nested_views_cancel_a_measured_retry() {
    use crate::style::{Overflow, px};

    let inner = RwSignal::new(Point { x: 0.0, y: 50.0 });
    let outer = RwSignal::new(inner.get());
    let inner_read = inner.clone();
    let inner_write = inner.clone();
    let outer_read = outer.clone();
    let outer_write = outer.clone();
    let height = RwSignal::new(300.0);
    let extent = height.clone();
    let mut app = App::new(scroll_config(), || {
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .scroll_offset(move || outer_read.get())
            .on_reveal(move |p| outer_write.set(p))
            .child(panel().height(px(200.0)).shrink(0.0))
            .child(
                panel()
                    .column()
                    .height(px(120.0))
                    .shrink(0.0)
                    .overflow(Overflow::Scroll)
                    .scroll_offset(move || inner_read.get())
                    .on_reveal(move |p| inner_write.set(p))
                    .child(
                        panel()
                            .height(move || px(extent.get()))
                            .shrink(0.0)
                            .reveal_measured(|| {
                                Some((RevealOrder::now(), |_: &crate::widget::Panel, _| {
                                    Some(Rect::new(0.0, 580.0, 8.0, 600.0))
                                }))
                            }),
                    ),
            )
            .child(panel().height(px(200.0)).shrink(0.0))
    });
    app.frame();
    assert!(app.needs_frame());
    let inner_y = inner.get().y - 10.0;
    let outer_y = outer.get().y + 10.0;
    inner.set(Point { x: 0.0, y: inner_y });
    outer.set(Point { x: 0.0, y: outer_y });
    height.set(600.0);
    app.frame();
    assert_eq!((inner.get().y, outer.get().y), (inner_y, outer_y));
    assert!(!app.needs_frame());
}

#[test]
fn removing_a_staged_query_flushes_its_cleanup_before_ordinary_delivery() {
    use crate::element::{FocusTarget, show};
    use crate::style::{Overflow, px};

    let mounted = RwSignal::new(true);
    let shown = mounted.clone();
    let removed = FocusTarget::default();
    let target = removed.clone();
    let ordinary = RwSignal::new(None);
    let read = ordinary.clone();
    let replacement = RwSignal::new(None);
    let captured = RefCell::new(None);
    let offsets = Rc::new(RefCell::new(Vec::new()));
    let writes = offsets.clone();
    let mut app = App::new(scroll_config(), || {
        let owner = Owner::current().unwrap().child();
        let replace = replacement.clone();
        owner.with(|| Owner::on_cleanup(move || replace.set(Some(RevealOrder::now()))));
        captured.replace(Some(owner));
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(move |p| writes.borrow_mut().push(p.y))
            .child(measured_panel(replacement))
            .child(
                panel()
                    .height(px(100.0))
                    .shrink(0.0)
                    .reveal(move || read.get()),
            )
            .child(show(
                move || shown.get(),
                move || panel().focus_target(&target),
            ))
    });
    app.frame();
    let capture = captured.take().unwrap();
    app.tree.request_measured_reveal(
        removed.mounted().unwrap().0,
        RevealOrder::now(),
        Box::new(move |_, _| {
            let _ = &capture;
            panic!("removed target measured")
        }),
    );
    ordinary.set(Some(Rect::new(0.0, 90.0, 8.0, 100.0)));
    mounted.set(false);
    app.frame();
    assert_eq!(&*offsets.borrow(), &[680.0]);
}

#[test]
fn measured_reveal_settles_when_opposite_pins_move_its_viewport() {
    use crate::element::FocusTarget;
    use crate::style::{Overflow, px};

    for (shift, start, top, expected) in [
        (30.0, 0.0, 680.0, &[600.0, 630.0][..]),
        (-30.0, 700.0, 100.0, &[100.0, 70.0]),
        (0.0, 0.0, 680.0, &[600.0]),
    ] {
        let request = RwSignal::new(None);
        let query = request.clone();
        let pin = RwSignal::new(0.0);
        let outer = pin.clone();
        let inner = pin.clone();
        let marker = FocusTarget::default();
        let viewport = FocusTarget::default();
        let offsets = Rc::new(RefCell::new(Vec::new()));
        let writes = offsets.clone();
        let offset = RwSignal::new(Point { x: 0.0, y: start });
        let bound = offset.clone();
        let mut config = scroll_config();
        config.viewport = Size::new(200.0, 200.0);
        let mut app = App::new(config, || {
            let tall = || panel().column().height(px(800.0)).shrink(0.0);
            let target = tall().focus_target(&marker).reveal_measured(move || {
                Some((query.get()?, move |_: &crate::widget::Panel, _| {
                    Some(Rect::new(0.0, top, 8.0, top + 20.0))
                }))
            });
            let inner_view = tall()
                .overflow(Overflow::Scroll)
                .on_reveal(|_| panic!("the marker fits its inner viewport"))
                .child(target);
            let pinned = tall()
                .pin_child(move || Some((0, inner.get())))
                .child(inner_view);
            let view = panel()
                .column()
                .height(px(100.0))
                .shrink(0.0)
                .focus_target(&viewport)
                .overflow(Overflow::Scroll)
                .scroll_offset(move || bound.get())
                .on_reveal(move |p| {
                    writes.borrow_mut().push(p.y);
                    offset.set(p);
                    pin.set(shift);
                })
                .child(pinned);
            panel()
                .column()
                .pin_child(move || Some((0, 40.0 - outer.get())))
                .child(view)
        });
        app.frame();
        request.set(Some(RevealOrder::now()));
        app.frame();
        assert_eq!(offsets.take(), expected);
        let view = app.tree.rect(viewport.mounted().unwrap().0).unwrap();
        let y = app.tree.rect(marker.mounted().unwrap().0).unwrap().y0 + top;
        assert!(view.y0 <= y && y + 20.0 <= view.y1);
        assert!(!app.stats().layout_ran);
        assert!(!app.needs_frame());
    }
}

#[test]
fn superseded_caret_preparations_notify_the_waiting_caller() {
    use crate::element::{FocusTarget, GestureOrder};

    for selection_wins in [true, false] {
        for accepted in [false, true] {
            let view = FocusTarget::default();
            let mut app = App::new(scroll_config(), || panel().focus_target(&view));
            app.frame();
            let called = Rc::new(Cell::new(false));
            let seen = called.clone();
            let flag = app.root.owner.with(|| {
                GestureOrder::selection_changed().prepare_caret(&view, move || {
                    seen.set(true);
                    true
                })
            });
            if accepted {
                app.frame();
            }
            assert!(!flag.get());
            app.root.owner.with(|| {
                if selection_wins {
                    GestureOrder::selection_changed();
                } else {
                    RevealOrder::now().prepare(Some(&view), || true);
                }
            });
            app.frame();
            assert_eq!(called.get(), accepted);
            assert!(
                flag.get(),
                "selection wins {selection_wins}, accepted {accepted}"
            );
        }
    }
}

#[test]
fn discarding_the_app_retires_queued_and_accepted_caret_preparations() {
    use crate::element::{FocusTarget, GestureOrder};

    for accept in [false, true] {
        let view = FocusTarget::default();
        let mut app = App::new(scroll_config(), || panel().focus_target(&view));
        app.frame();
        let called = Rc::new(Cell::new(false));
        let seen = called.clone();
        let flag = app.root.owner.with(|| {
            GestureOrder::selection_changed().prepare_caret(&view, move || {
                seen.set(true);
                true
            })
        });
        if accept {
            app.frame();
        }
        assert_eq!(called.get(), accept);
        assert!(!flag.get());
        drop(app);
        assert!(flag.get(), "accepted {accept}");
    }
}

#[test]
fn caret_preparation_checks_its_handle_after_layout_handlers() {
    use crate::element::{FocusTarget, GestureOrder};
    use crate::style::px;

    for ending in ["retained", "rejected", "cancelled", "dropped", "handler"] {
        let view = FocusTarget::default();
        let handle = Rc::new(RefCell::new(None));
        let waiting = handle.clone();
        let height = RwSignal::new(20.0);
        let size = height.clone();
        let mut app = App::new(scroll_config(), || {
            panel().column().child(
                panel()
                    .focus_target(&view)
                    .height(move || px(size.get()))
                    .on_layout(move |_| {
                        if ending == "handler" {
                            waiting.take();
                        }
                    }),
            )
        });
        app.frame();
        let calls = Rc::new(Cell::new(0));
        let called = calls.clone();
        let flag = app.root.owner.with(|| {
            GestureOrder::selection_changed().prepare_caret(&view, move || {
                called.set(called.get() + 1);
                ending != "rejected"
            })
        });
        flag.set(ending == "cancelled");
        if ending != "dropped" {
            handle.replace(Some(flag));
        } else {
            drop(flag);
        }
        height.set(40.0);
        app.frame();
        assert_eq!(
            calls.get(),
            usize::from(matches!(ending, "retained" | "rejected")),
            "{ending}"
        );
        if let Some(flag) = handle.take() {
            assert_eq!(flag.get(), ending != "retained");
        }
        app.frame();
        assert!(!app.needs_frame());
    }
}

#[test]
fn a_pin_moved_by_the_reveal_handler_keeps_the_marker_in_the_first_frame() {
    use crate::element::FocusTarget;
    use crate::style::{Overflow, px};

    for (pins, expected, bottom) in [
        (&[60.0][..], &[680.0, 740.0][..], 120.0),
        (&[30.0, 60.0], &[680.0, 710.0, 740.0], 120.0),
        (&[60.0, 90.0], &[680.0, 740.0, 770.0], 120.0),
        (&[60.0, 30.0], &[680.0, 740.0], 90.0),
        (&[140.0, -60.0], &[680.0, 780.0, 720.0], 20.0),
        (
            &[60.0, -80.0, -120.0, 80.0],
            &[680.0, 740.0, 700.0, 660.0, 760.0],
            120.0,
        ),
    ] {
        for marker_x in [0.0, 456.0] {
            let marker = FocusTarget::default();
            let request = RwSignal::new(None);
            let query = request.clone();
            let pin = RwSignal::new(0.0);
            let read = pin.clone();
            let offsets = Rc::new(RefCell::new(Vec::new()));
            let mut app = App::new(scroll_config(), || {
                let offsets = offsets.clone();
                let mut pins = pins.iter();
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .on_reveal(move |p| {
                        offsets.borrow_mut().push(p.y);
                        if let Some(&next) = pins.next() {
                            pin.set(next);
                        }
                    })
                    .child(
                        panel()
                            .column()
                            .shrink(0.0)
                            .width(px(460.0))
                            .pin_child(move || Some((0, read.get())))
                            .child(
                                panel()
                                    .height(px(800.0))
                                    .shrink(0.0)
                                    .focus_target(&marker)
                                    .reveal_measured(move || {
                                        Some((query.get()?, move |_: &crate::widget::Panel, _| {
                                            Some(Rect::new(marker_x, 780.0, marker_x + 8.0, 800.0))
                                        }))
                                    }),
                            ),
                    )
                    .child(panel().height(px(100.0)).shrink(0.0))
            });
            app.frame();
            request.set(Some(RevealOrder::now()));
            app.frame();
            let rect = app.tree.rect(marker.mounted().unwrap().0).unwrap();
            assert_eq!(rect.x0, if marker_x == 0.0 { 0.0 } else { -40.0 });
            assert_eq!(rect.y1, bottom, "pin sequence {pins:?}");
            assert_eq!(offsets.take(), expected);
            assert!(!app.stats().layout_ran);
            if marker_x != 0.0 {
                assert!(app.needs_frame());
                app.frame();
                assert!(offsets.take().is_empty());
            }
            assert!(!app.needs_frame());
        }
    }
}

#[test]
fn a_fixed_panel_can_reveal_its_full_height_with_any_pin() {
    use crate::style::{Overflow, px};

    for (index, hidden, absolute) in [
        (99, false, false),
        (0, true, false),
        (0, false, true),
        (0, false, false),
    ] {
        let height = RwSignal::new(190.0);
        let extent = height.clone();
        let request = RwSignal::new(None);
        let read = request.clone();
        let offset = Rc::new(Cell::new(0.0));
        let write = offset.clone();
        let mut app = App::new(scroll_config(), || {
            let anchor = panel().height(px(0.0)).hidden(hidden);
            let anchor = if absolute { anchor.absolute() } else { anchor };
            panel()
                .column()
                .overflow(Overflow::Scroll)
                .on_reveal(move |p| write.set(p.y))
                .child(
                    panel()
                        .column()
                        .shrink(0.0)
                        .pin_child(move || Some((index, 0.0)))
                        .child(anchor)
                        .child(
                            panel()
                                .height(move || px(extent.get()))
                                .shrink(0.0)
                                .reveal_measured(move || {
                                    Some((read.get()?, |_: &crate::widget::Panel, _| {
                                        Some(Rect::new(0.0, 680.0, 8.0, 700.0))
                                    }))
                                }),
                        ),
                )
        });
        app.frame();
        height.set(700.0);
        request.set(Some(RevealOrder::now()));
        app.frame();
        assert_eq!(offset.get(), 580.0);
        assert!(!app.needs_frame());
    }
}

#[test]
fn a_selection_wake_can_release_its_initiating_owner() {
    let mut app = App::new(scroll_config(), panel);
    app.frame();
    let owner = app.root.owner.child();
    let cleaned = Rc::new(Cell::new(false));
    owner.with(|| {
        let cleaned = cleaned.clone();
        Owner::on_cleanup(move || cleaned.set(true));
    });
    let _context =
        crate::reactive::runtime::ContextGuard::enter_live(&Rc::downgrade(owner.data())).unwrap();
    let last = Cell::new(Some(owner));
    app.set_wake_callback(move || drop(last.take()));
    crate::element::GestureOrder::selection_changed();
    assert!(cleaned.get());
}

#[test]
fn a_resize_clamp_allows_the_other_axis_to_finish_before_paint() {
    use crate::style::{Overflow, px};

    for transpose in [false, true] {
        for (preclamp, marker_start, marker_end) in [
            (true, 240.0, 252.0),
            (false, 240.0, 252.0),
            (false, 389.0, 401.0),
            (false, 101.0, 402.0),
        ] {
            let point = move |x, y| {
                if transpose {
                    Point { x: y, y: x }
                } else {
                    Point { x, y }
                }
            };
            let viewport = point(420.0, 120.0);
            let config = AppConfig {
                viewport: Size::new(viewport.x, viewport.y),
                ..scroll_config()
            };
            let request = RwSignal::new(None);
            let read = request.clone();
            let offset = RwSignal::new(point(200.0, 0.0));
            let calls = Rc::new(Cell::new(0));
            let count = calls.clone();
            let bound = offset.clone();
            let write = offset.clone();
            let mut app = App::new(config, move || {
                let grown = RwSignal::new(false);
                let size = grown.clone();
                let gap = grown.clone();
                let span = move || px(if size.get() { 300.0 } else { 200.0 });
                let space = move || px(if gap.get() { 220.0 } else { 20.0 });
                let (view, spacer) = if transpose {
                    (
                        panel().row().height(span).width(px(120.0)),
                        panel().width(space),
                    )
                } else {
                    (
                        panel().column().width(span).height(px(120.0)),
                        panel().height(space),
                    )
                };
                let content = point(400.0, 700.0);
                panel().child(
                    view.overflow(Overflow::Scroll)
                        .scroll_offset(move || bound.get())
                        .on_reveal(move |wanted| {
                            count.set(count.get() + 1);
                            grown.set(true);
                            write.set(if preclamp {
                                point(100.0, if transpose { wanted.x } else { wanted.y })
                            } else {
                                wanted
                            });
                        })
                        .child(spacer.shrink(0.0))
                        .child(
                            panel()
                                .width(px(content.x))
                                .height(px(content.y))
                                .shrink(0.0)
                                .reveal_measured(move || {
                                    Some((read.get()?, move |_: &crate::widget::Panel, _| {
                                        let start = point(marker_start, 680.0);
                                        let end = point(marker_end, 700.0);
                                        Some(Rect::new(start.x, start.y, end.x, end.y))
                                    }))
                                }),
                        ),
                )
            });
            app.frame();
            request.set(Some(RevealOrder::now()));
            app.frame();
            assert_eq!(offset.get(), point(100.0, 800.0));
            if marker_end > 400.0 {
                app.frame();
            }
            assert_eq!(calls.get(), 2);
            assert!(!app.needs_frame());
        }
    }
}

#[test]
fn a_leftward_reveal_retries_a_clamp_to_the_last_painted_extent() {
    use crate::style::{Overflow, WritingDirection, px};

    struct Content(Rc<Cell<f32>>);

    impl Widget for Content {
        fn paint(&self, cx: &PaintCx<'_>, _: &mut Vec<PaintOp>) {
            self.0.set(cx.rect.width());
        }
    }

    for shortfall in [0.0, 1.0] {
        let viewport = config(1.0).viewport.width;
        let width = RwSignal::new(viewport);
        let extent = width.clone();
        let painted = Rc::new(Cell::new(viewport));
        let reported = painted.clone();
        let request = RwSignal::new(None);
        let read = request.clone();
        let offset = RwSignal::new(Point::default());
        let bound = offset.clone();
        let write = offset.clone();
        let mut app = App::new(config(1.0), move || {
            panel()
                .column()
                .writing_direction(WritingDirection::RightToLeft)
                .overflow(Overflow::Scroll)
                .scroll_offset(move || bound.get())
                .on_reveal(move |p| {
                    let limit = (viewport - painted.get() + shortfall).min(0.0);
                    write.set(Point {
                        x: p.x.max(limit),
                        y: p.y,
                    });
                })
                .child(
                    Element::new(Content(reported))
                        .width(move || px(extent.get()))
                        .height(px(24.0))
                        .shrink(0.0)
                        .reveal_measured(move || {
                            Some((read.get()?, |_: &Content, _| {
                                Some(Rect::new(0.0, 0.0, 4.0, 4.0))
                            }))
                        }),
                )
        });
        app.frame();
        width.set(viewport + 100.0);
        request.set(Some(RevealOrder::now()));
        app.frame();
        assert_eq!(offset.get().x, 0.0);
        assert!(app.needs_frame());

        width.set(viewport + 200.0);
        app.frame();
        assert_eq!(offset.get().x, -100.0 + shortfall);
        assert_eq!(app.needs_frame(), shortfall == 0.0);
        if shortfall == 0.0 {
            app.frame();
            assert_eq!(offset.get().x, -200.0);
            assert!(!app.needs_frame());
        }
    }
}

#[test]
fn a_completed_caret_does_not_scroll_a_remounted_view() {
    use crate::element::{GestureOrder, show};
    use crate::style::{Overflow, px};

    for ending in ["visible", "unmounted by scroll", "clipped"] {
        let mounted = RwSignal::new(false);
        let shown = mounted.clone();
        let remove = mounted.clone();
        let caret = RwSignal::new(None);
        let read = caret.clone();
        let hidden = RwSignal::new(false);
        let hide = hidden.clone();
        let end = if ending == "clipped" { 800.0 } else { 700.0 };
        let rect = Rect::new(0.0, end - 20.0, 8.0, end);
        let bounds = RwSignal::new((ending != "clipped").then_some(rect));
        let marker = bounds.clone();
        let offsets = Rc::new(RefCell::new(Vec::new()));
        let writes = offsets.clone();
        let mut app = App::new(scroll_config(), || {
            panel().child(show(
                move || shown.get(),
                move || {
                    let read = read.clone();
                    let writes = writes.clone();
                    let remove = remove.clone();
                    let hide = hide.clone();
                    let marker = marker.clone();
                    panel()
                        .column()
                        .height(px(120.0))
                        .overflow(Overflow::Scroll)
                        .on_reveal(move |p| {
                            writes.borrow_mut().push(p.y);
                            if ending == "unmounted by scroll" && writes.borrow().len() == 1 {
                                remove.set(false);
                            }
                        })
                        .child(
                            panel()
                                .height(px(700.0))
                                .shrink(0.0)
                                .hidden(move || hide.get())
                                .reveal_ordered(move || {
                                    let order = read.get()?;
                                    let rect = marker.get();
                                    Some((Some(order), move || rect))
                                }),
                        )
                },
            ))
        });
        app.frame();
        let order = app.root.owner.with(GestureOrder::selection_changed);
        caret.set(Some(order));
        app.frame();
        mounted.set(true);
        app.frame();
        if ending == "clipped" {
            assert!(offsets.borrow().is_empty());
            bounds.set(Some(rect));
            app.frame();
        }
        assert_eq!(&*offsets.borrow(), &[580.0], "{ending}");
        if ending == "clipped" {
            assert!(app.needs_frame());
            app.frame();
        }
        assert!(!app.needs_frame(), "{ending}");
        mounted.set(false);
        app.frame();
        mounted.set(true);
        app.frame();
        assert_eq!(&*offsets.borrow(), &[580.0], "{ending} replayed on mount");
        hidden.set(true);
        caret.set(None);
        app.frame();
        hidden.set(false);
        caret.set(Some(order));
        app.frame();
        assert_eq!(&*offsets.borrow(), &[580.0], "{ending} replayed on rebind");
        caret.set(Some(app.root.owner.with(GestureOrder::selection_changed)));
        app.frame();
        assert_eq!(&*offsets.borrow(), &[580.0, 580.0], "{ending}");
    }
}

#[test]
fn an_ordinary_reveal_precedes_a_visibility_write_from_exit_cleanup() {
    use crate::animation::Spring;
    use crate::element::show;
    use crate::style::{Overflow, px};

    let present = RwSignal::new(true);
    let shown = present.clone();
    let hidden = RwSignal::new(false);
    let hide = hidden.clone();
    let visibility = hidden.clone();
    let request = RwSignal::new(None);
    let read = request.clone();
    let offsets = Rc::new(RefCell::new(Vec::new()));
    let writes = offsets.clone();
    let mut app = App::new(scroll_config(), || {
        panel()
            .column()
            .overflow(Overflow::Scroll)
            .on_reveal(move |p| writes.borrow_mut().push(p.y))
            .child(
                panel()
                    .height(px(700.0))
                    .shrink(0.0)
                    .hidden(move || visibility.get())
                    .reveal(move || read.get()),
            )
            .child(show(
                move || shown.get(),
                move || {
                    let hide = hide.clone();
                    Owner::on_cleanup(move || hide.set(true));
                    panel().exit(Spring::SMOOTH)
                },
            ))
    });
    app.frame();
    app.set_reduced_motion(true);
    present.set(false);
    app.frame();
    assert!(!hidden.get());
    request.set(Some(Rect::new(0.0, 680.0, 8.0, 700.0)));
    app.frame();
    assert!(hidden.get());
    assert_eq!(&*offsets.borrow(), &[580.0]);
}

#[test]
fn a_rejected_preparation_settles_visibility_before_the_next_candidate() {
    use crate::element::FocusTarget;
    use crate::style::Overflow;

    for prepared in [false, true] {
        for initially_hidden in [false, true] {
            let view = FocusTarget::default();
            let hidden = RwSignal::new(initially_hidden);
            let read = hidden.clone();
            let request = RwSignal::new(None);
            let earlier = Rc::new(Cell::new(false));
            let fallback = earlier.clone();
            let offset = Rc::new(Cell::new(0.0));
            let write = offset.clone();
            let mut app = App::new(scroll_config(), || {
                panel()
                    .column()
                    .overflow(Overflow::Scroll)
                    .on_reveal(move |p| write.set(p.y))
                    .child(
                        measured_panel(request.clone())
                            .focus_target(&view)
                            .hidden(move || read.get()),
                    )
            });
            app.frame();
            app.root.owner.with(|| {
                RevealOrder::now().prepare(None, move || {
                    fallback.set(true);
                    true
                });
                let order = RevealOrder::now();
                if prepared {
                    let deliver = order.clone();
                    order.prepare(Some(&view), move || {
                        request.set(Some(deliver.clone()));
                        true
                    });
                } else {
                    request.set(Some(order));
                }
                RevealOrder::now().prepare(None, move || {
                    hidden.set(!initially_hidden);
                    false
                });
            });
            app.frame();
            assert_eq!(
                offset.get(),
                if initially_hidden { 680.0 } else { 0.0 },
                "prepared {prepared}"
            );
            assert_eq!(earlier.get(), !initially_hidden, "prepared {prepared}");
            assert!(!app.needs_frame());
        }
    }
}
