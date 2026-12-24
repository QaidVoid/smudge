//! What an app shows of the languages and the clock of the person, all at the
//! edge where reading starts. `check/Language.java` knows the places.

use smudge::core::theme::ColorValue;
use smudge::core::window::{language, locale};
use smudge::prelude::*;

const EDGE: f32 = 40.0;

/// Shows below each other, from 80 logical pixels on: a square for the
/// language, one that is white where the clock counts 24 hours, a field with
/// a name, a list of bands that are 100 pixels high, with their number in
/// steps of four in the red part of the color, and a field of Android. The
/// first square is white where the app shows Arabic, and green where it only
/// knows that the person reads it.
pub(crate) fn view() -> impl IntoElement + 'static {
    let mark = || panel().width(px(EDGE)).height(px(EDGE)).shrink(0.0);
    let spoken = || -> ColorValue {
        let reads_arabic = locale()
            .languages
            .first()
            .is_some_and(|tag| tag.starts_with("ar"));
        match language().as_deref() {
            Some("ar") => Color::WHITE.into(),
            None if reads_arabic => Color::rgb(0, 160, 0).into(),
            _ => Color::BLACK.into(),
        }
    };
    let clock = || -> ColorValue {
        match locale().hours_24 {
            Some(true) => Color::WHITE.into(),
            _ => Color::BLACK.into(),
        }
    };
    let band = |number: u8| {
        panel()
            .height(px(100.0))
            .shrink(0.0)
            .background(Color::rgb(number * 4, 60, 160))
    };
    column()
        .width(pct(100.0))
        .height(pct(100.0))
        .align_items(Align::Start)
        .child(panel().height(px(80.0)).shrink(0.0))
        .child(mark().background(spoken))
        .child(mark().background(clock))
        .child(
            text_input(RwSignal::new(String::from("Layla")))
                .width(px(200.0))
                .height(px(60.0))
                .shrink(0.0),
        )
        .child(
            scroll(column().children((0..60).map(band)))
                .width(px(120.0))
                .height(px(300.0))
                .shrink(0.0),
        )
        .child(native())
}

/// A field of Android.
#[cfg(target_os = "android")]
fn native() -> impl IntoElement + 'static {
    use smudge::android::bridge::{bridge, hosted_view};

    hosted_view(&bridge("dev.smudge.echo.Views").view("field"))
        .width(px(200.0))
        .height(px(60.0))
        .shrink(0.0)
}

#[cfg(not(target_os = "android"))]
fn native() -> impl IntoElement + 'static {
    panel()
}
