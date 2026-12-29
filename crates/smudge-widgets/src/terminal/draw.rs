//! Turns rows of cells into paint operations.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use smudge_core::geometry::{Color, Corners, Point, Rect};
use smudge_core::paint::{GlyphRun, PaintOp, PositionedGlyph};
use smudge_core::path::{Path, PathPaint, Stroke};
use smudge_core::style::ComputedText;
use smudge_core::theme::{ColorToken, ColorValue, Theme};
use smudge_text::{FontWeight, TextLayout, TextStyle};

use super::cell::{Cell, Flags, Ink, Row, Underline};
use super::emulator::{Colors, Shape};

/// The most characters whose glyphs are kept.
const MOST_SHAPED: usize = 4096;

/// The size of a cell, in logical pixels that are whole physical ones.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Metrics {
    pub(super) width: f32,
    pub(super) height: f32,
    /// How far below the top of a row its letters stand.
    baseline: f32,
    /// One physical pixel.
    pixel: f32,
    /// How thick lines are.
    line: f32,
}

/// The colors of the terminal in the theme of the view.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Palette {
    named: [Color; 16],
    pub(super) text: Color,
    pub(super) back: Color,
    pub(super) cursor: Color,
    pub(super) selection: Color,
}

impl Default for Palette {
    fn default() -> Palette {
        Palette {
            named: [Color::TRANSPARENT; 16],
            text: Color::TRANSPARENT,
            back: Color::TRANSPARENT,
            cursor: Color::TRANSPARENT,
            selection: Color::TRANSPARENT,
        }
    }
}

impl Palette {
    pub(super) fn new(theme: &Theme, selection: Color) -> Palette {
        const NAMES: [&str; 16] = [
            "ansi-0", "ansi-1", "ansi-2", "ansi-3", "ansi-4", "ansi-5", "ansi-6", "ansi-7",
            "ansi-8", "ansi-9", "ansi-10", "ansi-11", "ansi-12", "ansi-13", "ansi-14", "ansi-15",
        ];
        let color = |name| ColorValue::Token(ColorToken(name)).resolve(theme);
        Palette {
            named: NAMES.map(color),
            text: color("ink"),
            back: color("screen"),
            cursor: color("caret"),
            selection,
        }
    }

    /// Returns the colors that a program can ask for.
    pub(super) fn colors(&self) -> Colors {
        let channels = |color: Color| [color.r, color.g, color.b];
        Colors {
            text: channels(self.text),
            back: channels(self.back),
            cursor: channels(self.cursor),
        }
    }

    fn color(&self, ink: Ink) -> Option<Color> {
        if let Some([red, green, blue]) = ink.channels() {
            return Some(Color::rgb(red, green, blue));
        }
        let index = ink.index()?;
        Some(match index {
            0..16 => self.named[usize::from(index)],
            16..232 => {
                let step = |step: u8| if step == 0 { 0 } else { 55 + 40 * step };
                let index = index - 16;
                Color::rgb(step(index / 36), step(index / 6 % 6), step(index % 6))
            }
            _ => {
                let gray = 8 + 10 * (index - 232);
                Color::rgb(gray, gray, gray)
            }
        })
    }

    /// Returns the colors of the text and of what is behind it.
    fn of(&self, cell: &Cell) -> (Color, Color) {
        let mut text = self.color(cell.text).unwrap_or(self.text);
        let mut back = self.color(cell.back).unwrap_or(self.back);
        if cell.flags.has(Flags::INVERSE) {
            (text, back) = (back, text);
        }
        if cell.flags.has(Flags::DIM) {
            text = mix(text, back);
        }
        (text, back)
    }
}

/// Returns a color that is three fifths `one` and the rest `other`.
fn mix(one: Color, other: Color) -> Color {
    let channel = |one: u8, other: u8| ((u16::from(one) * 3 + u16::from(other) * 2) / 5) as u8;
    Color {
        r: channel(one.r, other.r),
        g: channel(one.g, other.g),
        b: channel(one.b, other.b),
        a: one.a,
    }
}

