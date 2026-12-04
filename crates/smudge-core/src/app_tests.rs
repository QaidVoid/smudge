use super::*;
use crate::element::Element;
use crate::paint::PaintOp;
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
