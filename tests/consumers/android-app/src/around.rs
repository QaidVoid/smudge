//! What the app knows of the system around it, as bars that are as long as the
//! numbers they stand for, and a dialog that is open at the start.
//! `check/Around.java` knows the places and the order of the bars.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use smudge::core::paint::PaintOp;
use smudge::core::style::{Edges, Length};
use smudge::core::text::{TextRole, TextScale, text_scale};
use smudge::core::timer;
use smudge::core::widget::{PaintCx, Widget};
use smudge::core::window::{back_progress, keyboard_inset, safe_area};
use smudge::prelude::*;

const WHITE: Color = Color::rgb(255, 255, 255);

/// The bar that is number `at` from the top and `length` logical pixels long.
fn bar(at: usize, length: impl Fn() -> f32 + 'static) -> Element<Panel> {
    panel()
        .absolute()
        .inset(Edges {
            left: px(40.0),
            top: px(60.0 + 16.0 * at as f32),
            right: Length::Auto,
            bottom: Length::Auto,
        })
        .width(move || px(length()))
        .height(px(10.0))
        .background(WHITE)
}

/// Notes how far from the top the first frame placed it, and shows nothing.
struct First(Rc<Cell<Option<f32>>>);

impl Widget for First {
    fn paint(&self, cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {
        if self.0.get().is_none() {
            self.0.set(Some(cx.rect.y0));
        }
    }
}

/// Shows the top inset of the first frame, then the insets as they are, and
/// then the sizes of text that the system was asked for.
pub(crate) fn run_bars(options: WindowOptions) -> Result<(), PlatformError> {
    let noted = Rc::new(Cell::new(None));
    let first = RwSignal::new(0.0);
    let (placed, told) = (Rc::clone(&noted), first.clone());
    let view = move || {
        timer::after(Duration::from_secs(1), move || {
            told.set(noted.get().unwrap_or(0.0));
        });
        let mut root = panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .safe_area_padding()
            .child(Element::new(First(placed)).width(px(1.0)).height(px(1.0)))
            .child(bar(0, move || first.get()))
            .child(bar(1, || safe_area().top))
            .child(bar(2, || safe_area().bottom))
            .child(bar(3, keyboard_inset));
        for (at, size) in TextScale::SAMPLED.into_iter().enumerate() {
            let scaled = move || text_scale().scaled(size, TextRole::Body);
            root = root.child(bar(4 + at, scaled));
        }
        root
    };
    run(options, view)
}

/// Shows a dialog that only the back action closes. It shrinks to half its size
/// under the gesture that leads there. Behind it lies a form that is longer
/// than the screen, whose button opens the dialog again.
pub(crate) fn run_dialog(options: WindowOptions) -> Result<(), PlatformError> {
    let open = RwSignal::new(true);
    run(options, move || {
        column()
            .width(pct(100.0))
            .height(pct(100.0))
            .safe_area_padding()
            .child(scroll(form(open.clone())).grow(1.0))
            .child(modal(open, || {
                panel()
                    .width(|| px(120.0 * shown()))
                    .height(|| px(120.0 * shown()))
                    .background(Color::rgb(40, 90, 220))
            }))
    })
}

fn form(open: RwSignal<bool>) -> Element<Panel> {
    let text = "This text is long, so that it takes several lines on a phone. \
                When the person chooses larger text in the settings, it takes more of them.";
    let mut form = column()
        .gap(px(12.0))
        .padding(px(20.0))
        .child(label("A heading").font_size(px(28.0)))
        .child(label(text))
        .child(button("Open the dialog").on_press(move || open.set(true)));
    for number in 1..=12 {
        let name = format!("Field {number}");
        let focused = RwSignal::new(false);
        let told = focused.clone();
        let field = text_input(RwSignal::new(String::new()))
            .accessible_label(name.clone())
            .on_focus(move |has| told.set(has))
            .background(move || {
                let green = if focused.get() { 110 } else { 66 };
                Color::rgb(30, green, 60).into()
            });
        form = form.child(label(name)).child(field);
    }
    form.child(label(text))
}

fn shown() -> f32 {
    1.0 - 0.5 * back_progress().map_or(0.0, |back| back.progress)
}