/// What a row shows on top of its text.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Look {
    /// The number of the row.
    pub(super) row: u64,
    pub(super) selected: Range<usize>,
    pub(super) link: Range<usize>,
    pub(super) cursor: Option<CursorLook>,
    /// A text that an input method is composing at the cursor.
    pub(super) composed: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CursorLook {
    pub(super) column: usize,
    pub(super) shape: Shape,
    /// Whether the terminal has the focus. Without it, the cursor is an outline.
    pub(super) focused: bool,
}

/// The glyphs of one cell, from its left edge and the baseline.
struct Shaped {
    glyphs: Vec<(u32, PositionedGlyph)>,
    ink: Rect,
}

/// The glyphs that were shaped before.
#[derive(Default)]
pub(super) struct Shapes {
    style: Option<TextStyle>,
    /// The text style, the scale and the fonts that all of this belongs to.
    made_for: Option<(ComputedText, f32, u64)>,
    metrics: Metrics,
    /// The fonts that the glyphs come from, as runs without a glyph.
    fonts: Vec<GlyphRun>,
    shaped: Vec<Shaped>,
    /// The places in `shaped` of ASCII characters in each of the four faces,
    /// counted from 1.
    ascii: Vec<u32>,
    others: [HashMap<String, u32>; 4],
    key: String,
}

fn fill(out: &mut Vec<PaintOp>, rect: Rect, color: Color) {
    if color.a > 0 && !rect.is_empty() {
        out.push(PaintOp::FillRect {
            rect,
            radius: Corners::ZERO,
            brush: color.into(),
        });
    }
}

/// The glyphs of a row in one font and one color.
struct Group {
    font: u32,
    color: Color,
    glyphs: Vec<PositionedGlyph>,
    ink: Rect,
}

impl Shapes {
    pub(super) fn metrics(&self) -> Metrics {
        self.metrics
    }

    /// Uses the font of `text`, and returns whether that changed anything. All
    /// glyphs are shaped again then.
    pub(super) fn follow(&mut self, text: &ComputedText, scale: f32, fonts: u64) -> bool {
        let same = |(old, at, from): &(ComputedText, f32, u64)| {
            old.same_metrics(text) && *at == scale && *from == fonts
        };
        if self.made_for.as_ref().is_some_and(same) {
            return false;
        }
        let made_for = Some((text.clone(), scale, fonts));
        let style = TextStyle::from(text);
        let layout = TextLayout::new("M", &style, None);
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let pixels = |length: f32| (length * scale).round().max(1.0) / scale;
        let size = layout.size();
        let height = pixels(size.height);
        let run = layout.glyph_runs().next();
        let baseline = run.map_or(height * 0.8, |run| run.baseline());
        *self = Shapes {
            metrics: Metrics {
                width: pixels(size.width),
                height,
                baseline: (baseline * scale).round() / scale,
                pixel: scale.recip(),
                line: pixels(style.size / 14.0),
            },
            style: Some(style),
            ascii: vec![0; 128 * 4],
            made_for,
            ..Shapes::default()
        };
        true
    }

