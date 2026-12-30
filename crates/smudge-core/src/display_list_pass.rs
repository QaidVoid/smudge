//! The display list pass.
//!
//! The pass flattens the tree into one list of drawing items in paint order,
//! so a renderer replays one buffer instead of walking the tree. Every node
//! stores its operations in its own paint coordinates, so the structure the
//! list needs is the clip that a clipping node puts around its children and
//! the offset scope that a node with a scroll offset puts around the children
//! its scroll moves: a renderer replays the items translated by the open
//! offsets, which lands the operations back in the window without the tree
//! repainting anything that only scrolled. A row of a pinning column paints
//! from its own top, so it gets a scope for its place in the same way.

use slotmap::SecondaryMap;

use crate::geometry::{Corners, Point, Rect};
use crate::paint::{DisplayList, PaintOp, Shift};
use crate::style::{Overflow, Position};
use crate::transform::Affine;

use super::picture::Canvas;
use super::{WidgetId, WidgetTree};

/// The most items that the descendants of a node add to one piece. The rows of
/// a long list therefore stay pieces of their own while the list rests, and
/// are not made again when it moves on.
const JOINED: usize = 32;

/// The extent of a node that has to be found again.
pub(super) const UNKNOWN: Rect = Rect {
    x0: f32::NAN,
    y0: 0.0,
    x1: 0.0,
    y1: 0.0,
};

/// Returns the rectangle around both. One without area counts too, because its
/// edges take the pointer.
fn around(one: Rect, other: Rect) -> Rect {
    Rect::new(
        one.x0.min(other.x0),
        one.y0.min(other.y0),
        one.x1.max(other.x1),
        one.y1.max(other.y1),
    )
}

/// A rectangle of the window in the paint coordinates of a node.
#[derive(Default)]
pub(super) struct Sight {
    shift: Option<Shift>,
    area: Rect,
}

/// What the lists know about pieces.
pub(super) struct Pieces {
    /// The number of the next list. The first one is 1.
    next: u64,
    nodes: SecondaryMap<WidgetId, Known>,
}

/// What is known about the subtree of a node.
#[derive(Clone, Copy, Default)]
struct Known {
    /// The first list that has what the subtree draws now.
    drawn: u64,
    /// The last list that looked for pieces in it.
    visited: u64,
    /// Whether it could be one piece in that list.
    whole: bool,
}

impl Default for Pieces {
    fn default() -> Pieces {
        Pieces {
            next: 1,
            nodes: SecondaryMap::new(),
        }
    }
}

impl Pieces {
    /// Notes that the subtree of `id` changes with the next list, and returns
    /// whether that is news. If not, its ancestors know already.
    fn changes(&mut self, id: WidgetId) -> bool {
        let known = self.nodes.entry(id).map(|entry| entry.or_default());
        known.is_some_and(|known| std::mem::replace(&mut known.drawn, self.next) != self.next)
    }

    /// Returns the version of the subtree of `id` when it is one piece that an
    /// earlier list has too.
    fn version(&self, id: WidgetId) -> Option<u64> {
        let known = self.nodes.get(id)?;
        let kept = known.whole && known.drawn <= known.visited && known.drawn < self.next;
        kept.then_some(known.drawn)
    }

    /// Notes whether the subtree of `id` can be one piece, as the next list
    /// finds it.
    fn visited(&mut self, id: WidgetId, whole: bool) {
        if let Some(entry) = self.nodes.entry(id) {
            let known = entry.or_default();
            (known.visited, known.whole) = (self.next, whole);
        }
    }
}

