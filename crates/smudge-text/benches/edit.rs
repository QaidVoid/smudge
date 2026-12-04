//! Measures editing a fixed document at its end.
//!
//! The default mode runs the historical Criterion cases. Set
//! `SMUDGE_EDIT_SIZE` to `1KiB`, `1MiB` or `10MiB` to set up only that size.
//! For raw per-operation timings, set `SMUDGE_EDIT_MODE` to `editor` for the
//! historical workload or `widget` for a focused text area. Set the size
//! and `SMUDGE_EDIT_CASE` to `in-word`, `opening` or `undo`, then run the
//! benchmark executable directly. Each invocation warms up 30 operations
//! and writes 300 samples as CSV. Repeat in a fresh process for each trial.
//! The `in-word` case includes an opening keystroke at samples 1, 9, 17,
//! and so on, matching the historical mix.
//! Mode `smoke` takes only a size and verifies a widget mount, append,
//! reset and word undo.
//! The widget binds a `String` signal by default. Set `SMUDGE_EDIT_BINDING`
//! to `document` to bind a `TextDocument` signal instead.
//!
//! The widget path includes event dispatch and one application frame at
//! 1280 by 800 and scale 1. It does not rasterize, present, poll an input
//! method, or build or export accessibility semantics.
//!
//! Typing at the end of a full document is the load a streaming editor
//! faces, and the number that decides whether the editor's one `String`
//! needs a rope behind it. Each measured keystroke inserts one character at
//! the caret, which sits at the end of the text. The historical workload
//! inserts through the public [`Editor`], then makes the queries a text
//! area's frame makes: the caret and text size for scrolling (once for the
//! edit and once for paint), the selection and preedit geometry, the
//! input method area, the comparison the area's binding makes against the
//! bound value, and the glyph runs of every paragraph whose layout changed.
//! That covers the buffer write, the undo history, the signal write and the
//! relayout of the paragraph the keystroke touched.
//!
//! The document stays the same size: after every measured keystroke, or
//! every typed word, a backspace that is not measured takes the typed
//! characters off again, and its frame lays the paragraph out as it was.
//!
//! The undo case types a word unmeasured and measures the undo that takes
//! it off again, with the frame after it, which is the cost of one undo
//! step in a document of that size.

use std::hint::black_box;
use std::io::{self, BufWriter, Write};
use std::time::{Duration, Instant};

use criterion::Criterion;
use smudge_core::geometry::{Color, Point};
use smudge_core::reactive::RwSignal;
use smudge_core::reactive::prelude::*;
use smudge_text::{Editor, TextSystem};

#[path = "edit/widget.rs"]
mod widget;

/// The width the editor wraps its lines to, in logical pixels.
const WRAP_WIDTH: f32 = 600.0;

/// How many characters one typed word holds.
const WORD: usize = 8;

/// The document sizes and their selectors.
const SIZES: [(&str, usize); 3] = [
    ("1KiB", 1024),
    ("1MiB", 1024 * 1024),
    ("10MiB", 10 * 1024 * 1024),
];

/// The words the generated prose draws from.
const WORDS: [&str; 8] = [
    "stream", "row", "log", "line", "buffer", "pane", "edge", "glyph",
];

/// Builds about `target` bytes of prose, broken into lines of twelve words,
/// with no line break after the last line, so typing at the end lays out a
/// full line again.
fn prose(target: usize) -> String {
    let mut text = String::with_capacity(target + 16);
    let mut seed = 0x5EED_u64;
    while text.len() < target {
        for word in 0..12 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            text.push_str(WORDS[(seed >> 33) as usize % WORDS.len()]);
            if word == 11 {
                text.push('\n');
            } else {
                text.push(' ');
            }
        }
    }
    text.pop();
    text
}

/// An editor over a fixed document, with what a frame keeps between frames.
struct Document {
    /// The editor, with the caret at the end of the text.
    editor: Editor,
    /// The signal the editor writes, which the area's binding reads.
    value: RwSignal<String>,
    /// The layout stamp of every paragraph as the last frame saw it, which
    /// decides the paragraphs whose glyph runs a frame builds again.
    stamps: Vec<u64>,
}

impl Document {
    /// Creates a wrapped editor with the caret at the end of `text` and
    /// every paragraph laid out.
    fn new(text: &str) -> Document {
        TextSystem::bundled_only().install();
        let value = RwSignal::new(String::new());
        let editor = Editor::new(value.clone());
        editor.set_wrap_width(Some(WRAP_WIDTH));
        editor.set_text(text);
        let mut document = Document {
            editor,
            value,
            stamps: Vec::new(),
        };
        document.frame();
        document
    }

    /// Asks for what a text area's frame asks for after an edit.
    fn frame(&mut self) {
        let editor = &self.editor;
        for _ in 0..2 {
            black_box(editor.cursor_geometry(1.0));
            black_box(editor.layout_size());
        }
        black_box(self.value.read(|text| editor.has_text(text)));
        black_box(editor.selection_geometry());
        black_box(editor.compose_geometry());
        black_box(editor.is_empty());
        black_box(editor.ime_area());
        let stamps = &mut self.stamps;
        let mut index = 0;
        editor.paragraphs(|paragraph| {
            if stamps.get(index) != Some(&paragraph.stamp()) {
                black_box(paragraph.glyph_runs_at(Point::default(), Color::BLACK));
                if index < stamps.len() {
                    stamps[index] = paragraph.stamp();
                } else {
                    stamps.push(paragraph.stamp());
                }
            }
            index += 1;
        });
        stamps.truncate(index);
    }

