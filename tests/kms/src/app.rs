//! An app whose picture depends on one number, and which tells what it hears.

use smudge::commands;
use smudge::core::input::{Handled, Key};
use smudge::core::reactive::RenderEffect;
use smudge::kms::{self, KmsOptions, Mode};
use smudge::prelude::*;

const ROWS: u32 = 6;
const COLUMNS: u32 = 9;

pub(crate) fn show() {
    let argument = |name: &str| std::env::args().skip_while(|one| one != name).nth(1);
    let mode = argument("--mode").map(|_| Mode {
        width: 800,
        height: 600,
        refresh: None,
    });
    let options = KmsOptions {
        mode,
        ..KmsOptions::default()
    };
    let first = argument("--number").and_then(|text| text.parse().ok());
    let first = first.unwrap_or(0);
    let types = std::env::args().any(|one| one == "--field");
    let ended = kms::run_with(options, move || view(first, types), |_| println!("ready"));
    if let Err(error) = ended {
        println!("error {error}");
        std::process::exit(3);
    }
}

fn color(seed: u32) -> Color {
    let [red, green, blue, _] = seed.wrapping_mul(2_654_435_761).to_be_bytes();
    Color::rgb(red, green, blue)
}

/// Shows boxes, one of which has another color after each step of the number.
fn view(first: u32, types: bool) -> Element<Panel> {
    let number = RwSignal::new(first);
    let text = RwSignal::new(String::new());
    let (told, typed) = (number.clone(), text.clone());
    std::mem::forget([
        RenderEffect::new(move || println!("number {}", told.get())),
        RenderEffect::new(move || println!("text {}", typed.get())),
        RenderEffect::new(|| println!("monitors {}", commands::outputs().len())),
    ]);
    let shown = number.clone();
    let mut root = column()
        .padding(px(10.0))
        .gap(10.0)
        .child(label(move || format!("Picture {}", shown.get())));
    for line in 0..ROWS {
        let mut boxes = row().gap(7.0);
        for place in 0..COLUMNS {
            let (number, own) = (number.clone(), line * COLUMNS + place);
            let color = move || {
                let count = ROWS * COLUMNS;
                color(own + 1000 * ((number.get() + count - 1 - own) / count)).into()
            };
            boxes = boxes.child(panel().width(px(53.0)).height(px(31.0)).background(color));
        }
        root = root.child(boxes);
    }
    let root = root
        .on_pointer_down(|at| println!("down {:.0} {:.0}", at.x, at.y))
        .on_pointer_move(|at| println!("move {:.0} {:.0}", at.x, at.y))
        .on_wheel(|by| {
            println!("wheel {:.0}", by.y);
            Handled::Yes
        })
        .on_key_capture(move |event| {
            match event.key {
                Key::ArrowRight if event.pressed => number.update(|number| *number += 1),
                Key::Function(1) if event.pressed => commands::close(),
                Key::Function(3) if event.pressed => panic!("the app fails"),
                _ => return Handled::No,
            }
            Handled::Yes
        });
    if types {
        root.child(text_input(text).width(px(300.0)).autofocus())
    } else {
        root.focusable().autofocus()
    }
}