impl WidgetTree {
    /// Rebuilds `list` from the tree in paint order.
    ///
    /// A node contributes its cached operations, then the operations of
    /// [`Widget::paint_inside`](crate::widget::Widget::paint_inside) inside a
    /// clip to the area inside its border, then its children in the order of
    /// [`WidgetTree::paint_order`]. The
    /// children of a node that clips are wrapped in a
    /// [`PushClip`](crate::paint::DisplayItem::PushClip) carrying the area
    /// inside the node's border, in the node's paint coordinates, and a
    /// matching [`PopClip`](crate::paint::DisplayItem::PopClip), so a child
    /// that overflows its parent is cut off by the renderer before it reaches
    /// the border. A clipping node with rounded corners pushes a
    /// [`PushRoundedClip`](crate::paint::DisplayItem::PushRoundedClip)
    /// instead, whose radii are its corner radii less its border. A node that clips opens that clip before its inner
    /// operations and keeps it open for its children, and any other node
    /// closes it after them. The children a node's scroll offset moves are wrapped in a
    /// [`PushOffset`](crate::paint::DisplayItem::PushOffset) scope of minus
    /// the offset, so a renderer draws them moved by the scroll without the
    /// operations being repainted. A child that sticks to an edge of its scroll
    /// view has another such scope around it alone. A node drawn below full opacity wraps
    /// itself and its subtree in a
    /// [`PushGroup`](crate::paint::DisplayItem::PushGroup) at that opacity
    /// and a matching [`PopGroup`](crate::paint::DisplayItem::PopGroup). Inside
    /// of that, one with a filter has a
    /// [`PushFilter`](crate::paint::DisplayItem::PushFilter). One
    /// with a transform has a
    /// [`PushTransform`](crate::paint::DisplayItem::PushTransform) around that
    /// group. A hidden node, one at no opacity and one that its transform
    /// flattens to a line or a point contribute nothing, and neither does their
    /// subtree.
    ///
    /// The overlays follow the main tree, in the order they opened, each
    /// with no clip or offset around it, so they draw over everything.
    ///
    /// The list is cleared first, which keeps its allocated capacity, and
    /// [`DisplayList::finish`] runs at the end to check that the clips and
    /// offsets balance.
    ///
    /// A subtree that lies outside its clip is left out, until the lists have
    /// pieces.
    ///
    /// Once [`WidgetTree::mark_pieces`] has run, a subtree whose drawing has
    /// not changed since a list before is announced by a
    /// [`Piece`](crate::paint::DisplayItem::Piece), unless something in it can
    /// scroll, draws external content or lies outside its clip, where it has
    /// not painted yet, or its descendants draw a lot. Then the search goes on
    /// in its children.
    pub(crate) fn build_display_list(&mut self, list: &mut DisplayList) {
        list.clear();
        let mut pieces = self.pieces.take();
        let skips = pieces.is_none();
        #[cfg(not(target_arch = "wasm32"))]
        let is_cut = self.cut_window(list);
        if let Some(root) = self.root {
            self.emit(root, list, pieces.as_mut(), skips);
        }
        // Every overlay draws over the main tree, in the order they opened,
        // with no clip or offset around it.
        for overlay in &self.overlays {
            let is_here = self.nodes[overlay.root].canvas == Canvas::WINDOW;
            #[cfg(not(target_arch = "wasm32"))]
            let is_here = is_here && !self.is_lifted(overlay);
            if is_here && self.overlay_shown(overlay) {
                self.emit(overlay.root, list, pieces.as_mut(), skips);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if is_cut {
            list.pop_clip();
        }
        list.finish();
        if let Some(pieces) = &mut pieces {
            pieces.next += 1;
        }
        self.pieces = pieces;
    }

    /// Returns a rectangle around everything that `id` and its subtree draw,
    /// and around every box in it that can take the pointer, in the paint
    /// coordinates of `id`. The children of a node that clips add nothing.
    ///
    /// A scroll leaves it as it is, so only the way to the root from a node that
    /// was laid out or painted differently is found again.
    fn extent(&self, id: WidgetId) -> Rect {
        let node = &self.nodes[id];
        let known = node.extent.get();
        if !known.x0.is_nan() {
            return known;
        }
        let mut extent = node.paint_rect;
        if let Some(painted) = node.painted {
            let inner = painted.inner.intersect(painted.inside);
            for ink in [painted.bounds, inner] {
                if !ink.is_empty() {
                    extent = around(extent, ink);
                }
            }
        }
        if !node.resolved.layout.overflow.clips() {
            let watched = node.clip_retest.get().is_eligibility();
            if watched || node.scroll_offset != Point::default() {
                extent = Rect::new(
                    f32::NEG_INFINITY,
                    f32::NEG_INFINITY,
                    f32::INFINITY,
                    f32::INFINITY,
                );
            }
            let from = node.paint_shift.place;
            for &child in &node.children {
                let place = self.nodes[child].paint_shift.place;
                let stuck = self.nodes[child].stuck_by();
                let by = Point {
                    x: place.x - from.x + stuck.x,
                    y: place.y - from.y + stuck.y,
                };
                let reach = self.shown_extent(child).translated(by);
                if !self.nodes[child].resolved.layout.hidden {
                    extent = around(extent, reach);
                }
            }
        }
        node.extent.set(extent);
        extent
    }

    /// Returns the extent of `id` as it is drawn, in the same coordinates.
    pub(super) fn shown_extent(&self, id: WidgetId) -> Rect {
        self.laid_extent(id, self.extent(id))
    }

    /// Notes that the extent of `id` may differ, and with it that of the
    /// ancestors that it reaches out of.
    pub(super) fn forget_extent(&self, id: WidgetId) {
        let mut next = self.nodes.get(id);
        while let Some(node) = next
            && !node.extent.replace(UNKNOWN).x0.is_nan()
        {
            next = node.parent.and_then(|id| self.nodes.get(id));
            next = next.filter(|parent| !parent.resolved.layout.overflow.clips());
        }
    }

    /// Returns whether the clip that `id` has for `child` leaves nothing of it and
    /// its subtree.
    fn is_clipped_away(&self, id: WidgetId, child: WidgetId, sight: &mut Sight) -> bool {
        let clip = self.clip_around(child);
        match self.is_turned(id) {
            false => self.misses(child, clip, sight),
            true => self.misses_turned(id, child, clip),
        }
    }

    /// Returns whether everything of `child` and its subtree lies apart from
    /// `area`, a rectangle in the window. `sight` holds the area for the last
    /// child that asked, since most children of a node lie in the same
    /// coordinates.
    pub(super) fn misses(&self, child: WidgetId, area: Rect, sight: &mut Sight) -> bool {
        let shift = self.nodes[child].paint_shift;
        if sight.shift != Some(shift) {
            *sight = Sight {
                shift: Some(shift),
                area: self.paint_area(area, shift),
            };
        }
        let (extent, area) = (self.shown_extent(child), sight.area);
        extent.x0 > area.x1 || extent.x1 < area.x0 || extent.y0 > area.y1 || extent.y1 < area.y0
    }

    /// Returns whether no child of `id` can lie outside its clip, which saves
    /// the look at each of them. A node that clips does not know it.
    fn shows_whole(&self, id: WidgetId) -> bool {
        let node = &self.nodes[id];
        if node.resolved.layout.overflow.clips() {
            return false;
        }
        let area = self.paint_area(node.clip, node.paint_shift);
        around(area, self.extent(id)) == area
    }

    /// Returns `area` of the window in the paint coordinates that `shift` leads
    /// from, with room for the pixels that two edges share and for what the
    /// rounding of far coordinates takes away.
    fn paint_area(&self, area: Rect, shift: Shift) -> Rect {
        let back = |at: f32, place: f32, offset: f32, side: f32| {
            let at = at - offset - place;
            let far = (offset.abs() + place.abs() + at.abs()) * f32::EPSILON;
            at + side * (2.0 / self.scale + 2.0 * far)
        };
        let Shift { place, offset } = shift;
        Rect::new(
            back(area.x0, place.x, offset.x, -1.0),
            back(area.y0, place.y, offset.y, -1.0),
            back(area.x1, place.x, offset.x, 1.0),
            back(area.y1, place.y, offset.y, 1.0),
        )
    }

    /// Makes the lists from the next one on hold pieces.
    pub(crate) fn mark_pieces(&mut self) {
        self.pieces.get_or_insert_default();
    }

    /// Notes that `id` draws something else in the next list, which makes the
    /// subtrees of its ancestors differ too. An overlay is drawn on its own, so
    /// its host stays as it is.
    pub(super) fn redrawn(&mut self, id: WidgetId) {
        let mut changed = Some(id);
        while let Some(id) = changed
            && let Some(node) = self.nodes.get(id)
            && let Some(pieces) = &mut self.pieces
            && pieces.changes(id)
        {
            changed = node.parent.filter(|_| !self.is_overlay_root(id));
        }
    }

    /// Appends `id` and its subtree to `list` in paint order, as one of the
    /// `pieces` when it can be one. Returns whether the subtree can be part of
    /// a piece. There are no pieces inside of one, and none at all until
    /// [`WidgetTree::mark_pieces`] runs. With `skips`, the parts of the subtree
    /// that lie outside their clip are left out, which a piece cannot do,
    /// because it stays the same while it scrolls.
    pub(super) fn emit(
        &self,
        id: WidgetId,
        list: &mut DisplayList,
        pieces: Option<&mut Pieces>,
        skips: bool,
    ) -> bool {
        let Some(pieces) = pieces else {
            return self.emit_subtree(id, list, None, skips);
        };
        if let Some(version) = pieces.version(id) {
            let place = list.start_piece(id, version);
            self.emit_subtree(id, list, None, skips);
            list.end_piece(place);
            return true;
        }
        let own = self
            .nodes
            .get(id)
            .map_or(0, |node| node.ops.len() + node.inner_ops.len());
        let most = list.len() + own + JOINED;
        let whole = self.emit_subtree(id, list, Some(pieces), skips) && list.len() <= most;
        pieces.visited(id, whole);
        whole
    }

    /// Appends `id` and its subtree to `list` in paint order, and returns
    /// whether all of it can be one piece.
    fn emit_subtree(
        &self,
        id: WidgetId,
        list: &mut DisplayList,
        mut pieces: Option<&mut Pieces>,
        skips: bool,
    ) -> bool {
        let Some(style) = self.style(id) else {
            return true;
        };
        if style.layout.hidden {
            return true;
        }
        let clips = style.layout.overflow.clips();
        let node = self.nodes.get(id).expect("the id is a live node");
        if node.opacity <= 0.0 {
            return true;
        }
        let external =
            |ops: &[PaintOp]| ops.iter().any(|op| matches!(op, PaintOp::External { .. }));
        let mut whole = pieces.is_none()
            || (style.layout.overflow != Overflow::Scroll
                && node.scroll_offset == Point::default()
                && !node.clip.is_empty()
                && !external(&node.ops)
                && !external(&node.inner_ops));
        let turned = self.turned(id).filter(|by| *by != Affine::IDENTITY);
        if let Some(by) = turned {
            if by.inverse().is_none() {
                return true;
            }
            whole = false;
            pieces = None;
            list.push_transform(by);
        }
        let grouped = node.opacity < 1.0;
        if grouped {
            list.push_group(node.opacity);
        }
        let backdrop = match self.backdrops.is_empty() {
            true => None,
            false => self.backdrops.get(id),
        };
        if let Some(backdrop) = backdrop {
            whole = false;
            pieces = None;
            list.push_rounded_clip(backdrop.rect, backdrop.radii);
            list.push_backdrop(backdrop.filter);
            list.pop_clip();
        }
        let filter = match self.filters.is_empty() {
            true => None,
            false => self.filters.get(id),
        };
        if let Some(filter) = filter {
            whole = false;
            pieces = None;
            list.push_filter(*filter);
        }

        list.extend_ops(&node.ops);
        if clips {
            let inside = self.inside_border(id);
            if node.clip_radii == Corners::ZERO {
                list.push_clip(inside);
            } else {
                list.push_rounded_clip(inside, node.clip_radii);
            }
            if !node.inner_ops.is_empty() {
                let own = node.with_widget(|widget| widget.paint_inside_clip(inside));
                if own != inside {
                    list.push_clip(own);
                }
                list.extend_ops(&node.inner_ops);
                if own != inside {
                    list.pop_clip();
                }
            }
        } else if !node.inner_ops.is_empty() {
            let inside = self.inside_border(id);
            list.push_clip(node.with_widget(|widget| widget.paint_inside_clip(inside)));
            list.extend_ops(&node.inner_ops);
            list.pop_clip();
        }
        if node.children.is_empty() {
            if clips {
                list.pop_clip();
            }
            if filter.is_some() {
                list.pop_filter();
            }
            if grouped {
                list.pop_group();
            }
            if turned.is_some() {
                list.pop_transform();
            }
            return whole;
        }
        // The runs of children the scroll offset moves share one offset
        // scope, and an absolutely positioned child between them is emitted
        // outside it, because the scroll does not move it.
        let scroll = node.scroll_offset;
        let offset = Point {
            x: -scroll.x,
            y: -scroll.y,
        };
        let mut offset_open = false;
        let mut sight = Sight::default();
        let skips_children = skips && !self.shows_whole(id);
        for child in self.paint_order(node) {
            let Some(child_style) = self.style(child) else {
                continue;
            };
            if child_style.layout.hidden
                || (skips_children && self.is_clipped_away(id, child, &mut sight))
            {
                continue;
            }
            let flowing = child_style.layout.position == Position::Relative;
            if offset != Point::default() {
                if flowing && !offset_open {
                    list.push_scroll(id, offset);
                    offset_open = true;
                } else if !flowing && offset_open {
                    list.pop_offset();
                    offset_open = false;
                }
            }
            let place = self.nodes[child].paint_shift.place;
            let place = Point {
                x: place.x - node.paint_shift.place.x,
                y: place.y - node.paint_shift.place.y,
            };
            let stuck = self.nodes[child].stuck_by();
            let (placed, sticks) = (place != Point::default(), stuck != Point::default());
            if placed {
                list.push_place(place);
            }
            if sticks {
                list.push_offset(stuck);
            }
            whole &= self.emit(child, list, pieces.as_deref_mut(), skips);
            if sticks {
                list.pop_offset();
            }
            if placed {
                list.pop_place();
            }
        }
        if offset_open {
            list.pop_offset();
        }
        if clips {
            list.pop_clip();
        }
        if filter.is_some() {
            list.pop_filter();
        }
        if grouped {
            list.pop_group();
        }
        if turned.is_some() {
            list.pop_transform();
        }
        whole
    }
}

#[cfg(test)]
#[path = "display_list_pass_tests.rs"]
mod tests;