    fn shape(&mut self, content: &str, face: u8, cells: usize) -> u32 {
        let Some(style) = &self.style else {
            return 0;
        };
        let mut style = style.clone();
        if face & 1 != 0 {
            style.weight = FontWeight::BOLD;
        }
        style.italic |= face & 2 != 0;
        let room = self.metrics.width * cells as f32;
        let mut layout = TextLayout::new(content, &style, None);
        let width = layout.size().width;
        if width > room * 1.1 {
            style.size *= room / width;
            layout = TextLayout::new(content, &style, None);
        }
        let left = ((room - layout.size().width) * 0.5).max(0.0);
        let left = if cells > 1 { left } else { 0.0 };
        let baseline = layout.glyph_runs().next().map_or(0.0, |run| run.baseline());
        let by = Point {
            x: left,
            y: -baseline,
        };
        let mut shaped = Shaped {
            glyphs: Vec::new(),
            ink: Rect::default(),
        };
        for mut run in layout.paint_runs() {
            let glyphs = std::mem::take(&mut run.glyphs);
            shaped.ink = shaped.ink.union(run.ink_bounds.translated(by));
            run.ink_bounds = Rect::default();
            let font = self.fonts.iter().position(|font| *font == run);
            let font = font.unwrap_or_else(|| {
                self.fonts.push(run);
                self.fonts.len() - 1
            });
            shaped.glyphs.extend(glyphs.into_iter().map(|glyph| {
                let glyph = PositionedGlyph {
                    x: glyph.x + by.x,
                    y: glyph.y + by.y,
                    ..glyph
                };
                (font as u32, glyph)
            }));
        }
        self.shaped.push(shaped);
        self.shaped.len() as u32
    }

    /// Returns the glyphs of a cell.
    fn of(
        &mut self,
        character: char,
        marks: Option<&str>,
        face: u8,
        cells: usize,
    ) -> Option<&Shaped> {
        let mut key = std::mem::take(&mut self.key);
        key.clear();
        key.push(character);
        key.push_str(marks.unwrap_or_default());
        let at = if key.len() == 1 && !self.ascii.is_empty() {
            let slot = usize::from(face) * 128 + character as usize;
            if self.ascii[slot] == 0 {
                self.ascii[slot] = self.shape(&key, face, cells);
            }
            self.ascii[slot]
        } else if let Some(at) = self.others[usize::from(face)].get(&key) {
            *at
        } else {
            let at = self.shape(&key, face, cells);
            self.others[usize::from(face)].insert(key.clone(), at);
            at
        };
        self.key = key;
        self.shaped.get((at as usize).checked_sub(1)?)
    }

