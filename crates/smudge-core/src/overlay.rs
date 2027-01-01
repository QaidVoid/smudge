//! Overlays: subtrees laid out, painted and hit tested over the whole
//! window, outside every clip of the node that opened them.
//!
//! An overlay's top node has its host, the node that opened it, as its
//! parent, so keys bubble to the host and its owner hangs under the host's,
//! but the host does not list it among its children. Layout, the display
//! list, hit testing and the accessibility tree reach it through
//! [`WidgetTree::overlays`] instead, after the main tree.

use crate::geometry::{Point, Rect, Size};
use crate::input::{Key, KeyEvent, PointerKind};
use crate::reactive::{RwSignal, prelude::*};
use crate::style::{Edges, Length, WritingDirection};
use crate::widget::Widget;
use crate::window::KeyboardMove;

#[cfg(not(target_arch = "wasm32"))]
use super::beside::Leaving;
use super::layout::{CONTENT_SIZED, Place};
use super::picture::Canvas;
use super::{FocusPoint, WidgetId, WidgetTree};

/// Where an overlay goes, relative to the node it belongs to.
///
/// Each placement flips to the other side when the window has no room for
/// the overlay on the first and does on the other, and then shifts the
/// overlay along as little as it takes to keep it inside the window. What the
/// system's bars and the on-screen keyboard cover, as
/// [`window::safe_area`](crate::window::safe_area) and
/// [`window::keyboard_inset`](crate::window::keyboard_inset) tell, counts as
/// outside the window for every placement but [`Cover`](Self::Cover).
///
/// An overlay is as tall as its content, but one whose top node is a scroll
/// view is never taller than the room it has. That is the room beside the node,
/// on the side with more of it, for the placements above and below, and the
/// whole window for the others. When neither side has 120 logical pixels, an
/// overlay that does not fit there has the whole window too, and may cover the
/// node. A [`max_height`](crate::element::Element::max_height) in percent on any
/// top node is a share of the same room, and one that cuts the overlay sends it
/// to the side with more room.
///
/// An overlay that shows beside the window, as
/// [`Element::overlay`](crate::element::Element::overlay) describes, has the
/// monitor in the place of the window for all of this.
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Placement {
    /// Below the node, with the inline start edges aligned, as a dropdown
    /// opens.
    Below,
    /// Above the node, with the inline start edges aligned.
    Above,
    /// Below the node, its end edge on the node's end edge, as a menu at
    /// the end of a toolbar opens. The end edge is the right one in a
    /// left-to-right node and the left one in a right-to-left node.
    BelowEnd,
    /// Above the node, its end edge on the node's end edge.
    AboveEnd,
    /// Toward inline end from the node, both top edges aligned, as a submenu
    /// opens. A popup that opens this way from a node of another popup closes
    /// when the node has scrolled out of sight.
    After,
    /// With its top left corner at this point, relative to the top left of
    /// the node's rectangle, as a context menu opens at the pointer. It
    /// opens up and to the left of the point where the window has no room
    /// below and to the right.
    At(Point),
    /// Over the whole window, its top node laid out at the window's size,
    /// as a dialog's backdrop is.
    Cover,
    /// In the window's bottom right corner, as toasts are by default. Give
    /// the top node a margin to keep it off the edges.
    BottomRight,
    /// In the window's bottom left corner, as [`Placement::BottomRight`] is
    /// in the right one.
    BottomLeft,
    /// In the window's top right corner, as [`Placement::BottomRight`] is
    /// in the bottom one.
    TopRight,
    /// In the window's top left corner, as [`Placement::BottomRight`] is in
    /// the bottom right one.
    TopLeft,
    /// At a point in window coordinates, keeping at least 32 logical
    /// pixels, or the overlay's full size if smaller, visible on each axis.
    Window(Point),
    /// Along the bottom of the window, as a menu opens on a phone. A press
    /// anywhere else closes the overlay and does nothing more.
    /// [`Element::sheet_when_narrow`](crate::element::Element::sheet_when_narrow)
    /// chooses this placement by the width of the window, and makes the overlay
    /// as wide as the window. Without it the overlay is as wide as its content.
    Sheet,
    /// Below this rectangle, relative to the top left of the node's
    /// rectangle, with the inline start edges aligned, as
    /// [`Placement::Below`] places it under the whole node. A tooltip
    /// anchored at one word of a paragraph uses it.
    BelowRect(Rect),
}

/// Which layer an overlay draws in, and so what it draws above and below.
///
/// From the bottom: the app's tree, floating panels, popups, then tooltips,
/// then each open dialog in the order it opened, each with its own floating
/// panels, popups and tooltips above it, then the toasts. A floating panel,
/// popup or tooltip joins the stack of its enclosing dialog or toast. A
/// toast's overlays are placed and drawn above the toast. Within one layer,
/// the overlay opened last draws on top.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Layer {
    /// A nonmodal panel. Pressing it raises it above the other floating
    /// panels in the same stack. Escape does not dismiss it.
    Floating,
    /// A popup, a menu or a dropdown's list.
    #[default]
    Popup,
    /// A tooltip.
    Tooltip,
    /// A dialog.
    Dialog,
    /// A toast.
    Toast,
}

