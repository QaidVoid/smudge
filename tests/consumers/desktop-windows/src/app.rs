//! The app the checks look at. It prints what happens to it, one line each,
//! and does what the lines of its input ask for.

use std::cell::{Cell, RefCell};
use std::io::BufRead;
use std::rc::Rc;

use smudge::commands::{self, WindowHandle, WindowLevel};
use smudge::core::channel::channel;
use smudge::prelude::*;

use crate::shot::Rgb;

/// The color of the first window.
pub const FIRST: Rgb = [224, 32, 176];
/// The color of the second window.
pub const SECOND: Rgb = [120, 40, 220];
/// The size of the first window.
pub const SIZE: (u16, u16) = (400, 300);
/// The size of the second window, which leaves the first one free.
pub const SECOND_SIZE: (u16, u16) = (200, 150);
/// The text the field of the kind `filled` starts with.
pub const TEXT: &str = "copied text";

/// Shows an app of the kind `kind` until its window closes.
///
/// `plain` and `framed` have a window of one color, the second one with a frame
/// of the system. `empty` and `filled` hold a text field.
pub fn run(kind: &str) -> Result<(), PlatformError> {
    let shown = Cell::new(false);
    let options = WindowOptions {
        window: window((100, 100), SIZE, FIRST).decorations(kind == "framed"),
        on_frame: Some(Rc::new(move |_, _| {
            if !shown.replace(true) {
                println!("shown");
            }
        })),
        ..WindowOptions::default()
    };
    let field = match kind {
        "empty" => Some(""),
        "filled" => Some(TEXT),
        _ => None,
    };
    smudge::window::run(options, move || {
        follow_input();
        RenderEffect::new(|| {
            let size = commands::size();
            println!("size {} {}", size.width, size.height);
        });
        match field {
            Some(text) => text_field(text),
            None => pane(FIRST).on_press(|| println!("press")).into_any(),
        }
    })
}

fn window(place: (u16, u16), size: (u16, u16), color: Rgb) -> WindowAttributes {
    WindowAttributes::new()
        .title("Check")
        .position(Point {
            x: place.0.into(),
            y: place.1.into(),
        })
        .size(Size::new(size.0.into(), size.1.into()))
        .decorations(false)
        .clear_color(rgb(color))
}

/// Fills a window with one color and keeps it above the others.
fn pane(color: Rgb) -> Element<Panel> {
    RenderEffect::new(|| commands::set_level(WindowLevel::AlwaysOnTop));
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .background(rgb(color))
}

fn text_field(text: &str) -> AnyElement {
    let value = RwSignal::new(String::from(text));
    let read = value.clone();
    RenderEffect::new(move || println!("text {}", read.get()));
    pane(FIRST)
        .child(text_input(value).width(pct(100.0)).height(pct(100.0)))
        .into_any()
}

/// Does what each line of the input asks for.
fn follow_input() {
    let second: RefCell<Option<WindowHandle>> = RefCell::new(None);
    let asked = channel(move |line: String| match line.as_str() {
        "grow" => commands::set_size(Size::new(520.0, 340.0)),
        "hide" => commands::set_visible(false),
        "show" => commands::set_visible(true),
        "open" => {
            let attributes = window((560, 100), SECOND_SIZE, SECOND);
            *second.borrow_mut() = Some(commands::open(attributes, || pane(SECOND)));
        }
        "close" => {
            if let Some(second) = second.take() {
                second.close();
            }
        }
        other => println!("nothing is called {other}"),
    });
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if asked.send(line).is_err() {
                break;
            }
        }
    });
}

fn rgb([red, green, blue]: Rgb) -> Color {
    Color::rgb(red, green, blue)
}