    /// Appends what draws `row` with its top left corner at `origin`.
    pub(super) fn draw(
        &mut self,
        row: &Row,
        look: &Look,
        palette: &Palette,
        origin: Point,
        out: &mut Vec<PaintOp>,
    ) {
        if self.shaped.len() > MOST_SHAPED {
            self.ascii.fill(0);
            self.others.iter_mut().for_each(HashMap::clear);
            self.shaped.clear();
            self.fonts.clear();
        }
        let metrics = self.metrics;
        let Metrics { width, height, .. } = metrics;
        let across = |columns: Range<usize>| {
            let edge = |column: usize| origin.x + column as f32 * width;
            Rect::new(
                edge(columns.start),
                origin.y,
                edge(columns.end),
                origin.y + height,
            )
        };
        let covered = look.cursor.filter(|cursor| {
            cursor.focused && cursor.shape == Shape::Block && look.composed.is_none()
        });
        let wide = |column: usize| {
            let wide = row
                .cells
                .get(column)
                .is_some_and(|c| c.flags.has(Flags::WIDE));
            column..column + 1 + usize::from(wide)
        };
        let covered = covered.map_or(0..0, |cursor| wide(cursor.column));
        let colors = |column: usize, cell: &Cell| {
            let (text, back) = palette.of(cell);
            if covered.contains(&column) {
                (palette.back, palette.cursor)
            } else if look.selected.contains(&column) {
                (text, palette.selection)
            } else {
                (text, back)
            }
        };

        let mut behind: Option<(usize, Color)> = None;
        for column in 0..=row.cells.len() {
            let back = row.cells.get(column).map(|cell| colors(column, cell).1);
            if let Some((start, color)) = behind
                && back != Some(color)
            {
                fill(out, across(start..column), color);
                behind = None;
            }
            if behind.is_none() {
                behind = back
                    .filter(|back| *back != palette.back)
                    .map(|back| (column, back));
            }
        }

        let mut groups: Vec<Group> = Vec::new();
        for (column, cell) in row.cells.iter().enumerate() {
            let plain = matches!(cell.character, '\0' | ' ');
            let extra = row.extra(cell);
            let marks = extra.and_then(|extra| extra.marks.as_deref());
            if plain && marks.is_none() || cell.flags.has(Flags::HIDDEN) {
                continue;
            }
            let color = colors(column, cell).0;
            if marks.is_none()
                && draw_block(
                    cell.character,
                    across(column..column + 1),
                    metrics,
                    color,
                    out,
                )
            {
                continue;
            }
            let face = u8::from(cell.flags.has(Flags::BOLD))
                | u8::from(cell.flags.has(Flags::ITALIC)) << 1;
            let cells = 1 + usize::from(cell.flags.has(Flags::WIDE));
            let Some(shaped) = self.of(cell.character, marks, face, cells) else {
                continue;
            };
            let by = Point {
                x: column as f32 * width,
                y: 0.0,
            };
            for (font, glyph) in &shaped.glyphs {
                let same = |group: &Group| group.font == *font && group.color == color;
                let at = groups.iter().rposition(same).unwrap_or_else(|| {
                    groups.push(Group {
                        font: *font,
                        color,
                        glyphs: Vec::with_capacity(16),
                        ink: Rect::default(),
                    });
                    groups.len() - 1
                });
                let group = &mut groups[at];
                group.ink = group.ink.union(shaped.ink.translated(by));
                group.glyphs.push(PositionedGlyph {
                    x: glyph.x + by.x,
                    ..*glyph
                });
            }
        }
        let origin_of_text = Point {
            x: origin.x,
            y: origin.y + metrics.baseline,
        };
        for group in groups {
            let font = &self.fonts[group.font as usize];
            out.push(PaintOp::Glyphs {
                origin: origin_of_text,
                brush: group.color.into(),
                run: Arc::new(GlyphRun {
                    font: font.font.clone(),
                    coords: font.coords.clone(),
                    glyphs: group.glyphs,
                    ink_bounds: group.ink,
                    ..*font
                }),
            });
        }

        let mut lines: Option<(usize, (Underline, bool, Color))> = None;
        for column in 0..=row.cells.len() {
            let now = row.cells.get(column).and_then(|cell| {
                let mut underline = cell.flags.underline();
                if underline == Underline::None && look.link.contains(&column) {
                    underline = Underline::Single;
                }
                let struck = cell.flags.has(Flags::STRUCK);
                if underline == Underline::None && !struck {
                    return None;
                }
                let own = row.extra(cell).and_then(|extra| palette.color(extra.line));
                let color = own.unwrap_or_else(|| colors(column, cell).0);
                Some((underline, struck, color))
            });
            if let Some((start, line)) = lines
                && now != Some(line)
            {
                draw_lines(line, across(start..column), metrics, out);
                lines = None;
            }
            if lines.is_none() {
                lines = now.map(|now| (column, now));
            }
        }

        if let Some(cursor) = look.cursor {
            let rect = across(wide(cursor.column));
            draw_cursor(cursor, rect, metrics, palette.cursor, out);
        }
    }
}

fn draw_cursor(
    cursor: CursorLook,
    rect: Rect,
    metrics: Metrics,
    color: Color,
    out: &mut Vec<PaintOp>,
) {
    let line = metrics.line;
    let Rect { x0, y0, x1, y1 } = rect;
    if !cursor.focused {
        fill(out, Rect::new(x0, y0, x1, y0 + line), color);
        fill(out, Rect::new(x0, y1 - line, x1, y1), color);
        fill(out, Rect::new(x0, y0 + line, x0 + line, y1 - line), color);
        fill(out, Rect::new(x1 - line, y0 + line, x1, y1 - line), color);
        return;
    }
    match cursor.shape {
        Shape::Block => {}
        Shape::Underline => fill(out, Rect::new(x0, y1 - 2.0 * line, x1, y1), color),
        Shape::Bar => fill(out, Rect::new(x0, y0, x0 + 2.0 * line, y1), color),
    }
}

