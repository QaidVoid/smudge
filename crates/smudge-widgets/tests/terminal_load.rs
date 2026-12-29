//! Ten megabytes of output through a terminal: nothing is lost, the memory
//! stays bounded and every frame is in time. The timings need a build with
//! optimizations and a machine that does nothing else.

#![cfg(feature = "terminal")]
#![allow(clippy::print_stdout, reason = "the results are the output")]

use std::hash::{DefaultHasher, Hasher};
use std::time::{Duration, Instant};

use smudge_core::geometry::Point;
use smudge_core::input::InputEvent;
use smudge_core::style::{pct, px};
use smudge_test::Harness;
use smudge_widgets::terminal::{TerminalExt, TerminalIo, TerminalView, terminal};

/// Appends `count` pieces of output that a build, an editor and a monitor
/// could print, always the same for the same `seed`.
fn transcript(length: usize, rows: usize, mut seed: u64) -> Vec<u8> {
    const WORDS: [&str; 12] = [
        "Compiling",
        "warning:",
        "src/main.rs",
        "naïve",
        "漢字",
        "e\u{301}tude",
        "->",
        "0x7f3a",
        "finished",
        "│",
        "━━━",
        "test ... ok",
    ];
    let mut next = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let mut out = String::with_capacity(length + 256);
    while out.len() < length {
        match next(20) {
            0..12 => {
                for _ in 0..next(9) + 2 {
                    match next(4) {
                        0 => out += &format!("\x1b[{}m", [1, 3, 4, 7, 31, 32, 34, 95][next(8)]),
                        1 => out += &format!("\x1b[38;5;{}m", next(256)),
                        2 => {
                            let (red, green) = (next(256), next(256));
                            out += &format!("\x1b[48;2;{red};{green};40m");
                        }
                        _ => {}
                    }
                    out += WORDS[next(12)];
                    out += "\x1b[m ";
                }
                out += "\r\n";
            }
            12..15 => {
                let (row, column) = (next(rows) + 1, next(70) + 1);
                out += &format!("\x1b7\x1b[{row};{column}H{}\x1b[K\x1b8", next(100_000));
            }
            15..17 => {
                let top = next(rows / 2) + 1;
                let bottom = top + 2 + next(rows / 2 - 2);
                out +=
                    &format!("\x1b[{top};{bottom}r\x1b[{bottom}H\n\nmoved\x1b[r\x1b[{rows}H\r\n");
            }
            17 => out += "\x1b[5A\x1b[2L\x1b[3M\x1b[4P\x1b[2@\x1b[5B\r",
            _ => {
                out += &"plain text without any style at all, as a log has it. ".repeat(next(3) + 1)
            }
        }
    }
    out.into_bytes()
}

/// A terminal with exactly this many cells in a window that it fills.
fn harness(io: &TerminalIo, columns: u16, rows: u16) -> Harness {
    let mut size = (
        f32::from(columns) * 8.0 + 18.0,
        f32::from(rows) * 18.0 + 14.0,
    );
    for _ in 0..4 {
        let shown = io.clone();
        let mut harness = Harness::new(size.0, size.1, 1.0, move || {
            terminal(shown.clone()).width(pct(100.0)).height(pct(100.0))
        });
        harness.settle();
        let grid = io.grid();
        if grid == (columns, rows) {
            return harness;
        }
        size.0 *= f32::from(columns) / f32::from(grid.0) + 0.002;
        size.1 *= f32::from(rows) / f32::from(grid.1) + 0.002;
    }
    panic!("no window has {columns} by {rows} cells");
}

fn percentile(times: &mut [Duration], share: f64) -> Duration {
    times.sort();
    times[((times.len() - 1) as f64 * share).ceil() as usize]
}

fn report(name: &str, mut times: Vec<Duration>) {
    let half = percentile(&mut times, 0.5);
    let most = percentile(&mut times, 0.95);
    println!(
        "{name}: median {half:.2?}, p95 {most:.2?}, {} frames",
        times.len()
    );
    if !cfg!(debug_assertions) {
        assert!(most < Duration::from_millis(8), "{name} took {most:?}");
    }
}

/// The bytes that a terminal keeps at the most, as the guide states them.
fn bound(columns: usize, rows: usize, scrollback: usize) -> usize {
    (scrollback + 2 * rows) * (columns * 16 + 1024) + 3 * 1024 * 1024
}

