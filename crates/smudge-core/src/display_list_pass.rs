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

use crate::geometry::{Corners, Point};
use crate::paint::{DisplayList, PaintOp};
use crate::style::{Overflow, Position};

use super::picture::Canvas;
use super::{WidgetId, WidgetTree};

/// The most items that the descendants of a node add to one piece. The rows of
/// a long list therefore stay pieces of their own while the list rests, and
/// are not made again when it moves on.
const JOINED: usize = 32;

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
    /// clip to the area inside its border, then its children in order. The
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
    /// operations being repainted. A node drawn below full opacity wraps
    /// itself and its subtree in a
    /// [`PushGroup`](crate::paint::DisplayItem::PushGroup) at that opacity
    /// and a matching [`PopGroup`](crate::paint::DisplayItem::PopGroup). A
    /// hidden node, and a node at no opacity, contribute nothing, and
    /// neither does their subtree.
    ///
    /// The overlays follow the main tree, in the order they opened, each
    /// with no clip or offset around it, so they draw over everything.
    ///
    /// The list is cleared first, which keeps its allocated capacity, and
    /// [`DisplayList::finish`] runs at the end to check that the clips and
    /// offsets balance.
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
        if let Some(root) = self.root {
            self.emit(root, list, pieces.as_mut());
        }
        // Every overlay draws over the main tree, in the order they opened,
        // with no clip or offset around it.
        for overlay in &self.overlays {
            let is_here = self.nodes[overlay.root].canvas == Canvas::WINDOW;
            #[cfg(not(target_arch = "wasm32"))]
            let is_here = is_here && !self.is_lifted(overlay);
            if is_here && self.overlay_shown(overlay) {
                self.emit(overlay.root, list, pieces.as_mut());
            }
        }
        list.finish();
        if let Some(pieces) = &mut pieces {
            pieces.next += 1;
        }
        self.pieces = pieces;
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
    /// [`WidgetTree::mark_pieces`] runs.
    pub(super) fn emit(
        &self,
        id: WidgetId,
        list: &mut DisplayList,
        pieces: Option<&mut Pieces>,
    ) -> bool {
        let Some(pieces) = pieces else {
            return self.emit_subtree(id, list, None);
        };
        if let Some(version) = pieces.version(id) {
            let place = list.start_piece(id, version);
            self.emit_subtree(id, list, None);
            list.end_piece(place);
            return true;
        }
        let own = self
            .nodes
            .get(id)
            .map_or(0, |node| node.ops.len() + node.inner_ops.len());
        let most = list.len() + own + JOINED;
        let whole = self.emit_subtree(id, list, Some(pieces)) && list.len() <= most;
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
        let grouped = node.opacity < 1.0;
        if grouped {
            list.push_group(node.opacity);
        }

        list.extend_ops(&node.ops);
        if clips {
            let inside = self.inside_border(id);
            if node.clip_radii == Corners::ZERO {
                list.push_clip(inside);
            } else {
                list.push_rounded_clip(inside, node.clip_radii);
            }
            list.extend_ops(&node.inner_ops);
        } else if !node.inner_ops.is_empty() {
            list.push_clip(self.inside_border(id));
            list.extend_ops(&node.inner_ops);
            list.pop_clip();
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
        for &child in &node.children {
            let Some(child_style) = self.style(child) else {
                continue;
            };
            if child_style.layout.hidden {
                continue;
            }
            let flowing = child_style.layout.position == Position::Relative;
            if offset != Point::default() {
                if flowing && !offset_open {
                    list.push_offset(offset);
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
            if place == Point::default() {
                whole &= self.emit(child, list, pieces.as_deref_mut());
            } else {
                list.push_place(place);
                whole &= self.emit(child, list, pieces.as_deref_mut());
                list.pop_place();
            }
        }
        if offset_open {
            list.pop_offset();
        }
        if clips {
            list.pop_clip();
        }
        if grouped {
            list.pop_group();
        }
        whole
    }
}