impl Placement {
    /// Returns whether the overlay hangs off the node's rectangle, so a
    /// press on the node itself is not a press outside the overlay.
    fn anchored_to_node(self) -> bool {
        !matches!(
            self,
            Placement::At(_)
                | Placement::Cover
                | Placement::BottomRight
                | Placement::BottomLeft
                | Placement::TopRight
                | Placement::TopLeft
                | Placement::Window(_)
        )
    }

    /// Returns the rectangle that an overlay placed this way goes beside, where
    /// `host` is that of its node, and whether it can go to the left and above of
    /// it instead. Returns `None` for a place in the window.
    pub(super) fn anchor(self, host: Rect) -> Option<(Rect, [bool; 2])> {
        let corner = host.origin();
        Some(match self {
            Placement::Below | Placement::Above | Placement::BelowEnd | Placement::AboveEnd => {
                (host, [false, true])
            }
            Placement::BelowRect(rect) => (rect.translated(corner), [false, true]),
            Placement::After => (host, [true, false]),
            Placement::At(at) => {
                let (x, y) = (corner.x + at.x, corner.y + at.y);
                (Rect::new(x, y, x, y), [true, true])
            }
            _ => return None,
        })
    }

    /// Returns the height that an overlay placed this way against `anchor` has
    /// inside a window of the height `window`.
    fn room(self, anchor: Rect, window: f32) -> f32 {
        let (top, bottom) = match self {
            Placement::Below | Placement::Above | Placement::BelowEnd | Placement::AboveEnd => {
                (anchor.y0, anchor.y1)
            }
            Placement::BelowRect(rect) => (anchor.y0 + rect.y0, anchor.y0 + rect.y1),
            _ => return window,
        };
        let beside = top.max(window - bottom).min(window);
        if beside < LEAST_ROOM { window } else { beside }
    }

    /// Returns how an overlay that does not fit beside `anchor` goes to the
    /// side with more room in a window of the height `window`, and the
    /// rectangle it goes beside.
    fn roomier(self, anchor: Rect, window: f32) -> (Placement, Rect) {
        let (below, above, anchor) = match self {
            Placement::Below | Placement::Above => (Placement::Below, Placement::Above, anchor),
            Placement::BelowEnd | Placement::AboveEnd => {
                (Placement::BelowEnd, Placement::AboveEnd, anchor)
            }
            Placement::BelowRect(rect) => (
                Placement::Below,
                Placement::Above,
                rect.translated(anchor.origin()),
            ),
            _ => return (self, anchor),
        };
        let (over, under) = (anchor.y0, window - anchor.y1);
        let goes_above = over > under || (over == under && self == above);
        (if goes_above { above } else { below }, anchor)
    }

    /// Returns the top left corner of an overlay of `size` placed this way
    /// against `anchor`, the node's rectangle in window coordinates, inside a
    /// window of `viewport`, where `direction` is the node's writing
    /// direction.
    pub(crate) fn place(
        self,
        anchor: Rect,
        size: Size,
        viewport: Size,
        direction: WritingDirection,
    ) -> Point {
        let (width, height) = (size.width, size.height);
        let across = (anchor.x0, anchor.x1);
        let below = |after| beside((anchor.y0, anchor.y1), height, viewport.height, after);
        let is_mirrored = direction == WritingDirection::RightToLeft;
        let (x, y) = match self {
            Placement::BelowRect(rect) => {
                let rect = Rect::new(
                    anchor.x0 + rect.x0,
                    anchor.y0 + rect.y0,
                    anchor.x0 + rect.x1,
                    anchor.y0 + rect.y1,
                );
                return Placement::Below.place(rect, size, viewport, direction);
            }
            Placement::Below => (aligned(across, width, is_mirrored), below(true)),
            Placement::Above => (aligned(across, width, is_mirrored), below(false)),
            Placement::BelowEnd => (aligned(across, width, !is_mirrored), below(true)),
            Placement::AboveEnd => (aligned(across, width, !is_mirrored), below(false)),
            Placement::After => {
                let x = beside(across, width, viewport.width, !is_mirrored);
                (x, anchor.y0)
            }
            Placement::Window(at) => {
                return Point {
                    x: keep_visible(at.x, width, viewport.width),
                    y: keep_visible(at.y, height, viewport.height),
                };
            }
            Placement::Cover => (0.0, 0.0),
            Placement::BottomRight => (viewport.width - width, viewport.height - height),
            Placement::BottomLeft | Placement::Sheet => (0.0, viewport.height - height),
            Placement::TopRight => (viewport.width - width, 0.0),
            Placement::TopLeft => (0.0, 0.0),
            Placement::At(at) => {
                let (px, py) = (anchor.x0 + at.x, anchor.y0 + at.y);
                let x = beside((px, px), width, viewport.width, true);
                let y = beside((py, py), height, viewport.height, true);
                (x, y)
            }
        };
        Point {
            x: x.min(viewport.width - width).max(0.0),
            y: y.min(viewport.height - height).max(0.0),
        }
    }
}

