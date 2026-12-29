//! A terminal that plays a recorded session and then echoes what you type. It
//! starts no shell, so it shows what the view does and not how a program is
//! run. The Terminals section of the widgets guide connects one to a
//! pseudo-terminal.
//!
//! Run `cargo run -p smudge --example terminal --features terminal`.

use std::time::Duration;

use smudge::core::timer::after;
use smudge::prelude::*;
use smudge::widgets::terminal::{TerminalExt, TerminalIo, terminal};

/// What a shell printed, piece by piece.
const SESSION: [&str; 9] = [
    "\x1b]0;recorded session\x07\x1b[1;32mada@engine\x1b[m \x1b[34m~/notes\x1b[m $ ",
    "ls -l\r\n",
    "drwxr-xr-x  \x1b[1;34mdrafts\x1b[m\r\n-rw-r--r--  letter.md\r\n\
     -rwxr-xr-x  \x1b[1;32mpublish\x1b[m\r\n",
    "\x1b[1;32mada@engine\x1b[m \x1b[34m~/notes\x1b[m $ ./publish letter.md\r\n",
    "\x1b[2mchecking\x1b[m  spelling \x1b[32mok\x1b[m  links \x1b[32mok\x1b[m  \
     \x1b[4:3;58;5;1mlenght\x1b[m \x1b[33mdid you mean length?\x1b[m\r\n",
    "\r\x1b[K[██████▌      ]  50%",
    "\r\x1b[K[█████████████] 100%\r\n",
    "╭──────────────────────────────╮\r\n│ Published to                 │\r\n\
     │ \x1b[36mhttps://notes.example/letter\x1b[m │\r\n╰──────────────────────────────╯\r\n",
    "\r\nThe session is over. Whatever you type comes back.\r\n> ",
];

/// Plays the session from the piece at `at` on.
fn play(io: TerminalIo, at: usize) {
    let Some(piece) = SESSION.get(at) else {
        return;
    };
    after(Duration::from_millis(120), move || {
        io.feed(piece.as_bytes());
        play(io.clone(), at + 1);
    });
}

/// Answers the keys as a very simple shell would.
fn echo(input: &[u8]) -> String {
    let text = String::from_utf8_lossy(input);
    let mut output = String::new();
    for character in text.chars() {
        match character {
            '\r' => output += "\r\n> ",
            '\x7f' => output += "\x08 \x08",
            '\t' => output += "\t",
            character if character.is_control() => {
                output.extend(['^', char::from(character as u8 ^ 0x40)]);
            }
            character => output.push(character),
        }
    }
    output
}

fn page() -> Element<Panel> {
    let io = TerminalIo::new();
    let (title, bar) = {
        let title = RwSignal::new(String::from("Terminal"));
        (title.clone(), title)
    };
    let status = RwSignal::new(String::from("Control and a click open a link"));
    let (size, opened, shown) = (io.clone(), status.clone(), status);

    let program = io.clone();
    RenderEffect::new(move || {
        while program.has_input() {
            let mut input = Vec::new();
            program.take_input(&mut input);
            program.feed(echo(&input).as_bytes());
        }
    });
    play(io.clone(), 0);

    column()
        .width(pct(100.0))
        .height(pct(100.0))
        .padding(px(12.0))
        .gap(8.0)
        .child(label(move || bar.get()))
        .child(
            terminal(io)
                .on_title(move |new| title.set(new.into()))
                .on_open_link(move |address| opened.set(format!("Would open {address}")))
                .width(pct(100.0))
                .grow(1.0)
                .basis(px(0.0)),
        )
        .child(
            row()
                .justify_content(Justify::SpaceBetween)
                .child(label(move || shown.get()))
                .child(label(move || {
                    let (columns, rows) = size.grid();
                    format!("{columns} × {rows}")
                })),
        )
}

fn main() -> Result<(), PlatformError> {
    run_with(
        WindowAttributes::new()
            .title("Smudge terminal")
            .size(Size::new(720.0, 460.0)),
        page,
        |_| {},
    )
}