    /// Types a word unmeasured, then returns how long undoing it and the
    /// frame after the undo took.
    fn undo_word(&mut self) -> Duration {
        for _ in 0..WORD {
            self.editor.insert("x");
        }
        self.frame();
        let start = Instant::now();
        self.editor.undo();
        self.frame();
        start.elapsed()
    }

    /// Records one sample per character, then takes the characters off
    /// again unmeasured.
    fn type_and_reset(&mut self, times: &mut [Duration]) {
        for time in times.iter_mut() {
            let start = Instant::now();
            self.editor.insert("x");
            self.frame();
            *time = start.elapsed();
        }
        for _ in times {
            self.editor.backspace();
        }
        self.frame();
    }
}

/// The three editing workloads shared by the editor and widget modes.
#[derive(Clone, Copy)]
enum Case {
    InWord,
    Opening,
    Undo,
}

impl Case {
    /// Runs the two typing cases in batches of eight and one respectively.
    /// Each undo sample is independent.
    fn batch(self) -> usize {
        match self {
            Self::InWord => WORD,
            Self::Opening | Self::Undo => 1,
        }
    }

    /// Reads the required case for fixed sampling.
    fn selected() -> Self {
        match std::env::var("SMUDGE_EDIT_CASE").as_deref() {
            Ok("in-word") => Self::InWord,
            Ok("opening") => Self::Opening,
            Ok("undo") => Self::Undo,
            _ => panic!("set SMUDGE_EDIT_CASE to in-word, opening or undo"),
        }
    }
}

/// Runs the requested samples in batches, measuring individual operations.
fn batches(mut count: u64, width: usize, mut sample: impl FnMut(&mut [Duration])) {
    let mut times = [Duration::ZERO; WORD];
    while count > 0 {
        let len = count.min(width as u64) as usize;
        sample(&mut times[..len]);
        count -= len as u64;
    }
}

/// Captures warmup and measured operations without Criterion's adaptive
/// repetition or grouped sample averages.
fn fixed(case: Case, mut sample: impl FnMut(&mut [Duration])) -> io::Result<()> {
    batches(30, case.batch(), &mut sample);
    let mut samples = Vec::with_capacity(300);
    batches(300, case.batch(), |times| {
        sample(times);
        samples.extend_from_slice(times);
    });
    let mut out = BufWriter::new(io::stdout().lock());
    writeln!(out, "sample,elapsed_ns")?;
    for (index, time) in samples.into_iter().enumerate() {
        writeln!(out, "{},{}", index + 1, time.as_nanos())?;
    }
    out.flush()
}

/// Registers the original Criterion workloads, setting a document up only
/// if Criterion runs a case for its size.
fn editing(c: &mut Criterion, size: Option<usize>) {
    let mut group = c.benchmark_group("edit");
    for (_, bytes) in SIZES {
        if size.is_some_and(|size| size != bytes) {
            continue;
        }
        let mut document = None;
        for (case, name) in [
            (Case::InWord, "keystroke in a word"),
            (Case::Undo, "undo of a typed word"),
            (Case::Opening, "keystroke opening an undo step"),
        ] {
            group.bench_function(format!("{name} at end of {bytes} bytes"), |b| {
                let document = document.get_or_insert_with(|| Document::new(&prose(bytes)));
                b.iter_custom(|iters| {
                    let mut spent = Duration::ZERO;
                    batches(iters, case.batch(), |times| {
                        match case {
                            Case::Undo => times[0] = document.undo_word(),
                            _ => document.type_and_reset(times),
                        }
                        spent += times.iter().sum::<Duration>();
                    });
                    spent
                });
            });
        }
    }
    group.finish();
}

fn main() -> io::Result<()> {
    let size = std::env::var("SMUDGE_EDIT_SIZE").ok().map(|name| {
        SIZES
            .into_iter()
            .find_map(|(label, bytes)| (name == label).then_some(bytes))
            .expect("SMUDGE_EDIT_SIZE must be 1KiB, 1MiB or 10MiB")
    });
    let mode = std::env::var("SMUDGE_EDIT_MODE").unwrap_or_else(|_| "criterion".to_owned());
    if mode == "criterion" {
        let mut criterion = Criterion::default().configure_from_args();
        editing(&mut criterion, size);
        criterion.final_summary();
        return Ok(());
    }
    let bytes = size.expect("set SMUDGE_EDIT_SIZE for fixed sampling or smoke");
    let text = prose(bytes);
    eprintln!(
        "mode={mode} target_bytes={bytes} actual_bytes={} paragraphs={}",
        text.len(),
        text.lines().count()
    );
    match mode.as_str() {
        "editor" => {
            let case = Case::selected();
            let mut document = Document::new(&text);
            fixed(case, |times| match case {
                Case::Undo => times[0] = document.undo_word(),
                _ => document.type_and_reset(times),
            })?;
        }
        "widget" => {
            let case = Case::selected();
            let mut area = widget::Area::new(text);
            fixed(case, |times| match case {
                Case::Undo => times[0] = area.undo_word(),
                _ => area.type_and_reset(times),
            })?;
        }
        "smoke" => {
            let mut area = widget::Area::new(text);
            let mut edit = [Duration::ZERO];
            area.type_and_reset(&mut edit);
            let undo = area.undo_word();
            writeln!(
                io::stdout().lock(),
                "append_ns={} word_undo_ns={}",
                edit[0].as_nanos(),
                undo.as_nanos()
            )?;
        }
        _ => panic!("SMUDGE_EDIT_MODE must be criterion, editor, widget or smoke"),
    }
    Ok(())
}
