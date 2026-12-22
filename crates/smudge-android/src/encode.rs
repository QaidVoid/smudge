//! Turns the display list of a frame into the two streams that Java replays.
//!
//! The picture follows the CPU renderer: the same edges in physical pixels,
//! the same corners, and nothing for an operation that has no area, is not
//! finite or lies outside its clips.

use std::cell::Cell;

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::paint::{DisplayItem, GlyphRun, PaintOp};
use smudge_core::style::Edges;

use crate::atlas::{self, Atlas, Quad};
use crate::bitmaps::Bitmaps;
use crate::wire;

/// Writes frames into streams that it keeps and reuses.
pub(crate) struct Encoder {
    ints: Stream<i32>,
    floats: Stream<f32>,
    scopes: Vec<Scope>,
    offsets: Vec<Point>,
    /// The surface in physical pixels.
    surface: PixelRect,
    /// The number of physical pixels per logical pixel.
    scale: f32,
    /// The sum of the open offsets, in logical pixels.
    offset: Point,
    /// Where the layout of the list ends, in whole logical pixels, which is up
    /// to half of one before or after the surface does.
    end: Point,
    skipped: u32,
    bitmaps: Bitmaps,
    atlas: Atlas,
    /// The glyphs that wait to be written, because more of them can come
    /// from the same bitmaps.
    quads: Vec<Quad>,
    /// The pixels that the waiting glyphs can change.
    waiting: PixelRect,
}

/// Numbers in memory that grows and never shrinks.
///
/// Java keeps a pointer to the memory between two calls. Every entry is
/// therefore a cell, which only shared references touch, so writing one leaves
/// that pointer valid.
pub(crate) struct Stream<T> {
    /// Every entry is initialized, so Java can read all of them.
    data: Vec<Cell<T>>,
    len: usize,
    /// How often the memory was allocated.
    moves: i32,
}

impl<T: Copy + Default> Stream<T> {
    fn new(len: usize) -> Stream<T> {
        Stream {
            data: vec![Cell::default(); len],
            len: 0,
            moves: 0,
        }
    }

    /// Adds `values` at the end, in larger memory when they do not fit. Java
    /// then has to fetch its pointer again, which [`Encoder::memory`] tells.
    pub(crate) fn put<const N: usize>(&mut self, values: [T; N]) {
        let end = self.len + N;
        if end > self.data.len() {
            let len = end.max(self.data.len() * 2);
            self.data.resize_with(len, Cell::default);
            self.moves += 1;
        }
        self.set(self.len, values);
        self.len = end;
    }

    /// Writes `values` over the ones from `place` on.
    fn set<const N: usize>(&self, place: usize, values: [T; N]) {
        for (cell, value) in self.data[place..][..N].iter().zip(values) {
            cell.set(value);
        }
    }
}

/// A clip or a group that is open, or the whole list.
struct Scope {
    /// The pixels its operations can change, or `None` when it shows nothing.
    visible: Option<PixelRect>,
    /// The pixels its operations drew on.
    drawn: PixelRect,
    /// The lengths of both streams before it.
    start: (usize, usize),
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Nothing was written for it.
    Plain,
    Clip,
    /// A layer, whose bounds are written when it ends.
    Group,
}

impl Encoder {
    pub(crate) fn new() -> Encoder {
        let mut ints = Stream::new(1 << 10);
        ints.set(wire::INTS, [wire::HEADER as i32]);
        ints.set(wire::BITMAPS, [wire::HEADER as i32]);
        ints.len = wire::HEADER;
        Encoder {
            ints,
            floats: Stream::new(1 << 11),
            scopes: Vec::new(),
            offsets: Vec::new(),
            surface: PixelRect::default(),
            scale: 1.0,
            offset: Point::default(),
            end: Point::default(),
            skipped: 0,
            bitmaps: Bitmaps::default(),
            atlas: Atlas::new(atlas::LIMIT),
            quads: Vec::new(),
            waiting: PixelRect::default(),
        }
    }

