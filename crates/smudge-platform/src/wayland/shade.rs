//! The shadow around a window whose frame the app draws.
//!
//! It is one small picture, the shadow of the smallest window that has all of its
//! corners, cut into pieces around the window. The compositor stretches the pieces
//! between the corners, so another size or another content of the window needs no new
//! picture. Each piece is a surface below that of the window and changes together with
//! it.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use smudge_core::app::FrameOutput;
use smudge_core::geometry::{Color, Corners, PixelRect, Point, Rect};
use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};
use smudge_core::style::{Edges, Shadow};
use smudge_core::theme::ColorValue;
use smudge_core::window::{TiledEdges, WindowShape};
use smudge_cpu::CpuRenderer;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_shm::Format;
use wayland_client::protocol::wl_subsurface::WlSubsurface;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;

use super::outputs::SCALE_STEPS;
use super::{Shell, blur};
use crate::raw_handle::OwnedSurface;
use crate::shm::OutgoingBuffer;

/// How far around the window a press resizes it, in logical pixels. The strips of the
/// frame reach as far.
const GRIP: i32 = 10;

/// The most that a shadow reaches from an edge of the window, to either side of it.
const MOST_REACH: f32 = 256.0;

/// How many logical pixels are in the picture between the parts at the corners.
const BETWEEN: i32 = 4;

/// Everything that the pieces follow.
#[derive(Clone)]
pub(super) struct Cast {
    pub(super) shape: Rc<WindowShape>,
    /// The size of the window in logical pixels.
    pub(super) size: (i32, i32),
    /// The scale in steps of 1/[`SCALE_STEPS`].
    pub(super) scale: u32,
    /// The edges that touch something, on which no shadow falls.
    pub(super) tiled: TiledEdges,
    /// Whether a press beside the window resizes it.
    pub(super) grips: bool,
}

impl PartialEq for Cast {
    fn eq(&self, other: &Cast) -> bool {
        Rc::ptr_eq(&self.shape, &other.shape)
            && (self.size, self.scale, self.tiled, self.grips)
                == (other.size, other.scale, other.tiled, other.grips)
    }
}

/// The shadow around one window.
#[derive(Default)]
pub(super) struct Shade {
    /// What the pieces show, unless there are none.
    known: Option<Cast>,
    pieces: Vec<Piece>,
    picture: Option<Picture>,
    /// The picture before, which the compositor may read until the window changes
    /// again.
    before: Option<Picture>,
}

/// A surface that shows a part of the picture.
struct Piece {
    /// The part goes before its surface.
    part: WlSubsurface,
    viewport: WpViewport,
    surface: OwnedSurface,
    /// Its corner on the window in logical pixels.
    at: (i32, i32),
}

impl Drop for Piece {
    fn drop(&mut self) {
        self.viewport.destroy();
        self.part.destroy();
    }
}

/// A picture of the shadow, and what it was drawn for.
struct Picture {
    buffer: WlBuffer,
    /// The compositor reads it for as long as the buffer is there.
    _memory: OutgoingBuffer,
    shape: Rc<WindowShape>,
    /// The size in logical pixels of the window that casts it.
    size: (i32, i32),
    scale: u32,
}

impl Drop for Picture {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}

/// A part of the picture and where it shows, both along one side of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    /// Where it begins on the window, and how long it is there.
    at: i32,
    length: i32,
    /// Where it begins in the picture, and how long it is in there.
    from: i32,
    takes: i32,
    /// How much of it lies outside of the window, at the start and at the end.
    outside: [i32; 2],
}

impl Shade {
    /// Returns the corner on the window of the piece that `surface` is.
    pub(super) fn corner_of(&self, surface: &WlSurface) -> Option<(i32, i32)> {
        let mut pieces = self.pieces.iter();
        let piece = pieces.find(|piece| *piece.surface == *surface)?;
        Some(piece.at)
    }

