//! A mode that compares what Android shows with the CPU renderer.
//!
//! `check/Check.java` starts the app in this mode by making a directory, and
//! asks through files in it. The app shows a page of cells, Java copies the
//! window, and the app draws the same page with the CPU renderer and compares
//! every cell.

use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::time::Duration;

use smudge::core::app::{App, AppConfig, RepaintMode};
use smudge::core::paint::{DisplayItem, DisplayList, PaintOp, Shift};
use smudge::core::stylesheet::Stylesheet;
use smudge::core::timer;
use smudge::prelude::*;
use smudge_cpu::CpuRenderer;

use crate::cells::{Cell, Limit, at, cells};
use crate::scroll::{Rows, profile, rows};

/// The directory that turns the mode on.
const DIR: &str = "/data/data/dev.smudge.consumer/files/pixels";

/// A cell and its place on a page.
struct Placed {
    cell: Cell,
    x: f32,
    y: f32,
}

/// How the cells of a page are drawn, which the check asks for by a name.
#[derive(Clone, Copy, PartialEq)]
enum Drawn {
    /// For the first time.
    First,
    /// Again, beside something that changes.
    Again,
    /// Moved up by a length that is no whole number of pixels.
    Moved,
}

impl Drawn {
    /// Returns how far up the cells are, in logical pixels.
    fn up(self) -> f32 {
        if self == Drawn::Moved { 7.3 } else { 0.0 }
    }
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
    /// Rows that a finger scrolls.
    Rows(Rows, Surface),
}

/// A surface in physical pixels, with its number of physical pixels per
/// logical pixel.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Surface {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) scale: f32,
    /// Whether the device draws free paths without soft edges.
    pub(crate) jagged: bool,
    /// Whether the device can blur.
    pub(crate) blurs: bool,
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
    let build = || {
        let shown = RwSignal::new(Shown::Nothing);
        let drawn = RwSignal::new(Drawn::First);
        follow(shown.clone(), drawn.clone());
        panel().width(pct(100.0)).height(pct(100.0)).child(for_each(
            move || vec![shown.get()],
            |shown| match shown {
                Shown::Nothing => (0, 0, None),
                Shown::Page(number, _) => (1, *number as u32, None),
                Shown::Letters(step, _) => (2, *step, None),
                Shown::Kept(_) => (3, 0, None),
                Shown::Rows(list, _) => (4, 0, Some(*list)),
            },
            move |shown| element(shown, &drawn),
        ))
    };
    run_with(window, build, dress)
}

/// Gives the window and the CPU renderer the same colors, whichever the person
/// chose for the phone.
fn dress(app: &mut App) {
    app.set_color_scheme(Some(ColorScheme::Light));
    app.add_stylesheet(Stylesheet::parse(
        "check.css",
        ":root { --accent: #0060d0; }",
    ));
}

/// Looks for the files of the check again and again, and only rarely while a
/// list is measured.
fn follow(shown: RwSignal<Shown>, drawn: RwSignal<Drawn>) {
    step(&shown, &drawn);
    let pause = match shown.get() {
        Shown::Rows(..) => 500,
        _ => 16,
    };
    timer::after(Duration::from_millis(pause), move || {
        follow(shown.clone(), drawn.clone());
    });
}

