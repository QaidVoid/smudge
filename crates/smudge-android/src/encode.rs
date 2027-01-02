//! Turns the display list of a frame into the two streams that Java replays.
//!
//! The picture follows the CPU renderer: the same edges in physical pixels,
//! the same corners, and nothing for an operation that has no area, is not
//! finite or lies outside its clips.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use smudge_core::app::FrameOutput;
use smudge_core::brush::Brush;
use smudge_core::filter::Filter;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::image::Image;
use smudge_core::paint::{DisplayItem, ExternalTable, GlyphRun, PaintOp, Shift};
use smudge_core::path::{LineCap, LineJoin, Path, PathPaint, Stroke};
use smudge_core::sort::sort_small;
use smudge_core::style::Edges;
use smudge_core::transform::Affine;
use smudge_core::tree::WidgetId;
use smudge_cpu::glows::{self, Glows};
use smudge_cpu::shadows::{Inset, REACH, ShadowKey};

use crate::atlas::{self, Atlas, Quad, Text};
use crate::bitmaps::{Bitmaps, Pixels};
use crate::covers::Covers;
use crate::paths::Paths;
use crate::pictures::{self, Pictures};
use crate::pieces::{Piece, Pieces};
use crate::wire;

/// The fewest operations of a part that Java keeps. A smaller one, such as a line
/// of text, can cost the render thread more to place than to draw.
const FEWEST: usize = 4;

/// How many times as wide and as high as the surface a part may be that Java
/// keeps. It holds all of its glyphs, and only the ones that show are drawn
/// without it.
const LONGEST: f64 = 2.0;

/// How near an edge of a part comes to the end of the layout before the part is
/// drawn anew, because that edge stretches to the end of the surface there.
const END: f32 = 1e-3;

/// By how much of a pixel an edge may miss the end or the middle of one and
/// still count as there, because it is rounded a little differently in the part
/// that holds it and on the surface.
const ROUNDING: f32 = 1e-3;

/// How far from the origin the pixels under a transform can lie, so a transform
/// that flattens nearly everything stays within what a pixel can count.
const FARTHEST: f64 = 4_194_304.0;

/// How many times as large glyphs are at most kept to stay sharp under a
/// transform.
const SHARPEST: f32 = 8.0;

/// Writes frames into streams that it keeps and reuses.
pub(crate) struct Encoder {
    ints: Stream<i32>,
    floats: Stream<f32>,
    scopes: Vec<Scope>,
    offsets: Vec<(Shift, Point)>,
    /// What each open transform changed, or `None` for one that only moves.
    turns: Vec<Option<Upright>>,
    /// What the current commands draw on, in physical pixels: the surface, or
    /// the pixels of a part that Java keeps.
    surface: PixelRect,
    /// Where these pixels start on the surface.
    origin: [f64; 2],
    /// Where the surface ends, from there.
    far: [f32; 2],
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
    /// Reachable for the tests of the parts, which give it a smaller limit.
    pub(crate) atlas: Atlas,
    /// Reachable for its tests, which give it a smaller limit.
    pub(crate) pictures: Pictures,
    paths: Paths,
    /// The masks of blurred strokes, which are drawn as pictures.
    glows: Glows,
    /// The glyphs that wait to be written, because more of them can come
    /// from the same bitmaps.
    quads: Vec<Quad>,
    /// The pixels that the waiting glyphs can change.
    waiting: PixelRect,
    /// Where each hosted view is.
    places: Vec<Placed>,
    /// Where the first of them is in the integers.
    places_at: usize,
    /// Whether a hosted view is left out because of what is around it.
    hides: bool,
    /// Whether the picture draws a hosted view that hides when it is covered.
    yields: bool,
    covers: Covers,
    pieces: Pieces,
    /// How many pictures Java got since it started with nothing kept.
    count: i32,
    /// Where the commands of the last new part of this picture end.
    recorded: usize,
    /// Whether this picture can use parts that Java keeps.
    keeps: bool,
    /// Whether it did.
    kept: bool,
    /// The size of the last picture and its scale.
    shown: ((u32, u32), f32),
    /// The bitmaps and the paths that commands drew from since the last part
    /// began.
    bitmaps_used: Vec<usize>,
    paths_used: Vec<usize>,
    /// The open clips while a part is measured.
    clips: Vec<Rect>,
    /// The right and bottom ends of the last measured part.
    rims: Vec<[f32; 2]>,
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

    /// Takes `count` numbers out from `place` on.
    fn cut(&mut self, place: usize, count: usize) {
        self.len -= count;
        for at in place..self.len {
            self.data[at].set(self.data[at + count].get());
        }
    }

    /// Returns how many numbers were written.
    pub(crate) fn len(&self) -> usize {
        self.len
    }
}

/// What the commands around a transform draw on.
struct Upright {
    surface: PixelRect,
    origin: [f64; 2],
    far: [f32; 2],
    scale: f32,
    shift: Shift,
    exact: Point,
    end: Point,
    /// Leads from the pixels under the transform to the ones around it.
    map: Affine,
    /// How many of those a blur carries each pixel further.
    reach: f32,
}

/// A clip, a group or a transform that is open, or the whole list.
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
    /// The part of them that two of them drew on.
    twice: PixelRect,
    /// Whether it needs the layer.
    layer: bool,
    /// Whether it clips to whole pixels, because it holds a hosted view. Such a
    /// view can show through a hole in the window, which no layer can cut.
    whole: bool,
    /// Whether it lies under a transform, where every edge can cut pixels.
    turned: bool,
}

impl Soft {
    fn new(edges: [f32; 4], radii: [f32; 4]) -> Soft {
        Soft {
            edges,
            radii,
            drawn: PixelRect::default(),
            twice: PixelRect::default(),
            layer: false,
            whole: false,
            turned: false,
        }
    }

    /// Notes an operation on `area`.
    fn drew(&mut self, area: PixelRect) {
        if let Some(overlap) = self.drawn.intersect(area) {
            self.layer |= self.cuts(overlap);
            self.twice = self.twice.union(overlap);
        }
        self.drawn = self.drawn.union(area);
    }