    /// Lets `cast` show around the window `above` from its next commit on, or takes the
    /// shadow away with `None`. A compositor that cannot stretch a surface shows none,
    /// and neither does one that has no memory for it.
    pub(super) fn follow(&mut self, shell: &Shell, above: &WlSurface, cast: Option<Cast>) {
        if self.known == cast {
            return;
        }
        self.known = cast;
        let Some(cast) = self.known.clone() else {
            self.pieces.clear();
            (self.picture, self.before) = (None, None);
            return;
        };
        let reach = reach(&cast.shape.shadows);
        let deep = depth(&cast.shape);
        let casts = [cast.size.0, cast.size.1].map(|length| length.min(2 * deep + BETWEEN));
        let casts = (casts[0], casts[1]);
        let is_drawn = self.picture.as_ref().is_some_and(|picture| {
            Rc::ptr_eq(&picture.shape, &cast.shape)
                && (picture.size, picture.scale) == (casts, cast.scale)
        });
        if !is_drawn {
            let new = Picture::draw(shell, &cast, casts, reach);
            self.before = std::mem::replace(&mut self.picture, new);
        }
        let (Some(picture), Some(parts), Some(viewports)) =
            (&self.picture, &shell.parts, &shell.viewporter)
        else {
            self.pieces.clear();
            return;
        };
        let tiled = cast.tiled;
        let columns = spans(
            cast.size.0,
            casts.0,
            [(reach.left, tiled.left), (reach.right, tiled.right)],
            deep,
        );
        let rows = spans(
            cast.size.1,
            casts.1,
            [(reach.top, tiled.top), (reach.bottom, tiled.bottom)],
            deep,
        );
        let scale = f64::from(cast.scale) / f64::from(SCALE_STEPS);
        let grip = |tiled: bool| if cast.grips && !tiled { GRIP } else { 0 };
        let grips = [
            -grip(tiled.left),
            -grip(tiled.top),
            cast.size.0 + grip(tiled.right),
            cast.size.1 + grip(tiled.bottom),
        ];
        let mut used = 0;
        for (column, row) in around(&columns, &rows) {
            if used == self.pieces.len() {
                let queue = &shell.queue;
                let surface = OwnedSurface::new(shell.compositor.create_surface(queue, 0));
                let part = parts.get_subsurface(&surface, above, queue, ());
                part.place_below(above);
                self.pieces.push(Piece {
                    viewport: viewports.get_viewport(&surface, queue, ()),
                    part,
                    surface,
                    at: (0, 0),
                });
            }
            let piece = &mut self.pieces[used];
            used += 1;
            piece.at = (column.at, row.at);
            piece.part.set_position(column.at, row.at);
            piece.viewport.set_source(
                f64::from(column.from) * scale,
                f64::from(row.from) * scale,
                f64::from(column.takes) * scale,
                f64::from(row.takes) * scale,
            );
            piece.viewport.set_destination(column.length, row.length);
            let region = shell.compositor.create_region(&shell.queue, ());
            let (left, top) = (grips[0].max(column.at), grips[1].max(row.at));
            let right = grips[2].min(column.at + column.length);
            let bottom = grips[3].min(row.at + row.length);
            if cast.grips && left < right && top < bottom {
                let (width, height) = (right - left, bottom - top);
                region.add(left - column.at, top - row.at, width, height);
            }
            piece.surface.set_input_region(Some(&region));
            region.destroy();
            piece.surface.attach(Some(&picture.buffer), 0, 0);
            piece.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
            piece.surface.commit();
        }
        self.pieces.truncate(used);
    }
}

impl Picture {
    /// Draws the shadow that `cast` has on a window of `size` logical pixels, which
    /// `reach` surrounds.
    fn draw(shell: &Shell, cast: &Cast, size: (i32, i32), reach: Edges<i32>) -> Option<Picture> {
        let scale = cast.scale as f32 / SCALE_STEPS as f32;
        let (extent, pixels) = shadow(&cast.shape, size, reach, scale);
        let mut memory = OutgoingBuffer::new(extent.width, extent.height).ok()?;
        memory.write(&pixels, &[extent]).ok()?;
        let released = Arc::new(AtomicBool::new(false));
        let extent = (extent.width, extent.height);
        Some(Picture {
            buffer: shell.buffer(&memory, extent, Format::Argb8888, released),
            _memory: memory,
            shape: Rc::clone(&cast.shape),
            size,
            scale: cast.scale,
        })
    }
}

/// Fills `rects` with the parts of a window of `size` that nothing shows through, where
/// its content is opaque inside of these `corners`.
pub(super) fn solid(corners: Corners, (width, height): (u32, u32), rects: &mut Vec<[i32; 4]>) {
    rects.clear();
    blur::cover(
        &smudge_core::window::BlurRegion::Window(corners),
        [0, 0, width, height],
        rects,
    );
}

/// Returns how far the shadows reach out of each edge of the window.
fn reach(shadows: &[Shadow]) -> Edges<i32> {
    let mut most = Edges::all(0.0_f32);
    for shadow in shadows {
        let out = shadow.spread + blurs(shadow);
        let Point { x, y } = shadow.offset;
        most.top = most.top.max(out - y);
        most.right = most.right.max(out + x);
        most.bottom = most.bottom.max(out + y);
        most.left = most.left.max(out - x);
    }
    let whole = |length: f32| length.ceil().clamp(0.0, MOST_REACH) as i32;
    Edges {
        top: whole(most.top),
        right: whole(most.right),
        bottom: whole(most.bottom),
        left: whole(most.left),
    }
}

/// Returns how far from a corner of the window the shadow along an edge still changes.
fn depth(shape: &WindowShape) -> i32 {
    let round = largest(shape.corners);
    let deep = shape.shadows.iter().fold(round, |deep, shadow| {
        let Point { x, y } = shadow.offset;
        let round = (round + shadow.spread).max(0.0);
        deep.max(blurs(shadow) + round - shadow.spread + x.abs().max(y.abs()))
    });
    deep.ceil().clamp(1.0, MOST_REACH) as i32
}

/// Returns how far the edge of `shadow` is blurred to either side.
fn blurs(shadow: &Shadow) -> f32 {
    shadow.blur.max(0.0) * 1.5
}

/// Returns the radius of the roundest corner.
fn largest(corners: Corners) -> f32 {
    let top = corners.top_left.max(corners.top_right);
    let bottom = corners.bottom_left.max(corners.bottom_right);
    top.max(bottom).max(0.0)
}

