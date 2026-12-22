//! A mode that compares what Android shows with the CPU renderer.
//!
//! `check/Check.java` starts the app in this mode by making a directory, and
//! asks through files in it. The app shows a page of cells, Java copies the
//! window, and the app draws the same page with the CPU renderer and compares
//! every cell.

use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use smudge::core::app::{App, AppConfig, RepaintMode};
use smudge::core::paint::{DisplayItem, PaintOp};
use smudge::core::style::{Edges, Length};
use smudge::core::timer;
use smudge::prelude::*;
use smudge::widgets::{ListScroll, virtual_list_keyed_with_scroll};
use smudge_cpu::CpuRenderer;

/// The directory that turns the mode on.
const DIR: &str = "/data/data/dev.smudge.consumer/files/pixels";

/// The room around the content of a cell, in logical pixels.
const GAP: f32 = 4.0;

/// How much a cell may differ from the CPU renderer.
#[derive(Clone, Copy)]
enum Limit {
    /// The same glyphs at the same places, with almost the same edges.
    Text,
    /// Colors that differ little on average, and are not all grey.
    Emoji,
}

/// One thing to compare, on a white ground.
struct Cell {
    name: &'static str,
    limit: Limit,
    /// The size in logical pixels.
    size: (f32, f32),
    build: Box<dyn Fn() -> AnyElement>,
}

/// A cell and its place on a page.
struct Placed {
    cell: Cell,
    x: f32,
    y: f32,
}

/// What the app shows.
#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Nothing,
    /// A page of cells, on a surface of this size and scale.
    Page(usize, Surface),
    /// Letters in a size that belongs to this step alone, which fill glyph
    /// pages that no other step uses.
    Letters(u32, Surface),
    /// Nothing, under the first page that the check recorded before the
    /// letters and draws itself.
    Kept(Surface),
    /// Rows that scroll by on their own.
    Rows,
}

/// A surface in physical pixels, with its number of physical pixels per
/// logical pixel.
#[derive(Clone, Copy, PartialEq)]
struct Surface {
    width: u32,
    height: u32,
    scale: f32,
}

/// Returns whether the check asked for this mode.
pub(crate) fn asked() -> bool {
    Path::new(DIR).is_dir()
}

/// Shows what the check asks for.
pub(crate) fn run() -> Result<(), PlatformError> {
    let window = WindowAttributes::new()
        .title("Pixels")
        .size(Size::new(320.0, 320.0))
        .clear_color(Color::WHITE);
    smudge::prelude::run(window, || {
        let shown = RwSignal::new(Shown::Nothing);
        let steps = shown.clone();
        timer::every(Duration::from_millis(16), move || step(&steps)).detach();
        panel().width(pct(100.0)).height(pct(100.0)).child(for_each(
            move || vec![shown.get()],
            |shown| match shown {
                Shown::Nothing => (0, 0),
                Shown::Page(number, _) => (1, *number as u32),
                Shown::Letters(step, _) => (2, *step),
                Shown::Kept(_) => (3, 0),
                Shown::Rows => (4, 0),
            },
            element,
        ))
    })
}

/// Answers the files of the check, and goes on with the letters.
fn step(shown: &RwSignal<Shown>) {
    if let Shown::Letters(step, surface) = shown.get() {
        if step < 60 {
            shown.set(Shown::Letters(step + 1, surface));
        } else {
            shown.set(Shown::Kept(surface));
            answer("ready", "");
        }
        return;
    }
    if let Some(ask) = take("ask") {
        let ask = String::from_utf8_lossy(&ask).into_owned();
        let mut words = ask.split(' ');
        let mut next = || words.next().unwrap_or_default();
        let (what, width, height, scale) = (next(), next(), next(), next());
        let surface = Surface {
            width: width.parse().unwrap_or(1),
            height: height.parse().unwrap_or(1),
            scale: scale.parse().unwrap_or(1.0),
        };
        if let Ok(number) = what.parse() {
            shown.set(Shown::Page(number, surface));
            answer("ready", "");
        } else if what == "rows" {
            shown.set(Shown::Rows);
            answer("ready", "");
        } else {
            shown.set(Shown::Letters(0, surface));
        }
    }
    let (number, surface) = match shown.get() {
        Shown::Page(number, surface) => (number, surface),
        Shown::Kept(surface) => (0, surface),
        _ => return,
    };
    if let Some(copy) = take("shown") {
        answer("result", &compare(number, surface, &copy));
    }
}

