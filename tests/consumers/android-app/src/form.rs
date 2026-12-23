//! A form for typing: one field for each kind of keyboard, a long text, and a
//! dialog with a field of its own.

use smudge::core::input::{Handled, ImePurpose, Key};
use smudge::core::widget::Widget;
use smudge::prelude::*;
use smudge::widgets::checkbox;

const LONG: &str = "This text is long, so that it takes several lines on a phone. \
    Type in the middle of it, delete a word, and slide along the space bar.\n\n\
    A second paragraph follows an empty line.";

/// Shows the form, whose button opens the dialog.
pub(crate) fn run_form(options: WindowOptions) -> Result<(), PlatformError> {
    run(options, || {
        let open = RwSignal::new(false);
        let name = RwSignal::new(String::new());
        let named = name.clone();
        column()
            .width(pct(100.0))
            .height(pct(100.0))
            .safe_area_padding()
            .background(ColorToken::SURFACE)
            .child(scroll(fields(open.clone(), name)).grow(1.0))
            .child(modal(open.clone(), move || {
                rename(open.clone(), named.clone())
            }))
    })
}

fn boxed<W: Widget + 'static>(field: Element<W>, name: &str) -> Element<W> {
    field
        .padding_xy(Size::new(12.0, 12.0))
        .border(1.0)
        .border_color(ColorToken::BORDER)
        .corner_radius(8.0)
        .accessible_label(String::from(name))
}

fn field(name: &str) -> Element<TextInput> {
    boxed(text_input(RwSignal::new(String::new())), name)
}

pub(crate) fn fields(open: RwSignal<bool>, name: RwSignal<String>) -> Element<Panel> {
    let shown = RwSignal::new(false);
    let hidden = shown.clone();
    let long = RwSignal::new(String::from(LONG));
    let count = long.clone();
    column()
        .gap(px(12.0))
        .padding(px(20.0))
        .child(label("A form").font_size(px(28.0)))
        .child(label("Name"))
        .child(boxed(text_input(name), "Name"))
        .child(button("Change the name in a dialog").on_press(move || open.set(true)))
        .child(label("Number"))
        .child(field("Number").purpose(ImePurpose::Number))
        .child(label("Email"))
        .child(field("Email").purpose(ImePurpose::Email))
        .child(label("Password"))
        .child(field("Password").password(move || !hidden.get()))
        .child(checkbox("Show the password", shown))
        .child(label("Long text"))
        .child(boxed(text_area(long), "Long text").height(px(200.0)))
        .child(label(move || {
            format!("{} characters", count.get().chars().count())
        }))
}

fn rename(open: RwSignal<bool>, name: RwSignal<String>) -> Element<Panel> {
    let done = open.clone();
    column()
        .gap(px(12.0))
        .padding(px(20.0))
        .width(px(280.0))
        .background(ColorToken::SURFACE)
        .corner_radius(12.0)
        .accessible_label("What is your name?")
        .child(label("What is your name?"))
        .child(boxed(text_input(name), "Name"))
        .child(button("Done").on_press(move || done.set(false)))
        .on_key(move |event| {
            if event.pressed && event.key == Key::Enter {
                open.set(false);
                return Handled::Yes;
            }
            Handled::No
        })
}