    /// Frees the memory of the last picture, which is gone then, and forgets
    /// what Java kept for it.
    pub(crate) fn trim(&mut self) {
        let mut small = Encoder::new();
        small.ints.moves = self.ints.moves + 1;
        small.floats.moves = self.floats.moves;
        *self = small;
    }

    /// Lets go of everything Java keeps for the pictures, because a new view
    /// starts with nothing. The next picture brings again what it draws.
    pub(crate) fn forget(&mut self) {
        self.bitmaps = Bitmaps::default();
        self.atlas = Atlas::new(atlas::LIMIT);
    }

    /// Replaces the picture with `frame` for a surface of `size` physical
    /// pixels, and `overlay` over it.
    pub(crate) fn encode(
        &mut self,
        frame: &FrameOutput<'_>,
        overlay: Option<&FrameOutput<'_>>,
        size: (u32, u32),
    ) {
        self.ints.len = wire::HEADER;
        self.floats.len = 0;
        self.skipped = 0;
        self.surface = PixelRect {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        };
        self.bitmaps.begin();
        self.atlas.begin(&mut self.bitmaps);
        self.list(frame);
        if let Some(overlay) = overlay {
            self.list(overlay);
        }
        self.atlas.end(&mut self.bitmaps);
        self.ints.set(wire::BITMAPS, [self.ints.len as i32]);
        self.bitmaps.write(&mut self.ints);
        self.ints.set(wire::INTS, [self.ints.len as i32]);
        self.ints.set(wire::FLOATS, [self.floats.len as i32]);
        self.ints.set(wire::WIDTH, [size.0 as i32]);
        self.ints.set(wire::HEIGHT, [size.1 as i32]);
    }

    /// Writes what the app asks of Android into the header.
    pub(crate) fn ask(&self, requests: i32, wait: i32) {
        self.ints.set(wire::REQUESTS, [requests]);
        self.ints.set(wire::WAIT, [wait]);
    }

    /// Returns the number of the streams' memory, which changes when either
    /// of them moved.
    pub(crate) fn memory(&self) -> i32 {
        1 + self.ints.moves + self.floats.moves
    }

    /// Returns how many operations of the last picture are missing in it,
    /// because this encoder does not know how to draw them.
    pub(crate) fn skipped(&self) -> u32 {
        self.skipped
    }

    /// Lends the whole memory of the integer stream, used or not.
    pub(crate) fn ints(&self) -> &[Cell<i32>] {
        &self.ints.data
    }

    /// Lends the whole memory of the float stream, used or not.
    pub(crate) fn floats(&self) -> &[Cell<f32>] {
        &self.floats.data
    }

    /// Lends the pixels of a bitmap that the last picture brings or changes.
    pub(crate) fn bitmap(&self, number: i32) -> &[Cell<u8>] {
        usize::try_from(number).map_or(&[], |number| self.bitmaps.changed(number))
    }

    fn list(&mut self, frame: &FrameOutput<'_>) {
        self.scale = frame.scale;
        self.offset = Point::default();
        self.end = Point {
            x: (self.surface.width as f32 / self.scale).round(),
            y: (self.surface.height as f32 / self.scale).round(),
        };
        self.offsets.clear();
        self.scopes.clear();
        self.open(Some(self.surface), Kind::Plain);
        if frame.clear_color.a > 0 {
            self.ints.put([wire::CLEAR, argb(frame.clear_color)]);
        }
        for item in frame.list.items() {
            match item {
                DisplayItem::Op(op) => self.op(op),
                DisplayItem::PushClip(rect) => self.clip(*rect, Corners::ZERO),
                DisplayItem::PushRoundedClip { rect, radii } => self.clip(*rect, *radii),
                DisplayItem::PushGroup(opacity) => self.group(*opacity),
                DisplayItem::PopClip | DisplayItem::PopGroup => self.close(),
                DisplayItem::PushOffset(by) => {
                    self.offsets.push(self.offset);
                    self.offset.x += by.x;
                    self.offset.y += by.y;
                }
                DisplayItem::PopOffset => {
                    self.offset = self.offsets.pop().unwrap_or(self.offset);
                }
                _ => self.skipped += 1,
            }
        }
        while self.scopes.len() > 1 {
            self.close();
        }
        self.flush();
    }