fn draw_lines(
    (underline, struck, color): (Underline, bool, Color),
    rect: Rect,
    metrics: Metrics,
    out: &mut Vec<PaintOp>,
) {
    let Metrics {
        baseline,
        pixel,
        line,
        width,
        ..
    } = metrics;
    let snap = |length: f32| (length / pixel).round() * pixel;
    if struck {
        let y = rect.y0 + snap(baseline * 0.7);
        fill(out, Rect::new(rect.x0, y, rect.x1, y + line), color);
    }
    let y = (rect.y0 + baseline + 2.0 * line).min(rect.y1 - line);
    let mut pieces = |on: f32, off: f32| {
        let count = ((rect.width() + off) / (on + off)).round() as usize;
        for at in 0..count {
            let x = rect.x0 + at as f32 * (on + off);
            let end = (x + on).min(rect.x1);
            fill(out, Rect::new(x, y, end, y + line), color);
        }
    };
    match underline {
        Underline::None => {}
        Underline::Single => fill(out, Rect::new(rect.x0, y, rect.x1, y + line), color),
        Underline::Double => {
            let upper = y - 2.0 * line;
            fill(out, Rect::new(rect.x0, upper, rect.x1, upper + line), color);
            fill(out, Rect::new(rect.x0, y, rect.x1, y + line), color);
        }
        Underline::Dotted => pieces(line, line),
        Underline::Dashed => {
            let on = snap(width * 0.5).max(pixel);
            pieces(on, width - on);
        }
        Underline::Curly => {
            let count = (rect.width() / width * 4.0).round() as usize;
            let points = (0..=count).map(|at| Point {
                x: rect.x0 + at as f32 * width * 0.25,
                y: y + line * [0.0, 1.0, 0.0, -1.0][at % 4],
            });
            let stroke = Stroke::new(line, color);
            let path = PathPaint::stroked(Path::polyline(points), stroke);
            out.push(PaintOp::Path(Arc::new(path)));
        }
    }
}

