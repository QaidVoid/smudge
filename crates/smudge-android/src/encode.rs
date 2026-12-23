//! Turns the display list of a frame into the two streams that Java replays.
//!
//! The picture follows the CPU renderer: the same edges in physical pixels,
//! the same corners, and nothing for an operation that has no area, is not
//! finite or lies outside its clips.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::image::Image;
use smudge_core::paint::{DisplayItem, ExternalTable, GlyphRun, PaintOp, Shift};
use smudge_core::path::{LineCap, LineJoin, PathPaint};
use smudge_core::style::Edges;
use smudge_cpu::shadows::{REACH, ShadowKey};

use crate::atlas::{self, Atlas, Quad};
use crate::bitmaps::{Bitmaps, Pixels};
use crate::paths::Paths;
use crate::pictures::{self, Pictures};
use crate::wire;

/// Writes frames into streams that it keeps and reuses.
pub(crate) struct Encoder {
    ints: Stream<i32>,
    floats: Stream<f32>,
    scopes: Vec<Scope>,
    offsets: Vec<(Shift, Point)>,
    /// The surface in physical pixels.
    surface: PixelRect,
    /// The number of physical pixels per logical pixel.
    scale: f32,
    /// How far the open scopes move what is drawn. The offsets are rounded to
    /// whole physical pixels, so shapes keep their distance from text, which
    /// lies on them.
    shift: Shift,
    /// The sum of the open offsets without the rounding, which tells what
    /// reaches `end`.
    exact: Point,
    /// Where the layout of the list ends, in whole logical pixels, which is up
    /// to half of one before or after the surface does.
    end: Point,
    skipped: u32,
    bitmaps: Bitmaps,
    atlas: Atlas,
    /// Reachable for its tests, which give it a smaller limit.
    pub(crate) pictures: Pictures,
    paths: Paths,
    /// The glyphs that wait to be written, because more of them can come
    /// from the same bitmaps.
    quads: Vec<Quad>,
    /// The pixels that the waiting glyphs can change.
    waiting: PixelRect,
    /// The integers of [`wire::PLACE`] for each hosted view.
    places: Vec<[i32; 7]>,
    /// Whether a hosted view is left out because of what is around it.
    hides: bool,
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

    /// Returns how many numbers were written.
    pub(crate) fn len(&self) -> usize {
        self.len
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
    /// Its outline, when that covers some pixels only in part.
    soft: Option<Soft>,
}

/// The outline of a clip that covers some pixels only in part. Android clips
/// each shape there on its own, so one that covers another would let it shine
/// through. Shapes that overlap there are drawn into a layer, which is clipped
/// once.
struct Soft {
    edges: [f32; 4],
    radii: [f32; 4],
    /// The pixels its operations drew on, rounded to whole ones, so shapes
    /// that only meet do not overlap.
    drawn: PixelRect,
    /// Whether it needs the layer.
    layer: bool,
    /// Whether it clips to whole pixels, because it holds a hosted view. Such a
    /// view can show through a hole in the window, which no layer can cut.
    whole: bool,
}

impl Soft {
    /// Notes an operation on `area`.
    fn drew(&mut self, area: PixelRect) {
        let overlap = self.drawn.intersect(area);
        self.layer |= overlap.is_some_and(|overlap| self.cuts(overlap));
        self.drawn = self.drawn.union(area);
    }

