//! An ordinary window of one color that tells when it shows, when it is
//! pressed and when a key reaches it.

use std::cell::Cell;
use std::rc::Rc;

use smudge::commands::{self, WindowLevel};
use smudge::core::input::{Handled, KeyEvent};
use smudge::prelude::*;

use crate::shot::Rgb;

/// The color of the window, which no desktop has in this amount by itself.
pub const COLOR: Rgb = [224, 32, 176];
const WIDTH: u16 = 400;
const HEIGHT: u16 = 300;
const LEFT: u16 = 100;
const TOP: u16 = 100;
/// How many pixels the window has on a screen without scaling.
pub const AREA: usize = WIDTH as usize * HEIGHT as usize;
/// Where the middle of the window is when the system keeps to its position.
pub const CENTER: (i32, i32) = ((LEFT + WIDTH / 2) as i32, (TOP + HEIGHT / 2) as i32);

/// Shows the window until the program is ended.
pub fn run() -> Result<(), PlatformError> {
    let [red, green, blue] = COLOR;
    let color = Color::rgb(red, green, blue);
    let (width, height) = (f32::from(WIDTH), f32::from(HEIGHT));
    let shown = Cell::new(false);
    let options = WindowOptions {
        window: WindowAttributes::new()
            .title("Probe")
            .position(Point {
                x: f32::from(LEFT),
                y: f32::from(TOP),
            })
            .size(Size::new(width, height))
            .decorations(false)
            .clear_color(color),
        on_frame: Some(Rc::new(move |_, _| {
            if !shown.replace(true) {
                println!("shown");
            }
        })),
        ..WindowOptions::default()
    };
    smudge::window::run(options, move || {
        RenderEffect::new(|| commands::set_level(WindowLevel::AlwaysOnTop));
        panel()
            .width(px(width))
            .height(px(height))
            .background(color)
            .autofocus()
            .on_press(|| println!("press"))
            .on_key(|event: &KeyEvent| {
                if event.pressed {
                    println!("key");
                }
                Handled::Yes
            })
    })
}