/// Reads a file of the check and removes it.
fn take(name: &str) -> Option<Vec<u8>> {
    let path = Path::new(DIR).join(name);
    let bytes = fs::read(&path).ok()?;
    fs::remove_file(path).ok()?;
    Some(bytes)
}

/// Writes a file for the check, which appears whole.
fn answer(name: &str, text: &str) {
    let path = Path::new(DIR).join(name);
    let part = path.with_extension("part");
    let written = fs::write(&part, text).and_then(|()| fs::rename(part, path));
    written.expect("the app can write its own files");
}

fn element(shown: Shown) -> AnyElement {
    match shown {
        Shown::Nothing | Shown::Kept(_) => panel().into_any(),
        Shown::Page(number, surface) => page(number, surface),
        Shown::Letters(step, _) => label("ABCDEFGHJKLMNOPRSTUVXYZabdefgh")
            .font_size(60.0 + step as f32 / 8.0)
            .into_any(),
        Shown::Rows => rows(),
    }
}

/// How many rows scroll by, how high each is, and how far the list moves in a
/// second, in logical pixels.
const ROWS: (usize, f32, f32) = (10_000, 24.0, 800.0);

/// Builds a list of rows of text, and scrolls it from its start to its end.
fn rows() -> AnyElement {
    let (count, height, speed) = ROWS;
    let items: Rc<[usize]> = (0..count).collect();
    let scroll = ListScroll::new();
    let list = virtual_list_keyed_with_scroll(
        move || items.clone(),
        |row| *row,
        height,
        move |row| label(characters(*row).as_str()).height(px(height)),
        None,
        &scroll,
    );
    let start = Instant::now();
    timer::every(Duration::from_millis(4), move || {
        scroll.seek(start.elapsed().as_secs_f32() * speed);
    })
    .detach();
    list.width(pct(100.0)).height(pct(100.0)).into_any()
}

/// The text of a row: a character that no row near it has, and more of the
/// 3,500 common ones, each as often as in real text, where the use of a
/// character falls with its rank. Characters of a similar rank lie far apart
/// in the font.
fn characters(row: usize) -> String {
    let character = |place: usize| char::from_u32(0x4E00 + (place * 7919 % 20_000) as u32);
    let mut random = row as u32;
    let common = (0..19).filter_map(|_| {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let share = (random >> 8) as f32 / (1 << 24) as f32;
        character(3500_f32.powf(share) as usize)
    });
    let text = character(3500 + row).into_iter().chain(common);
    format!("{row} ").chars().chain(text).collect()
}

/// Builds the cells of a page at their places.
fn page(number: usize, surface: Surface) -> AnyElement {
    let cells = pages(surface).into_iter().nth(number).unwrap_or_default();
    let cells = cells.into_iter().map(|Placed { cell, x, y }| {
        panel()
            .absolute()
            .inset(at(x, y))
            .width(px(cell.size.0))
            .height(px(cell.size.1))
            .clip(true)
            .child((cell.build)())
            .into_any()
    });
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .children(cells)
        .into_any()
}

/// The inset of an element whose upper left corner is at this place.
fn at(x: f32, y: f32) -> Edges<Length> {
    Edges {
        left: px(x),
        top: px(y),
        right: Length::Auto,
        bottom: Length::Auto,
    }
}

/// Puts the cells into rows on as many pages as the surface needs.
fn pages(surface: Surface) -> Vec<Vec<Placed>> {
    let width = surface.width as f32 / surface.scale;
    let height = surface.height as f32 / surface.scale;
    let mut pages: Vec<Vec<Placed>> = vec![Vec::new()];
    let (mut x, mut y, mut row) = (0.0, 0.0, 0.0_f32);
    for cell in cells(surface.scale) {
        let (wide, high) = cell.size;
        if x + wide > width && x > 0.0 {
            (x, y, row) = (0.0, y + row, 0.0);
        }
        if y + high > height && y > 0.0 {
            pages.push(Vec::new());
            (x, y, row) = (0.0, 0.0, 0.0);
        }
        row = row.max(high);
        if let Some(page) = pages.last_mut() {
            page.push(Placed { cell, x, y });
        }
        x += wide;
    }
    pages
}

