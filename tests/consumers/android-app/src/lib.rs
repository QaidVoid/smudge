//! Shapes at fixed places, a marker in each corner, and a bar that grows each
//! second and by twenty units with every press. `check/Check.java` knows the
//! same places and colors, and compares them with what an Android device shows.
//!
//! The other checks set the variable `SMUDGE_SCENE` before the app starts. With
//! `idle` the bar does not grow, with `motion` rows of shapes move, and with
//! `rests` they move for five seconds and rest for five in turn. With `around`
//! bars show what the system covers and the sizes of its text, and `dialog`
//! opens a dialog over a form. With `bands` a list of colored bands scrolls
//! under a finger, and `chart` draws samples that another thread sends sixty
//! times a second. The scenes `services` and `bridge` show nothing and answer
//! `check/Services.java`, and `check/Bridge.java` with `check/Permissions.java`.
//! `check/Step.java` flings the lists of `step`, `tenth` and `surfaces`, whose
//! rows hold views of Android. With `reader` there is something of each kind
//! that a screen reader reads. With `restores` a page comes back after Android
//! ended the process. With `form` the form is there for typing, and with
//! `typing` it has a field for each kind of text. With `reading` a list has
//! text to select. `check/Language.java` changes the language of the system for
//! `language`, which has texts in Arabic, and `untranslated`, which has none.
//! The variable names the scene for a person too, who opens the
//! app from the launcher, when it is set while the app is built.
#![forbid(unsafe_code)]

use std::time::Duration;

mod around;
mod chart;
mod files;
mod form;
mod language;
mod motion;
mod notes;
mod reader;
mod reading;
#[cfg(target_os = "android")]
mod restores;
mod services;
#[cfg(target_os = "android")]
mod slots;
mod typing;

use smudge::core::style::{Edges, Length};
use smudge::core::theme::ColorValue;
use smudge::core::timer;
use smudge::core::window::{Cursor, ResizeEdge, color_scheme, reduced_motion};
use smudge::prelude::*;

#[cfg(feature = "pixels")]
mod cells;
#[cfg(feature = "pixels")]
mod pixels;
#[cfg(feature = "pixels")]
mod scroll;

smudge::android_main!(main);

/// Opens the app.
///
/// # Errors
///
/// Returns the error that kept the app from starting.
pub fn main() -> Result<(), PlatformError> {
    #[cfg(feature = "pixels")]
    if pixels::asked() {
        return pixels::run();
    }
    let window = WindowAttributes::new()
        .title("Shapes")
        .size(Size::new(320.0, 320.0))
        .clear_color(Color::rgb(24, 28, 36));
    let options = WindowOptions::from(window);
    let scene = std::env::var("SMUDGE_SCENE").ok();
    match scene.as_deref().or(option_env!("SMUDGE_SCENE")) {
        Some("motion") => motion::run(options),
        Some("rests") => motion::run_and_rest(options),
        Some("chart") => run(options, chart::view),
        Some("files") => run(options, files::view),
        Some("notes") => run(options, notes::view),
        #[cfg(target_os = "android")]
        Some("restores") => restores::run_page(options),
        Some("reading") => run(options, reading::view),
        Some("around") => around::run_bars(options),
        Some("looks") => run(WindowOptions::default(), looks),
        Some("language") => run(options.languages(["en", "ar"]), language::view),
        Some("untranslated") => run(options, language::view),
        Some("dialog") => around::run_dialog(options),
        Some("bands") => run(options, bands),
        Some("services") => services::run(options),
        Some("reader") => reader::run_scene(options),
        Some("form") => form::run_form(options),
        Some("typing") => typing::run_fields(options),
        #[cfg(target_os = "android")]
        Some("slots") => run(options, slots::view),
        #[cfg(target_os = "android")]
        Some("bridge") => run(options, consumer_android_bridge::scene),
        #[cfg(target_os = "android")]
        Some("hosted") => run(options, consumer_android_bridge::hosted::scene),
        #[cfg(target_os = "android")]
        Some("step") => run(options, || consumer_android_bridge::hosted::list("row", 1)),
        #[cfg(target_os = "android")]
        Some("tenth") => run(options, || consumer_android_bridge::hosted::list("row", 10)),
        #[cfg(target_os = "android")]
        Some("surfaces") => run(options, || {
            consumer_android_bridge::hosted::list("surface", 4)
        }),
        Some("idle") => run(options, || shapes(false)),
        _ => run(options, || shapes(true)),
    }
}

