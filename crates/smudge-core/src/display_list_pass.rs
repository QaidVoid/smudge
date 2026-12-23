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

use crate::geometry::{Corners, Point};
use crate::paint::DisplayList;
use crate::style::Position;

use super::{WidgetId, WidgetTree};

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
    pub(crate) fn build_display_list(&self, list: &mut DisplayList) {
        list.clear();
        if let Some(root) = self.root {
            self.emit(root, list);
        }
        // Every overlay draws over the main tree, in the order they opened,
        // with no clip or offset around it.
        for overlay in &self.overlays {
            if self.overlay_shown(overlay) {
                self.emit(overlay.root, list);
            }
        }
        list.finish();
    }

    /// Appends `id` and its subtree to `list` in paint order.
    fn emit(&self, id: WidgetId, list: &mut DisplayList) {
        let Some(style) = self.style(id) else {
            return;
        };
        if style.layout.hidden {
            return;
        }
        let clips = style.layout.overflow.clips();
        let node = self.nodes.get(id).expect("the id is a live node");
        if node.opacity <= 0.0 {
            return;
        }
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
                self.emit(child, list);
            } else {
                list.push_place(place);
                self.emit(child, list);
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
    }
}