/// Runs the frames that a terminal needs to read all that it can hold.
fn drain(harness: &mut Harness) {
    for _ in 0..12 {
        harness.frame();
    }
}

fn stream(columns: u16, rows: u16) {
    let length = if cfg!(debug_assertions) { 2 } else { 10 } * 1_000_000;
    let output = transcript(length, usize::from(rows), 0x5eed);
    let io = TerminalIo::new();
    let mut harness = harness(&io, columns, rows);
    let bound = bound(usize::from(columns), usize::from(rows), 10_000);
    let mut times = Vec::new();
    let mut taken = 0;
    let (mut accepted, mut digest) = (0, DefaultHasher::new());
    let mut rest = 8;
    while rest > 0 {
        let end = (taken + 1_000_000).min(output.len());
        let start = Instant::now();
        let count = io.feed(&output[taken..end]);
        harness.frame();
        times.push(start.elapsed());
        digest.write(&output[taken..taken + count]);
        accepted += count;
        taken += count;
        rest -= usize::from(taken == output.len());
        let kept = io.retained_bytes();
        assert!(kept < bound, "{kept} bytes are more than {bound}");
    }
    let mut whole = DefaultHasher::new();
    whole.write(&output);
    assert_eq!((accepted, digest.finish()), (output.len(), whole.finish()));
    println!("{columns}x{rows} keeps {} bytes", io.retained_bytes());
    harness.assert_matches_full_repaint();

    let whole = TerminalIo::new();
    let mut other = self::harness(&whole, columns, rows);
    for piece in output.chunks(1_000_000) {
        assert_eq!(whole.feed(piece), piece.len());
        drain(&mut other);
    }
    assert_eq!(io.checksum(), whole.checksum(), "output was lost");
    report(&format!("{columns}x{rows} output"), times);
}

#[test]
fn a_flood_of_output_loses_nothing_and_stays_bounded() {
    stream(80, 24);
    stream(200, 60);
}

#[test]
fn a_key_in_a_full_screen_is_drawn_in_time() {
    let io = TerminalIo::new();
    let mut harness = harness(&io, 200, 60);
    io.feed(&transcript(60_000, 60, 7));
    io.feed(b"\x1b[60;1H\x1b[K$ ");
    harness.settle();
    let mut times = Vec::new();
    for at in 0..=250_u8 {
        io.feed(&[b'a' + at % 26]);
        let start = Instant::now();
        harness.frame();
        times.push(start.elapsed());
    }
    harness.assert_matches_full_repaint();
    report("one key", times);
}

#[test]
fn scrolling_through_the_history_is_drawn_in_time() {
    let io = TerminalIo::new();
    let mut harness = harness(&io, 200, 60);
    for line in 0..10_100 {
        let text = transcript(120, 60, line * 7 + 1);
        let text = String::from_utf8_lossy(&text).replace(['\r', '\n', '\x1b'], "");
        io.feed(format!("\x1b[3{}m{line} {text:.150}\r\n", line % 8).as_bytes());
        if line % 1000 == 0 {
            drain(&mut harness);
        }
    }
    drain(&mut harness);
    harness.move_to(Point { x: 200.0, y: 200.0 });
    let mut times = Vec::new();
    for _ in 0..if cfg!(debug_assertions) { 100 } else { 1000 } {
        harness.event(InputEvent::Wheel {
            delta: Point {
                x: 0.0,
                y: -9.0 * 19.0,
            },
        });
        let start = Instant::now();
        harness.frame();
        times.push(start.elapsed());
    }
    harness.assert_matches_full_repaint();
    report("scrolling", times);
}

#[test]
fn a_shorter_history_takes_less() {
    let io = TerminalIo::new();
    let shown = io.clone();
    let make = move || -> smudge_core::element::Element<TerminalView> {
        terminal(shown.clone())
            .scrollback(100)
            .width(px(660.0))
            .height(px(450.0))
    };
    let mut harness = Harness::new(700.0, 500.0, 1.0, make);
    harness.settle();
    for piece in transcript(1_000_000, 24, 3).chunks(100_000) {
        assert_eq!(io.feed(piece), piece.len());
        drain(&mut harness);
    }
    let (columns, rows) = io.grid();
    assert!(io.retained_bytes() < bound(usize::from(columns), usize::from(rows), 100));
}
