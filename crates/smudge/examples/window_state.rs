//! Save and restore a desktop window's geometry.
//!
//! Run `cargo run -p smudge --example window_state -- path/to/window.json`.
//! Resize or move the window, wait for the label to update, and close it.
//! Run the same command again to restore it. Repeat after maximizing, then
//! unmaximize the reopened window to check the saved restore size. Wayland
//! leaves placement to the compositor.

use std::cell::Cell;
use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use smudge::commands;
use smudge::prelude::*;

#[derive(Clone, Copy, Deserialize, Serialize)]
struct Geometry {
    size: [f32; 2],
    position: Option<[f32; 2]>,
    maximized: bool,
}

fn main() -> Result<(), Box<dyn Error>> {
    let path = std::env::args_os()
        .nth(1)
        .map_or_else(|| PathBuf::from("smudge-window.json"), PathBuf::from);
    let saved = fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Geometry>(&bytes).ok())
        .filter(|geometry| {
            geometry
                .size
                .iter()
                .all(|&side| side.is_finite() && side > 0.0)
        });
    let mut options = WindowOptions {
        title: "Window geometry".into(),
        ..WindowOptions::default()
    };
    if let Some(geometry) = saved {
        let [width, height] = geometry.size;
        options.size = Size { width, height };
        options.position = geometry.position.map(|[x, y]| Point { x, y });
        options.maximized = geometry.maximized;
    }
    let latest = Rc::new(Cell::new(None));
    let observed = Rc::clone(&latest);
    run_with(
        options,
        move || {
            column()
                .padding(px(24.0))
                .child(label("Resize or move this window, then close and reopen it."))
                .child(label(move || {
                    let Size { width, height } = commands::size();
                    let position = commands::position().map(|Point { x, y }| [x, y]);
                    let maximized = commands::maximized();
                    if width > 0.0 && height > 0.0 {
                        observed.set(Some(Geometry { size: [width, height], position, maximized }));
                    }
                    let place = position.map_or_else(
                        || "not reported".to_owned(),
                        |[x, y]| format!("({x:.1}, {y:.1})"),
                    );
                    format!("Restore size: {width:.1} × {height:.1}\nPosition: {place}\nMaximized: {maximized}")
                }))
        },
        |_| {},
    )?;
    if let Some(geometry) = latest.get() {
        fs::write(&path, serde_json::to_vec_pretty(&geometry)?)?;
    }
    Ok(())
}