/// A list of bands that are 100 logical pixels high. The red part of the color
/// counts them in steps of four, and the green part changes 300 from the left.
fn bands() -> impl IntoElement + 'static {
    const CURSORS: [Cursor; 8] = [
        Cursor::Default,
        Cursor::Pointer,
        Cursor::Text,
        Cursor::Hidden,
        Cursor::ColumnResize,
        Cursor::RowResize,
        Cursor::Resize(ResizeEdge::NorthEast),
        Cursor::Resize(ResizeEdge::NorthWest),
    ];
    let band = |number| {
        panel()
            .height(px(100.0))
            .shrink(0.0)
            .background(Color::rgb(number * 4, 60, 160))
            .cursor(CURSORS[usize::from(number) % CURSORS.len()])
            .child(
                panel()
                    .width(px(300.0))
                    .height(pct(100.0))
                    .background(Color::rgb(number * 4, 120, 160)),
            )
    };
    let bands = column().width(px(2000.0)).children((0..60_u8).map(band));
    scroll(bands)
        .axis(ScrollAxis::Both)
        .width(pct(100.0))
        .height(pct(100.0))
}

/// Squares of 40 logical pixels below each other, on the color of the palette's
/// window: white where the app is dark, white where it moves less, the accent,
/// and the border, which more contrast changes. Where it moves less, a black
/// header lies behind the bar at the top. `check/Looks.java` knows them.
fn looks() -> impl IntoElement + 'static {
    fn mark(on: bool) -> ColorValue {
        if on { Color::WHITE } else { Color::BLACK }.into()
    }
    let square = |at: u8, color: fn() -> ColorValue| {
        shape(40.0, 80.0 + 60.0 * f32::from(at), 40.0, 40.0, Color::BLACK).background(color)
    };
    let header = shape(0.0, 0.0, 0.0, 70.0, Color::BLACK)
        .width(|| pct(if reduced_motion() { 100.0 } else { 0.0 }));
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .child(header)
        .child(square(0, || mark(color_scheme() == ColorScheme::Dark)))
        .child(square(1, || mark(reduced_motion())))
        .child(square(2, || ColorToken::ACCENT.into()))
        .child(square(3, || ColorToken::BORDER.into()))
}

/// A rectangle of one color.
fn shape(x: f32, y: f32, width: f32, height: f32, color: Color) -> Element<Panel> {
    panel()
        .absolute()
        .inset(Edges {
            left: px(x),
            top: px(y),
            right: Length::Auto,
            bottom: Length::Auto,
        })
        .width(px(width))
        .height(px(height))
        .background(color)
}

/// A marker in the corner whose two edges are zero.
fn marker(edges: [Length; 4], color: Color) -> impl IntoElement + 'static {
    let [left, top, right, bottom] = edges;
    panel()
        .absolute()
        .inset(Edges {
            left,
            top,
            right,
            bottom,
        })
        .width(px(12.0))
        .height(px(12.0))
        .background(color)
}

fn shapes(counts: bool) -> impl IntoElement + 'static {
    let count = RwSignal::new(1);
    let (ticks, presses) = (count.clone(), count.clone());
    if counts {
        timer::every(Duration::from_secs(1), move || {
            ticks.update(|count| *count += 1);
        })
        .detach();
    }
    let red = Color::rgb(220, 50, 40);
    let blue = Color::rgb(40, 90, 220);
    let yellow = Color::rgb(240, 200, 40);
    let green = Color::rgb(40, 160, 80);
    let violet = Color::rgb(150, 70, 200);
    let white = Color::rgb(255, 255, 255);
    let zero = || px(0.0);
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .cursor(Cursor::Pointer)
        .on_press(move || presses.update(|count| *count += 20))
        .child(shape(40.0, 40.0, 100.0, 60.0, red))
        .child(shape(100.0, 70.0, 80.0, 60.0, blue))
        .child(
            shape(40.0, 150.0, 100.0, 80.0, green)
                .corner_radius(16.0)
                .border(8.0)
                .border_color(yellow),
        )
        .child(
            shape(260.0, 150.0, 100.0, 100.0, Color::rgb(24, 28, 36))
                .corner_radius(40.0)
                .border_edges(Edges {
                    left: 5.0,
                    top: 5.0,
                    right: 84.0,
                    bottom: 5.0,
                })
                .border_color(red),
        )
        .child(
            shape(160.0, 150.0, 80.0, 80.0, blue)
                .corner_radius(24.0)
                .clip(true)
                .child(shape(-10.0, -10.0, 60.0, 100.0, violet)),
        )
        .child(
            shape(200.0, 40.0, 40.0, 40.0, white)
                .opacity(0.5)
                .child(shape(10.0, 10.0, 20.0, 20.0, red)),
        )
        .child(shape(40.0, 250.0, 0.0, 16.0, yellow).width(move || px(2.0 * count.get() as f32)))
        .child(marker([zero(), zero(), Length::Auto, Length::Auto], red))
        .child(marker([Length::Auto, zero(), zero(), Length::Auto], green))
        .child(marker([Length::Auto, Length::Auto, zero(), zero()], blue))
        .child(marker([zero(), Length::Auto, Length::Auto, zero()], yellow))
}