/// Draws a character for lines or blocks over its whole cell, so that it meets
/// the ones around it in any font. Returns whether `character` is one of them.
fn draw_block(
    character: char,
    rect: Rect,
    metrics: Metrics,
    color: Color,
    out: &mut Vec<PaintOp>,
) -> bool {
    let Rect { x0, y0, x1, y1 } = rect;
    let Metrics { pixel, line, .. } = metrics;
    let snap = |length: f32| (length / pixel).round() * pixel;
    let part = |share: f32, of: f32| snap(share * of);
    let code = character as u32;
    if let 0x256d..=0x2570 = code {
        let middle = Point {
            x: x0 + snap((x1 - x0) * 0.5) - snap(line * 0.5) + line * 0.5,
            y: y0 + snap((y1 - y0) * 0.5) - snap(line * 0.5) + line * 0.5,
        };
        let side = if matches!(character, '╭' | '╰') {
            x1
        } else {
            x0
        };
        let end = if matches!(character, '╭' | '╮') {
            y1
        } else {
            y0
        };
        let reach = (x1 - x0) * 0.5;
        let turn = middle.y + reach.copysign(end - middle.y);
        let path = Path::new()
            .move_to(Point {
                x: middle.x,
                y: end,
            })
            .line_to(Point {
                x: middle.x,
                y: turn,
            })
            .quad_to(
                middle,
                Point {
                    x: side,
                    y: middle.y,
                },
            );
        let path = PathPaint::stroked(path, Stroke::new(line, color));
        out.push(PaintOp::Path(Arc::new(path)));
        return true;
    }
    if let 0x2550..=0x256c = code {
        draw_double(code, rect, metrics, color, out);
        return true;
    }
    if let 0x2500..=0x257f = code {
        let Some([left, right, up, down]) = arms(character) else {
            return false;
        };
        let half = |weight: u8| snap(line * f32::from(weight) * 0.5);
        let thick = |weight: u8| line * f32::from(weight);
        let across = left.max(right);
        let along = up.max(down);
        let middle_x = x0 + snap((x1 - x0) * 0.5);
        let middle_y = y0 + snap((y1 - y0) * 0.5);
        let mut row = |from: f32, to: f32, weight: u8| {
            let top = middle_y - half(weight);
            fill(out, Rect::new(from, top, to, top + thick(weight)), color);
        };
        let start = middle_x - half(along);
        let end = start + thick(along);
        if left == right && left > 0 {
            row(x0, x1, left);
        } else {
            if left > 0 {
                row(x0, end.max(middle_x), left);
            }
            if right > 0 {
                row(start.min(middle_x), x1, right);
            }
        }
        let mut column = |from: f32, to: f32, weight: u8| {
            let start = middle_x - half(weight);
            fill(
                out,
                Rect::new(start, from, start + thick(weight), to),
                color,
            );
        };
        let top = middle_y - half(across);
        let bottom = top + thick(across);
        if up > 0 {
            column(y0, if across > 0 { top } else { middle_y }, up);
        }
        if down > 0 {
            column(if across > 0 { bottom } else { middle_y }, y1, down);
        }
        return true;
    }
    let (width, height) = (x1 - x0, y1 - y0);
    let shade = |quarters: u16| Color {
        a: (u16::from(color.a) * quarters / 4) as u8,
        ..color
    };
    match code {
        0x2580 => fill(out, Rect::new(x0, y0, x1, y0 + part(0.5, height)), color),
        0x2581..=0x2588 => {
            let share = (code - 0x2580) as f32 / 8.0;
            fill(out, Rect::new(x0, y1 - part(share, height), x1, y1), color);
        }
        0x2589..=0x258f => {
            let share = (0x2590 - code) as f32 / 8.0;
            fill(out, Rect::new(x0, y0, x0 + part(share, width), y1), color);
        }
        0x2590 => fill(out, Rect::new(x0 + part(0.5, width), y0, x1, y1), color),
        0x2591..=0x2593 => fill(out, rect, shade((code - 0x2590) as u16)),
        0x2594 => fill(out, Rect::new(x0, y0, x1, y0 + part(0.125, height)), color),
        0x2595 => fill(out, Rect::new(x1 - part(0.125, width), y0, x1, y1), color),
        0x2596..=0x259f => {
            const QUARTERS: [u8; 10] = [
                0b0100, 0b1000, 0b0001, 0b1101, 0b1001, 0b0111, 0b1011, 0b0010, 0b0110, 0b1110,
            ];
            let quarters = QUARTERS[(code - 0x2596) as usize];
            let (middle_x, middle_y) = (x0 + part(0.5, width), y0 + part(0.5, height));
            for (at, rect) in [
                Rect::new(x0, y0, middle_x, middle_y),
                Rect::new(middle_x, y0, x1, middle_y),
                Rect::new(x0, middle_y, middle_x, y1),
                Rect::new(middle_x, middle_y, x1, y1),
            ]
            .into_iter()
            .enumerate()
            {
                if quarters >> at & 1 == 1 {
                    fill(out, rect, color);
                }
            }
        }
        _ => return false,
    }
    true
}