    /// Returns whether the outline covers some pixel of `area` in part.
    fn cuts(&self, area: PixelRect) -> bool {
        let [left, top, right, bottom] = self.edges;
        let [x0, y0] = [area.x, area.y].map(|edge| edge as f32);
        let [x1, y1] = [area.x + area.width, area.y + area.height].map(|edge| edge as f32);
        let side = x0 < left || y0 < top || x1 > right || y1 > bottom;
        let [top_left, top_right, bottom_right, bottom_left] = self.radii;
        side || (x0 < left + top_left && y0 < top + top_left)
            || (x1 > right - top_right && y0 < top + top_right)
            || (x1 > right - bottom_right && y1 > bottom - bottom_right)
            || (x0 < left + bottom_left && y1 > bottom - bottom_left)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Nothing was written for it.
    Plain,
    Clip,
    /// A layer, whose bounds are written when it ends.
    Group,
}

/// What the content of a [`PaintOp::External`] is that Java draws as a view.
pub(crate) struct Place {
    pub(crate) source: Rc<Source>,
    /// The width in pixels at which the view says how high it is, or zero when
    /// the layout knows.
    pub(crate) width: i32,
}

/// A view that Java draws.
pub(crate) struct Source {
    /// The number of the view, or zero for one that shows nothing any more.
    pub(crate) number: Cell<i32>,
}

impl Source {
    /// Creates the content of the view with this number, or of one that never
    /// shows for zero.
    pub(crate) fn new(number: i32) -> Source {
        Source {
            number: Cell::new(number),
        }
    }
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
            shift: Shift::default(),
            exact: Point::default(),
            end: Point::default(),
            skipped: 0,
            bitmaps: Bitmaps::default(),
            atlas: Atlas::new(atlas::LIMIT),
            pictures: Pictures::new(pictures::LIMIT),
            paths: Paths::default(),
            quads: Vec::new(),
            waiting: PixelRect::default(),
            places: Vec::new(),
            hides: false,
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
        self.pictures = Pictures::new(pictures::LIMIT);
        self.paths = Paths::default();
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
        self.places.clear();
        self.hides = false;
        self.surface = PixelRect {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        };
        self.bitmaps.begin();
        self.atlas.begin(&mut self.bitmaps);
        self.pictures.begin(&mut self.bitmaps);
        self.paths.begin();
        self.list(frame);
        if let Some(overlay) = overlay {
            self.list(overlay);
        }
        self.atlas.end(&mut self.bitmaps);
        self.ints.set(wire::BITMAPS, [self.ints.len as i32]);
        self.pictures.end(&mut self.bitmaps);
        self.bitmaps.write(&mut self.ints);
        self.paths.write(&mut self.ints, &mut self.floats);
        for place in &self.places {
            self.ints.put([wire::PLACE]);
            self.ints.put(*place);
        }
        self.ints.set(wire::INTS, [self.ints.len as i32]);
        self.ints.set(wire::FLOATS, [self.floats.len as i32]);
        self.ints.set(wire::WIDTH, [size.0 as i32]);
        self.ints.set(wire::HEIGHT, [size.1 as i32]);
    }