    fn open(&mut self, visible: Option<PixelRect>, kind: Kind) {
        if kind != Kind::Plain {
            self.flush();
        }
        self.scopes.push(Scope {
            visible,
            drawn: PixelRect::default(),
            start: (self.ints.len, self.floats.len),
            kind,
        });
    }

    /// Returns the pixels the innermost scope lets operations change.
    fn visible(&self) -> Option<PixelRect> {
        self.scopes.last().and_then(|scope| scope.visible)
    }

    /// Ends the innermost scope, and takes back what was written for it when
    /// nothing was drawn inside. The list itself has no end to match.
    fn close(&mut self) {
        if self.scopes.len() < 2 {
            return;
        }
        let Some(scope) = self.scopes.pop() else {
            return;
        };
        let area = scope.drawn;
        if area.area() == 0 {
            if scope.kind != Kind::Plain {
                (self.ints.len, self.floats.len) = scope.start;
            }
            return;
        }
        if scope.kind != Kind::Plain {
            self.flush();
        }
        if scope.kind == Kind::Group {
            let bounds = [area.x, area.y, area.x + area.width, area.y + area.height];
            self.floats
                .set(scope.start.1, bounds.map(|edge| edge as f32));
        }
        if scope.kind != Kind::Plain {
            self.ints.put([wire::RESTORE]);
        }
        self.drew(area);
    }