/// Every cell, for a surface with this scale.
fn cells(scale: f32) -> Vec<Cell> {
    let mut cells = Vec::new();
    let mut text = |name, limit, size, build: Box<dyn Fn() -> Element<Label>>| {
        cells.push(Cell {
            name,
            limit,
            size,
            build: Box::new(move || {
                let place = at(GAP + 0.3, GAP + 0.4);
                panel()
                    .absolute()
                    .inset(place)
                    .child(build().text_color(Color::rgb(20, 20, 24)))
                    .into_any()
            }),
        });
    };
    let wide = (176.0, 40.0);
    let sample = "Hamburg 0123";
    let sized = |size: f32| Box::new(move || label("Hamburg 0123, fi").font_size(size));
    text("10 pixels", Limit::Text, wide, sized(10.0));
    text("14 pixels", Limit::Text, wide, sized(14.0));
    text("19.5 pixels", Limit::Text, wide, sized(19.5));
    let large = move || label("Rags 08").font_size(36.0);
    text("36 pixels", Limit::Text, (176.0, 60.0), Box::new(large));
    let weighted = |weight: u16| Box::new(move || label(sample).font_weight(weight));
    text("weight 300", Limit::Text, wide, weighted(300));
    text("weight 600", Limit::Text, wide, weighted(600));
    text("weight 900", Limit::Text, wide, weighted(900));
    let slanted = move || label(sample).italic(true);
    text("slanted", Limit::Text, wide, Box::new(slanted));
    let mono = move || {
        label(sample)
            .font_family(FontFamily::Monospace)
            .font_weight(700)
    };
    text("monospace, bold", Limit::Text, wide, Box::new(mono));
    let right = || label("שלום 123 עולם").font_size(18.0);
    text("Hebrew, from the right", Limit::Text, wide, Box::new(right));
    let arabic = || label("مرحبا بالعالم").font_size(18.0);
    text(
        "Arabic, from the right",
        Limit::Text,
        wide,
        Box::new(arabic),
    );
    let emoji = |size: f32| Box::new(move || label("😀🍎🚗").font_size(size));
    let devanagari = || label("नमस्ते दुनिया").font_size(18.0);
    text("Devanagari", Limit::Text, wide, Box::new(devanagari));
    let chinese = || label("你好，世界 漢字").font_size(18.0);
    text("Chinese", Limit::Text, wide, Box::new(chinese));
    text("emoji, 20 pixels", Limit::Emoji, wide, emoji(20.0));
    text("emoji, 40 pixels", Limit::Emoji, (176.0, 70.0), emoji(40.0));
    let huge = move || label("g").font_size(600.0 / scale);
    let size = 600.0 / scale;
    text(
        "a glyph of 600 pixels",
        Limit::Text,
        (size, size * 1.4),
        Box::new(huge),
    );
    cells
}

/// Draws a page with the CPU renderer, and returns its pixels and how many
/// characters no font has.
fn reference(number: usize, surface: Surface) -> (Vec<u8>, usize) {
    let config = AppConfig {
        viewport: Size::new(
            surface.width as f32 / surface.scale,
            surface.height as f32 / surface.scale,
        ),
        scale: surface.scale,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Full,
    };
    let mut app = App::new(config, || page(number, surface));
    let mut renderer = CpuRenderer::new(surface.width, surface.height);
    app.frame();
    let frame = app.frame();
    renderer.render(&frame);
    let missing = frame.list.items().iter().map(|item| match item {
        DisplayItem::Op(PaintOp::Glyphs(run)) => {
            run.glyphs.iter().filter(|glyph| glyph.id == 0).count()
        }
        _ => 0,
    });
    (renderer.pixels().to_vec(), missing.sum())
}