/// Returns where something of `length` starts next to an anchor that spans
/// `start` to `end`, after it or before it. It goes to the other side when only
/// that one has the room.
pub(crate) fn beside((start, end): (f32, f32), length: f32, room: f32, after: bool) -> f32 {
    let before = start - length;
    let fits_after = end + length <= room;
    let fits_before = before >= 0.0;
    let goes_after = if after {
        fits_after || !fits_before
    } else {
        !fits_before && fits_after
    };
    if goes_after { end } else { before }
}

/// Returns where something of `length` starts whose start, or with `at_end`
/// whose end, is that of an anchor from `start` to `end`.
pub(crate) fn aligned((start, end): (f32, f32), length: f32, at_end: bool) -> f32 {
    if at_end { end - length } else { start }
}

/// How an overlay opens: where it goes, what keeps it open, and whether the
/// pointer passes through it.
#[derive(Clone)]
pub(crate) struct Opening {
    /// Where it goes relative to its host.
    pub(crate) placement: Placement,
    /// The signal that keeps it open.
    pub(crate) open: RwSignal<bool>,
    /// Whether the pointer passes through it to what lies under it.
    pub(crate) passes_pointer: bool,
    /// Whether it marks the rectangle it hangs under, as
    /// [`Element::touch_handle`](crate::element::Element::touch_handle) says.
    pub(crate) marks: bool,
    /// The layer it draws in.
    pub(crate) layer: Layer,
}

/// How much of what hangs under a mark stays inside the window at its bottom,
/// so a finger can still take hold of it, in logical pixels.
pub(super) const MARK_ROOM: f32 = 24.0;

/// The least room beside a node that an overlay shrinks into, about three
/// rows of a list, in logical pixels.
const LEAST_ROOM: f32 = 120.0;

/// Where an overlay sorts, as [`Overlay::order`] describes.
type OverlayOrder = (u64, u8, u64, u64);

/// An overlay the tree shows.
pub(crate) struct Overlay {
    /// The overlay's top node, whose parent is its host.
    pub(crate) root: WidgetId,
    /// Where it goes relative to its host.
    pub(crate) placement: Placement,
    /// The signal that keeps it open, which Escape and a press outside it
    /// set to `false`.
    pub(crate) open: RwSignal<bool>,
    /// The top left corner it was last placed at, in window coordinates.
    pub(crate) origin: Point,
    /// The height it has without its margin, in whole pixels, once it was
    /// placed.
    pub(crate) room: Option<f32>,
    /// Whether it shows beside the window.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) leaving: Leaving,
    /// Whether the pointer passes through it to what lies under it, as it
    /// does through a tooltip.
    pub(crate) passes_pointer: bool,
    /// Whether it marks the rectangle it hangs under.
    pub(crate) marks: bool,
    /// The layer it draws in.
    pub(crate) layer: Layer,
    /// Where it sorts among the overlays: the dialog it belongs to, by the
    /// order the dialogs opened, zero for the app's tree and the most for a
    /// toast, then its rank in that dialog's layers, then the order it
    /// opened in. One that marks a rectangle has the order of the overlay its
    /// host lies in, and then its own, which is zero for all others.
    pub(crate) order: OverlayOrder,
    /// When it last opened, in the count that also orders the handlers of
    /// the back action. A handler inside it is newer than it.
    pub(crate) opened: u64,
    /// The node that held the focus when the focus last moved into the
    /// overlay from outside it, where the focus goes back when the node
    /// inside that holds it is removed.
    pub(crate) entered_from: Option<FocusPoint>,
}

impl Overlay {
    /// Returns the rectangle of its host that it marks, if it does.
    pub(super) fn mark(&self) -> Option<Rect> {
        match self.placement {
            Placement::BelowRect(rect) if self.marks => Some(rect),
            _ => None,
        }
    }

    /// Returns whether Escape can close it.
    pub(crate) fn dismissible(&self) -> bool {
        matches!(self.layer, Layer::Popup | Layer::Tooltip | Layer::Dialog)
    }

    /// Returns whether a press outside it or the window losing the input
    /// focus closes it: a popup or a tooltip does, while a dialog, which
    /// often holds work in progress, and a toast stay.
    pub(crate) fn transient(&self) -> bool {
        matches!(self.layer, Layer::Popup | Layer::Tooltip)
    }
}

impl WidgetTree {
    /// Returns whether `id` is the top node of an overlay.
    pub(crate) fn is_overlay_root(&self, id: WidgetId) -> bool {
        self.overlays.iter().any(|overlay| overlay.root == id)
    }

    /// Returns the parent of `id` as the pointer sees it: none for the top
    /// node of an overlay, whose host lies under it in the window but not
    /// under it on the screen.
    pub(crate) fn pointer_parent(&self, id: WidgetId) -> Option<WidgetId> {
        if self.is_overlay_root(id) {
            None
        } else {
            self.nodes.get(id)?.parent
        }
    }

