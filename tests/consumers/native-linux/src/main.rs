//! An app with an ordinary window that tells when it shows and which libraries it
//! has loaded by then, until its input ends.

use std::cell::Cell;
use std::rc::Rc;

use smudge::commands;
use smudge::core::channel::channel;
use smudge::prelude::*;

fn main() -> Result<(), PlatformError> {
    let shown = Cell::new(false);
    let options = WindowOptions {
        window: WindowAttributes::new()
            .title("Native")
            .size(Size::new(280.0, 140.0)),
        on_frame: Some(Rc::new(move |_, _| {
            if !shown.replace(true) {
                for library in loaded() {
                    println!("loaded {library}");
                }
                println!("shown");
            }
        })),
        ..WindowOptions::default()
    };
    run_with(
        options,
        || column().child(label("Hello, Linux")),
        |_| {
            let ended = channel(|()| commands::quit());
            std::thread::spawn(move || {
                let _ = std::io::stdin().read_line(&mut String::new());
                let _ = ended.send(());
            });
        },
    )
}

/// Returns the names of the libraries in the memory of the app, or none where the
/// system does not tell.
fn loaded() -> Vec<String> {
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
    let files = maps.lines().filter_map(|line| line.rsplit('/').next());
    let mut libraries: Vec<String> = files
        .filter(|file| file.contains(".so"))
        .map(String::from)
        .collect();
    libraries.sort_unstable();
    libraries.dedup();
    libraries
}