/// Draws a character for lines that has at least one double line.
fn draw_double(code: u32, rect: Rect, metrics: Metrics, color: Color, out: &mut Vec<PaintOp>) {
    const LEFT: u8 = 1;
    const RIGHT: u8 = 2;
    const UP: u8 = 4;
    const DOWN: u8 = 8;
    const SHAPES: [u8; 9] = [
        RIGHT | DOWN,
        LEFT | DOWN,
        RIGHT | UP,
        LEFT | UP,
        UP | DOWN | RIGHT,
        UP | DOWN | LEFT,
        LEFT | RIGHT | DOWN,
        LEFT | RIGHT | UP,
        LEFT | RIGHT | UP | DOWN,
    ];
    let (arms, level_double, upright_double) = match code {
        0x2550 => (LEFT | RIGHT, true, false),
        0x2551 => (UP | DOWN, false, true),
        _ => {
            let kind = (code - 0x2552) % 3;
            let shape = SHAPES[((code - 0x2552) / 3) as usize];
            (shape, kind != 1, kind != 0)
        }
    };
    let Metrics { pixel, line, .. } = metrics;
    let half = (line * 0.5 / pixel).round() * pixel;
    let middle = |from: f32, to: f32| from + ((to - from) * 0.5 / pixel).round() * pixel - half;
    let center = Point {
        x: middle(rect.x0, rect.x1),
        y: middle(rect.y0, rect.y1),
    };
    for (arm, opposite, sides) in [
        (LEFT, RIGHT, [UP, DOWN]),
        (RIGHT, LEFT, [UP, DOWN]),
        (UP, DOWN, [LEFT, RIGHT]),
        (DOWN, UP, [LEFT, RIGHT]),
    ] {
        if arms & arm == 0 {
            continue;
        }
        let level = matches!(arm, LEFT | RIGHT);
        let (double, crossing_double) = if level {
            (level_double, upright_double)
        } else {
            (upright_double, level_double)
        };
        let reach = if crossing_double { line } else { 0.0 };
        let through = arms & opposite != 0;
        let [before, after] = sides.map(|side| arms & side != 0);
        // How far from the center each line starts, toward the end of the arm.
        let start = |beside: bool| match (beside, through) {
            (true, _) => reach,
            (false, true) => 0.0,
            (false, false) => -reach,
        };
        let lines = if double {
            [Some((-line, start(before))), Some((line, start(after)))]
        } else if through {
            [Some((0.0, 0.0)), None]
        } else {
            [Some((0.0, start(before && after))), None]
        };
        for (aside, start) in lines.into_iter().flatten() {
            let (x, y) = (center.x + aside, center.y + aside);
            let rect = match arm {
                LEFT => Rect::new(rect.x0, y, center.x - start + line, y + line),
                RIGHT => Rect::new(center.x + start, y, rect.x1, y + line),
                UP => Rect::new(x, rect.y0, x + line, center.y - start + line),
                _ => Rect::new(x, center.y + start, x + line, rect.y1),
            };
            fill(out, rect, color);
        }
    }
}

/// Returns how heavy the lines of `character` to the left, the right, the top
/// and the bottom are, or `None` for one that the font draws.
fn arms(character: char) -> Option<[u8; 4]> {
    Some(match character {
        '─' => [1, 1, 0, 0],
        '━' => [2, 2, 0, 0],
        '│' => [0, 0, 1, 1],
        '┃' => [0, 0, 2, 2],
        '┌' => [0, 1, 0, 1],
        '┐' => [1, 0, 0, 1],
        '└' => [0, 1, 1, 0],
        '┘' => [1, 0, 1, 0],
        '├' => [0, 1, 1, 1],
        '┤' => [1, 0, 1, 1],
        '┬' => [1, 1, 0, 1],
        '┴' => [1, 1, 1, 0],
        '┼' => [1, 1, 1, 1],
        '┏' => [0, 2, 0, 2],
        '┓' => [2, 0, 0, 2],
        '┗' => [0, 2, 2, 0],
        '┛' => [2, 0, 2, 0],
        '┣' => [0, 2, 2, 2],
        '┫' => [2, 0, 2, 2],
        '┳' => [2, 2, 0, 2],
        '┻' => [2, 2, 2, 0],
        '╋' => [2, 2, 2, 2],
        '╴' => [1, 0, 0, 0],
        '╵' => [0, 0, 1, 0],
        '╶' => [0, 1, 0, 0],
        '╷' => [0, 0, 0, 1],
        '╸' => [2, 0, 0, 0],
        '╹' => [0, 0, 2, 0],
        '╺' => [0, 2, 0, 0],
        '╻' => [0, 0, 0, 2],
        '╼' => [1, 2, 0, 0],
        '╽' => [0, 0, 1, 2],
        '╾' => [2, 1, 0, 0],
        '╿' => [0, 0, 2, 1],
        _ => return None,
    })
}