/// Compares every cell of a page with the copy of the window. Returns a line
/// for each, and a last one that says whether another page follows.
fn compare(number: usize, surface: Surface, copy: &[u8]) -> String {
    let (wanted, missing) = reference(number, surface);
    let mut lines = String::new();
    if missing > 0 {
        let _ = writeln!(lines, "FAILED no font has {missing} of the characters");
    }
    if copy.len() != wanted.len() {
        return format!("FAILED the copy has {} bytes\nend\n", copy.len());
    }
    let mut pages = pages(surface).into_iter().skip(number);
    for Placed { cell, x, y } in pages.next().unwrap_or_default() {
        let edge = |length: f32, most: u32| ((length * surface.scale) as u32).min(most) as usize;
        let area = Area {
            left: edge(x, surface.width),
            top: edge(y, surface.height),
            right: edge(x + cell.size.0, surface.width),
            bottom: edge(y + cell.size.1, surface.height),
            stride: surface.width as usize,
        };
        let found = area.measure(&wanted, copy);
        let verdict = if found.within(cell.limit) {
            "ok"
        } else {
            "FAILED"
        };
        let name = cell.name;
        let _ = writeln!(lines, "{verdict} {name}: {found}");
    }
    lines.push_str(if pages.next().is_some() {
        "more\n"
    } else {
        "end\n"
    });
    lines
}

/// The pixels of a cell in a picture whose rows have `stride` pixels.
struct Area {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
    stride: usize,
}

/// How a cell differs from the CPU renderer.
struct Found {
    /// The largest difference of a channel.
    most: u8,
    /// The mean difference of the channels where either of them drew.
    mean: f32,
    /// The ink over the ink that the renderer drew.
    ink: f32,
    /// How far the center of the ink lies to the right and down, in pixels.
    apart: (f32, f32),
    /// The largest difference between two channels of a pixel.
    colorful: u8,
}

impl Area {
    fn measure(&self, wanted: &[u8], copy: &[u8]) -> Found {
        let (mut most, mut colorful) = (0, 0);
        let (mut sum, mut channels) = (0.0, 0.0_f32);
        let mut inks = [[0.0_f64; 3]; 2];
        for y in self.top..self.bottom {
            for x in self.left..self.right {
                let start = (y * self.stride + x) * 4;
                let pair = [&wanted[start..start + 3], &copy[start..start + 3]];
                for (ink, pixel) in inks.iter_mut().zip(pair) {
                    let dark: f64 = pixel.iter().map(|value| f64::from(255 - value)).sum();
                    ink[0] += dark;
                    ink[1] += dark * x as f64;
                    ink[2] += dark * y as f64;
                }
                let [red, green, blue] = [0, 1, 2].map(|channel| pair[1][channel]);
                colorful = colorful.max(red.max(green).max(blue) - red.min(green).min(blue));
                let drawn = pair.iter().any(|pixel| *pixel != [255; 3]);
                for (wanted, found) in pair[0].iter().zip(pair[1]) {
                    let apart = wanted.abs_diff(*found);
                    most = most.max(apart);
                    if drawn {
                        sum += f32::from(apart);
                        channels += 1.0;
                    }
                }
            }
        }
        let [wanted, found] = inks;
        let center = |axis: usize| (found[axis] / found[0] - wanted[axis] / wanted[0]) as f32;
        Found {
            most,
            mean: sum / channels,
            ink: (found[0] / wanted[0]) as f32,
            apart: (center(1), center(2)),
            colorful,
        }
    }
}

impl Found {
    fn within(&self, limit: Limit) -> bool {
        match limit {
            Limit::Text => {
                (0.9..=1.1).contains(&self.ink)
                    && self.apart.0.abs() <= 0.25
                    && self.apart.1.abs() <= 0.5
                    && self.most <= 8
            }
            Limit::Emoji => self.mean <= 8.0 && self.colorful > 100,
        }
    }
}

impl std::fmt::Display for Found {
    fn fmt(&self, line: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            line,
            "at most {}, mean {:.2}, ink {:.3}, center {:+.2} {:+.2}",
            self.most, self.mean, self.ink, self.apart.0, self.apart.1
        )
    }
}