    /// Returns whether the outline covers some pixel of `area` in part.
    fn cuts(&self, area: PixelRect) -> bool {
        let [left, top, right, bottom] = self.edges;
        let [x0, y0] = [area.x, area.y].map(|edge| edge as f32 + ROUNDING);
        let [x1, y1] =
            [area.x + area.width, area.y + area.height].map(|edge| edge as f32 - ROUNDING);
        let side = x0 < left || y0 < top || x1 > right || y1 > bottom;
        let [top_left, top_right, bottom_right, bottom_left] = self.radii;
        self.turned
            || side
            || (x0 < left + top_left && y0 < top + top_left)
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
    /// A part that Java keeps, which has pixels of its own.
    Piece,
    /// A transform, which has pixels of its own.
    Turn,
    /// A filter, which has pixels of its own too.
    Filter,
}

/// Returns the edges of `area`.
fn pixels(area: PixelRect) -> Rect {
    let [x, y, width, height] = [area.x, area.y, area.width, area.height];
    let [x0, y0, x1, y1] = [x, y, x + width, y + height].map(|edge| edge as f32);
    Rect::new(x0, y0, x1, y1)
}

/// The integers of a [`wire::PLACE`]. The sixth says whether the view shows.
pub(crate) type Placed = [i32; 8];

/// What the content of a [`PaintOp::External`] is that Java draws as a view.
pub(crate) struct Place {
    pub(crate) source: Rc<Source>,
    /// The width in pixels at which the view says how high it is, or zero when
    /// the layout knows.
    pub(crate) width: i32,
    /// Whether the element reads from right to left.
    pub(crate) mirrored: bool,
    /// The number of the element among those of the view.
    pub(crate) slot: u32,
}

/// A view that Java draws.
pub(crate) struct Source {
    /// The number of the view, or zero for one that shows nothing any more.
    pub(crate) number: Cell<i32>,
    /// The number of the element that a picture showed it in last, or zero, also
    /// when it hides below something.
    pub(crate) shown: Cell<u32>,
    /// How many elements it got so far.
    pub(crate) slots: Cell<u32>,
    /// Whether it hides while something covers it.
    pub(crate) yields: Cell<bool>,
}

impl Source {
    /// Creates the content of the view with this number, or of one that never
    /// shows for zero.
    pub(crate) fn new(number: i32) -> Source {
        Source {
            number: Cell::new(number),
            shown: Cell::new(0),
            slots: Cell::new(0),
            yields: Cell::new(false),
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
            turns: Vec::new(),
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
            glows: Glows::default(),
            quads: Vec::new(),
            waiting: PixelRect::default(),
            places: Vec::new(),
            places_at: 0,
            hides: false,
            yields: false,
            covers: Covers::default(),
            origin: [0.0; 2],
            far: [0.0; 2],
            pieces: Pieces::default(),
            count: 0,
            recorded: 0,
            keeps: false,
            kept: false,
            shown: Default::default(),
            bitmaps_used: Vec::new(),
            paths_used: Vec::new(),
            clips: Vec::new(),
            rims: Vec::new(),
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
        self.pieces = Pieces::default();
        self.count = 0;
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
        self.yields = false;
        self.recorded = 0;
        self.bitmaps_used.clear();
        self.paths_used.clear();
        self.surface = PixelRect {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        };
        self.bitmaps.begin();
        self.pieces.begin();
        self.keeps = self.atlas.begin(&mut self.bitmaps, !self.kept);
        self.kept = false;
        if !self.keeps || self.shown != (size, frame.scale) {
            self.pieces.clear();
        }
        self.shown = (size, frame.scale);
        self.pictures.begin(&mut self.bitmaps);
        self.paths.begin();
        self.glows.begin();
        self.list(frame);
        if self.yields {
            self.covers.hide(frame, size, &mut self.places);
        }
        if let Some(overlay) = overlay {
            self.list(overlay);
        }
        self.atlas.end(&mut self.bitmaps);
        self.ints.set(wire::BITMAPS, [self.ints.len as i32]);
        self.places_at = self.ints.len;
        for place in &self.places {
            self.ints.put([wire::PLACE]);
            self.ints.put(*place);
        }
        self.pictures.end(&mut self.bitmaps);
        self.bitmaps.write(&mut self.ints);
        self.paths.write(&mut self.ints, &mut self.floats);
        self.pieces.write(&self.bitmaps, &mut self.ints);
        self.ints.set(wire::INTS, [self.ints.len as i32]);
        self.ints.set(wire::FLOATS, [self.floats.len as i32]);
        self.ints.set(wire::WIDTH, [size.0 as i32]);
        self.ints.set(wire::HEIGHT, [size.1 as i32]);
        self.count = self.count.wrapping_add(1);
        self.ints.set(wire::COUNT, [self.count]);
    }

    /// Writes what the app asks of Android into the header, the numbers about
    /// the keyboard, the menu and the mouse pointer, and the hosted view whose
    /// element has the focus, with the number of that element.
    pub(crate) fn ask(
        &self,
        requests: i32,
        wait: i32,
        keyboard: [i32; wire::MENU - wire::ANSWER],
        menu: [i32; wire::COUNT - wire::MENU],
        icon: i32,
        holder: [i32; wire::HEADER - wire::HOLDER],
    ) {
        self.ints.set(wire::REQUESTS, [requests]);
        self.ints.set(wire::WAIT, [wait]);
        self.ints.set(wire::ANSWER, keyboard);
        self.ints.set(wire::MENU, menu);
        self.ints.set(wire::ICON, [icon]);
        self.ints.set(wire::HOLDER, holder);
    }

    /// Says for each hosted view that the last picture draws whether a screen
    /// reader reaches it, which `reached` tells by its number.
    pub(crate) fn cover(&self, reached: impl Fn(i32) -> bool) {
        for (at, [number, _, _, _, _, draws, ..]) in self.places.iter().enumerate() {
            if *draws != 0 && !reached(*number) {
                let record = self.places_at + at * (self.places[at].len() + 1);
                self.ints.set(record + 6, [wire::COVERED]);
            }
        }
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
        self.origin = [0.0; 2];
        self.far = [self.surface.width, self.surface.height].map(|side| side as f32);
        self.end = Point {
            x: (self.surface.width as f32 / self.scale).round(),
            y: (self.surface.height as f32 / self.scale).round(),
        };
        self.offsets.clear();
        self.turns.clear();
        self.scopes.clear();
        self.open(Some(self.surface), Kind::Plain);
        if frame.clear_color.a > 0 {
            self.ints.put([wire::CLEAR, argb(frame.clear_color)]);
        }
        let mut items = frame.list.items();
        while let Some((item, rest)) = items.split_first() {
            items = rest;
            if let DisplayItem::Piece { id, version, len } = *item {
                let (piece, rest) = items.split_at(len.min(items.len()));
                if self.keeps
                    && self.turns.is_empty()
                    && is_large(piece)
                    && self.piece(id, version, piece, frame.externals)
                {
                    items = rest;
                }
                continue;
            }
            self.item(item, frame.externals);
        }
        while self.scopes.len() > 1 {
            self.close();
        }
        self.flush();
    }

    fn item(&mut self, item: &DisplayItem, externals: &ExternalTable) {
        match item {
            DisplayItem::Op(op) => self.op(op, externals),
            DisplayItem::PushClip(rect) => self.clip(*rect, Corners::ZERO),
            DisplayItem::PushRoundedClip { rect, radii } => self.clip(*rect, *radii),
            DisplayItem::PushGroup(opacity) => self.group(*opacity),
            DisplayItem::PopClip | DisplayItem::PopGroup => self.close(),
            DisplayItem::PushOffset(_)
            | DisplayItem::PushPlace(_)
            | DisplayItem::PopOffset
            | DisplayItem::PopPlace => self.moves(item),
            DisplayItem::PushTransform(map) => self.turn(*map),
            DisplayItem::PushFilter(filter) => self.filter(*filter),
            DisplayItem::Backdrop(filter) => self.backdrop(*filter),
            DisplayItem::PopTransform | DisplayItem::PopFilter => match self.turns.pop() {
                Some(None) => self.moves(&DisplayItem::PopPlace),
                Some(turn) => {
                    self.turns.push(turn);
                    self.close();
                }
                None => {}
            },
            _ => self.skipped += 1,
        }
    }

    /// Opens or ends an offset or a place.
    fn moves(&mut self, item: &DisplayItem) {
        match item {
            DisplayItem::PushOffset(by) => {
                self.offsets.push((self.shift, self.exact));
                self.exact.x += by.x;
                self.exact.y += by.y;
                self.shift.offset = self.offset();
            }
            DisplayItem::PushPlace(by) => {
                self.offsets.push((self.shift, self.exact));
                self.shift.push_place(*by);
            }
            _ => {
                if let Some(before) = self.offsets.pop() {
                    (self.shift, self.exact) = before;
                }
            }
        }
    }

    /// Opens a transform. What it holds is drawn upright on pixels of its own,
    /// which start where they can first show, and Java draws these through a
    /// matrix. They are smaller than the ones around when the transform enlarges,
    /// so text stays sharp.
    fn turn(&mut self, map: Affine) {
        if let Some(by) = map.moved() {
            self.moves(&DisplayItem::PushPlace(by));
            self.turns.push(None);
            return;
        }
        let stretch = map.xx.hypot(map.xy).max(map.yx.hypot(map.yy));
        let finer = [2.0, 4.0, SHARPEST].into_iter();
        let finer = finer.fold(
            1.0,
            |finer, next| if stretch > finer { next } else { finer },
        );
        let at = Affine::translation(self.shift.point(Point::default()));
        let map = map.then(at).then(Affine::scaling(self.scale));
        let before = Upright {
            surface: self.surface,
            origin: self.origin,
            far: self.far,
            scale: self.scale,
            shift: self.shift,
            exact: self.exact,
            end: self.end,
            map,
            reach: 0.0,
        };
        let shown = self.visible().zip(map.inverse());
        let shown = shown.map(|(area, back)| back.rect(pixels(area)));
        let scale = self.scale * finer;
        let sides = shown.map(|shown| {
            let edge = |edge: f32| (f64::from(edge) * f64::from(scale)).clamp(-FARTHEST, FARTHEST);
            let start = [shown.x0, shown.y0].map(|start| edge(start).floor() - 1.0);
            let end = [shown.x1, shown.y1].map(|end| edge(end).ceil() + 1.0);
            (start, [end[0] - start[0], end[1] - start[1]])
        });
        let visible = sides.map(|(start, sides)| {
            self.origin = start;
            self.surface = PixelRect {
                x: 0,
                y: 0,
                width: sides[0] as u32,
                height: sides[1] as u32,
            };
            self.surface
        });
        self.scale = scale;
        self.far = [self.surface.width, self.surface.height].map(|side| side as f32);
        self.exact = Point::default();
        self.end = Point {
            x: f32::NAN,
            y: f32::NAN,
        };
        self.shift = Shift::default();
        self.shift.offset = self.offset();
        self.open(visible, Kind::Turn);
        let [x, y] = self.origin.map(|start| start as f32);
        let map = Affine::translation(Point { x, y })
            .then(Affine::scaling(scale.recip()))
            .then(map);
        self.turns.push(Some(Upright { map, ..before }));
        if visible.is_some() {
            self.ints.put([wire::TURN]);
            self.floats.put([
                map.xx, map.yx, map.dx, map.xy, map.yy, map.dy, 0.0, 0.0, 1.0,
            ]);
        }
    }

    /// Opens a filter. What it holds is drawn on pixels of its own, which also
    /// hold what lies outside of the clips and of the surface, as far as the
    /// blur carries it back in.
    fn filter(&mut self, filter: Filter) {
        let (deviation, colors) = filter.to_parts();
        let deviation = deviation * self.scale;
        let reach = (3.0 * deviation).ceil();
        let area = self.visible();
        let shown = area.map_or(Rect::default(), pixels);
        let start = [shown.x0 - reach, shown.y0 - reach];
        self.turns.push(Some(Upright {
            surface: self.surface,
            origin: self.origin,
            far: self.far,
            scale: self.scale,
            shift: self.shift,
            exact: self.exact,
            end: self.end,
            map: Affine::translation(Point {
                x: start[0],
                y: start[1],
            }),
            reach,
        }));
        let sides = [shown.width(), shown.height()].map(|side| side + 2.0 * reach);
        self.origin = [0, 1].map(|axis| self.origin[axis] + f64::from(start[axis]));
        self.surface = PixelRect {
            x: 0,
            y: 0,
            width: sides[0] as u32,
            height: sides[1] as u32,
        };
        self.far = sides;
        self.end = Point {
            x: f32::NAN,
            y: f32::NAN,
        };
        self.shift.offset = self.offset();
        self.open(area.map(|_| self.surface), Kind::Filter);
        self.ints.put([wire::FILTER, 0, 0]);
        self.floats
            .put([start[0], start[1], sides[0], sides[1], deviation]);
        self.floats.put(colors);
    }

    /// Filters what was drawn so far inside of the open clips, but not in a
    /// filter, whose pixels hold only a part of that.
    fn backdrop(&mut self, filter: Filter) {
        let Some(area) = self.visible() else {
            return;
        };
        if self.scopes.iter().any(|scope| scope.kind == Kind::Filter) {
            return;
        }
        let turns = || self.turns.iter().flatten();
        let map = turns()
            .rev()
            .fold(Affine::IDENTITY, |map, turn| map.then(turn.map));
        let Some(back) = map.inverse() else {
            return;
        };
        let whole = turns().next().map_or(self.surface, |turn| turn.surface);
        let (deviation, colors) = filter.to_parts();
        let stretch = (map.xx * map.yy - map.yx * map.xy).abs().sqrt();
        let deviation = (deviation * self.scale * stretch).min(FARTHEST as f32);
        let reach = (3.0 * deviation).ceil() + 1.0;
        let shown = map.rect(pixels(area));
        let from = Rect::new(
            shown.x0.floor() - reach,
            shown.y0.floor() - reach,
            shown.x1.ceil() + reach,
            shown.y1.ceil() + reach,
        );
        let from = from.intersect(pixels(whole));
        if from.is_empty() || !deviation.is_finite() {
            return;
        }
        self.flush();
        self.ints.put([wire::BACKDROP]);
        self.floats
            .put([from.x0, from.y0, from.x1, from.y1, deviation]);
        self.floats.put(colors);
        self.floats.put([
            back.xx, back.yx, back.dx, back.xy, back.yy, back.dy, 0.0, 0.0, 1.0,
        ]);
        self.drew(area);
        self.overlap(area);
    }

    /// Goes back to the pixels around the innermost transform or filter, and returns which
    /// of them the ones of `area` under it can change.
    fn upright(&mut self, area: PixelRect) -> PixelRect {
        let Some(before) = self.turns.pop().flatten() else {
            return area;
        };
        self.surface = before.surface;
        self.origin = before.origin;
        self.far = before.far;
        self.scale = before.scale;
        self.shift = before.shift;
        self.exact = before.exact;
        self.end = before.end;
        if area.area() == 0 {
            return area;
        }
        let around = before.map.rect(pixels(area));
        let reach = before.reach;
        let around = Rect::new(
            around.x0 - reach,
            around.y0 - reach,
            around.x1 + reach,
            around.y1 + reach,
        );
        PixelRect::from_logical(around, 1.0, self.surface.width, self.surface.height)
            .and_then(|area| area.intersect(self.visible()?))
            .unwrap_or_default()
    }

    /// Returns the open offsets in whole physical pixels, from the pixels that
    /// the current commands draw on.
    fn offset(&self) -> Point {
        let scale = f64::from(self.scale);
        let [x, y] = [0, 1].map(|axis| {
            let exact = [self.exact.x, self.exact.y][axis];
            let pixels = f64::from((exact * self.scale).round()) - self.origin[axis];
            (pixels / scale) as f32
        });
        Point { x, y }
    }

    /// Returns the place of the current node on the surface in physical pixels.
    fn place(&self) -> [f64; 2] {
        let Shift { place, .. } = self.shift;
        let pixels = |place: f32, exact: f32| {
            f64::from(place) * f64::from(self.scale) + f64::from((exact * self.scale).round())
        };
        [pixels(place.x, self.exact.x), pixels(place.y, self.exact.y)]
    }

    /// Draws `items`, the subtree of `id`, as a part that Java keeps, and
    /// returns whether it did. If not, they are drawn like any others.
    fn piece(
        &mut self,
        id: WidgetId,
        version: u64,
        items: &[DisplayItem],
        externals: &ExternalTable,
    ) -> bool {
        let place = self.place();
        if self.place_piece(id, version, place) {
            return true;
        }
        let Some(bounds) = self.measure(items) else {
            return false;
        };
        let scale = f64::from(self.scale);
        let edges =
            [bounds.x0, bounds.y0, bounds.x1, bounds.y1].map(|edge| f64::from(edge) * scale);
        let start = [0, 1].map(|axis| edges[axis].floor() - 1.0);
        let sides = [0, 1].map(|axis| (edges[axis + 2] + scale).ceil() + 1.0 - start[axis]);
        let surface = [self.surface.width, self.surface.height].map(f64::from);
        if (0..2).any(|axis| sides[axis] > surface[axis] * LONGEST) {
            return false;
        }
        let Some(visible) = self.visible() else {
            return true;
        };
        let from = [visible.x, visible.y].map(f64::from);
        let sizes = [visible.width, visible.height].map(f64::from);
        let to = [0, 1].map(|axis| from[axis] + sizes[axis]);
        if (0..2).any(|axis| edges[axis] >= to[axis] || edges[axis + 2] + scale <= from[axis]) {
            return true;
        }
        let node = self.node();
        let ends = [self.end.x, self.end.y];
        let piece = Piece {
            version,
            number: self.pieces.number(),
            start: [0, 1].map(|axis| start[axis] - place[axis]),
            bound: [0, 1]
                .map(|axis| meets(&self.rims, axis, ends[axis] - node[axis]).then_some(node[axis])),
            rims: self.rims.clone(),
            ..Piece::default()
        };
        self.record(id, piece, start, sides, items, externals);
        self.place_piece(id, version, place)
    }

    /// Returns the place of the current node in logical pixels.
    fn node(&self) -> [f32; 2] {
        let place = self.shift.place;
        [self.exact.x + place.x, self.exact.y + place.y]
    }

    /// Draws the part that Java has of `id` in this version, whose place in
    /// physical pixels is `place`, and returns whether there is one.
    fn place_piece(&mut self, id: WidgetId, version: u64, place: [f64; 2]) -> bool {
        let node = self.node();
        let Some(piece) = self.pieces.find(id, version, &self.bitmaps) else {
            return false;
        };
        let ends = [self.end.x, self.end.y];
        let fits = (0..2).all(|axis| match piece.bound[axis] {
            Some(at) => at == node[axis],
            None => !meets(&piece.rims, axis, ends[axis] - node[axis]),
        });
        let Some(origin) = piece.origin(place).filter(|_| fits) else {
            self.pieces.remove(id);
            return false;
        };
        let (number, areas) = (piece.number, [piece.drawn, piece.twice, piece.shape]);
        let skipped = piece.skipped;
        let [drawn, twice, shape] = areas.map(|area| self.moved(area, origin));
        let Some(drawn) = drawn else {
            return true;
        };
        self.pieces.shows(id, &mut self.bitmaps, &mut self.paths);
        self.skipped += skipped;
        self.kept = true;
        if self.waiting.intersect(drawn).is_some() {
            self.flush();
        }
        self.ints.put([wire::PIECE, number, origin[0], origin[1]]);
        self.drew(drawn);
        for area in [twice, twice, shape].into_iter().flatten() {
            self.overlap(area);
        }
        true
    }

    /// Writes the commands of `items` for `piece`, whose own pixels start at
    /// `start` on the surface and have the length `sides`.
    fn record(
        &mut self,
        id: WidgetId,
        mut piece: Piece,
        start: [f64; 2],
        sides: [f64; 2],
        items: &[DisplayItem],
        externals: &ExternalTable,
    ) {
        self.flush();
        let before = (self.surface, self.far, self.shift, self.skipped);
        self.ints.put([wire::KEPT, 0, 0]);
        let first = (self.ints.len, self.floats.len);
        self.surface = PixelRect {
            x: 0,
            y: 0,
            width: sides[0] as u32,
            height: sides[1] as u32,
        };
        self.origin = start;
        self.far = [0, 1].map(|axis| (f64::from(before.1[axis]) - start[axis]) as f32);
        self.shift.offset = self.offset();
        self.bitmaps_used.clear();
        self.paths_used.clear();
        let depth = self.scopes.len();
        self.open(Some(self.surface), Kind::Piece);
        if let Some(scope) = self.scopes.last_mut() {
            scope.soft = Some(Soft::new([0.0; 4], [0.0; 4]));
        }
        for item in items {
            self.item(item, externals);
        }
        while self.scopes.len() > depth + 1 {
            self.close();
        }
        self.flush();
        if let Some(scope) = self.scopes.pop() {
            piece.drawn = scope.drawn;
            (piece.shape, piece.twice) = scope
                .soft
                .map_or_else(Default::default, |soft| (soft.drawn, soft.twice));
        }
        piece.skipped = self.skipped - before.3;
        (self.surface, self.far, self.shift, self.skipped) = before;
        self.origin = [0.0; 2];
        for used in [&mut self.bitmaps_used, &mut self.paths_used] {
            sort_small(used, |a, b| a < b);
            used.dedup();
        }
        let bitmaps = self.bitmaps_used.iter();
        let bitmaps = bitmaps.filter_map(|&number| Some((number, self.bitmaps.made(number)?)));
        piece.bitmaps = bitmaps.collect();
        piece.paths.clone_from(&self.paths_used);
        let [ints, floats] = [self.ints.len - first.0, self.floats.len - first.1];
        self.ints.set(first.0 - 2, [ints as i32, floats as i32]);
        let made = [
            piece.number,
            first.0 as i32,
            ints as i32,
            first.1 as i32,
            floats as i32,
            sides[0] as i32,
            sides[1] as i32,
        ];
        self.recorded = self.ints.len;
        self.pieces.keep(id, piece, made);
    }

    /// Returns whether an operation looks the same wherever it is drawn. A
    /// shadow whose mask is too large to stretch has one only for the pixels
    /// that show, and so has the blurred stroke of a long path.
    fn keepable(&self, op: &PaintOp) -> bool {
        match *op {
            PaintOp::External { .. } => false,
            PaintOp::Shadow {
                rect, radius, blur, ..
            } if blur > 0.0 => {
                let unit = blur * 0.5;
                let [width, height] = [rect.x1 - rect.x0, rect.y1 - rect.y0];
                let radius = radius.min(width / 2.0).min(height / 2.0).max(0.0);
                ShadowKey::new(width / unit, height / unit, radius / unit).is_some()
            }
            PaintOp::InnerShadow { rect, .. } => {
                let longest = (rect.x1 - rect.x0).max(rect.y1 - rect.y0);
                longest * self.scale < LARGEST_INSET
            }
            PaintOp::Path(ref paint) => glows::is_whole(paint, self.scale),
            _ => true,
        }
    }

    /// Returns the surface in the coordinates of the current node.
    fn around(&self) -> Rect {
        let Point { x, y } = self.shift.point(Point::default());
        let [right, bottom] = [self.surface.width, self.surface.height];
        let [right, bottom] = [right, bottom].map(|side| side as f32 / self.scale);
        Rect::new(-x, -y, right - x, bottom - y)
    }

    /// Returns the pixels that `area` of a part covers inside the innermost
    /// scope, when the part starts at `origin`.
    fn moved(&self, area: PixelRect, origin: [i32; 2]) -> Option<PixelRect> {
        let side = |at: u32, length: u32, origin: i32| {
            let start = i64::from(at) + i64::from(origin);
            let [start, end] = [start, start + i64::from(length)]
                .map(|edge| edge.clamp(0, i64::from(u32::MAX)) as u32);
            (start, end - start)
        };
        let (x, width) = side(area.x, area.width, origin[0]);
        let (y, height) = side(area.y, area.height, origin[1]);
        let area = PixelRect {
            x,
            y,
            width,
            height,
        };
        area.intersect(self.visible()?)
    }

    /// Returns what the operations of `items` cover, in logical pixels of the
    /// surface, and notes where each of them and each clip ends from the place
    /// of the current node. Returns `None` when they cover nothing, or when one
    /// of them is only right for the pixels that show.
    fn measure(&mut self, items: &[DisplayItem]) -> Option<Rect> {
        let depth = self.offsets.len();
        let (shift, exact) = (self.shift, self.exact);
        let mut bounds: Option<Rect> = None;
        let mut whole = true;
        let node = self.node();
        self.clips.clear();
        self.rims.clear();
        whole &= !items.iter().any(|item| {
            matches!(
                item,
                DisplayItem::PushTransform(_)
                    | DisplayItem::PushFilter(_)
                    | DisplayItem::Backdrop(_)
            )
        });
        for item in items {
            let rect = match item {
                DisplayItem::Op(op) => {
                    whole &= self.keepable(op);
                    op.bounds()
                }
                DisplayItem::PushClip(rect) | DisplayItem::PushRoundedClip { rect, .. } => *rect,
                DisplayItem::PopClip => {
                    self.clips.pop();
                    continue;
                }
                DisplayItem::PushOffset(_)
                | DisplayItem::PushPlace(_)
                | DisplayItem::PopOffset
                | DisplayItem::PopPlace => {
                    self.moves(item);
                    continue;
                }
                _ => continue,
            };
            let place = self.node();
            let mut ends = |rect: Rect| {
                let rim = [place[0] - node[0] + rect.x1, place[1] - node[1] + rect.y1];
                if self.rims.last() != Some(&rim) {
                    self.rims.push(rim);
                }
            };
            ends(rect);
            if let DisplayItem::Op(PaintOp::Shadow { rect, .. }) = item {
                ends(*rect);
            }
            let mut rect = self.shift.rect(rect);
            if let Some(clip) = self.clips.last() {
                rect = Rect::new(
                    rect.x0.max(clip.x0),
                    rect.y0.max(clip.y0),
                    rect.x1.min(clip.x1),
                    rect.y1.min(clip.y1),
                );
            }
            if !matches!(item, DisplayItem::Op(_)) {
                self.clips.push(rect);
            } else if !rect.is_empty() {
                bounds = Some(bounds.map_or(rect, |bounds| bounds.union(rect)));
            }
        }
        self.offsets.truncate(depth);
        (self.shift, self.exact) = (shift, exact);
        bounds.filter(|_| whole)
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
        let Some(mut scope) = self.scopes.pop() else {
            return;
        };
        let mut area = scope.drawn;
        let own = matches!(scope.kind, Kind::Turn | Kind::Filter);
        if own {
            self.flush();
            area = self.upright(area);
        }
        if area.area() == 0 {
            if scope.kind != Kind::Plain && scope.start.0 < self.recorded {
                self.ints.put([wire::RESTORE]);
            } else if scope.kind != Kind::Plain {
                (self.ints.len, self.floats.len) = scope.start;
            }
            return;
        }
        let group = scope.kind == Kind::Group;
        if group && self.fade(scope.start) {
            scope.kind = Kind::Plain;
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
        if scope.kind == Kind::Filter {
            let (ints, floats) = scope.start;
            let content = [self.ints.len - ints - 3, self.floats.len - floats - 17];
            self.ints.set(ints + 1, content.map(|len| len as i32));
        } else if scope.kind != Kind::Plain {
            self.ints.put([wire::RESTORE]);
        }
        self.drew(area);
        if group {
            self.overlap(area);
        }
        if own {
            self.overlap(area);
            self.overlap(area);
        }
    }

    /// Fades the colors of what the group from `start` on holds, and takes the
    /// group out, because a layer costs far more. Returns whether it did, which
    /// needs shapes that do not overlap: letters that do not touch, or a single
    /// command.
    fn fade(&mut self, start: (usize, usize)) -> bool {
        let content = start.0 + 2;
        let alpha = self.ints.data[start.0 + 1].get() as u32;
        let fade = |own: u8| ((u32::from(own) * alpha + 127) / 255) as u8;
        if self.ints.len == content {
            if atlas::touch(&self.quads) {
                return false;
            }
            for quad in &mut self.quads {
                quad.tint.a = fade(quad.tint.a);
            }
        } else {
            let (color, len) = match self.ints.data[content].get() {
                wire::RECT | wire::ROUND | wire::CORNERS | wire::RING | wire::RING_CUT => (1, 2),
                wire::STRETCH | wire::IMAGE | wire::FILL_PATH => (2, 4),
                wire::STROKE_PATH => (2, 6),
                _ => return false,
            };
            if self.ints.len != content + len || !self.quads.is_empty() {
                return false;
            }
            let color = &self.ints.data[content + color];
            let [own, rest @ ..] = color.get().to_be_bytes();
            color.set(i32::from_be_bytes([fade(own), rest[0], rest[1], rest[2]]));
        }
        self.ints.cut(start.0, 2);
        self.floats.cut(start.1, 4);
        true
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
        for scope in scopes
            .take_while(|scope| !matches!(scope.kind, Kind::Group | Kind::Turn | Kind::Filter))
        {
            if let Some(soft) = &mut scope.soft {
                soft.drew(area);
            }
            if scope.kind == Kind::Piece {
                break;
            }
        }
    }

    /// Returns `area` without the pixels that `rect` covers by less than half.
    fn rounded(&self, rect: Rect, area: PixelRect) -> Option<PixelRect> {
        let rect = self.shift.rect(rect);
        let [x0, y0, x1, y1] = [rect.x0, rect.y0, rect.x1, rect.y1]
            .map(|edge| (edge * self.scale + ROUNDING).round() as u32);
        let whole = PixelRect {
            x: x0,
            y: y0,
            width: x1.saturating_sub(x0),
            height: y1.saturating_sub(y0),
        };
        whole.intersect(area)
    }

    /// Returns the pixels inside the innermost scope that `rect` touches with more
    /// than its rounding.
    fn touched(&self, rect: Rect) -> Option<PixelRect> {
        if rect.is_empty() {
            return None;
        }
        let [right, bottom] = self.ends(rect);
        let mut rect = self.shift.rect(rect);
        if right {
            rect.x1 = self.far[0] / self.scale;
        }
        if bottom {
            rect.y1 = self.far[1] / self.scale;
        }
        let missed = ROUNDING / self.scale;
        let rect = Rect::new(
            rect.x0 + missed,
            rect.y0 + missed,
            rect.x1 - missed,
            rect.y1 - missed,
        );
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
            edges[2] = self.far[0];
        }
        if bottom {
            edges[3] = self.far[1];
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
        let turned = self.is_turned();
        if !turned && radii == [0.0; 4] && edges.iter().all(|edge| edge.fract() == 0.0) {
            self.ints.put([wire::CLIP]);
            self.floats.put(edges);
            return;
        }
        if let Some(scope) = self.scopes.last_mut() {
            scope.soft = Some(Soft {
                turned,
                ..Soft::new(edges, radii)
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

    /// Returns whether a transform is open that does more than to move.
    fn is_turned(&self) -> bool {
        self.turns.iter().any(Option::is_some)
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
        let Place { source, slot, .. } = place;
        let number = source.number.get();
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
        let turned = self.is_turned();
        let plain = !turned && radius == Corners::ZERO && self.scopes.iter().all(plain);
        self.hides |= area.is_some() && !plain;
        let shown = area.filter(|_| plain);
        let mut high = rect;
        high.y1 = high.y1.max(rect.y0 + 1.0 / self.scale);
        let mut edges = self.edges(high).unwrap_or_default();
        for turn in self.turns.iter().rev().flatten() {
            let [x0, y0, x1, y1] = edges;
            let around = turn.map.rect(Rect::new(x0, y0, x1, y1));
            edges = [around.x0, around.y0, around.x1, around.y1];
        }
        let [left, top, right, bottom] = edges.map(|edge| (edge + 0.01).round() as i32);
        let bottom = if high == rect { bottom } else { top };
        let draws = i32::from(shown.is_some());
        let mirrored = i32::from(place.mirrored);
        let place = [
            number,
            left,
            top,
            right,
            bottom,
            draws,
            place.width,
            mirrored,
        ];
        match placed {
            None => self.places.push(place),
            Some(at) if shown.is_some() => self.places[at] = place,
            Some(_) => {}
        }
        let Some(area) = shown else {
            return;
        };
        source.shown.set(*slot);
        self.yields |= source.yields.get();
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
        let text = matches!(op, PaintOp::Glyphs { .. });
        if !text && self.waiting.intersect(area).is_some() {
            self.flush();
        }
        let drew = match *op {
            PaintOp::FillRect {
                rect,
                radius,
                ref brush,
            } => match brush.color() {
                Some(color) => self.fill(rect, radius, color),
                None => self.shade_rect(rect, radius, brush),
            },
            PaintOp::StrokeRect {
                rect,
                radius,
                width,
                ref brush,
            } => self.stroke(rect, radius, Edges::all(width), brush, area),
            PaintOp::StrokeSides {
                rect,
                radius,
                widths,
                ref brush,
            } => self.stroke(rect, radius, widths, brush, area),
            PaintOp::Shadow {
                rect,
                radius,
                blur,
                color,
            } => self.shadow(rect, radius, blur, color, area),
            PaintOp::InnerShadow {
                rect,
                radius,
                hole,
                hole_radius,
                blur,
                color,
            } => {
                if hole.is_empty() {
                    self.fill(rect, radius, color)
                } else {
                    self.inner_shadow((rect, radius), (hole, hole_radius), blur, color, area)
                }
            }
            PaintOp::Glyphs {
                origin,
                ref brush,
                ref run,
            } => match brush.color() {
                Some(color) => self.glyphs(run, origin, color, area),
                None => self.shade_glyphs(run, origin, brush, op.bounds(), area),
            },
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

    /// Takes the glyphs of `run`, drawn at `origin` in `ink`, inside `area`, and
    /// returns whether there are any. They wait until something else draws over them, so the glyphs of
    /// several runs in one bitmap share a command.
    fn glyphs(&mut self, run: &GlyphRun, origin: Point, ink: Color, area: PixelRect) -> bool {
        let before = self.quads.len();
        self.atlas.draw(
            &mut self.bitmaps,
            Text { run, origin, ink },
            self.scale,
            self.shift,
            area,
            &mut self.quads,
        );
        let (waiting, new) = self.quads.split_at_mut(before);
        if new.is_empty() {
            return false;
        }
        let same = |quad: &Quad| !quad.color && quad.tint == ink;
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
        let command = if self.is_turned() {
            wire::STRETCH
        } else {
            wire::GLYPHS
        };
        for group in self
            .quads
            .chunk_by(|quad, next| quad.bitmap == next.bitmap && quad.tint == next.tint)
            .flat_map(|group| group.chunks(wire::GLYPHS_MOST))
        {
            self.bitmaps_used.push(group[0].bitmap);
            let (bitmap, count) = (group[0].bitmap as i32, group.len() as i32);
            self.ints.put([command, bitmap, argb(group[0].tint), count]);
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
            self.bitmaps_used.push(bitmap);
            self.ints
                .put([wire::STRETCH, bitmap as i32, argb(color), 1]);
            let [x, y, width, height] =
                [area.x, area.y, area.width, area.height].map(|length| length as f32);
            self.floats.put(corners([x, y, x + width, y + height]));
            self.floats.put(corners([0.0, 0.0, width, height]));
            return true;
        };
        let bitmap = self.pictures.shadow(&mut self.bitmaps, key);
        self.bitmaps_used.push(bitmap);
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

    /// Writes a shadow that lies inside of `rect` around `hole`, and returns
    /// whether it has anything to show. Its bitmap leaves out the pixels in the
    /// middle that repeat, and the middle is stretched over their place.
    fn inner_shadow(
        &mut self,
        (rect, radius): (Rect, Corners),
        (hole, hole_radius): (Rect, f32),
        blur: f32,
        color: Color,
        area: PixelRect,
    ) -> bool {
        let Some(edges) = self.edges(rect).filter(|_| color.a > 0) else {
            return false;
        };
        let hole = self.shift.rect(hole);
        let hole = [hole.x0, hole.y0, hole.x1, hole.y1].map(|edge| edge * self.scale);
        let shorter = (hole[2] - hole[0]).min(hole[3] - hole[1]);
        let blurs = blur.is_finite() && blur > 0.0;
        let mut inset = Inset {
            edges,
            radii: self.radii(radius, edges),
            hole,
            hole_radius: (hole_radius * self.scale).min(shorter / 2.0).max(0.0),
            deviation: if blurs { blur * 0.5 * self.scale } else { 0.0 },
        };
        let margins = inset.margins();
        let mut across = Slices::new([edges[0], edges[2]], [margins[0], margins[2]]);
        let mut down = Slices::new([edges[1], edges[3]], [margins[1], margins[3]]);
        if across.size().max(down.size()) as f32 > LARGEST_INSET {
            across = Slices::whole(area.x, area.width);
            down = Slices::whole(area.y, area.height);
        }
        for sides in [&mut inset.edges, &mut inset.hole] {
            for (at, slices) in [&across, &down, &across, &down].into_iter().enumerate() {
                let cut = if at < 2 { 0 } else { slices.cut };
                sides[at] -= slices.start + cut as f32;
            }
        }
        let size = (across.size(), down.size());
        let bitmap = self.pictures.inset(&mut self.bitmaps, &inset, size);
        self.bitmaps_used.push(bitmap);
        let count = across.parts().count() * down.parts().count();
        self.ints
            .put([wire::STRETCH, bitmap as i32, argb(color), count as i32]);
        for part in [0, 1] {
            for down in down.parts() {
                for across in across.parts() {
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
        let Some(edges) = self.edges(rect) else {
            return false;
        };
        let radii = self.radii(radius, edges);
        self.picture(edges, radii, image, tint)
    }

    /// Does the same between `edges` in physical pixels.
    fn picture(
        &mut self,
        edges: [f32; 4],
        radii: [f32; 4],
        image: &Image,
        tint: Option<Color>,
    ) -> bool {
        let color = tint.unwrap_or(Color::WHITE);
        if color.a == 0 {
            return false;
        }
        let bitmap = self
            .pictures
            .image(&mut self.bitmaps, image, tint.is_some());
        self.bitmaps_used.push(bitmap);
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
        let stroke = stroke.filter(|stroke| stroke.draws() && stroke.brush.draws());
        let fill = paint.fill.as_ref().filter(|brush| brush.draws());
        if !paint.path.is_drawable() || (fill.is_none() && stroke.is_none()) {
            return false;
        }
        if fill.is_some()
            && stroke.is_some()
            && let Some(area) = self.rounded(paint.bounds(), area)
        {
            self.overlap(area);
        }
        let blurs = stroke.is_some_and(|stroke| stroke.deviation().is_some());
        let (glow, stroke) = if blurs {
            (stroke, None)
        } else {
            (None, stroke)
        };
        let drew = fill.is_some() || stroke.is_some();
        if drew {
            self.outline(paint, fill, stroke);
        }
        if let Some(stroke) = glow
            && let Some((rect, mask)) = self.glows.draw(paint, self.scale, self.around())
        {
            let rect = self.shift.rect(rect);
            let edges = [rect.x0, rect.y0, rect.x1, rect.y1].map(|edge| edge * self.scale);
            let color = stroke.brush.color();
            return solid(edges).is_some_and(|edges| self.picture(edges, [0.0; 4], &mask, color))
                || drew;
        }
        drew
    }

    /// Writes the fill and the stroke of a free path without a blur.
    fn outline(&mut self, paint: &Arc<PathPaint>, fill: Option<&Brush>, stroke: Option<&Stroke>) {
        let (number, start) = self.paths.number(paint);
        self.paths_used.push(number);
        let number = number as i32;
        let at = self.shift.point(start);
        let place = [at.x * self.scale, at.y * self.scale, self.scale];
        if let Some(brush) = fill {
            let [color, gradient] = self.brush(brush, start);
            self.ints.put([wire::FILL_PATH, number, color, gradient]);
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
            let [color, gradient] = self.brush(&stroke.brush, start);
            self.ints
                .put([wire::STROKE_PATH, number, color, gradient, cap, join]);
            self.floats.put(place);
            self.floats
                .put([stroke.width, stroke.effective_miter_limit()]);
        }
    }

    /// Returns the color and the number of the gradient of `brush`, as a path
    /// that starts at `start` takes them.
    fn brush(&mut self, brush: &Brush, start: Point) -> [i32; 2] {
        match self.paths.gradient(brush, start) {
            Some(number) => {
                self.paths_used.push(number);
                [argb(Color::BLACK), number as i32]
            }
            None => [argb(brush.color().unwrap_or(Color::TRANSPARENT)), -1],
        }
    }

    /// Writes a filled rectangle, and returns whether it has anything to show.
    fn fill(&mut self, rect: Rect, radius: Corners, color: Color) -> bool {
        let Some(edges) = self.edges(rect).filter(|_| color.a > 0) else {
            return false;
        };
        self.shape(edges, self.radii(radius, edges), color);
        true
    }

    /// Fills a rectangle with a gradient, as a free path between the edges that a
    /// solid one has.
    fn shade_rect(&mut self, rect: Rect, radius: Corners, brush: &Brush) -> bool {
        let Some(edges) = self.edges(rect).filter(|_| brush.draws()) else {
            return false;
        };
        let Point { x, y } = self.shift.point(Point::default());
        let [x0, y0, x1, y1] = edges.map(|edge| edge / self.scale);
        let rect = Rect::new(x0 - x, y0 - y, x1 - x, y1 - y);
        let paint = PathPaint::filled(Path::rounded_rect(rect, radius), brush.clone());
        self.outline(&Arc::new(paint), Some(brush), None);
        true
    }

    /// Writes a border of one color, or one with a gradient.
    fn stroke(
        &mut self,
        rect: Rect,
        radius: Corners,
        widths: Edges<f32>,
        brush: &Brush,
        area: PixelRect,
    ) -> bool {
        match brush.color() {
            Some(color) => self.border(rect, radius, widths, color),
            None => self.shade(brush, rect, area, |encoder| {
                encoder.border(rect, radius, widths, Color::BLACK)
            }),
        }
    }

    /// Writes the glyphs of `run` with a gradient. The ones with colors of their
    /// own go over the others.
    fn shade_glyphs(
        &mut self,
        run: &GlyphRun,
        origin: Point,
        brush: &Brush,
        bounds: Rect,
        area: PixelRect,
    ) -> bool {
        let mut own = Vec::new();
        let drew = self.shade(brush, bounds, area, |encoder| {
            encoder.glyphs(run, origin, brush.stand_in(), area);
            let quads = &mut encoder.quads;
            own.extend(quads.extract_if(.., |quad| quad.color));
            quads.iter_mut().for_each(|quad| quad.tint = Color::BLACK);
            !quads.is_empty()
        });
        let colored = !own.is_empty();
        if colored {
            self.quads = own;
            self.waiting = area;
        }
        drew || colored
    }

    /// Writes what `draw` does on `area` as a mask of a gradient, which covers at
    /// least `bounds`. Returns whether there was anything.
    fn shade(
        &mut self,
        brush: &Brush,
        bounds: Rect,
        area: PixelRect,
        draw: impl FnOnce(&mut Self) -> bool,
    ) -> bool {
        if !brush.draws() {
            return false;
        }
        self.flush();
        let start = (self.ints.len, self.floats.len);
        self.ints.put([wire::GROUP, 255]);
        let edges = [area.x, area.y, area.x + area.width, area.y + area.height];
        self.floats.put(edges.map(|edge| edge as f32));
        if !draw(self) {
            (self.ints.len, self.floats.len) = start;
            return false;
        }
        self.flush();
        let around = Rect::new(
            bounds.x0 - 1.0,
            bounds.y0 - 1.0,
            bounds.x1 + 1.0,
            bounds.y1 + 1.0,
        );
        let command = self.ints.len;
        let paint = PathPaint::filled(Path::rounded_rect(around, Corners::ZERO), brush.clone());
        self.outline(&Arc::new(paint), Some(brush), None);
        self.ints.set(command, [wire::MASK_PATH]);
        self.ints.put([wire::RESTORE]);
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

/// Returns whether `items` have enough operations for a part that Java keeps.
fn is_large(items: &[DisplayItem]) -> bool {
    let operations = items
        .iter()
        .filter(|item| matches!(item, DisplayItem::Op(_)));
    operations.take(FEWEST).count() == FEWEST
}

/// Returns whether one of `rims` lies at `end` in a direction.
fn meets(rims: &[[f32; 2]], axis: usize, end: f32) -> bool {
    rims.iter().any(|rim| (rim[axis] - end).abs() <= END)
}

/// The longest side of the bitmap of an inner shadow in pixels. A longer one
/// holds only what shows.
const LARGEST_INSET: f32 = 2048.0;

/// One direction of an inner shadow in whole pixels.
struct Slices {
    /// Where the first pixel starts on the view.
    start: f32,
    /// The pixels before and after the ones that repeat.
    ends: [u32; 2],
    /// How many pixels the bitmap leaves out. One of them stays, which covers
    /// the place of all.
    cut: u32,
}

impl Slices {
    fn new([from, to]: [f32; 2], [before, after]: [u32; 2]) -> Slices {
        let start = from.floor();
        let length = (to.ceil() - start) as u32;
        let kept = before.saturating_add(after).saturating_add(1);
        if length > kept {
            Slices {
                start,
                ends: [before, after],
                cut: length - kept,
            }
        } else {
            Slices {
                start,
                ends: [length, 0],
                cut: 0,
            }
        }
    }

    /// Returns all of `length` pixels from `start` on.
    fn whole(start: u32, length: u32) -> Slices {
        Slices {
            start: start as f32,
            ends: [length, 0],
            cut: 0,
        }
    }

    /// Returns how many pixels the bitmap has.
    fn size(&self) -> u32 {
        self.ends[0] + self.ends[1] + u32::from(self.cut > 0)
    }

    /// Yields the ends of each part, on the view and in the bitmap.
    fn parts(&self) -> impl Iterator<Item = [[f32; 2]; 2]> + use<> {
        let [before, after] = self.ends.map(|pixels| pixels as f32);
        let (start, cut) = (self.start, self.cut as f32);
        let (view, last) = (start + before, start + before + cut + 1.0);
        let parts = [
            [[start, view], [0.0, before]],
            [[view, last], [before + 0.5; 2]],
            [[last, last + after], [before + 1.0, before + 1.0 + after]],
        ];
        parts.into_iter().take(if self.cut > 0 { 3 } else { 1 })
    }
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

pub(crate) fn argb(color: Color) -> i32 {
    i32::from_be_bytes([color.a, color.r, color.g, color.b])
}

#[cfg(test)]
#[path = "encode_tests.rs"]
mod tests;
