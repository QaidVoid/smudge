use super::*;
use crate::element::Element;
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
