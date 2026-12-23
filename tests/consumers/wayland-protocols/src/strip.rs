//! The strip, and the window of another app.

use std::io::BufRead;

use smudge::commands::{self, ExclusiveZone, LayerAttributes};
use smudge::core::channel::channel;
use smudge::core::reactive::RenderEffect;
use smudge::core::style::Edges;
use smudge::prelude::*;
use smudge::window::wayland;
use smudge::window::{WindowOptions, run_with};

use crate::windows::{Taskbar, follow_windows};

/// Runs the strip, or with `--window` and a title the window of another app,
/// until the input ends the run.
///
/// # Errors
///
/// Fails where the desktop shows no windows, and the strip also where it has
/// no surfaces for a desktop shell.
pub fn main() -> Result<(), PlatformError> {
    let mut arguments = std::env::args().skip(1);
    if arguments.next().is_some_and(|first| first == "--window") {
        return window(arguments.next().unwrap_or_default());
    }
    let layer = LayerAttributes::new()
        .anchor(Edges {
            bottom: false,
            ..Edges::all(true)
        })
        .exclusive_zone(ExclusiveZone::Auto);
    let options = WindowOptions {
        window: WindowAttributes::new()
            .size(Size::new(0.0, 32.0))
            .layer(layer),
        ..WindowOptions::default()
    };
    run_with(options, strip, |_| listen(|_| commands::quit()))?;
    println!("ended {}", wayland::connection().is_none());
    Ok(())
}

/// Shows a button for every window, which activates it, and prints all titles
/// whenever one changes.
fn strip() -> Element<Panel> {
    let Some(Taskbar { windows, seat }) = follow_windows() else {
        return row().child(label("This desktop does not list its windows"));
    };
    let shown = windows.clone();
    RenderEffect::new(move || {
        let windows = windows.get().into_iter();
        let mut titles: Vec<String> = windows.map(|(_, title)| title).collect();
        titles.sort();
        println!("{titles:?}");
    });
    let list = for_each(
        move || shown.get(),
        |window| window.clone(),
        move |(handle, title)| {
            let seat = seat.clone();
            button(title).on_press(move || handle.activate(&seat))
        },
    );
    row().child(list.direction(Direction::Row))
}

/// Opens a window that takes the lines of the input as its title, and closes
/// with an empty one. It prints whether it is the active one.
fn window(title: String) -> Result<(), PlatformError> {
    let options = WindowOptions {
        window: WindowAttributes::new().title(title),
        ..WindowOptions::default()
    };
    run_with(options, active, |_| {
        println!("connected {}", wayland::connection().is_some());
        listen(|line| match line.as_str() {
            "" => commands::quit(),
            title => commands::set_title(title),
        });
    })
}

fn active() -> Element<Panel> {
    RenderEffect::new(|| println!("active {}", smudge::core::window::focused()));
    row()
}

/// Runs `each` with every line of the input.
fn listen(each: impl Fn(String) + 'static) {
    let lines = channel(each);
    std::thread::spawn(move || {
        let input = std::io::stdin().lock().lines();
        for line in input.map_while(Result::ok) {
            if lines.send(line).is_err() {
                break;
            }
        }
    });
}