    /// Returns the host of the overlay whose top node is `root`, when it marks
    /// a rectangle of that host.
    pub(super) fn marked_host(&self, root: WidgetId) -> Option<WidgetId> {
        self.overlays
            .iter()
            .find(|overlay| overlay.root == root && overlay.mark().is_some())?;
        self.nodes.get(root)?.parent
    }

    /// Returns whether the overlay `overlay` shows: its host and every
    /// ancestor of the host are live and neither hidden nor fading out, and
    /// the rectangle it marks, if any, is not scrolled out of sight. A rounded
    /// rectangle at the edge still counts as in sight.
    pub(crate) fn overlay_shown(&self, overlay: &Overlay) -> bool {
        if let Some(mark) = overlay.mark()
            && let Some(host) = self.marked_host(overlay.root)
        {
            let origin = self.nodes[host].rect.origin();
            let Point { x, y } = self.window_point(
                host,
                Point {
                    x: origin.x + mark.x0,
                    y: origin.y + (mark.y0 + mark.y1) * 0.5,
                },
            );
            let clip = self.window_clip(host).unwrap_or_default();
            if x < clip.x0 - 1.0 || x > clip.x1 + 1.0 || y < clip.y0 || y > clip.y1 {
                return false;
            }
        }
        let mut next = self.nodes.get(overlay.root).and_then(|node| node.parent);
        while let Some(id) = next {
            let Some(node) = self.nodes.get(id) else {
                return false;
            };
            if node.withdrawn() {
                return false;
            }
            next = node.parent;
        }
        true
    }

    /// Returns the deepest node `position` hits, trying the overlays first,
    /// the topmost first, then the main tree. A point inside an overlay's
    /// rectangle stays there even where nothing in the overlay is hit, so the
    /// main tree under it hears nothing. A toast overlay holds only the
    /// points its toasts cover: its own rectangle, which spans the gaps
    /// between them and the room beside a narrow one, lets the rest through.
    pub(crate) fn hit_any(&self, position: Point, disabled: bool) -> Option<WidgetId> {
        self.hit_any_with_clip::<false, false>(position, disabled, None, None)
    }

    pub(super) fn hit_any_with_clip<const PROJECTED: bool, const PENDING: bool>(
        &self,
        position: Point,
        disabled: bool,
        eligibility: Option<super::interaction::EligibilityClipQuery<'_>>,
        settled_clips: Option<super::interaction::SettledClipQuery<'_>>,
    ) -> Option<WidgetId> {
        for overlay in self.overlays.iter().rev() {
            if !self.pointer_reaches(self.nodes[overlay.root].canvas) {
                continue;
            }
            let fading = self
                .nodes
                .get(overlay.root)
                .is_none_or(|node| node.withdrawn());
            if overlay.passes_pointer
                || (overlay.marks && !self.touch.by_finger())
                || fading
                || !self.overlay_shown(overlay)
            {
                continue;
            }
            if overlay.layer == Layer::Toast {
                if let Some(hit) = self
                    .hit::<PROJECTED, PENDING, true>(
                        overlay.root,
                        position,
                        disabled,
                        eligibility,
                        settled_clips,
                    )
                    .filter(|&hit| hit != overlay.root)
                {
                    return Some(hit);
                }
                continue;
            }
            if let Some(hit) = self.hit::<PROJECTED, PENDING, true>(
                overlay.root,
                position,
                disabled,
                eligibility,
                settled_clips,
            ) {
                return Some(hit);
            }
            if overlay.placement == Placement::Sheet || self.rect_holds(overlay.root, position) {
                return None;
            }
        }
        let root = self.root.filter(|_| self.pointer_reaches(Canvas::WINDOW));
        root.and_then(|root| {
            self.hit::<PROJECTED, PENDING, true>(
                root,
                position,
                disabled,
                eligibility,
                settled_clips,
            )
        })
    }