/// Cuts one side of the window, which is `length` long, into the two parts at its ends
/// and the one between them. `casts` is the length of the side in the picture, `reach`
/// how far the shadow goes out of either end, and whether that touches something, and
/// `deep` how long a part is at the least. A side that touches something looks as if it
/// went on there.
fn spans(length: i32, casts: i32, reach: [(i32, bool); 2], deep: i32) -> Vec<Span> {
    let [start, end] = reach;
    let is_whole = casts < 2 * deep + BETWEEN;
    let (first, last) = if is_whole {
        (length / 2, length - length / 2)
    } else {
        let deep = |(_, tiled): (i32, bool)| if tiled { 0 } else { deep };
        (deep(start), deep(end))
    };
    let out = |(reach, tiled): (i32, bool)| if tiled { 0 } else { reach };
    let (before, after) = (out(start), out(end));
    let all = [
        Span {
            at: -before,
            length: before + first,
            from: start.0 - before,
            takes: before + first,
            outside: [before, 0],
        },
        Span {
            at: first,
            length: length - first - last,
            from: start.0 + deep + BETWEEN / 2 - 1,
            takes: 2,
            outside: [0, 0],
        },
        Span {
            at: length - last,
            length: last + after,
            from: start.0 + casts - last,
            takes: last + after,
            outside: [0, after],
        },
    ];
    all.into_iter().filter(|span| span.length > 0).collect()
}

/// Returns the pieces around the window. One between two corners is only what lies
/// outside of the window.
fn around(columns: &[Span], rows: &[Span]) -> Vec<(Span, Span)> {
    let is_corner = |span: &Span| span.outside != [0, 0];
    let outside = |span: &Span| {
        let [before, after] = span.outside;
        let inside = span.length - before - after;
        let skipped = if after > 0 { inside } else { 0 };
        Span {
            at: span.at + skipped,
            length: before + after,
            from: span.from + skipped,
            takes: before + after,
            ..*span
        }
    };
    let mut pieces = Vec::with_capacity(8);
    for row in rows {
        for column in columns {
            match (is_corner(column), is_corner(row)) {
                (true, true) => pieces.push((*column, *row)),
                (true, false) => pieces.push((outside(column), *row)),
                (false, true) => pieces.push((*column, outside(row))),
                (false, false) => {}
            }
        }
    }
    pieces
}

/// Draws what the shadow of `shape` shows around a window of `size` logical pixels, as
/// far as `reach` goes. Nothing is behind the window but at its corners, so that none of
/// it shows through a transparent one.
fn shadow(
    shape: &WindowShape,
    size: (i32, i32),
    reach: Edges<i32>,
    scale: f32,
) -> (PixelRect, Vec<u32>) {
    let (left, top) = (reach.left as f32, reach.top as f32);
    let window = Rect::new(left, top, left + size.0 as f32, top + size.1 as f32);
    let round = largest(shape.corners);
    let mut list = DisplayList::new();
    for layer in &shape.shadows {
        let rect = window.translated(layer.offset);
        let rect = Rect::new(
            rect.x0 - layer.spread,
            rect.y0 - layer.spread,
            rect.x1 + layer.spread,
            rect.y1 + layer.spread,
        );
        if let ColorValue::Literal(color) = layer.color
            && !rect.is_empty()
        {
            list.push_op(PaintOp::Shadow {
                rect,
                radius: (round + layer.spread).max(0.0),
                blur: layer.blur,
                color,
            });
        }
    }
    let long = |length: i32| ((length as f32 * scale).ceil() as u32).max(1);
    let extent = PixelRect {
        x: 0,
        y: 0,
        width: long(reach.left + size.0 + reach.right),
        height: long(reach.top + size.1 + reach.bottom),
    };
    let mut renderer = CpuRenderer::new(extent.width, extent.height);
    renderer.render(&FrameOutput {
        list: &list,
        externals: &ExternalTable::default(),
        damage: &[extent],
        full: true,
        clear_color: Color::TRANSPARENT,
        scale,
    });
    let (pixels, _) = renderer.pixels().as_chunks::<4>();
    let argb = |&[red, green, blue, alpha]: &[u8; 4]| u32::from_be_bytes([alpha, red, green, blue]);
    let mut pixels: Vec<u32> = pixels.iter().map(argb).collect();
    let across = |inset: f32| {
        let edge = |at: f32| (at * scale) as usize;
        edge(window.x0 + inset).min(extent.width as usize)
            ..edge(window.x1 - inset).min(extent.width as usize)
    };
    for (row, line) in pixels.chunks_exact_mut(extent.width as usize).enumerate() {
        let down = (row as f32 + 0.5) / scale;
        if down > window.y0 && down < window.y1 {
            let is_corner = down < window.y0 + round || down > window.y1 - round;
            let hidden = across(if is_corner { round } else { 1.0 });
            if !hidden.is_empty() {
                line[hidden].fill(0);
            }
        }
    }
    (extent, pixels)
}

#[cfg(test)]
#[path = "shade_tests.rs"]
mod tests;
