//! An app with an ordinary window that tells when it shows, until its input
//! ends.

use std::cell::Cell;
use std::rc::Rc;

use smudge::commands;
use smudge::core::channel::channel;
use smudge::prelude::*;

fn main() -> Result<(), PlatformError> {
    let shown = Cell::new(false);
    let options = WindowOptions {
        window: WindowAttributes::new()
            .title("Wayland only")
            .size(Size::new(280.0, 140.0)),
        on_frame: Some(Rc::new(move |_, _| {
            if !shown.replace(true) {
                println!("shown");
            }
        })),
        ..WindowOptions::default()
    };
    run_with(
        options,
        || column().child(label("Hello, Wayland")),
        |_| {
            let ended = channel(|()| commands::quit());
            std::thread::spawn(move || {
                let _ = std::io::stdin().read_line(&mut String::new());
                let _ = ended.send(());
            });
        },
    )
}