/// Answers the files of the check, and goes on with the letters.
fn step(shown: &RwSignal<Shown>, drawn: &RwSignal<Drawn>) {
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
            jagged: next() == "jagged",
            blurs: next() == "blurs",
        };
        let again = match what {
            "again" => Some(Drawn::Again),
            "moved" => Some(Drawn::Moved),
            _ => None,
        };
        drawn.set(again.unwrap_or(Drawn::First));
        if again.is_some() {
            answer("ready", "");
        } else if let Ok(number) = what.parse() {
            shown.set(Shown::Page(number, surface));
            answer("ready", "");
        } else if let Some(list) = Rows::named(what) {
            shown.set(Shown::Rows(list, surface));
            answer("ready", "");
        } else if let Some(list) = what.strip_prefix("profile-").and_then(Rows::named) {
            answer("ready", &profile(list, surface));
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
        answer("result", &compare(number, surface, drawn.get(), &copy));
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
fn answer(name: &str, content: impl AsRef<[u8]>) {
    let path = Path::new(DIR).join(name);
    let part = path.with_extension("part");
    let written = fs::write(&part, content).and_then(|()| fs::rename(part, path));
    written.expect("the app can write its own files");
}

fn element(shown: Shown, drawn: &RwSignal<Drawn>) -> AnyElement {
    match shown {
        Shown::Nothing | Shown::Kept(_) => panel().into_any(),
        Shown::Page(number, surface) => page(number, surface, drawn),
        Shown::Letters(step, _) => label("ABCDEFGHJKLMNOPRSTUVXYZabdefgh")
            .font_size(60.0 + step as f32 / 8.0)
            .into_any(),
        Shown::Rows(list, surface) => rows(list, surface),
    }
}

/// Builds the cells of a page at their places, over a white bar that is another
/// one each time they are drawn.
fn page(number: usize, surface: Surface, drawn: &RwSignal<Drawn>) -> AnyElement {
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
    let (bar, up) = (drawn.clone(), drawn.clone());
    let bar = panel()
        .absolute()
        .inset(at(0.0, 0.0))
        .width(move || px(1.0 + bar.get() as u8 as f32))
        .height(px(1.0))
        .background(Color::WHITE);
    let cells = panel()
        .width(pct(100.0))
        .height(px(surface.height as f32 / surface.scale + 20.0))
        .shrink(0.0)
        .children(cells);
    panel()
        .width(px(surface.width as f32 / surface.scale))
        .height(px(surface.height as f32 / surface.scale))
        .overflow(Overflow::Scroll)
        .scroll_offset(move || Point {
            x: 0.0,
            y: up.get().up(),
        })
        .child(bar)
        .child(cells)
        .into_any()
}

/// Puts the cells into rows on as many pages as the surface needs.
fn pages(surface: Surface) -> Vec<Vec<Placed>> {
    let width = surface.width as f32 / surface.scale;
    let height = surface.height as f32 / surface.scale;
    let mut pages: Vec<Vec<Placed>> = vec![Vec::new()];
    let (mut x, mut y, mut row) = (0.0, 0.0, 0.0_f32);
    for cell in cells(surface, (width, height)) {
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

/// Draws a page with the CPU renderer, and returns its pixels and how many
/// characters no font has.
fn reference(number: usize, surface: Surface, drawn: Drawn) -> (Vec<u8>, usize) {
    let config = AppConfig {
        viewport: Size::new(
            surface.width as f32 / surface.scale,
            surface.height as f32 / surface.scale,
        ),
        scale: surface.scale,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Full,
    };
    let mut app = App::new(config, || page(number, surface, &RwSignal::new(drawn)));
    dress(&mut app);
    let mut renderer = CpuRenderer::new(surface.width, surface.height);
    app.frame();
    let mut frame = app.frame();
    let list = as_a_window_shows(frame.list, surface);
    frame.list = &list;
    renderer.render(&frame);
    let missing = frame.list.items().iter().map(|item| match item {
        DisplayItem::Op(PaintOp::Glyphs { run, .. }) => {
            run.glyphs.iter().filter(|glyph| glyph.id == 0).count()
        }
        _ => 0,
    });
    (renderer.pixels().to_vec(), missing.sum())
}

/// Returns `list` with what ends where the layout does drawn up to the end of
/// the surface, and with a scroll by whole pixels.
///
/// The layout ends on a whole logical pixel, which can be a pixel before the
/// surface does. An Android window leaves no line there.
fn as_a_window_shows(list: &DisplayList, surface: Surface) -> DisplayList {
    let ends = [surface.width, surface.height].map(|length| length as f32 / surface.scale);
    let mut shift = Shift::default();
    let mut shifts = Vec::new();
    let mut reaching = DisplayList::new();
    for item in list.items() {
        let extended = |rect: Rect| {
            if rect.is_empty() {
                return rect;
            }
            let shown = shift.rect(rect);
            let [right, bottom] = [(shown.x1, ends[0]), (shown.y1, ends[1])]
                .map(|(at, end)| if at == end.round() { end - at } else { 0.0 });
            Rect::new(rect.x0, rect.y0, rect.x1 + right, rect.y1 + bottom)
        };
        match item {
            DisplayItem::Op(op) => {
                let mut op = op.clone();
                if let PaintOp::FillRect { rect, .. }
                | PaintOp::Shadow { rect, .. }
                | PaintOp::StrokeRect { rect, .. }
                | PaintOp::StrokeSides { rect, .. }
                | PaintOp::Image { rect, .. } = &mut op
                {
                    *rect = extended(*rect);
                }
                reaching.push_op(op);
            }
            DisplayItem::PushClip(rect) => reaching.push_clip(extended(*rect)),
            DisplayItem::PushRoundedClip { rect, radii } => {
                reaching.push_rounded_clip(extended(*rect), *radii);
            }
            DisplayItem::PopClip => reaching.pop_clip(),
            DisplayItem::PushGroup(opacity) => reaching.push_group(*opacity),
            DisplayItem::PopGroup => reaching.pop_group(),
            DisplayItem::PushOffset(by) => {
                shifts.push(shift);
                let whole = |by: f32| (by * surface.scale).round() / surface.scale;
                let by = Point {
                    x: whole(by.x),
                    y: whole(by.y),
                };
                shift.push_offset(by);
                reaching.push_offset(by);
            }
            DisplayItem::PushPlace(by) => {
                shifts.push(shift);
                shift.push_place(*by);
                reaching.push_place(*by);
            }
            DisplayItem::PopOffset => {
                shift = shifts.pop().unwrap_or(shift);
                reaching.pop_offset();
            }
            DisplayItem::PopPlace => {
                shift = shifts.pop().unwrap_or(shift);
                reaching.pop_place();
            }
            DisplayItem::PushTransform(map) => reaching.push_transform(*map),
            DisplayItem::PopTransform => reaching.pop_transform(),
            DisplayItem::PushFilter(filter) => reaching.push_filter(*filter),
            DisplayItem::PopFilter => reaching.pop_filter(),
            DisplayItem::Backdrop(filter) => reaching.push_backdrop(*filter),
            item => panic!("no place is known for {item:?}"),
        }
    }
    reaching.finish();
    reaching
}

/// Compares every cell of a page with the copy of the window. Returns a line
/// for each, and a last one that says whether another page follows.
fn compare(number: usize, surface: Surface, drawn: Drawn, copy: &[u8]) -> String {
    let (wanted, missing) = reference(number, surface, drawn);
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
        let y = y - drawn.up();
        let area = Area {
            left: edge(x, surface.width),
            top: edge(y, surface.height),
            right: edge(x + cell.size.0, surface.width),
            bottom: edge(y + cell.size.1, surface.height),
            stride: surface.width as usize,
        };
        let found = area.measure(&wanted, copy);
        let verdict = if found.within(cell.limit, surface.jagged) {
            "ok"
        } else {
            "FAILED"
        };
        let name = cell.name;
        let _ = writeln!(lines, "{verdict} {name}: {found}");
    }
    if lines.contains("FAILED ") {
        answer("wanted", &wanted);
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
    /// The largest difference of a channel where the picture is smooth.
    inside: u8,
    /// How many of these pixels differ by more than [`STEP`].
    specks: usize,
    /// The largest difference of a channel at an edge, but for those of
    /// `stray`.
    edge: u8,
    /// How many pixels at an edge differ by more than [`EDGE`], and by how
    /// much at most.
    stray: (usize, u8),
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
        let mut specks = 0;
        let (mut inside, mut edge, mut stray, mut colorful) = (0, 0, (0, 0), 0);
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
                let apart = [0, 1, 2].map(|channel| pair[0][channel].abs_diff(pair[1][channel]));
                let most = apart[0].max(apart[1]).max(apart[2]);
                if self.smooth(wanted, x, y) {
                    inside = inside.max(most);
                    specks += usize::from(most > STEP);
                } else if most > EDGE {
                    stray = (stray.0 + 1, stray.1.max(most));
                } else {
                    edge = edge.max(most);
                }
                if pair.iter().any(|pixel| *pixel != [255; 3]) {
                    sum += apart.iter().map(|apart| f32::from(*apart)).sum::<f32>();
                    channels += 3.0;
                }
            }
        }
        let [wanted, found] = inks;
        let center = |axis: usize| (found[axis] / found[0] - wanted[axis] / wanted[0]) as f32;
        Found {
            inside,
            specks,
            edge,
            stray,
            mean: sum / channels,
            ink: (found[0] / wanted[0]) as f32,
            apart: (center(1), center(2)),
            colorful,
        }
    }
}

