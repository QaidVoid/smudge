//! Fields at fixed places, which `check/Typing.java` knows.

use smudge::core::input::ImePurpose;
use smudge::core::style::{Edges, Length};
use smudge::prelude::*;

/// Shows a field for each kind of text. Two show the password, one as a plain
/// text and one as a password that is not hidden. The second area takes no more
/// than twelve characters.
pub(crate) fn run_fields(options: WindowOptions) -> Result<(), PlatformError> {
    run(options, || {
        let [text, line, email, password, limited, phone, url] =
            std::array::from_fn(|_| RwSignal::new(String::new()));
        panel()
            .width(pct(100.0))
            .height(pct(100.0))
            .child(at(60.0, text_area(text).height(px(100.0))))
            .child(at(180.0, text_input(line)))
            .child(at(230.0, text_input(email).purpose(ImePurpose::Email)))
            .child(at(280.0, text_input(password.clone()).password(true)))
            .child(at(330.0, text_input(password.clone())))
            .child(at(380.0, text_input(password).password(false)))
            .child(at(430.0, text_area(limited).max_length(12)))
            .child(at(480.0, text_input(phone).purpose(ImePurpose::Phone)))
            .child(at(530.0, text_input(url).purpose(ImePurpose::Url)))
    })
}

fn at(top: f32, field: impl IntoElement + 'static) -> Element<Panel> {
    column()
        .absolute()
        .inset(Edges {
            left: px(20.0),
            top: px(top),
            right: Length::Auto,
            bottom: Length::Auto,
        })
        .width(px(280.0))
        .background(Color::WHITE)
        .child(field)
}
