//! Measures a keystroke at the top of a long Rust file.
//!
//! Each sample types one character in the third line and runs the next frame
//! at 1280 by 800 and scale 1. It lays out and paints, and does not
//! rasterize or present. A backspace that is not measured takes the character
//! off again.
//!
//! Run the benchmark with the name of a case, or with none for all of them.
//! `SMUDGE_EDIT_LINES` sets the length of the file, which is 10,000 lines
//! otherwise.

#![allow(clippy::print_stdout, reason = "the results are the output")]

use std::hint::black_box;
use std::time::{Duration, Instant};

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::element::{AnyElement, Element, IntoElement};
use smudge_core::geometry::{Color, Size};
use smudge_core::input::{InputEvent, Key, KeyEvent, Modifiers};
use smudge_core::reactive::RwSignal;
use smudge_core::reactive::prelude::*;
use smudge_core::style::{FontFamily, px};
use smudge_markdown::code_editor;
use smudge_text::{TextArea, TextAreaExt, TextSystem, text_area};

/// The keystrokes a case measures, after as many that only warm it up.
const SAMPLES: usize = 300;

/// The part that the file repeats.
const PART: &str = "\
/// Returns the sum of the lengths of `lines`, up to `limit`.
pub fn measure(lines: &[String], limit: usize) -> Result<usize, Error> {
    let mut total = 0;
    for (index, line) in lines.iter().enumerate() {
        // A line that is too long ends the walk.
        if line.len() > limit {
            return Err(Error::TooLong { index, len: line.len() });
        }
        total += line.chars().filter(|c| c.is_alphanumeric()).count();
    }
    println!(\"measured {} of {limit}\", total + 0x2a);
    Ok(total)
}

";

/// One way to show the file.
type Case = (&'static str, fn(RwSignal<String>) -> AnyElement);

/// Gives the area of a case its font, its size and the focus.
fn sized(area: Element<TextArea>) -> AnyElement {
    area.font_family(FontFamily::Monospace)
        .width(px(1280.0))
        .height(px(800.0))
        .autofocus()
        .into_any()
}

const CASES: &[Case] = &[
    ("text-area", |source| sized(text_area(source))),
    ("text-area-no-wrap", |source| {
        sized(text_area(source).wrap_lines(false))
    }),
    ("code-editor", |source| {
        sized(code_editor(source, "rust").into_area())
    }),
    ("code-editor-wrap", |source| {
        sized(code_editor(source, "rust").wrap(true).into_area())
    }),
    ("code-editor-plain", |source| {
        sized(code_editor(source, "").into_area())
    }),
];

fn file(lines: usize) -> String {
    let mut text: String = PART
        .lines()
        .cycle()
        .take(lines)
        .flat_map(|line| [line, "\n"])
        .collect();
    text.pop();
    text
}

fn press(key: Key, modifiers: Modifiers, text: Option<&str>) -> InputEvent {
    InputEvent::Key(KeyEvent {
        key,
        modifiers,
        text: text.map(str::to_owned),
        pressed: true,
        repeat: false,
    })
}

fn timed(app: &mut App, event: InputEvent) -> Duration {
    let start = Instant::now();
    app.handle_event(event);
    black_box(app.frame());
    start.elapsed()
}

fn run((name, build): Case, text: &str) {
    TextSystem::bundled_only().install();
    let source = RwSignal::new(text.to_owned());
    let bound = source.clone();
    let config = AppConfig {
        viewport: Size::new(1280.0, 800.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    };
    let start = Instant::now();
    let mut app = App::new(config, move || build(bound));
    app.handle_event(InputEvent::WindowFocus(true));
    black_box(app.frame());
    let mount = start.elapsed();
    let command = Modifiers {
        control: cfg!(not(target_os = "macos")),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    };
    let plain = Modifiers::default();
    app.handle_event(press(Key::Home, command, None));
    app.handle_event(press(Key::ArrowDown, plain, None));
    app.handle_event(press(Key::ArrowDown, plain, None));
    app.handle_event(press(Key::End, plain, None));
    black_box(app.frame());

    let mut samples = Vec::with_capacity(SAMPLES);
    for index in 0..2 * SAMPLES {
        let typed = press(Key::Character("x".into()), plain, Some("x"));
        let elapsed = timed(&mut app, typed);
        if index >= SAMPLES {
            samples.push(elapsed);
        }
        assert_eq!(source.read(String::len), text.len() + 1);
        timed(&mut app, press(Key::Backspace, plain, None));
    }
    assert!(source.read(|now| now == text));
    samples.sort_unstable();
    let at = |share: usize| samples[samples.len() * share / 100];
    println!(
        "{name}: median {:?}, 95% {:?}, mount {mount:?}",
        at(50),
        at(95)
    );
}

fn main() {
    let lines = std::env::var("SMUDGE_EDIT_LINES")
        .ok()
        .and_then(|lines| lines.parse().ok())
        .unwrap_or(10_000);
    let text = file(lines);
    let only = std::env::args().skip(1).find(|arg| !arg.starts_with('-'));
    for case in CASES {
        if only.as_deref().is_none_or(|only| only == case.0) {
            run(*case, &text);
        }
    }
}