    /// Notes that the innermost scope drew on `area`.
    fn drew(&mut self, area: PixelRect) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.drawn = scope.drawn.union(area);
        }
    }

    /// Returns the pixels that `rect` touches inside the innermost scope.
    fn touched(&self, rect: Rect) -> Option<PixelRect> {
        if rect.is_empty() {
            return None;
        }
        let mut rect = rect.translated(self.offset);
        if rect.x1 == self.end.x {
            rect.x1 = self.surface.width as f32 / self.scale;
        }
        if rect.y1 == self.end.y {
            rect.y1 = self.surface.height as f32 / self.scale;
        }
        PixelRect::from_logical(rect, self.scale, self.surface.width, self.surface.height)?
            .intersect(self.visible()?)
    }

    /// Returns the edges of `rect` in physical pixels, or `None` when it has
    /// no area or an edge that is not finite. What reaches the end of the
    /// layout reaches the end of the surface.
    fn edges(&self, rect: Rect) -> Option<[f32; 4]> {
        if rect.is_empty() {
            return None;
        }
        let rect = rect.translated(self.offset);
        let mut edges = [rect.x0, rect.y0, rect.x1, rect.y1].map(|edge| edge * self.scale);
        if rect.x1 == self.end.x {
            edges[2] = self.surface.width as f32;
        }
        if rect.y1 == self.end.y {
            edges[3] = self.surface.height as f32;
        }
        solid(edges)
    }

    /// Returns the radii in physical pixels, each at most half the shorter
    /// side between `edges`.
    fn radii(&self, radii: Corners, edges: [f32; 4]) -> [f32; 4] {
        let limit = (edges[2] - edges[0]).min(edges[3] - edges[1]) / 2.0;
        [
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left,
        ]
        .map(|radius| (radius * self.scale).max(0.0).min(limit).min(f32::MAX))
    }

    fn clip(&mut self, rect: Rect, radii: Corners) {
        let shown = self.touched(rect).zip(self.edges(rect));
        let Some((visible, edges)) = shown else {
            self.open(None, Kind::Plain);
            return;
        };
        self.open(Some(visible), Kind::Clip);
        let radii = self.radii(radii, edges);
        if radii != [0.0; 4] {
            self.ints.put([wire::CLIP_CORNERS]);
            self.floats.put(edges);
            self.floats.put(radii);
        } else {
            let whole = edges.iter().all(|edge| edge.fract() == 0.0);
            let command = if whole { wire::CLIP } else { wire::CLIP_PART };
            self.ints.put([command]);
            self.floats.put(edges);
        }
    }

    fn group(&mut self, opacity: f32) {
        let alpha = if opacity.is_nan() {
            255
        } else {
            (opacity.clamp(0.0, 1.0) * 255.0).round() as i32
        };
        match alpha {
            0 => self.open(None, Kind::Plain),
            255 => self.open(self.visible(), Kind::Plain),
            _ => {
                self.open(self.visible(), Kind::Group);
                self.ints.put([wire::GROUP, alpha]);
                self.floats.put([0.0; 4]);
            }
        }
    }

    fn op(&mut self, op: &PaintOp) {
        let Some(area) = self.touched(op.bounds()) else {
            return;
        };
        let text = matches!(op, PaintOp::Glyphs(_));
        if !text && self.waiting.intersect(area).is_some() {
            self.flush();
        }
        let drew = match *op {
            PaintOp::FillRect {
                rect,
                radius,
                color,
            } => self.fill(rect, radius, color),
            PaintOp::StrokeRect {
                rect,
                radius,
                width,
                color,
            } => self.border(rect, radius, Edges::all(width), color),
            PaintOp::StrokeSides {
                rect,
                radius,
                widths,
                color,
            } => self.border(rect, radius, widths, color),
            PaintOp::Glyphs(ref run) => self.glyphs(run, area),
            _ => {
                self.skipped += 1;
                false
            }
        };
        if drew {
            self.drew(area);
        }
    }

    /// Takes the glyphs of `run` inside `area`, and returns whether there are
    /// any. They wait until something else draws over them, so the glyphs of
    /// several runs in one bitmap share a command.
    fn glyphs(&mut self, run: &GlyphRun, area: PixelRect) -> bool {
        let before = self.quads.len();
        self.atlas.draw(
            &mut self.bitmaps,
            run,
            self.scale,
            self.offset,
            area,
            &mut self.quads,
        );
        let (waiting, new) = self.quads.split_at_mut(before);
        if new.is_empty() {
            return false;
        }
        let same = |quad: &Quad| !quad.color && quad.tint == run.color;
        if self.waiting.intersect(area).is_some()
            && !(waiting.iter().all(same) && new.iter().all(same))
        {
            let turns = waiting.iter().map(|quad| quad.turn + 1).max().unwrap_or(0);
            new.iter_mut().for_each(|quad| quad.turn += turns);
        }
        self.waiting = self.waiting.union(area);
        true
    }

    /// Writes the glyphs that wait. The ones that follow each other in one
    /// bitmap and one color share a command.
    fn flush(&mut self) {
        self.quads
            .sort_unstable_by_key(|quad| (quad.turn, quad.bitmap, argb(quad.tint)));
        for group in self
            .quads
            .chunk_by(|quad, next| quad.bitmap == next.bitmap && quad.tint == next.tint)
            .flat_map(|group| group.chunks(wire::GLYPHS_MOST))
        {
            let (bitmap, count) = (group[0].bitmap as i32, group.len() as i32);
            self.ints
                .put([wire::GLYPHS, bitmap, argb(group[0].tint), count]);
            for quad in group {
                self.floats.put(corners(quad.edges));
            }
            for quad in group {
                self.floats.put(corners(quad.source));
            }
        }
        self.quads.clear();
        self.waiting = PixelRect::default();
    }

    /// Writes a filled rectangle, and returns whether it has anything to show.
    fn fill(&mut self, rect: Rect, radius: Corners, color: Color) -> bool {
        let Some(edges) = self.edges(rect).filter(|_| color.a > 0) else {
            return false;
        };
        self.shape(edges, self.radii(radius, edges), color);
        true
    }

    fn shape(&mut self, edges: [f32; 4], radii: [f32; 4], color: Color) {
        let color = argb(color);
        let equal = radii.iter().all(|radius| *radius == radii[0]);
        let command = match (equal, radii[0] == 0.0) {
            (true, true) => wire::RECT,
            (true, false) => wire::ROUND,
            (false, _) => wire::CORNERS,
        };
        self.ints.put([command, color]);
        self.floats.put(edges);
        match command {
            wire::ROUND => self.floats.put([radii[0]]),
            wire::CORNERS => self.floats.put(radii),
            _ => {}
        }
    }

    /// Writes a border inside `rect`, and returns whether it has anything to
    /// show. An inner corner is a quarter ellipse around the center of the
    /// outer one, or square when either of its radii comes to nothing. A wide
    /// side can end the inner edges before the ellipse does. Then the inner
    /// shape is the one with room for its corners, cut off at these edges.
    fn border(&mut self, rect: Rect, radius: Corners, widths: Edges<f32>, color: Color) -> bool {
        let [left, top, right, bottom] = [widths.left, widths.top, widths.right, widths.bottom]
            .map(|width| {
                if width.is_finite() && width > 0.0 {
                    width * self.scale
                } else {
                    0.0
                }
            });
        let Some(edges) = self.edges(rect).filter(|_| color.a > 0) else {
            return false;
        };
        if [left, top, right, bottom] == [0.0; 4] {
            return false;
        }
        let radii = self.radii(radius, edges);
        let inner = [
            edges[0] + left,
            edges[1] + top,
            edges[2] - right,
            edges[3] - bottom,
        ];
        let Some(inner) = solid(inner) else {
            self.shape(edges, radii, color);
            return true;
        };
        let mut across = [0.0; 4];
        let mut down = [0.0; 4];
        let sides = [(left, top), (right, top), (right, bottom), (left, bottom)];
        for (corner, (beside, above)) in sides.into_iter().enumerate() {
            let (x, y) = (radii[corner] - beside, radii[corner] - above);
            if x > 0.0 && y > 0.0 {
                (across[corner], down[corner]) = (x, y);
            }
        }
        let whole = [
            inner[0].min(inner[2] - across[1]).min(inner[2] - across[2]),
            inner[1].min(inner[3] - down[2]).min(inner[3] - down[3]),
            inner[2].max(inner[0] + across[0]).max(inner[0] + across[3]),
            inner[3].max(inner[1] + down[0]).max(inner[1] + down[1]),
        ];
        let command = if whole == inner {
            wire::RING
        } else {
            wire::RING_CUT
        };
        self.ints.put([command, argb(color)]);
        self.floats.put(edges);
        self.floats.put(radii);
        self.floats.put(whole);
        self.floats.put(across);
        self.floats.put(down);
        if command == wire::RING_CUT {
            self.floats.put(inner);
        }
        true
    }
}

/// Returns `edges` when they are finite and have an area between them.
fn solid(edges: [f32; 4]) -> Option<[f32; 4]> {
    let finite = edges.iter().all(|edge| edge.is_finite());
    (finite && edges[0] < edges[2] && edges[1] < edges[3]).then_some(edges)
}

/// Returns the corners between `edges`: the two upper ones from the left, then
/// the two lower ones.
fn corners([left, top, right, bottom]: [f32; 4]) -> [f32; 8] {
    [left, top, right, top, left, bottom, right, bottom]
}

fn argb(color: Color) -> i32 {
    i32::from_be_bytes([color.a, color.r, color.g, color.b])
}

#[cfg(test)]
#[path = "encode_tests.rs"]
mod tests;
