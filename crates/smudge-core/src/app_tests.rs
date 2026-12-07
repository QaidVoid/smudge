use super::*;
use crate::element::Element;
#[cfg(feature = "devtools")]
use crate::geometry::Corners;
use crate::paint::PaintOp;
#[cfg(feature = "devtools")]
use crate::paint::{DisplayItem, External, ExternalId};
use crate::widget::{MeasureInput, PaintCx, Widget, panel};
use std::cell::Cell;

fn config(scale: f32) -> AppConfig {
    AppConfig {
        viewport: Size {
            width: 48.0,
            height: 24.0,
        },
        scale,
        clear_color: Color::WHITE,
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