/// The most that a channel may differ at the edge of a shape.
const EDGE: u8 = 48;

/// The step between two neighbors from which on they lie at an edge.
const STEP: u8 = 24;

impl Area {
    /// Returns whether the neighbors of a pixel in the cell are close to it.
    fn smooth(&self, picture: &[u8], x: usize, y: usize) -> bool {
        let pixel = |x: usize, y: usize| &picture[(y * self.stride + x) * 4..][..3];
        let own = pixel(x, y);
        let rows = y.saturating_sub(1).max(self.top)..(y + 2).min(self.bottom);
        rows.into_iter().all(|y| {
            let columns = x.saturating_sub(1).max(self.left)..(x + 2).min(self.right);
            columns.into_iter().all(|x| {
                let mut channels = own.iter().zip(pixel(x, y));
                channels.all(|(own, other)| own.abs_diff(*other) <= STEP)
            })
        })
    }
}

impl Found {
    fn within(&self, limit: Limit, jagged: bool) -> bool {
        match limit {
            Limit::Text => {
                (0.9..=1.1).contains(&self.ink)
                    && self.apart.0.abs() <= 0.25
                    && self.apart.1.abs() <= 0.5
                    && self.inside.max(self.edge) <= 8
                    && self.stray.0 == 0
            }
            Limit::Emoji => self.mean <= 8.0 && self.colorful > 100,
            Limit::Shape { inside, stray } => {
                self.inside <= inside && self.stray.0 <= stray.0 && self.stray.1 <= stray.1
            }
            Limit::Fading if jagged => {
                self.specks <= 40
                    && (0.98..=1.02).contains(&self.ink)
                    && self.apart.0.abs().max(self.apart.1.abs()) < 3.0
                    && self.stray.0 <= 360
                    && self.stray.1 <= 185
            }
            Limit::Fading => {
                let limit = Limit::Path {
                    inside: 8,
                    jagged: (360, 185),
                };
                self.within(limit, false)
            }
            Limit::Shadow => self.inside.max(self.edge) <= 8 && self.stray.0 == 0,
            Limit::Path {
                inside,
                jagged: most,
            } => {
                let most = if jagged { most } else { (64, 110) };
                self.inside <= inside
                    && (0.98..=1.02).contains(&self.ink)
                    && self.apart.0.abs().max(self.apart.1.abs()) < 0.75
                    && self.stray.0 <= most.0
                    && self.stray.1 <= most.1
            }
        }
    }
}

impl std::fmt::Display for Found {
    fn fmt(&self, line: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            line,
            "inside {}, {} specks, edge {}, {} more up to {}, mean {:.2}, ink {:.3}, center {:+.2} {:+.2}",
            self.inside,
            self.specks,
            self.edge,
            self.stray.0,
            self.stray.1,
            self.mean,
            self.ink,
            self.apart.0,
            self.apart.1
        )
    }
}

#[cfg(test)]
#[path = "pixels_tests.rs"]
mod tests;