    /// Places every overlay against its host, and lays out the subtree of
    /// each one whose place changed, or of every one with `all`. Returns
    /// whether any rectangle or clip changed.
    pub(crate) fn place_overlays(&mut self, all: bool) -> bool {
        let Some(viewport) = self.viewport else {
            return false;
        };
        let window = Rect::new(0.0, 0.0, viewport.width, viewport.height);
        let mut changed = false;
        for at in 0..self.overlays.len() {
            let (root, placement) = (self.overlays[at].root, self.overlays[at].placement);
            let Some(host) = self.nodes.get(root).and_then(|node| node.parent) else {
                continue;
            };
            let (anchor, direction) = self
                .nodes
                .get(host)
                .map(|node| (self.window_rect(host, node.rect), node.resolved_direction))
                .unwrap_or_default();
            if self.lost_its_opener(&self.overlays[at]) {
                let open = self.overlays[at].open.clone();
                if open.read(|open| *open) {
                    open.set(false);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(moved) = self.place_beside(at, anchor, direction, all) {
                changed |= moved;
                continue;
            }
            let free = self.uncovered(window);
            let is_cut = self.fit_overlay(at, anchor, free, all);
            // The layout root's location already holds its margin, so the
            // overlay is placed as its margin box.
            let size = self.margin_box(root);
            let origin = match placement {
                Placement::Cover => Point::default(),
                placement => {
                    let start = free.origin();
                    let placement = match placement {
                        Placement::Window(at) => Placement::Window(Point {
                            x: at.x - start.x,
                            y: at.y - start.y,
                        }),
                        placement => placement,
                    };
                    let anchor = anchor.translated(Point {
                        x: -start.x,
                        y: -start.y,
                    });
                    let room = Size {
                        width: free.width(),
                        height: free.height(),
                    };
                    let at = match self.overlays[at].mark() {
                        Some(mark) => {
                            let line = mark.translated(anchor.origin());
                            let lowest = if (line.y0 + line.y1) * 0.5 < room.height {
                                room.height - MARK_ROOM
                            } else {
                                f32::INFINITY
                            };
                            Point {
                                x: line.x0,
                                y: line.y1.min(lowest),
                            }
                        }
                        None if is_cut => {
                            let (placement, anchor) = placement.roomier(anchor, room.height);
                            placement.place(anchor, size, room, direction)
                        }
                        None => placement.place(anchor, size, room, direction),
                    };
                    Point {
                        x: at.x + start.x,
                        y: at.y + start.y,
                    }
                }
            };
            if !all && origin == self.overlays[at].origin {
                continue;
            }
            self.overlays[at].origin = origin;
            let hidden = !self.overlay_shown(&self.overlays[at]);
            changed |= self.update_overlay(root, origin, window, hidden);
        }
        changed
    }

    /// Returns the size of the overlay `root` with its margin.
    pub(super) fn margin_box(&self, root: WidgetId) -> Size {
        let layout = &self.nodes[root].layout;
        Size {
            width: finite_length(layout.size.width + layout.margin.left + layout.margin.right),
            height: finite_length(layout.size.height + layout.margin.top + layout.margin.bottom),
        }
    }

    /// Returns whether `overlay` is a popup beside a node of another popup, and
    /// that node has scrolled out of sight.
    pub(super) fn lost_its_opener(&self, overlay: &Overlay) -> bool {
        let Some(host) = self.nodes.get(overlay.root).and_then(|node| node.parent) else {
            return false;
        };
        let node = &self.nodes[host];
        if overlay.placement != Placement::After
            || overlay.layer != Layer::Popup
            || node.rect.is_empty()
            || !self.shown_rect(host, node.rect).is_empty()
        {
            return false;
        }
        let top = std::iter::successors(Some(host), |&id| self.pointer_parent(id)).last();
        self.overlays
            .iter()
            .any(|overlay| Some(overlay.root) == top && overlay.layer == Layer::Popup)
    }

    /// Returns the height that the room of the overlay with the top node `id`
    /// leaves it: all of it for a scroll view, and the share that a limit in
    /// percent names. Another node, and an overlay that has no room yet, has no
    /// such limit.
    fn room_limit(&self, id: WidgetId) -> Option<f32> {
        let overlay = self.overlays.iter().find(|overlay| overlay.root == id)?;
        let room = overlay.room?;
        let node = &self.nodes[id];
        let share = match node.resolved.layout.max_height {
            Length::Percent(share) if share.is_finite() => Some(room * share / 100.0),
            _ => None,
        };
        let scrolls =
            node.widget.scroll_range_child_limit().is_some() && node.widget.scroll_axes().1;
        match share {
            Some(share) if scrolls => Some(share.min(room)),
            None if scrolls => Some(room),
            share => share,
        }
    }

    /// Returns the upper bound of the height of `id` that comes from the room
    /// of its overlay and from its own limit in pixels, if the room bounds it.
    pub(super) fn overlay_max_height(&self, id: WidgetId) -> Option<f32> {
        let limit = self.room_limit(id)?;
        Some(match self.nodes[id].resolved.layout.max_height {
            Length::Px(own) if own.is_finite() => own.min(limit),
            _ => limit,
        })
    }

    /// Gives the overlay at `at` the room it has beside `anchor` in `free`, and
    /// returns whether that cuts it. Lays the overlay out again where the room
    /// changes its height, during a layout pass (`now`), or asks for a pass. A
    /// focused node inside it that shows stays in view.
    pub(super) fn fit_overlay(&mut self, at: usize, anchor: Rect, free: Rect, now: bool) -> bool {
        let overlay = &self.overlays[at];
        if overlay.placement == Placement::Cover {
            return false;
        }
        let root = overlay.root;
        let room = self.overlay_room(at, anchor, free);
        let is_cut = |tree: &WidgetTree| {
            let height = tree.nodes[root].layout.size.height;
            tree.room_limit(root)
                .is_some_and(|limit| height + 1.0 > limit)
        };
        let was_cut = is_cut(self);
        self.overlays[at].room = Some(room);
        let Some(limit) = self.overlay_max_height(root) else {
            return false;
        };
        let engine = self.nodes[root].taffy;
        let limited = taffy::LengthPercentageAuto::length(limit);
        if self.engine_style(engine).max_size.height == limited {
            return was_cut;
        }
        let mut style = self.engine_style(engine).clone();
        style.max_size.height = limited;
        self.set_engine_style(engine, style);
        if !was_cut && self.nodes[root].layout.size.height <= limit {
            return is_cut(self);
        }
        if self.focused().is_some_and(|id| {
            let node = &self.nodes[id];
            self.is_within(id, root)
                && !self.shown_rect(id, node.rect).is_empty()
                && !self.is_scrolled_by_touch(id)
        }) && !self.measured_reveal_pending()
        {
            self.reveal_focus = true;
            self.reveal_pending = true;
        }
        if now {
            self.run_engine(root, CONTENT_SIZED);
            self.round_child(root, Place::default());
        } else {
            self.layout_dirty = true;
        }
        is_cut(self)
    }

    /// Returns the height without its margin that the overlay at `at` can have
    /// beside `anchor` in `free`.
    pub(super) fn overlay_room(&self, at: usize, anchor: Rect, free: Rect) -> f32 {
        let overlay = &self.overlays[at];
        let margin = &self.nodes[overlay.root].layout.margin;
        let anchor = anchor.translated(Point {
            x: -free.x0,
            y: -free.y0,
        });
        let room = overlay.placement.room(anchor, free.height()) - margin.top - margin.bottom;
        room.floor().max(0.0)
    }

    /// Returns the part of `area` that no bar of the system and no keyboard
    /// covers, or all of it when nothing would be left.
    pub(crate) fn uncovered(&self, area: Rect) -> Rect {
        let Some(viewport) = self.viewport else {
            return area;
        };
        let covered = self.covered;
        let mut free = area;
        if covered.left > 0.0 {
            free.x0 = free.x0.max(covered.left);
        }
        if covered.top > 0.0 {
            free.y0 = free.y0.max(covered.top);
        }
        if covered.right > 0.0 {
            free.x1 = free.x1.min(viewport.width - covered.right);
        }
        if covered.bottom > 0.0 {
            free.y1 = free.y1.min(viewport.height - covered.bottom);
        }
        if free.is_empty() { area } else { free }
    }

    /// Takes what the system covers at each edge of the window, and moves the
    /// overlays out of its way. A keyboard that comes scrolls the focused node
    /// into view again, and one that grows does while a part of it shows. A
    /// finger that scrolls the node goes before both.
    pub(crate) fn set_covered(&mut self, covered: Edges<f32>, keyboard: KeyboardMove) {
        let reveals = match keyboard {
            KeyboardMove::Rests => false,
            KeyboardMove::Comes => true,
            KeyboardMove::Grows => self.focused().is_some_and(|id| {
                let node = &self.nodes[id];
                let shown = self.shown_rect(id, node.rect);
                let window = self.viewport.unwrap_or_default();
                let window = Rect::new(0.0, 0.0, window.width, window.height);
                !shown.intersect(self.uncovered(window)).is_empty()
            }),
        };
        self.covered = covered;
        self.move_overlays();
        if reveals
            && !self.measured_reveal_pending()
            && self
                .focused()
                .is_some_and(|id| !self.is_scrolled_by_touch(id))
        {
            self.reveal_focus = true;
            self.reveal_pending = true;
        }
    }

    /// Places the overlay whose top node is `root`, which is open, by `placement`
    /// from now on, and moves it at once when that changes where it goes. When the
    /// window system closed its surface meanwhile, it gets another one.
    pub(crate) fn set_overlay_placement(&mut self, root: WidgetId, placement: Placement) {
        #[cfg(not(target_arch = "wasm32"))]
        self.reopen_picture(root);
        let Some(overlay) = self
            .overlays
            .iter_mut()
            .find(|overlay| overlay.root == root)
        else {
            return;
        };
        if overlay.placement != placement {
            overlay.placement = placement;
            overlay.room = None;
            #[cfg(not(target_arch = "wasm32"))]
            self.reconsider_place(root);
            // Covering the window, or no longer covering it, changes the
            // size the root resolves to.
            self.re_resolve(root);
            self.move_overlays();
        }
    }

    /// Moves each overlay whose place changed, and tells what the pointer is
    /// over now.
    pub(super) fn move_overlays(&mut self) {
        if self.place_overlays(false) && self.pointer_inside() {
            if !self.holds_pointer() {
                self.refresh_hover();
            }
            self.deliver_drag_over();
            self.redeliver_dnd();
        }
    }

    /// Returns what keeps the popups and tooltips open that a press at
    /// `position` lands outside of, the topmost first: those whose subtree the
    /// press misses, unless it lands on the node one hangs off.
    pub(crate) fn popups_outside(&self, position: Point) -> Vec<RwSignal<bool>> {
        let hit = self.hit_any(position, true);
        self.overlays
            .iter()
            .rev()
            .filter(|overlay| overlay.transient())
            .filter(|overlay| {
                let inside = hit.is_some_and(|hit| self.is_within(hit, overlay.root));
                let on_anchor = overlay.placement.anchored_to_node()
                    && hit.is_some_and(|hit| {
                        self.nodes
                            .get(overlay.root)
                            .and_then(|node| node.parent)
                            .is_some_and(|host| self.is_within(hit, host))
                    });
                !inside && !on_anchor
            })
            .map(|overlay| overlay.open.clone())
            .collect()
    }

    /// Closes the popups and tooltips a press at `position` lands outside of.
    pub(crate) fn dismiss_outside(&mut self, position: Point) {
        for open in self.popups_outside(position) {
            if open.get() {
                open.set(false);
            }
        }
    }

    /// Returns the widget that shows at `position` with nothing above it for a
    /// pointer of this `kind`, unless it is disabled or a press there closes a
    /// popup.
    ///
    /// What fades out counts as above everything, since a press meant for it can
    /// come a moment late, and so does a tooltip, although a press goes through
    /// it.
    pub(crate) fn widget_under(&self, position: Point, kind: PointerKind) -> Option<&dyn Widget> {
        self.ask_by_finger(Some(kind == PointerKind::Touch));
        let hit = self.hit_any(position, true);
        let outside = self.popups_outside(position);
        self.ask_by_finger(None);
        let hit = hit.filter(|&hit| self.enabled_hit(hit))?;
        let closes = outside.iter().any(|open| open.get());
        let mut moving = self
            .paint_queue
            .iter()
            .chain(&self.animating)
            .chain(&self.exited);
        let fades = moving.any(|&id| {
            let exits = self.nodes.get(id).is_some_and(|node| node.exit.is_some());
            exits && self.reaches(id, position)
        });
        let noted = self
            .overlays
            .iter()
            .any(|overlay| overlay.passes_pointer && self.reaches(overlay.root, position));
        (!closes && !fades && !noted).then(|| &*self.nodes[hit].widget)
    }

    /// Returns whether a node of the subtree of `id` lies over `position`.
    fn reaches(&self, id: WidgetId, position: Point) -> bool {
        self.nodes.get(id).is_some_and(|node| {
            self.clip_holds(id, position)
                && (self.rect_holds(id, position)
                    || node.children.iter().any(|&id| self.reaches(id, position)))
        })
    }

    /// Returns when the topmost open popup or dialog that shows opened, and
    /// the signal that keeps it open.
    pub(crate) fn open_overlay_for_back(&self) -> Option<(u64, RwSignal<bool>)> {
        self.overlays
            .iter()
            .rev()
            .find(|overlay| {
                matches!(overlay.layer, Layer::Popup | Layer::Dialog)
                    && self.overlay_shown(overlay)
                    && overlay.open.get()
            })
            .map(|overlay| (overlay.opened, overlay.open.clone()))
    }

    /// Closes the last opened overlay that shows when `event` is a fresh
    /// press of Escape, and returns whether one closed.
    pub(crate) fn dismiss_on_escape(&mut self, event: &KeyEvent) -> bool {
        if !event.pressed || event.key != Key::Escape {
            return false;
        }
        let Some(open) = self
            .overlays
            .iter()
            .rev()
            .find(|overlay| {
                overlay.dismissible() && self.overlay_shown(overlay) && overlay.open.get()
            })
            .map(|overlay| overlay.open.clone())
        else {
            return false;
        };
        open.set(false);
        true
    }
}

impl WidgetTree {
    /// Returns where an overlay of `layer` that `host` opens sorts among the
    /// overlays, and counts it as opened.
    pub(crate) fn overlay_order(
        &mut self,
        host: WidgetId,
        layer: Layer,
        marks: bool,
    ) -> OverlayOrder {
        self.overlay_count += 1;
        let opened = self.overlay_count;
        if marks {
            let (stack, rank, order, _) = self.enclosing_order(host);
            return (stack, rank, order, opened);
        }
        match layer {
            Layer::Dialog => (opened, 0, opened, 0),
            Layer::Floating => (self.overlay_stack(host), 1, opened, 0),
            Layer::Popup => (self.overlay_stack(host), 2, opened, 0),
            Layer::Tooltip => (self.overlay_stack(host), 3, opened, 0),
            Layer::Toast => (u64::MAX, 0, opened, 0),
        }
    }

    /// Returns the order of the overlay `node` lies in, or that of the app's
    /// tree.
    fn enclosing_order(&self, node: WidgetId) -> OverlayOrder {
        let mut next = Some(node);
        while let Some(id) = next {
            if let Some(overlay) = self.overlays.iter().find(|overlay| overlay.root == id) {
                return overlay.order;
            }
            next = self.nodes.get(id).and_then(|node| node.parent);
        }
        OverlayOrder::default()
    }

    /// Sorts the overlays after the order of some changed, with those that
    /// mark a rectangle right above the overlay their host lies in.
    ///
    /// They are few and nearly in order, so each moves down one by one, which
    /// takes less room in a web build than a sort.
    fn restack_overlays(&mut self) {
        for at in 0..self.overlays.len() {
            let root = self.overlays[at].root;
            let Some(host) = self.marked_host(root) else {
                continue;
            };
            let (stack, rank, order, _) = self.enclosing_order(host);
            let own = self.overlays[at].order.3;
            if self.overlays[at].order != (stack, rank, order, own) {
                self.overlays[at].order = (stack, rank, order, own);
                self.queue_subtree_damage(root);
                self.push_a11y(root);
            }
        }
        for end in 1..self.overlays.len() {
            let mut at = end;
            while at > 0 && self.overlays[at - 1].order > self.overlays[at].order {
                self.overlays.swap(at - 1, at);
                at -= 1;
            }
        }
    }

    /// Raises the floating overlay under a press within its own stack, also
    /// for a press on an overlay that marks a rectangle inside it.
    pub(crate) fn raise_floating(&mut self, position: Point) {
        if !self
            .overlays
            .iter()
            .any(|overlay| overlay.layer == Layer::Floating)
        {
            return;
        }
        let Some(mut hit) = self.hit_any(position, true) else {
            return;
        };
        while let Some(parent) = self.pointer_parent(hit).or_else(|| self.marked_host(hit)) {
            hit = parent;
        }
        let Some(at) = self
            .overlays
            .iter()
            .position(|overlay| overlay.layer == Layer::Floating && hit == overlay.root)
        else {
            return;
        };
        let (stack, rank, order, _) = self.overlays[at].order;
        if !self.overlays[at..].iter().any(|overlay| {
            overlay.order.0 == stack && overlay.order.1 == rank && overlay.order.2 > order
        }) {
            return;
        }
        let root = self.overlays[at].root;
        self.queue_subtree_damage(root);
        self.push_a11y(root);
        self.overlay_count += 1;
        self.overlays[at].order.2 = self.overlay_count;
        self.restack_overlays();
    }

    fn overlay_stack(&self, host: WidgetId) -> u64 {
        let mut next = Some(host);
        while let Some(id) = next {
            if let Some(overlay) = self.overlays.iter().find(|overlay| {
                overlay.root == id && matches!(overlay.layer, Layer::Dialog | Layer::Toast)
            }) {
                return overlay.order.0;
            }
            next = self.nodes.get(id).and_then(|node| node.parent);
        }
        0
    }

    pub(super) fn reparent_overlays(&mut self, subtree: WidgetId) {
        let mut restacked = false;
        for at in 0..self.overlays.len() {
            let overlay = &self.overlays[at];
            if !matches!(
                overlay.layer,
                Layer::Floating | Layer::Popup | Layer::Tooltip
            ) {
                continue;
            }
            let root = overlay.root;
            let Some(host) = self.nodes.get(root).and_then(|node| node.parent) else {
                continue;
            };
            if self.is_within(host, subtree) {
                let stack = self.overlay_stack(host);
                if self.overlays[at].order.0 != stack {
                    self.queue_subtree_damage(root);
                    self.overlays[at].order.0 = stack;
                    restacked = true;
                }
            }
        }
        if restacked {
            self.restack_overlays();
        }
    }

    /// Draws the overlay `top`, and every overlay opened inside it, above
    /// the overlays of their layers opened since, as a fresh open would, and
    /// asks again for the focus its nodes asked for when they mounted. An
    /// overlay that shows again after it began to fade out reopens this way.
    pub(crate) fn reopen_overlay(&mut self, top: WidgetId) {
        for at in 0..self.overlays.len() {
            let overlay = &self.overlays[at];
            let (root, layer, marks) = (overlay.root, overlay.layer, overlay.marks);
            if !self.is_within(root, top) {
                continue;
            }
            let Some(host) = self.nodes.get(root).and_then(|node| node.parent) else {
                continue;
            };
            self.overlays[at].order = self.overlay_order(host, layer, marks);
            #[cfg(not(target_arch = "wasm32"))]
            self.reopen_picture(root);
        }
        self.restack_overlays();
        self.requeue_focus_first(top);
    }

    /// When each overlay that is `top` or opened inside it last opened.
    pub(crate) fn opened_within(&mut self, top: WidgetId) -> Vec<&mut u64> {
        let inside: Vec<bool> = self
            .overlays
            .iter()
            .map(|overlay| self.is_within(overlay.root, top))
            .collect();
        self.overlays
            .iter_mut()
            .zip(inside)
            .filter_map(|(overlay, inside)| inside.then_some(&mut overlay.opened))
            .collect()
    }

    /// Closes the popups and tooltips, which the window losing the input
    /// focus does. Dialogs and toasts stay.
    pub(crate) fn close_transient_overlays(&mut self) {
        let transient: Vec<RwSignal<bool>> = self
            .overlays
            .iter()
            .filter(|overlay| overlay.transient())
            .map(|overlay| overlay.open.clone())
            .collect();
        for open in transient {
            if open.get() {
                open.set(false);
            }
        }
    }
}

fn keep_visible(at: f32, length: f32, viewport: f32) -> f32 {
    at.max(0.0).min((viewport - length.min(32.0)).max(0.0))
}

/// Returns `length`, or zero when it is not finite and positive.
fn finite_length(length: f32) -> f32 {
    if length.is_finite() && length > 0.0 {
        length
    } else {
        0.0
    }
}

#[cfg(test)]
#[path = "overlay_tests.rs"]
mod tests;