    /// Writes what the app asks of Android into the header, and the numbers
    /// about the keyboard and the menu.
    pub(crate) fn ask(
        &self,
        requests: i32,
        wait: i32,
        keyboard: [i32; wire::MENU - wire::ANSWER],
        menu: [i32; wire::HEADER - wire::MENU],
    ) {
        self.ints.set(wire::REQUESTS, [requests]);
        self.ints.set(wire::WAIT, [wait]);
        self.ints.set(wire::ANSWER, keyboard);
        self.ints.set(wire::MENU, menu);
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

    /// Returns whether the last picture left a hosted view out, because it is
    /// faded or cut by round corners.
    pub(crate) fn hides(&self) -> bool {
        self.hides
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
    pub(crate) fn bitmap(&self, number: i32) -> Option<&Pixels> {
        self.bitmaps.changed(usize::try_from(number).ok()?)
    }

    fn list(&mut self, frame: &FrameOutput<'_>) {
        self.scale = frame.scale;
        self.shift = Shift::default();
        self.exact = Point::default();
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
                DisplayItem::Op(op) => self.op(op, frame.externals),
                DisplayItem::PushClip(rect) => self.clip(*rect, Corners::ZERO),
                DisplayItem::PushRoundedClip { rect, radii } => self.clip(*rect, *radii),
                DisplayItem::PushGroup(opacity) => self.group(*opacity),
                DisplayItem::PopClip | DisplayItem::PopGroup => self.close(),
                DisplayItem::PushOffset(by) => {
                    self.offsets.push((self.shift, self.exact));
                    let whole = |length: f32| (length * self.scale).round() / self.scale;
                    self.exact.x += by.x;
                    self.exact.y += by.y;
                    self.shift.offset.x = whole(self.exact.x);
                    self.shift.offset.y = whole(self.exact.y);
                }
                DisplayItem::PushPlace(by) => {
                    self.offsets.push((self.shift, self.exact));
                    self.shift.push_place(*by);
                }
                DisplayItem::PopOffset | DisplayItem::PopPlace => {
                    if let Some(before) = self.offsets.pop() {
                        (self.shift, self.exact) = before;
                    }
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
            soft: None,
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
        match scope.soft {
            Some(Soft { whole: true, .. }) => self.ints.set(scope.start.0 + 1, [2]),
            Some(Soft { layer: true, .. }) => {
                self.ints.set(scope.start.0 + 1, [1]);
                self.ints.put([wire::RESTORE]);
            }
            _ => {}
        }
        if scope.kind != Kind::Plain {
            self.ints.put([wire::RESTORE]);
        }
        self.drew(area);
        if scope.kind == Kind::Group {
            self.overlap(area);
        }
    }

    /// Notes that the innermost scope drew on `area`.
    fn drew(&mut self, area: PixelRect) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.drawn = scope.drawn.union(area);
        }
    }

    /// Notes a shape on `area`, in whole pixels, for every clip around it up to
    /// the innermost group, which is a shape of its own when it ends.
    fn overlap(&mut self, area: PixelRect) {
        let scopes = self.scopes.iter_mut().rev();
        let scopes = scopes.take_while(|scope| scope.kind != Kind::Group);
        for soft in scopes.filter_map(|scope| scope.soft.as_mut()) {
            soft.drew(area);
        }
    }

    /// Returns `area` without the pixels that `rect` covers by less than half.
    fn rounded(&self, rect: Rect, area: PixelRect) -> Option<PixelRect> {
        let rect = self.shift.rect(rect);
        let [x0, y0, x1, y1] =
            [rect.x0, rect.y0, rect.x1, rect.y1].map(|edge| (edge * self.scale).round() as u32);
        let whole = PixelRect {
            x: x0,
            y: y0,
            width: x1.saturating_sub(x0),
            height: y1.saturating_sub(y0),
        };
        whole.intersect(area)
    }

    /// Returns the pixels that `rect` touches inside the innermost scope.
    fn touched(&self, rect: Rect) -> Option<PixelRect> {
        if rect.is_empty() {
            return None;
        }
        let [right, bottom] = self.ends(rect);
        let mut rect = self.shift.rect(rect);
        if right {
            rect.x1 = self.surface.width as f32 / self.scale;
        }
        if bottom {
            rect.y1 = self.surface.height as f32 / self.scale;
        }
        PixelRect::from_logical(rect, self.scale, self.surface.width, self.surface.height)?
            .intersect(self.visible()?)
    }

    /// Returns whether `rect` reaches the right and the bottom end of the
    /// layout.
    fn ends(&self, rect: Rect) -> [bool; 2] {
        let exact = Shift {
            offset: self.exact,
            ..self.shift
        };
        let rect = exact.rect(rect);
        [rect.x1 == self.end.x, rect.y1 == self.end.y]
    }

    /// Returns the edges of `rect` in physical pixels, or `None` when it has
    /// no area or an edge that is not finite. What reaches the end of the
    /// layout reaches the end of the surface.
    fn edges(&self, rect: Rect) -> Option<[f32; 4]> {
        if rect.is_empty() {
            return None;
        }
        let [right, bottom] = self.ends(rect);
        let rect = self.shift.rect(rect);
        let mut edges = [rect.x0, rect.y0, rect.x1, rect.y1].map(|edge| edge * self.scale);
        if right {
            edges[2] = self.surface.width as f32;
        }
        if bottom {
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
        if radii == [0.0; 4] && edges.iter().all(|edge| edge.fract() == 0.0) {
            self.ints.put([wire::CLIP]);
            self.floats.put(edges);
            return;
        }
        if let Some(scope) = self.scopes.last_mut() {
            scope.soft = Some(Soft {
                edges,
                radii,
                drawn: PixelRect::default(),
                layer: false,
                whole: false,
            });
        }
        if radii == [0.0; 4] {
            self.ints.put([wire::CLIP_PART, 0]);
            self.floats.put(edges);
        } else {
            self.ints.put([wire::CLIP_CORNERS, 0]);
            self.floats.put(edges);
            self.floats.put(radii);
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

    /// Places a hosted view over `rect`, and draws it there unless
    /// something around it cannot be applied to a view.
    ///
    /// Each edge goes to the nearest pixel, so views that touch in the layout do
    /// so on the screen. At many scales an edge lies between two pixels, where
    /// the sum of a place and a scroll falls to either side. A hundredth of a
    /// pixel settles that, or a view that scrolls would change its size.
    ///
    /// Of several places, the first where the view can be drawn is its own.
    fn host(&mut self, place: &Place, rect: Rect, radius: Corners) {
        let number = place.source.number.get();
        let placed = self.places.iter().position(|place| place[0] == number);
        if number == 0 || placed.is_some_and(|at| self.places[at][5] != 0) {
            return;
        }
        let area = self.touched(rect);
        let plain = |scope: &Scope| {
            scope.kind != Kind::Group
                && scope
                    .soft
                    .as_ref()
                    .is_none_or(|soft| soft.radii == [0.0; 4])
        };
        let plain = radius == Corners::ZERO && self.scopes.iter().all(plain);
        self.hides |= area.is_some() && !plain;
        let shown = area.filter(|_| plain);
        let mut high = rect;
        high.y1 = high.y1.max(rect.y0 + 1.0 / self.scale);
        let edges = self.edges(high).unwrap_or_default();
        let [left, top, right, bottom] = edges.map(|edge| (edge + 0.01).round() as i32);
        let bottom = if high == rect { bottom } else { top };
        let draws = i32::from(shown.is_some());
        let place = [number, left, top, right, bottom, draws, place.width];
        match placed {
            None => self.places.push(place),
            Some(at) if shown.is_some() => self.places[at] = place,
            Some(_) => {}
        }
        let Some(area) = shown else {
            return;
        };
        if self.waiting.intersect(area).is_some() {
            self.flush();
        }
        let clips = self.scopes.iter_mut();
        clips
            .filter_map(|scope| scope.soft.as_mut())
            .for_each(|soft| soft.whole = true);
        self.ints.put([wire::HOSTED, number]);
        self.drew(area);
    }

    fn op(&mut self, op: &PaintOp, externals: &ExternalTable) {
        let external = match *op {
            PaintOp::External { id, .. } => externals.get(id),
            _ => None,
        };
        if let PaintOp::External { rect, radius, .. } = *op
            && let Some(source) = external.and_then(|external| external.source.as_ref())
            && let Some(place) = source.downcast_ref::<Place>()
        {
            self.host(place, rect, radius);
            return;
        }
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
            PaintOp::Shadow {
                rect,
                radius,
                blur,
                color,
            } => self.shadow(rect, radius, blur, color, area),
            PaintOp::Glyphs(ref run) => self.glyphs(run, area),
            PaintOp::Image {
                rect,
                radius,
                ref image,
                tint,
            } => self.image(rect, radius, image, tint),
            PaintOp::Path(ref paint) => self.path(paint, area),
            PaintOp::External { rect, radius, .. } => {
                let fallback = external.and_then(|external| external.fallback.as_ref());
                fallback.is_some_and(|image| self.image(rect, radius, image, None))
            }
            _ => {
                self.skipped += 1;
                false
            }
        };
        if drew {
            self.drew(area);
            if let Some(area) = self.rounded(op.bounds(), area) {
                self.overlap(area);
            }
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
            self.shift,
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

    /// Writes a shadow inside `area`, and returns whether it has anything to
    /// show. Its mask is one quarter, which the corners mirror and the middle
    /// between them stretches.
    fn shadow(
        &mut self,
        rect: Rect,
        radius: f32,
        blur: f32,
        color: Color,
        area: PixelRect,
    ) -> bool {
        if !blur.is_finite() || blur <= 0.0 {
            return self.fill(rect, Corners::all(radius), color);
        }
        let Some(edges) = self.edges(rect).filter(|_| color.a > 0) else {
            return false;
        };
        let unit = (blur * 0.5 * self.scale).max(1e-5);
        let [left, top, right, bottom] = edges;
        let radius = self.radii(Corners::all(radius), edges)[0];
        let key = ShadowKey::new((right - left) / unit, (bottom - top) / unit, radius / unit);
        let Some(key) = key else {
            let bitmap = self
                .pictures
                .sharp(&mut self.bitmaps, edges, radius, unit, area);
            self.ints
                .put([wire::STRETCH, bitmap as i32, argb(color), 1]);
            let [x, y, width, height] =
                [area.x, area.y, area.width, area.height].map(|length| length as f32);
            self.floats.put(corners([x, y, x + width, y + height]));
            self.floats.put(corners([0.0, 0.0, width, height]));
            return true;
        };
        let bitmap = self.pictures.shadow(&mut self.bitmaps, key);
        let (span, size) = (key.span(), key.size());
        let reach = REACH * unit;
        let across = thirds(
            (left - reach, right + reach),
            (area.x as f32, (area.x + area.width) as f32),
            span.0 * unit,
            size.0,
        );
        let down = thirds(
            (top - reach, bottom + reach),
            (area.y as f32, (area.y + area.height) as f32),
            span.1 * unit,
            size.1,
        );
        self.ints
            .put([wire::STRETCH, bitmap as i32, argb(color), 9]);
        for part in [0, 1] {
            for down in &down {
                for across in &across {
                    let ([left, right], [top, bottom]) = (across[part], down[part]);
                    self.floats.put(corners([left, top, right, bottom]));
                }
            }
        }
        true
    }

    /// Writes an image stretched over `rect`, and returns whether it has
    /// anything to show. A tint colors its alpha.
    fn image(&mut self, rect: Rect, radius: Corners, image: &Image, tint: Option<Color>) -> bool {
        let color = tint.unwrap_or(Color::WHITE);
        let Some(edges) = self.edges(rect).filter(|_| color.a > 0) else {
            return false;
        };
        let radii = self.radii(radius, edges);
        let bitmap = self
            .pictures
            .image(&mut self.bitmaps, image, tint.is_some());
        let size = [edges[2] - edges[0], edges[3] - edges[1]];
        let shader = self.pictures.shader(bitmap, size) as i32;
        self.ints
            .put([wire::IMAGE, bitmap as i32, argb(color), shader]);
        self.floats.put(edges);
        self.floats.put(radii);
        true
    }

    /// Writes the fill and the stroke of a free path, and returns whether it
    /// has anything to show.
    fn path(&mut self, paint: &Arc<PathPaint>, area: PixelRect) -> bool {
        let stroke = paint.stroke.as_ref();
        let stroke = stroke.filter(|stroke| stroke.draws() && stroke.color.a > 0);
        let fill = paint.fill.filter(|color| color.a > 0);
        if !paint.path.is_drawable() || (fill.is_none() && stroke.is_none()) {
            return false;
        }
        if fill.is_some()
            && stroke.is_some()
            && let Some(area) = self.rounded(paint.bounds(), area)
        {
            self.overlap(area);
        }
        let (number, start) = self.paths.number(paint);
        let number = number as i32;
        let start = self.shift.point(start);
        let place = [start.x * self.scale, start.y * self.scale, self.scale];
        if let Some(color) = fill {
            self.ints.put([wire::FILL_PATH, number, argb(color)]);
            self.floats.put(place);
        }
        if let Some(stroke) = stroke {
            let cap = match stroke.cap {
                LineCap::Round => 1,
                LineCap::Square => 2,
                _ => 0,
            };
            let join = match stroke.join {
                LineJoin::Round => 1,
                LineJoin::Bevel => 2,
                _ => 0,
            };
            let color = argb(stroke.color);
            self.ints.put([wire::STROKE_PATH, number, color, cap, join]);
            self.floats.put(place);
            self.floats
                .put([stroke.width, stroke.effective_miter_limit()]);
        }
        true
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

/// Splits one direction of a shadow between `ends` into the two sides that
/// show the mask and the middle that repeats its last pixel. Returns the ends
/// of each part on the view, inside `shown`, and in the mask, whose `pixels`
/// lie over `span` pixels of the view.
fn thirds(ends: (f32, f32), shown: (f32, f32), span: f32, pixels: u32) -> [[[f32; 2]; 2]; 3] {
    let middle = ends.0 * 0.5 + ends.1 * 0.5;
    let inner = [(ends.0 + span).min(middle), (ends.1 - span).max(middle)];
    let last = (pixels - 1) as f32;
    let source = |distance: f32| 0.5 + distance / span * last;
    let part = |from: f32, to: f32, source: &dyn Fn(f32) -> f32| {
        let view = [from, to].map(|end| end.clamp(shown.0, shown.1));
        [view, view.map(source)]
    };
    [
        part(shown.0, inner[0], &|end| source(end - ends.0)),
        part(inner[0], inner[1], &|_| source(span)),
        part(inner[1], shown.1, &|end| source(ends.1 - end)),
    ]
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
