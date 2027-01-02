//! The layout pass.
//!
//! The pass runs the layout engine only when a node needs it, then walks the
//! tree once to turn the engine's parent-relative rectangles into absolute
//! rectangles and clips. In between, the boxes are put on whole logical pixels,
//! so a layout rectangle never carries a fraction of a pixel.

use taffy::{
    AvailableSpace as TaffySpace, LayoutInput, LayoutOutput, MaybeResolve, ResolveOrZero,
    Size as TaffySize,
};

use crate::geometry::{Corners, Point, Rect, Size};
use crate::moves::{self, Scroll};
use crate::paint::Shift;
use crate::reactive::{Read, RwSignal};
use crate::style::{Display, Length, Overflow, Position, WritingDirection, bounded_or};
use crate::theme::LengthValue;
use crate::widget::{AvailableSpace, MeasureInput};
use slotmap::SlotMap;

use super::overlay::Placement;
use super::paint_pass::inner_radii;
use super::picture::Canvas;
use super::{
    ClipCauses, ClipRetest, Dirty, HoverResponseChanges, HoverRetarget, Interaction,
    MeasuredBounds, Node, WidgetId, WidgetTree, retain_inset_clip_outer,
};

/// The space of something laid out against no box of its own, such as an
/// overlay, whose size comes from its content alone.
pub(super) const CONTENT_SIZED: TaffySize<TaffySpace> = TaffySize {
    width: TaffySpace::MaxContent,
    height: TaffySpace::MaxContent,
};

/// The space of something laid out in a box of `size`.
fn definite(size: Size) -> TaffySize<TaffySpace> {
    TaffySize {
        width: TaffySpace::Definite(size.width),
        height: TaffySpace::Definite(size.height),
    }
}

/// Converts the engine's space variant to the type a widget's measure sees.
fn from_engine(space: TaffySpace) -> AvailableSpace {
    match space {
        TaffySpace::Definite(size) => AvailableSpace::Definite(size),
        TaffySpace::MinContent => AvailableSpace::MinContent,
        TaffySpace::MaxContent => AvailableSpace::MaxContent,
    }
}

impl WidgetTree {
    /// Sets the scale the next layout pass measures at, in physical pixels
    /// per logical pixel.
    ///
    /// A scale change changes every widget's measure answer without changing
    /// any style or offered space, so the layout engine's cached measures are
    /// all stale and every widget is asked again, past the engine's cache
    /// and the answers each node keeps. The tree starts at 1.0.
    ///
    /// A scale that is not finite or not positive is ignored, the way
    /// [`PixelRect::from_logical`](crate::geometry::PixelRect::from_logical)
    /// ignores one.
    pub(crate) fn set_scale(&mut self, scale: f32) {
        if !scale.is_finite() || scale <= 0.0 || self.scale == scale {
            return;
        }
        self.scale = scale;
        self.layout_dirty = true;
        self.forget_wanted_size();
        for (_, node) in self.nodes.iter_mut() {
            node.measures.clear();
            node.forgot_measure = false;
            node.extent.set(super::display_list_pass::UNKNOWN);
            self.taffy
                .mark_dirty(node.taffy)
                .expect("every widget node has a live layout node");
        }
    }

    /// Lays the tree out for `viewport` and returns whether the layout engine
    /// ran.
    ///
    /// The engine runs only when a node is marked [`Dirty::Layout`] or when the
    /// viewport differs from the previous pass, so a paint-only change costs
    /// nothing here. The root is sized to the viewport, which overrides any
    /// size set on the root element. After the pass, a node that mounted with
    /// autofocus takes the focus, a node whose follow signal reads `true`
    /// pins its scroll offset to the end of its content with the rectangles
    /// this pass just wrote, a focus move that asked for it scrolls the
    /// focused node into view, and a focus, hover, follow or reveal change
    /// that carries a layout patch runs the engine once more, so all of them
    /// settle in this frame. A focus move on a frame that lays nothing out is
    /// revealed with the rectangles the last pass left.
    ///
    /// Each node ends the pass with an absolute rectangle and clip. A node
    /// whose rectangle in paint coordinates changed, or whose clip became or
    /// stopped being empty, is marked [`Dirty::Paint`], because it has to
    /// paint again; a node that only moved in the window keeps its operations
    /// and damages its old and new area. A hidden node and its subtree get an
    /// empty rectangle and an empty clip, so they paint nothing. Hiding a node
    /// therefore empties its clip, which marks it so the paint pass clears the
    /// pixels it painted last frame. Every [`Dirty::Layout`] flag drops to
    /// [`Dirty::Paint`], because a laid out node still has to be painted.
    ///
    /// The root's clip is the viewport. Every other node is clipped to its
    /// parent's clip, intersected with the area inside the parent's border
    /// when the parent clips its children. A node scrolled with
    /// [`WidgetTree::set_scroll_offset`] places its flowing children that much
    /// further up and to the left.
    ///
    /// # Panics
    ///
    /// Panics when a node has no live layout node, which is an internal
    /// invariant: every node in the tree owns exactly one layout node.
    pub(crate) fn layout_round(&mut self, viewport: Size) -> bool {
        self.resolve_focus_requests();
        let kept_size = self.compare_measures();
        self.pair_related_eligibility_clips();
        let mut deferred_hover = self.hover_updates_wait_for_layout();
        self.settle_ends();
        let sheet_hover = std::mem::take(&mut self.sheet_hover_dirty);
        let mut geometry_changed = false;
        let ran = match self.layout_pass(viewport) {
            Some(rects_changed) => {
                let rects_changed = std::mem::take(&mut self.retained.moved) || rects_changed;
                geometry_changed = rects_changed;
                // A trap that showed records the focus before an autofocus
                // inside it moves the focus in, and a trap that hid gives the
                // focus back.
                self.resolve_focus_traps();
                // A node that mounted for this frame with autofocus takes the
                // focus here: after the pass laid it out, so the styles the
                // pass resolved say whether it can hold the focus, and before
                // the frame paints, so it never shows a frame without the
                // focus.
                self.resolve_autofocus();
                // A node that the pass moved under a pointer that stays still
                // keeps a stale hover, because no pointer event announces the
                // move. The chain is rebuilt from the last pointer position,
                // unless a held press or a drag in the air keeps the hover
                // where it is.
                deferred_hover |= self.hover_updates_wait_for_layout();
                if !deferred_hover {
                    self.reconcile_frame_hover(HoverRetarget::None, sheet_hover, rects_changed);
                }
                // A pinned child goes back to its place with the sizes this
                // pass gave its siblings, so no frame shows a grown child over
                // the next.
                self.apply_range_offsets();
                self.resolve_pins();
                // A following node pins its offset here, after the pass laid
                // its content out and before the frame paints, so a frame
                // that grows the content never shows the end out of view. The
                // painted heights the bindings read are one frame old.
                self.resolve_follow();
                // A held drag hears the content that moved under the
                // pointer, once the pins and the follow pin put it where it
                // shows. A pointer outside the window hears nothing, so a
                // drag that waits out there stays dormant until it returns.
                if rects_changed {
                    self.redeliver_drag_over();
                }
                true
            }
            None => {
                if kept_size {
                    self.resolve_follow();
                }
                if !deferred_hover {
                    self.reconcile_frame_hover(HoverRetarget::None, sheet_hover, false);
                }
                false
            }
        };
        // The focused node comes into view after the pins and the follow
        // pin, so a view that follows its end still shows a focus that moved
        // inside it, and before the frame paints, so no frame shows the
        // focus out of view.
        if self.focused.is_some_and(|point| point.stop.is_some()) {
            self.drop_invalid_focus();
        }
        self.resolve_focus_target();
        if self.wrapped_focus && !self.has_deferred_reveals() {
            self.wrapped_focus = false;
            self.reveal_focus = true;
            self.reveal_pending = true;
        }
        let reveal = ran || self.reveal_pending;
        let needs_layout_handlers =
            self.reveal_focus && self.focused.is_some_and(|point| point.stop.is_some());
        if reveal {
            self.reveal_pending = false;
            if !needs_layout_handlers {
                self.resolve_reveal();
            }
        }
        // The focus autofocus set, the hover the refresh above set, and the
        // offsets a follow pin or a reveal wrote, whose moved content can
        // pick up a hover, can carry variant patches that change the layout,
        // and nothing would ask for another frame to apply them. One more
        // pass settles them all in this frame.
        self.compare_measures();
        let settled_geometry = self
            .layout_is_dirty()
            .then(|| self.layout_pass(viewport))
            .flatten();
        let settled = settled_geometry.is_some();
        if settled {
            // The settle pass can change the extent a following view reaches,
            // the way a hover variant its own pin picked up can. Pin again so
            // the frame still ends at the end, and reveal again so a focus
            // style that resized the focused node still ends in view. The
            // offsets they write usually equal the ones already applied and
            // do nothing. When one moves, the hover it refreshes may carry a
            // layout patch that waits for a later pass, so the passes a frame
            // runs stay bounded at two.
            self.apply_range_offsets();
            self.resolve_pins();
            self.resolve_follow();
            if !needs_layout_handlers {
                self.resolve_reveal();
            }
        }
        deferred_hover |= self.hover_updates_wait_for_layout();
        if settled_geometry == Some(true)
            && !deferred_hover
            && self.pointer_inside()
            && !self.holds_pointer()
            && std::iter::successors(self.hovered, |&id| self.pointer_parent(id))
                .any(|id| self.hover_moves_layout(id))
            && self.hover_pick(self.pointer).target != self.hovered
        {
            self.hover_layout_pinned = true;
        }
        let indexed_focus = needs_layout_handlers && (reveal || settled);
        if indexed_focus {
            self.run_layout_handlers();
            self.resolve_reveal();
        }
        self.pair_related_eligibility_clips();
        if self.pending_press_hover.is_some() && self.holds_pointer() {
            self.settle_pending_press_hover();
        } else {
            self.pending_press_hover = None;
            if deferred_hover || self.hover_updates_wait_for_layout() {
                self.arm_queued_eligibility_clips();
                let retarget = std::mem::take(&mut self.hover_retarget);
                self.reconcile_frame_hover(
                    retarget,
                    sheet_hover,
                    geometry_changed || settled_geometry == Some(true),
                );
            }
        }
        if (ran || settled)
            && let Some((_, _, geometry)) = &mut self.measured_reveal
            && matches!(geometry.bounds, MeasuredBounds::Applied { .. })
        {
            geometry.bounds = MeasuredBounds::Reflowed;
        }
        if !indexed_focus || self.has_deferred_reveals() {
            self.run_layout_handlers();
        }
        ran || settled
    }

    fn reconcile_frame_hover(
        &mut self,
        retarget: HoverRetarget,
        sheet_hover: bool,
        geometry_changed: bool,
    ) {
        let hit_needed = sheet_hover
            || geometry_changed
            || matches!(retarget, HoverRetarget::Layout | HoverRetarget::Removed)
            || self.retained.hover_before.is_some();
        let clip_hit_needed = !self.hover_clip_roots.is_empty();
        let response_hit_needed = self.hover_response_changes.has_physical_changes();
        let semantic_needed = self.hover_response_changes.has_semantic_changes();
        if !(hit_needed
            || clip_hit_needed
            || response_hit_needed
            || semantic_needed
            || retarget != HoverRetarget::None
            || self.hover_membership_dirty)
            || self.holds_pointer()
        {
            return;
        }
        let mut eligibility = std::mem::take(&mut self.hover_clip_roots);
        let mut responses = std::mem::take(&mut self.hover_response_changes);
        let eligibility_work = !eligibility.is_empty()
            || !responses.is_empty()
            || !self.eligibility_clip_observations.is_empty()
            || self.hover_membership_dirty
            || retarget == HoverRetarget::Pointer;
        let mut repicked = false;
        let mut semantic_accepted = false;
        if !self.pointer_inside() {
            self.hover_hit = None;
            self.set_hover_target(None);
        } else if retarget == HoverRetarget::Pointer {
            if let Some(pick) = self.layout_release_hover_target(self.pointer, &eligibility) {
                self.apply_hover_clip_samples();
                self.hover_layout_pinned = false;
                self.accept_hover_pick(pick, true);
                repicked = true;
            }
        } else {
            repicked = (hit_needed || clip_hit_needed || response_hit_needed)
                && self.refresh_hover_layout(
                    retarget == HoverRetarget::Removed,
                    Some(&eligibility),
                    Some(&responses),
                    !hit_needed,
                );
            if semantic_needed && !repicked {
                semantic_accepted = self.restore_cached_hover_response(
                    (!responses.recheck_cached).then_some(&responses.responders),
                );
            }
            if self.hover_membership_dirty || self.retained.hover_before.is_some() {
                self.set_hover_target(self.hovered);
            }
        }
        let follow_eligibility_entry =
            std::mem::take(&mut self.hover_response_changes.recheck_cached);
        if self.pointer_inside() && (follow_eligibility_entry || (repicked && eligibility_work)) {
            if repicked || semantic_accepted {
                self.follow_cached_stylesheet_hover();
            } else {
                self.restore_cached_hover_response(None);
            }
            self.hover_response_changes.recheck_cached = false;
        }
        if self.hover_clip_roots.is_empty() {
            eligibility.clear();
            self.hover_clip_roots = eligibility;
        }
        if self.hover_response_changes.is_empty() {
            responses.clear();
            self.hover_response_changes = responses;
        }
    }

    /// Retires the layout's scroll requests before a deferred action can
    /// change layout again. A later focus move issues its own request.
    pub(crate) fn finish_layout_reveals(&mut self) {
        self.reveal_focus = false;
        self.retire_nearest_reveals();
        self.fixed_reveal = None;
    }

    /// Returns whether a measured request remains for the next frame.
    pub(crate) fn finish_frame_layout(&mut self, settled: bool) -> bool {
        if settled {
            self.fixed_reveal = None;
        }
        self.measured_reveal.is_some()
    }

    /// Retains the settled destination while it needs another paint retry.
    /// Dropping a finished query can post updates in its captured owners.
    pub(crate) fn finish_measured_reveal(&mut self) {
        if let Some(mut request) = self.measured_reveal.take()
            && self.continue_measured_reveal(request.0, &mut request.2)
        {
            self.measured_reveal = Some(request);
        }
    }

    /// Runs an isolated whole layout for low-level tests, retaining a new
    /// focus reveal as the standalone pass did before frame settling.
    #[cfg(test)]
    pub(crate) fn layout(&mut self, viewport: Size) -> bool {
        let focus_before = self.focused;
        let ran = self.layout_round(viewport);
        if self.focused == focus_before {
            self.reveal_focus = false;
        }
        self.measured_reveal = None;
        self.finish_frame_layout(true);
        self.retire_nearest_reveals();
        ran
    }

    /// Delivers this layout round's geometry changes in current tree order.
    /// Intermediate changes that lead back to the old geometry do not notify.
    pub(crate) fn run_layout_handlers(&mut self) {
        if self.laid_out.is_empty() {
            return;
        }
        let mut previous = std::mem::take(&mut self.layout_previous);
        for (id, rect, content, place) in self.laid_out.drain(..) {
            previous.entry(id).or_insert((rect, content, place));
        }
        if let Some(root) = self.root {
            self.notify_layout_subtree(root, &mut previous);
        }
        for index in 0..self.overlays.len() {
            let root = self.overlays[index].root;
            self.notify_layout_subtree(root, &mut previous);
        }
        previous.clear();
        self.layout_previous = previous;
    }

    /// Walks even hidden descendants, which receive a change to an empty box.
    fn notify_layout_subtree(
        &mut self,
        id: WidgetId,
        previous: &mut std::collections::HashMap<WidgetId, (Rect, Rect, Point)>,
    ) {
        if previous.is_empty() {
            return;
        }
        if let Some((old_rect, old_content, old_place)) = previous.remove(&id)
            && let Some(owner) = self.owner(id).cloned()
        {
            let engine = self.engine_layout(id);
            let node = &mut self.nodes[id];
            let rect = node.paint_rect;
            let content = node.paint_content;
            let placed = rect.translated(node.paint_shift.place);
            let exact = finite(engine).size;
            owner.with(|| {
                if rect != old_rect || content != old_content {
                    node.widget.laid_out(rect, content);
                }
                if placed != old_rect.translated(old_place)
                    && let Some(on_layout) = node
                        .handlers
                        .watchers
                        .as_mut()
                        .and_then(|watchers| watchers.on_layout.as_mut())
                {
                    owner.with(|| on_layout(placed));
                }
                let exact = Size {
                    width: exact.width,
                    height: exact.height,
                };
                if let Some(watch) = node
                    .handlers
                    .watchers
                    .as_mut()
                    .and_then(|watchers| watchers.on_exact_size.as_mut())
                    && !node.resolved.layout.hidden
                    && watch.heard != exact
                {
                    watch.heard = exact;
                    owner.with(|| (watch.handler)(exact));
                }
            });
        }
        let mut index = 0;
        while !previous.is_empty()
            && let Some(child) = self
                .nodes
                .get(id)
                .and_then(|node| node.children.get(index))
                .copied()
        {
            self.notify_layout_subtree(child, previous);
            index += 1;
        }
    }

    /// Lays the tree out now, for input that arrives before the next frame,
    /// and leaves that frame's layout pass and the pending focus reveal to
    /// run again.
    ///
    /// Handlers that this pass and the code before it ran, such as an
    /// `on_focus` that grows a node above the focused one, write signals
    /// that land only in the next frame's flush. The follow pin and the
    /// focus reveal must see their result, so the next frame lays the tree
    /// out again and reveals the focus after that flush, whether the focus
    /// was restored before this pass or taken by an autofocus during it. A
    /// press before that frame drops the reveal as usual.
    pub(crate) fn layout_ahead(&mut self, viewport: Size) {
        if !self.take_ordinary_batch() {
            self.retire_stale_reveals();
            self.take_ordinary_batch();
        }
        self.layout_round(viewport);
        self.fixed_reveal = None;
        self.layout_dirty = true;
    }

    /// Sets the scroll offset of `id` and moves its flowing descendants.
    ///
    /// The offset is a translation applied after layout, so this never runs
    /// the layout engine: it re-runs the walk that computes absolute
    /// rectangles for the subtree of `id` alone, from the origin and the clip
    /// its parent gives it, which is what makes scrolling cheap next to a
    /// layout pass.
    ///
    /// The children that move keep their operations: the walk queues their
    /// painted bounds as damage at the old and the new position, and the
    /// display list pass wraps them in an offset scope that moves them in the
    /// window, so a scroll frame repaints no moved node at all.
    ///
    /// The walk leaves the absolutely positioned children of `id` where their
    /// insets place them. Before the first layout pass, and while `id` or an
    /// ancestor is hidden, the offset is only stored, and the next walk that
    /// reaches the subtree applies it. A stale id does nothing. An equal
    /// offset does nothing.
    pub(crate) fn set_scroll_offset(&mut self, id: WidgetId, offset: Point) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        if node.scroll_offset == offset {
            return;
        }
        let scroll = if self.pieces.is_some() {
            0
        } else {
            note_scroll(&mut self.scrolls, id, node.scroll_offset)
        };
        node.scroll_offset = offset;
        if !node.resolved.layout.overflow.clips() {
            self.forget_extent(id);
        }
        self.mark_scroll_room(id);
        self.redrawn(id);
        if let Some((target, _, geometry)) = &self.measured_reveal
            && matches!(
                geometry.bounds,
                MeasuredBounds::Applied { moved: false, .. }
            )
            && self.is_within(*target, id)
            && let Some((_, _, geometry)) = &mut self.measured_reveal
            && let MeasuredBounds::Applied { moved, .. } = &mut geometry.bounds
        {
            *moved = true;
        }
        let Some(moved) = self.walk_again(id, scroll) else {
            return;
        };
        // A scroll moves the hosts of the overlays inside it, which follow.
        if self.place_overlays(false) || moved {
            // The subtree moved under a pointer that stays still, so the
            // hovered chain is rebuilt from the last pointer position, as the
            // layout pass does. A hover style can mark a node for layout,
            // which the frame's layout pass applies after this. A held press
            // or a drag in the air keeps the hover where it is, and a
            // pointer outside the window hears nothing, as in the layout
            // pass.
            if self.pointer_inside() && !self.holds_pointer() {
                self.refresh_hover();
            }
            self.redeliver_drag_over();
            self.redeliver_drag(id);
        }
    }

    /// Writes the rectangles of `id` and its subtree again where the last layout
    /// put them, and returns whether one of them moved, or `None` for a node that
    /// is hidden or that no layout has placed. `scroll` is the number of the
    /// scroll that moves the content of `id`, or 0.
    pub(super) fn walk_again(&mut self, id: WidgetId, scroll: u8) -> Option<bool> {
        let viewport = self.viewport?;
        let parent = self.nodes[id].parent;
        let mut ancestor = Some(id);
        while let Some(current) = ancestor {
            let node = &self.nodes[current];
            if node.resolved.layout.hidden {
                return None;
            }
            ancestor = node.parent;
        }
        let window = Rect::new(0.0, 0.0, viewport.width, viewport.height);
        let overlay = self
            .overlays
            .iter()
            .find(|overlay| overlay.root == id)
            .map(|overlay| overlay.origin);
        let (origin, clip, shift) = match (overlay, parent) {
            (Some(origin), _) => {
                let clip = self.canvas_area(self.nodes[id].canvas, window);
                (origin, clip, Shift::default())
            }
            (None, Some(parent)) => {
                let frame = self.child_frame(parent);
                let pins = self.nodes[parent].pin.is_some();
                let (origin, shift) = frame.child(&self.nodes[id], pins);
                (origin, frame.clip, self.stick(id, origin, shift))
            }
            (None, None) => (Point::default(), window, Shift::default()),
        };
        self.walked = self.nodes[id].canvas;
        self.walked_plane = self.plane_around(id);
        self.scrolling = if self.walked_plane == 0 { scroll } else { 0 };
        let moved = self.update_subtree(id, origin, clip, false, shift);
        self.scrolling = 0;
        self.sticks = false;
        self.walked = Canvas::WINDOW;
        self.walked_plane = 0;
        Some(moved)
    }

    /// Records that a view which measures its range may have other room to
    /// scroll. A node that only carries an offset describes nothing by it.
    pub(crate) fn mark_scroll_room(&mut self, id: WidgetId) {
        let ranged = self.nodes.get(id).is_some_and(|node| {
            node.with_widget(|widget| widget.scroll_range_child_limit().is_some())
        });
        if ranged {
            self.mark_a11y(id, false);
        }
    }

    /// Sets the signal that pins the scroll offset of `id` to the end of its
    /// flowing content while it reads `true`.
    ///
    /// The element's builders call this at mount. While the signal reads
    /// `true`, the layout pass pins the offset after it runs. See
    /// [`WidgetTree::resolve_follow`]. A stale id does nothing.
    pub(crate) fn set_follow(&mut self, id: WidgetId, signal: RwSignal<bool>) {
        if let Some(node) = self.nodes.get_mut(id) {
            if node.follow.is_none() {
                self.following.push(id);
            }
            node.follow = Some(signal);
        }
    }

    /// Sets the flowing child that `id` keeps in place, by index, and how far
    /// below the top of its content box it sits.
    ///
    /// The element's builders call this. Outside a pending layout pass the
    /// children move at once, with the sizes the last pass gave them, so a
    /// pin that changes on a frame that lays nothing out still applies. The
    /// rows of a pinning column paint from their own tops, so the first pin
    /// and the last one to go ask for a layout. A stale id does nothing.
    pub(crate) fn set_pin(&mut self, id: WidgetId, pin: Option<(usize, f32)>) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        if !self.pinned.contains(&id) {
            self.pinned.push(id);
        }
        let switched = node.pin.is_some() != pin.is_some();
        node.pin = pin;
        if switched {
            self.mark(id, Dirty::Layout);
        }
        if !self.layout_is_dirty() {
            self.apply_pin(id);
        }
    }

    /// Moves the children of every pinning node so each pinned child sits
    /// where its pin says, with the sizes the last pass gave the children.
    fn resolve_pins(&mut self) {
        let nodes = &self.nodes;
        self.pinned.retain(|id| nodes.contains_key(*id));
        for at in 0..self.pinned.len() {
            let id = self.pinned[at];
            self.apply_pin(id);
        }
    }

    /// Puts the boxes the layout engine gave `id` and its descendants on whole
    /// pixels, where `start` is the place of `id` before rounding and `parent`
    /// the one of its parent.
    ///
    /// Edges round by where they lie from the layout root, so boxes that touch
    /// still touch.
    ///
    /// # Panics
    ///
    /// Panics when `id` is stale or has no live layout node, which are
    /// internal invariants for an id taken from the tree.
    fn round_subtree(&mut self, id: WidgetId, start: Place, parent: Place) {
        let mut layout = self.engine_layout(id);
        let size = layout.size;
        let end = start.plus(size.width, size.height);
        (layout.location.x, layout.location.y) = parent.pixels_to(start);
        (layout.size.width, layout.size.height) = start.pixels_to(end);
        for edges in [&mut layout.border, &mut layout.padding] {
            (edges.left, edges.top) = start.pixels_to(start.plus(edges.left, edges.top));
            (edges.right, edges.bottom) = end.plus(-edges.right, -edges.bottom).pixels_to(end);
        }
        let node = &mut self.nodes[id];
        node.layout = finite(layout);
        node.top = f64::NAN;
        if node.resolved.layout.hidden {
            self.hide_children(id);
            return;
        }
        if node.pin.is_some() {
            self.round_pinned_children(id, start);
            return;
        }
        let mut index = 0;
        while let Some(&child) = self.nodes[id].children.get(index) {
            self.round_child(child, start);
            index += 1;
        }
    }

    /// Takes over the empty boxes of the engine for everything inside `id`,
    /// which is hidden. The rows of a column in it keep the place they had, so
    /// they come back as they were.
    fn hide_children(&mut self, id: WidgetId) {
        let mut index = 0;
        while let Some(&child) = self.nodes[id].children.get(index) {
            self.nodes[child].layout = finite(self.engine_layout(child));
            self.hide_children(child);
            index += 1;
        }
    }

    /// Rounds `id` where the engine put it in a parent that starts at `parent`.
    pub(super) fn round_child(&mut self, id: WidgetId, parent: Place) {
        let location = self.engine_layout(id).location;
        self.round_subtree(id, parent.plus(location.x, location.y), parent);
    }

    /// Rounds the children of the column `id`, which pins one of them and
    /// starts at `column` before rounding.
    ///
    /// A column of mounted rows starts at another row whenever one leaves, and
    /// the engine then puts the others at another fraction of a pixel, where
    /// they could come out a pixel taller or shorter while nothing about them
    /// changed. So the flowing children move by less than a pixel, all by the
    /// same, to the fraction that the pinned one or else the first known one
    /// had before. Together they can then come out a pixel taller or shorter
    /// than the engine made them, and every box that ends where they end
    /// follows them. When another box touches that end, and the pin asks for
    /// the top, they stay where the engine put them.
    ///
    /// Their tops add up from their heights and the gaps of the style, so two
    /// children that touch round their common edge from the same number, and a
    /// child rounds the same way wherever it lies. A gap that the style does
    /// not tell, such as one that shares out the room, counts in steps of 1/256
    /// of a pixel.
    fn round_pinned_children(&mut self, id: WidgetId, column: Place) {
        let pin = self.active_pin(id);
        let gap = self.row_gap(id);
        let children = std::mem::take(&mut self.nodes[id].children);
        let mut end = None::<(f64, f32, f32)>;
        let mut first = None;
        let mut kept = None;
        for &child in &children {
            if !self.nodes[child].flows() {
                self.round_child(child, column);
                continue;
            }
            let layout = self.engine_layout(child);
            let (y, height) = (layout.location.y, layout.size.height);
            let top = match end {
                Some((end, before, margin)) => {
                    let (known, found) = (margin + gap + layout.margin.top, y - before);
                    let exact = (found - known).abs() <= slack(y);
                    let steps = (found * 256.0).round() / 256.0;
                    end + f64::from(if exact { known } else { steps })
                }
                None => column.plus(0.0, y).down(),
            };
            first = first.or(Some((top, y)));
            end = Some((top + f64::from(height), y + height, layout.margin.bottom));
            let known = std::mem::replace(&mut self.nodes[child].top, top);
            if known.is_finite() && (kept.is_none() || pin.is_some_and(|pin| pin.0 == child)) {
                kept = Some(known - top);
            }
        }
        let by = kept.filter(|by| by.is_finite());
        let by = by.map_or(0.0, |by| by - round(by));
        let boxes = end.map_or(Some(0), |(_, end, _)| self.boxes_ending_at(id, end));
        let moves = pin.is_some_and(|(_, y)| y != 0.0 || boxes.is_some());
        for &child in &children {
            if !self.nodes[child].flows() {
                continue;
            }
            let layout = self.engine_layout(child);
            if !moves {
                self.round_child(child, column);
                self.nodes[child].top = column.plus(0.0, layout.location.y).down();
                continue;
            }
            let top = self.nodes[child].top + by;
            let start = Place {
                x: column.x + layout.location.x,
                row: top,
                y: 0.0,
            };
            self.round_subtree(child, start, column);
            self.nodes[child].top = top;
        }
        self.nodes[id].children = children;
        if moves && let Some(((top, y), (bottom, end, _))) = first.zip(end) {
            let height = round(bottom + by) - round(top + by);
            let (_, engine) = column.plus(0.0, y).pixels_to(column.plus(0.0, end));
            let taller = height as f32 - engine;
            let mut ending = Some(id);
            for _ in 0..boxes.unwrap_or(0) {
                let node = &mut self.nodes[ending.expect("the boxes are the column and around it")];
                node.layout.size.height += taller;
                node.layout = finite(node.layout);
                ending = node.parent;
            }
        }
    }

    /// Counts the boxes that end where the children of the column `id` end,
    /// `end` below its top in the engine's layout: the column and those around
    /// it, up to the first that has room below or clips its content. Returns
    /// `None` when a box beside one of them reaches that end too.
    fn boxes_ending_at(&self, mut id: WidgetId, mut end: f32) -> Option<usize> {
        let mut boxes = 0;
        loop {
            let slack = slack(end);
            let layout = self.engine_layout(id);
            let inside = layout.size.height - layout.border.bottom - layout.padding.bottom;
            let node = &self.nodes[id];
            if inside > end + slack || node.resolved.layout.overflow.clips() {
                return Some(boxes);
            }
            boxes += 1;
            let around = node.parent.filter(|_| node.flows());
            let Some(around) = around.filter(|&around| self.nodes[around].children.contains(&id))
            else {
                return Some(boxes);
            };
            end = layout.location.y + layout.size.height;
            let beside = self.nodes[around].children.iter().any(|&child| {
                let layout = self.engine_layout(child);
                child != id
                    && self.nodes[child].flows()
                    && layout.location.y + layout.size.height >= end - slack
            });
            if beside {
                return None;
            }
            id = around;
        }
    }

    /// Returns the space the style of `id` puts between two rows.
    fn row_gap(&self, id: WidgetId) -> f32 {
        let height = self.engine_layout(id).content_box_height();
        let style = self.taffy.style(self.nodes[id].taffy);
        let gap = style.expect("every node has a live layout node").gap;
        gap.height.resolve_or_zero(Some(height), |_, _| 0.0)
    }

    /// Returns the box the layout engine gave `id`, before rounding.
    ///
    /// # Panics
    ///
    /// Panics when `id` is stale or has no live layout node, which are
    /// internal invariants for an id taken from the tree.
    fn engine_layout(&self, id: WidgetId) -> taffy::Layout {
        *self
            .taffy
            .layout(self.nodes[id].taffy)
            .expect("every node has a live layout node")
    }

    /// The flowing child and requested position that can pin this column.
    pub(super) fn active_pin(&self, id: WidgetId) -> Option<(WidgetId, f32)> {
        let node = self.nodes.get(id)?;
        let (index, y) = node.pin?;
        let child = *node.children.get(index)?;
        let layout = &self.nodes.get(child)?.resolved.layout;
        (!node.resolved.layout.hidden
            && !layout.hidden
            && layout.position != Position::Absolute
            && y.is_finite())
        .then_some((child, y))
    }

    /// Moves the children of `id` so its pinned child sits where the pin
    /// says, through the node's scroll offset.
    ///
    /// A hidden node, a missing pin, an index past the last child, and an
    /// absolutely positioned or hidden child leave the children where they
    /// are.
    ///
    /// # Panics
    ///
    /// Panics when the node or the pinned child is gone, which is an
    /// internal invariant for ids the caller took from the tree.
    fn apply_pin(&mut self, id: WidgetId) {
        let Some((child, y)) = self.active_pin(id) else {
            return;
        };
        let node = &self.nodes[id];
        let child = &self.nodes[child];
        let top = node.layout.border.top + node.layout.padding.top;
        let child_top = child.layout.location.y;
        let current = node.scroll_offset;
        let offset = child_top - top - y;
        if offset.is_finite() {
            self.set_scroll_offset(
                id,
                Point {
                    x: current.x,
                    y: offset,
                },
            );
        }
    }

    /// Pins every following node's scroll offset to the end of its content.
    ///
    /// Only the nodes that carry a follow signal are visited. A node whose
    /// follow signal reads `true` takes the furthest offset its
    /// flowing content reaches. The pin reads the rectangles the passes of
    /// this frame just wrote, where the heights a widget reports when it
    /// paints are one frame old, so a frame that grows the content never
    /// paints a following view short of its end. A hidden node is skipped,
    /// because its rectangles are empty and say nothing about its content.
    ///
    /// The pin itself runs no layout: an offset is a translation applied
    /// after layout. A hover the moved content picks up may ask for one. The
    /// settle pass after the pin that runs before it applies that patch in
    /// the same frame, and a hover the pin after the settle pass picks up
    /// waits for a later frame's pass.
    fn resolve_follow(&mut self) {
        let nodes = &self.nodes;
        self.following.retain(|id| nodes.contains_key(*id));
        for at in 0..self.following.len() {
            self.pin_to_end(self.following[at]);
        }
    }

    /// Pins `id` to the end of its content when it follows it, with the sizes of
    /// the last pass. A pass that is still to come does that by itself.
    pub(crate) fn follow_now(&mut self, id: WidgetId) {
        if !self.layout_is_dirty() {
            self.pin_to_end(id);
        }
    }

    fn pin_to_end(&mut self, id: WidgetId) {
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        let active = !node.resolved.layout.hidden
            && node
                .follow
                .as_ref()
                .is_some_and(|signal| signal.read(|active| *active));
        if !active {
            return;
        }
        let current = node.scroll_offset;
        let Some(end) = self.scroll_end_offset(id) else {
            return;
        };
        node.with_widget(|widget| widget.follow_pinned(end.y));
        self.set_scroll_offset(
            id,
            Point {
                x: current.x,
                y: end.y,
            },
        );
    }

    /// Moves each widget that chose an offset for its new range, before a
    /// pin overrides that offset or a reveal reads its geometry.
    fn apply_range_offsets(&mut self) {
        for at in 0..self.range_offsets.len() {
            let (id, offset) = self.range_offsets[at];
            self.set_bound_scroll_offset(id, offset);
        }
        self.range_offsets.clear();
    }

    /// Returns the furthest offset the flowing content of `id` reaches on
    /// each axis, or `None` when `id` is stale.
    ///
    /// The extent is measured from the content box, like the sizes a scroll
    /// view reports when it paints are, so the follow pin, a reveal and the
    /// wheel clamp agree on where the end is. The horizontal extent is
    /// negative in RTL, where the content overflows to the left. Hidden and
    /// absolutely positioned children do not contribute to the extent.
    ///
    /// # Panics
    ///
    /// Panics when a node in the subtree has no live layout node, which is
    /// an internal invariant for ids the caller took from the tree.
    pub(super) fn scroll_end_offset(&self, id: WidgetId) -> Option<Point> {
        let node = self.nodes.get(id)?;
        let limit = node.widget.scroll_range_child_limit().unwrap_or(usize::MAX);
        Some(scroll_end(&self.nodes, node, limit))
    }

    /// Runs the layout engine once when anything needs it, and returns whether
    /// any rectangle or clip changed, or `None` when no pass ran.
    fn layout_pass(&mut self, viewport: Size) -> Option<bool> {
        let viewport_changed = self.viewport != Some(viewport);
        if !self.layout_dirty && !viewport_changed {
            if self.dirty_boxes.is_empty() {
                return None;
            }
            if let Some(rects_changed) = self.layout_boxes() {
                return Some(rects_changed);
            }
        }
        self.dirty_boxes.clear();
        self.box_places.clear();
        #[cfg(not(target_arch = "wasm32"))]
        self.reconsider_leaving(viewport);
        self.viewport = Some(viewport);
        self.set_style_window(viewport);
        if let Some(sheets) = &self.sheets {
            (sheets.choose)(self);
        }

        let Some(root) = self.root else {
            self.layout_dirty = false;
            return None;
        };

        let size = (Length::px(viewport.width), Length::px(viewport.height));
        let resolved = &self.nodes[root].resolved.layout;
        if (resolved.width, resolved.height) != size {
            let wanted = self.wanted;
            self.re_resolve(root);
            self.wanted = wanted;
        }

        let available = definite(viewport);
        // An overlay that covers the window resolves to the window's size,
        // which a resize changes.
        for at in 0..self.overlays.len() {
            if self.overlays[at].placement == Placement::Cover {
                let cover = self.overlays[at].root;
                self.re_resolve(cover);
            }
        }
        self.run_contained(true, &|tree| {
            tree.run_engine(root, available);
            for at in 0..tree.overlays.len() {
                let overlay = &tree.overlays[at];
                let space = if overlay.placement == Placement::Cover {
                    available
                } else {
                    CONTENT_SIZED
                };
                tree.run_engine(overlay.root, space);
            }
        });
        self.dirty_boxes.clear();
        self.round_child(root, Place::default());
        for at in 0..self.overlays.len() {
            self.round_child(self.overlays[at].root, Place::default());
        }

        self.layout_runs += 1;

        let clip = Rect::new(0.0, 0.0, viewport.width, viewport.height);
        #[cfg(not(target_arch = "wasm32"))]
        let clip = self.reach_of_frame(clip);
        let rects_changed =
            self.update_subtree(root, Point::default(), clip, false, Shift::default());
        let rects_changed = self.place_overlays(true) || rects_changed;
        let engine = &self.taffy;
        let settled: Vec<WidgetId> = self
            .nodes
            .iter_mut()
            .filter_map(|(id, node)| settle(engine, node).then_some(id))
            .collect();
        for id in settled {
            self.mark(id, Dirty::Paint);
        }

        self.layout_dirty = false;
        let mut revealing = Vec::new();
        for (id, node) in &mut self.nodes {
            if let Some(limit) = end_layout(node) {
                revealing.push((id, limit));
            }
        }
        for (id, limit) in revealing {
            self.measure_range(id, limit);
        }
        Some(rects_changed)
    }

    /// Lets the widget of `id`, which measures the range of its first `limit`
    /// children, choose an offset for the range of this layout.
    fn measure_range(&mut self, id: WidgetId, limit: usize) {
        let node = &self.nodes[id];
        let end = scroll_end(&self.nodes, node, limit);
        let offset = node.with_widget(|widget| widget.scroll_end_laid_out(end));
        self.range_offsets.extend(offset.map(|offset| (id, offset)));
    }

    /// Notes that `id` needs layout: the box of a fixed size around it alone
    /// when there is one, or else the whole tree.
    pub(super) fn request_layout(&mut self, id: WidgetId) {
        let mut around = self.parent_in_layout(id);
        while let Some(parent) = around {
            if self.dirty_boxes.contains(&parent) {
                return;
            }
            if self.is_fixed_box(parent) {
                break;
            }
            around = self.parent_in_layout(parent);
        }
        match around {
            Some(fixed) if self.dirty_boxes.len() < MAX_DIRTY_BOXES => self.dirty_boxes.push(fixed),
            _ => self.layout_dirty = true,
        }
    }

    /// The node whose layout places `id`, which the root and the top node of
    /// an overlay do not have.
    fn parent_in_layout(&self, id: WidgetId) -> Option<WidgetId> {
        let node = &self.nodes[id];
        self.taffy
            .parent(node.taffy)
            .and(node.parent)
            .filter(|parent| self.nodes.contains_key(*parent))
    }

    /// Whether nothing inside `id` can change its size or what is around it.
    ///
    /// Both sides are fixed by its own style, with room for the padding and the
    /// border, and it neither grows nor shrinks, because a box shrinks no
    /// further than its content.
    fn is_fixed_box(&self, id: WidgetId) -> bool {
        let layout = &self.nodes[id].resolved.layout;
        let is_auto = |length: Length| length == Length::Auto;
        if layout.shrink != 0.0
            || layout.grow != 0.0
            || layout.hidden
            || layout.display == Display::Block
            || layout.position == Position::Absolute
            || !is_auto(layout.basis)
            || !is_auto(layout.min_width)
            || !is_auto(layout.min_height)
            || !is_auto(layout.max_width)
            || !is_auto(layout.max_height)
        {
            return false;
        }
        let style = self.engine_style(self.nodes[id].taffy);
        let (Some(width), Some(height), Some(padding)) = (
            style.size.width.maybe_resolve(None, |_, _| 0.0),
            style.size.height.maybe_resolve(None, |_, _| 0.0),
            super::fixed_padding(style),
        ) else {
            return false;
        };
        let edges = (padding + style.border.resolve_or_zero(None, |_, _| 0.0)).sum_axes();
        edges.width <= width && edges.height <= height && self.parent_in_layout(id).is_some()
    }

    /// Lays out only the boxes of a fixed size that hold every node marked for
    /// layout, and returns whether any rectangle or clip changed. Returns
    /// `None`, with nothing laid out, when one of them cannot be laid out
    /// without the nodes around it.
    fn layout_boxes(&mut self) -> Option<bool> {
        if !self.covered_shares().is_empty() {
            return None;
        }
        let mut boxes = std::mem::take(&mut self.dirty_boxes);
        boxes.retain(|id| self.nodes.contains_key(*id));
        let alone = boxes.iter().all(|&id| self.lays_out_alone(id));
        let mut changed = false;
        if alone {
            for &id in &boxes {
                if !boxes
                    .iter()
                    .any(|&other| other != id && self.is_within(id, other))
                {
                    changed |= self.layout_box(id);
                }
            }
            self.layout_runs += 1;
            changed |= self.place_overlays(true);
        }
        boxes.clear();
        self.dirty_boxes = boxes;
        alone.then_some(changed)
    }

    /// Whether the box `id` still has a fixed size, shows in the main tree,
    /// has no part in how a pinning column rounds its rows, and holds no
    /// container, whose rules take a layout of their own.
    fn lays_out_alone(&self, id: WidgetId) -> bool {
        let mut top = id;
        while let Some(parent) = self.parent_in_layout(top) {
            let node = &self.nodes[parent];
            if node.pin.is_some() || node.resolved.layout.hidden {
                return false;
            }
            top = parent;
        }
        let mut contained = self.containers.iter().flat_map(|all| all.ids());
        Some(top) == self.root
            && self.is_fixed_box(id)
            && !contained.any(|inner| inner != id && self.is_within(inner, id))
            && !self
                .pinned
                .iter()
                .any(|&pinned| self.nodes.contains_key(pinned) && self.is_within(pinned, id))
    }

    /// Lays out the box `id` from its fixed size and walks what is in it.
    ///
    /// The engine treats it as a root, which loses its place in the parent. The
    /// parent stays marked there, so the next layout of it puts the box back.
    fn layout_box(&mut self, id: WidgetId) -> bool {
        let (start, parent_start) = self.place_of(id);
        let mut places = std::mem::take(&mut self.box_places);
        places.retain(|inner, _| self.nodes.contains_key(inner) && !self.is_within(inner, id));
        places.insert(id, (start, parent_start));
        self.box_places = places;

        let parent = self.nodes[id].parent.expect("a fixed box has a parent");
        self.taffy
            .mark_dirty(self.nodes[parent].taffy)
            .expect("every node has a live layout node");
        let size = self.engine_layout(id).size;
        let space = Size {
            width: size.width,
            height: size.height,
        };
        self.run_engine(id, definite(space));
        self.round_subtree(id, start, parent_start);
        let frame = self.child_frame(parent);
        let (origin, shift) = frame.child(&self.nodes[id], false);
        let shift = self.stick(id, origin, shift);
        self.walked_plane = self.plane_around(id);
        let changed = self.update_subtree(id, origin, frame.clip, false, shift);
        self.walked_plane = 0;
        self.sticks = false;
        self.end_box(id);
        changed
    }

    /// Where `id` and its parent start before rounding.
    fn place_of(&self, id: WidgetId) -> (Place, Place) {
        if let Some(&places) = self.box_places.get(id) {
            return places;
        }
        let parent = self
            .parent_in_layout(id)
            .map_or(Place::default(), |parent| self.place_of(parent).0);
        let location = self.engine_layout(id).location;
        (parent.plus(location.x, location.y), parent)
    }

    /// Ends the layout of `id` and everything in it as the pass over the whole
    /// tree does for every node.
    fn end_box(&mut self, id: WidgetId) {
        if settle(&self.taffy, &mut self.nodes[id]) {
            self.mark(id, Dirty::Paint);
        }
        if let Some(limit) = end_layout(&mut self.nodes[id]) {
            self.measure_range(id, limit);
        }
        let mut index = 0;
        while let Some(&child) = self.nodes[id].children.get(index) {
            self.end_box(child);
            index += 1;
        }
    }

    /// Returns the style that the layout engine has for `node`.
    pub(super) fn engine_style(&self, node: taffy::NodeId) -> &taffy::Style {
        self.taffy
            .style(node)
            .expect("every node has a live layout node")
    }

    /// Gives the layout engine `style` for `node`.
    pub(super) fn set_engine_style(&mut self, node: taffy::NodeId, style: taffy::Style) {
        self.taffy
            .set_style(node, style)
            .expect("every node has a live layout node");
    }

    /// Lays out with `run`, and with `asks` lets the rules of the stylesheets
    /// ask for the sizes of the containers.
    fn run_contained(&mut self, asks: bool, run: &dyn Fn(&mut WidgetTree)) {
        match &self.containers {
            Some(containers) => (containers.run)(self, asks, run),
            None => self.run_beside_covered(run),
        }
    }

    /// Lays out with `run`. Where what the system covers is added to a padding
    /// that is a share of the box around it, it runs a first time to tell how
    /// large that share is.
    pub(super) fn run_beside_covered(&mut self, run: &dyn Fn(&mut WidgetTree)) {
        let shares = self.covered_shares();
        if !shares.is_empty() {
            for (node, style) in &shares {
                self.set_engine_style(*node, style.clone());
            }
            run(self);
            for (node, mut style) in shares {
                let own = self
                    .taffy
                    .layout(node)
                    .expect("every node has a live layout node")
                    .padding;
                style.padding = self.padding_around_covered(own);
                self.set_engine_style(node, style);
            }
        }
        run(self);
    }

    /// Returns the size with its margin that the root takes in a window of the
    /// width `window`, or for its content alone, in whole pixels that hold all
    /// of it. A limit of its height in percent is a share of what its margin
    /// leaves of `room`.
    fn content_size(&mut self, root: WidgetId, window: Option<f32>, room: f32) -> Size {
        let node = self.nodes[root].taffy;
        let mut style = self.node_taffy_style(root);
        if let Length::Percent(share) = self.nodes[root].resolved.layout.max_height
            && share.is_finite()
        {
            let around = style.margin.resolve_or_zero(window, |_, _| 0.0);
            let limit = (room - around.top - around.bottom).max(0.0) * share / 100.0;
            style.max_size.height = taffy::LengthPercentageAuto::length(limit);
        }
        self.set_engine_style(node, style);
        let space = TaffySize {
            width: window.map_or(CONTENT_SIZED.width, TaffySpace::Definite),
            ..CONTENT_SIZED
        };
        self.run_contained(false, &|tree| tree.run_engine(root, space));
        let layout = self.taffy.unrounded_layout(node);
        let margin = layout.margin;
        Size {
            width: (layout.size.width + margin.left + margin.right).ceil(),
            height: (layout.size.height + margin.top + margin.bottom).ceil(),
        }
    }

    /// Runs the layout engine for the subtree of `id` in `space`.
    ///
    /// The leaf algorithm resolves the node's own size, limits, padding and
    /// border before it measures, and offers the space inside them. The sizes
    /// it treats as fixed are the node's outer ones, so they lose the same
    /// insets here and the widget is offered the content box on every axis. Its
    /// result is used only for an axis the style leaves open, but the engine
    /// calls it on the final pass regardless.
    pub(super) fn run_engine(&mut self, id: WidgetId, space: TaffySize<TaffySpace>) {
        let WidgetTree {
            nodes,
            taffy,
            measure_queries,
            measure_hits,
            scale,
            ..
        } = self;
        let layout_root = nodes[id].taffy;
        taffy
            .compute_layout_with_measure(
                layout_root,
                space,
                |inputs: LayoutInput,
                 _node: taffy::NodeId,
                 context: Option<&mut WidgetId>,
                 style: &taffy::Style|
                 -> LayoutOutput {
                    let node = context.and_then(|id| nodes.get_mut(*id));
                    let parent_width = inputs.parent_size.width;
                    let inset = (style.padding.resolve_or_zero(parent_width, |_, _| 0.0)
                        + style.border.resolve_or_zero(parent_width, |_, _| 0.0))
                    .sum_axes();
                    taffy::compute_leaf_layout(
                        inputs,
                        style,
                        |_, _| 0.0,
                        |known, available| {
                            *measure_queries += 1;
                            let measured = node.and_then(|node| {
                                let input = MeasureInput {
                                    known_width: known
                                        .width
                                        .map(|width| (width - inset.width).max(0.0)),
                                    known_height: known
                                        .height
                                        .map(|height| (height - inset.height).max(0.0)),
                                    available_width: from_engine(available.width),
                                    available_height: from_engine(available.height),
                                    scale: *scale,
                                };
                                node.measure(input, measure_hits)
                            });
                            measured
                                .map(|size| TaffySize {
                                    width: size.width,
                                    height: size.height,
                                })
                                .unwrap_or(TaffySize::ZERO)
                        },
                    )
                },
            )
            .expect("the root is a live layout node");
    }

    /// Returns the size that the content takes in a window that offers it
    /// `room`: that of the root with its margin, laid out like an overlay, and
    /// wrapped where it is wider than the room. The answer stays until a node
    /// needs layout. The layout of the window stays as it is.
    ///
    /// The next frame may lay the children of the `late` nodes out again,
    /// such as the text of a field that got a line, so they are measured
    /// afresh.
    pub(crate) fn wanted_size(&mut self, room: Size, late: &[WidgetId]) -> Size {
        if let Some((asked, Some(size))) = self.wanted
            && asked == room
        {
            return size;
        }
        let Some(root) = self.root else {
            return Size::default();
        };
        let shown = self.viewport.is_some();
        let before: Vec<(WidgetId, _)> = self
            .nodes
            .iter_mut()
            .map(|(id, node)| (id, node.set_measures_aside(shown)))
            .collect();
        let engine = self.taffy.clone();
        for node in self.unmeasured.iter().filter_map(|id| self.nodes.get(*id)) {
            self.taffy
                .mark_dirty(node.taffy)
                .expect("every node has a live layout node");
        }
        for node in late.iter().filter_map(|id| self.nodes.get(*id)) {
            for id in &node.children {
                self.taffy
                    .mark_dirty(self.nodes[*id].taffy)
                    .expect("every node has a live layout node");
            }
        }
        let layout = self.nodes[root].resolved.layout.clone();
        let mut size = self.fit_root(root, room);
        size.width = size.width.min(room.width).max(0.0);
        size.height = size.height.min(room.height).max(0.0);

        self.nodes[root].resolved.layout = layout;
        self.taffy = engine;
        for (id, aside) in before {
            self.nodes[id].restore_measures(aside);
        }
        self.wanted = Some((room, Some(size)));
        size
    }

    /// Lays the root out at its own size, at most `room` wide, and returns what
    /// [`WidgetTree::content_size`] returns for it.
    ///
    /// A padding or a margin that is a share of the width of the window makes
    /// the window wider, and its share with it. Without that share the content
    /// is as wide as the rest of the window, which tells the width of both. A
    /// limit of the root can take some of that back, and one of its height in
    /// percent is a share of the room.
    fn fit_root(&mut self, root: WidgetId, room: Size) -> Size {
        let layout = &mut self.nodes[root].resolved.layout;
        (layout.width, layout.height) = self.root_size;
        let (padding, margin) = (layout.padding, layout.margin);
        let mut size = self.content_size(root, None, room.height);

        let style = self.node_taffy_style(root);
        let spacing = |window: f32| {
            let window = Some(window);
            (
                style.padding.resolve_or_zero(window, |_, _| 0.0),
                style.margin.resolve_or_zero(window, |_, _| 0.0),
            )
        };
        let has_shares = spacing(0.0) != spacing(1.0);
        if has_shares {
            let across = |window| {
                let (padding, margin) = spacing(window);
                padding.left + padding.right + margin.left + margin.right
            };
            let share = across(1.0) - across(0.0);
            size.width = if share < 1.0 {
                let window = size.width / (1.0 - share);
                let Node {
                    resolved, theme, ..
                } = &mut self.nodes[root];
                let part = |value: LengthValue| match value.resolve(theme) {
                    Length::Percent(part) => Length::px(part / 100.0 * window).into(),
                    _ => value,
                };
                resolved.layout.padding = padding.map(part);
                resolved.layout.margin = margin.map(part);
                self.content_size(root, None, room.height).width
            } else {
                room.width
            };
        }
        if has_shares || size.width > room.width {
            let window = size.width.min(room.width);
            let (_, around) = spacing(window);
            let layout = &mut self.nodes[root].resolved.layout;
            (layout.padding, layout.margin) = (padding, margin);
            layout.width = Length::px((window - around.left - around.right).max(0.0));
            size = self.content_size(root, Some(window), room.height);
        }
        size
    }

    /// Notes that the last answer of [`WidgetTree::wanted_size`] is out of
    /// date.
    pub(crate) fn forget_wanted_size(&mut self) {
        if let Some((_, answer)) = &mut self.wanted {
            *answer = None;
        }
    }

    /// Returns whether something changed the size that
    /// [`WidgetTree::wanted_size`] returned last. It says so once for each
    /// answer.
    pub(crate) fn take_wanted_change(&mut self) -> bool {
        let changed = matches!(self.wanted, Some((_, None)));
        if changed {
            self.wanted = None;
        }
        changed
    }

    /// Writes the absolute rectangle and clip of `id` and its subtree, given
    /// the subtree's origin in paint coordinates, its clip in window
    /// coordinates and its paint shift, and returns whether any node in the
    /// subtree changed its rectangle or clip in the window.
    ///
    /// `hidden` reports whether an ancestor is hidden, which makes this node
    /// and everything below it empty. A flowing child adds the scroll offset
    /// of its parent to the shift it inherits, and an absolutely positioned
    /// child keeps it.
    ///
    /// A node is marked for painting when its rectangle or content box in
    /// paint coordinates changed, or when its clip became empty or stopped
    /// being empty, so its operations are regenerated and its old and new
    /// bounds reach the damage of the frame. A node that only moved in the
    /// window or changed its clip, which is how a scroll moves its flowing
    /// children, keeps its operations, because they hold neither: its painted
    /// bounds are queued as damage at the old and the new shift and clip,
    /// where they come near that clip, and
    /// the display list pass later wraps the moved children in an offset
    /// scope so renderers draw them at the moved position without repainting
    /// them. A move that brings back into its clip a node whose motion
    /// stopped asking for frames out of sight repaints it, so the motion
    /// resumes.
    fn update_subtree(
        &mut self,
        id: WidgetId,
        origin: Point,
        clip: Rect,
        hidden: bool,
        shift: Shift,
    ) -> bool {
        let node = self.nodes.get(id).expect("the id is a live node");
        let hidden = hidden || node.resolved.layout.hidden;
        let overflow = node.resolved.layout.overflow;

        let layout = node.layout;
        let clip = if hidden { Rect::default() } else { clip };
        let around = self.walked_plane;
        let clip = if node.plane == around {
            clip
        } else {
            self.enter_plane(id, clip, shift)
        };
        let node = self.nodes.get(id).expect("the id is a live node");
        let (paint_rect, paint_content, rect, content) = if hidden {
            Default::default()
        } else {
            let paint_rect = Rect::new(
                origin.x + layout.location.x,
                origin.y + layout.location.y,
                origin.x + layout.location.x + layout.size.width,
                origin.y + layout.location.y + layout.size.height,
            );
            let paint_content = inset(inset(paint_rect, layout.border), layout.padding);
            (
                paint_rect,
                paint_content,
                shift.rect(paint_rect),
                shift.rect(paint_content),
            )
        };

        let watchers = node.handlers.watchers.as_ref();
        let resized = !hidden
            && watchers
                .and_then(|watchers| watchers.on_exact_size.as_ref())
                .is_some_and(|watch| {
                    let exact = finite(self.engine_layout(id)).size;
                    (watch.heard.width, watch.heard.height) != (exact.width, exact.height)
                });
        let node = self.nodes.get_mut(id).expect("the id is a live node");
        let moved = node.rect != rect || node.content != content;
        let changed = moved
            || node.clip != clip
            || node.canvas != self.walked
            || node.plane != self.walked_plane;
        let repaint = node.paint_rect != paint_rect
            || node.paint_content != paint_content
            || node.clip.is_empty() != clip.is_empty();
        let shows_other = changed
            && !moved
            && !repaint
            && super::visible_part(rect, node.clip) != super::visible_part(rect, clip);
        if !repaint
            && (changed || self.sticks)
            && let Some(painted) = &mut node.painted
        {
            let room = 2.0 / self.scale;
            let alone = self.scrolling > 0
                && !self.sticks
                && painted.clip == clip
                && painted.shift.place == shift.place
                && painted.canvas == self.walked;
            let scroll = if alone { self.scrolling } else { 0 };
            let was = *painted;
            (painted.clip, painted.shift, painted.canvas) = (clip, shift, self.walked);
            painted.plane = self.walked_plane;
            let is = *painted;
            for bounds in [was, is] {
                if bounds.near_clip(room) {
                    self.pend_damage(&bounds, scroll);
                }
            }
        }
        let node = self.nodes.get_mut(id).expect("the id is a live node");
        let shift = Shift {
            place: if hidden {
                Point::default()
            } else {
                shift.place
            },
            ..shift
        };
        let place = node.paint_shift.place;
        let watched = || {
            let watchers = node.handlers.watchers.as_ref();
            watchers.is_some_and(|watchers| watchers.on_layout.is_some())
        };
        if node.paint_rect != paint_rect
            || node.paint_content != paint_content
            || (place != shift.place && watched())
            || resized
        {
            self.laid_out
                .push((id, node.paint_rect, node.paint_content, place));
        }
        node.rect = rect;
        node.content = content;
        node.clip = clip;
        node.canvas = self.walked;
        node.plane = self.walked_plane;
        if self.focused.is_some_and(|focus| focus.id == id) {
            self.editor_moved(id);
        }
        let node = self.nodes.get_mut(id).expect("the id is a live node");
        if clip.is_empty() {
            self.unacknowledged_clips.remove(&id);
            if node.clip_retest.get().is_eligibility() {
                self.armed_clip_footprints.get_mut().remove(&id);
            }
        }
        node.paint_shift = shift;
        let placed = shift.place;
        let extends = node.paint_rect != paint_rect || place != placed;
        node.paint_rect = paint_rect;
        node.paint_content = paint_content;
        if matches!(
            node.clip_retest.get(),
            ClipRetest::Direction | ClipRetest::DirectionChanged
        ) && !clip.is_empty()
        {
            let current = if self.reduced_motion || node.resolved.paint.transition.is_none() {
                &node.resolved
            } else {
                node.transition
                    .as_ref()
                    .map_or(&node.resolved, |motion| motion.animated())
            };
            let radii = if overflow.clips() {
                let outer = current
                    .paint
                    .corner_radius
                    .resolve(node.resolved_direction, &node.theme);
                let inner = inner_radii(outer, paint_rect, inset(paint_rect, layout.border));
                retain_inset_clip_outer(&mut self.inset_clip_outer_radii, id, outer, inner);
                inner
            } else {
                Corners::ZERO
            };
            if radii != node.clip_radii {
                node.clip_radii = radii;
                node.clip_retest.set(node.clip_retest.get().changed());
                self.subtree_changed.push(id);
            }
        }
        let repaint = repaint || (changed && node.stalled && node.shows());
        let frame = ChildFrame::new(
            paint_rect,
            rect,
            clip,
            overflow,
            layout.border,
            node.scroll_offset,
            shift,
        );
        let pins = node.pin.is_some();
        node.lifts = false;
        if extends {
            self.forget_extent(id);
        }
        if repaint {
            self.mark_render(id, Dirty::Paint);
        }
        if moved || repaint || shows_other {
            self.mark_a11y(id, false);
        }

        let sticks = self.sticks;
        let mut subtree_changed = changed;
        let mut index = 0;
        while let Some(child) = self
            .nodes
            .get(id)
            .and_then(|node| node.children.get(index))
            .copied()
        {
            let (origin, shift) = frame.child(&self.nodes[child], pins);
            if pins && self.pieces.is_some() {
                let was = self.nodes[child].paint_shift.place;
                if was.y - place.y != shift.place.y - placed.y {
                    self.redrawn(id);
                }
            }
            let shift = self.stick(child, origin, shift);
            subtree_changed |= self.update_subtree(child, origin, frame.clip, hidden, shift);
            self.sticks = sticks;
            index += 1;
        }
        self.walked_plane = around;
        subtree_changed
    }

    /// Lays out the subtree of the overlay whose top node is `root` with its
    /// top left corner at `origin` in the window, clipped to `window`, or
    /// empty while `hidden`, and returns whether any rectangle or clip in it
    /// changed. An overlay's paint coordinates are the window's, since no
    /// scroll view lies around it.
    pub(super) fn update_overlay(
        &mut self,
        root: WidgetId,
        origin: Point,
        window: Rect,
        hidden: bool,
    ) -> bool {
        self.update_subtree(root, origin, window, hidden, Shift::default())
    }

    /// Returns the area inside the border of `id` in its paint coordinates,
    /// which is what a node that clips its children clips them to.
    ///
    /// # Panics
    ///
    /// Panics when `id` is stale or has no live layout node, which are
    /// internal invariants for an id the caller took from the tree.
    pub(super) fn inside_border(&self, id: WidgetId) -> Rect {
        let node = &self.nodes[id];
        inset(node.paint_rect, node.layout.border)
    }

    /// Returns the area the children of `id` show in, in window
    /// coordinates: its clip, cut to the inside of its border when it clips
    /// its children. A stale id answers `None`.
    pub(super) fn children_clip(&self, id: WidgetId) -> Option<Rect> {
        self.nodes.get(id)?;
        Some(self.child_frame(id).clip)
    }

    /// Returns the origin, the clip and the shifts the walk gives the
    /// children of `id`, from the geometry the last walk left on it.
    ///
    /// # Panics
    ///
    /// Panics when `id` is stale or has no live layout node, which are
    /// internal invariants for an id taken from a live node's parent.
    fn child_frame(&self, id: WidgetId) -> ChildFrame {
        let node = &self.nodes[id];
        ChildFrame::new(
            node.paint_rect,
            node.rect,
            node.clip,
            node.resolved.layout.overflow,
            node.layout.border,
            node.scroll_offset,
            node.paint_shift,
        )
    }

    /// Rebuilds the hovered chain from the last pointer position.
    ///
    /// The layout pass and a scroll offset change both move nodes under a
    /// pointer that stays still, and no pointer event announces the move, so
    /// both rebuild the chain the same way.
    ///
    /// A rebuild never takes the hover away from a node whose hover patch
    /// changes its layout. Such a patch can move the node off the pointer,
    /// by narrowing it for example, and dropping the hover would put the
    /// node back under the pointer, so the hover would flip with every frame
    /// that lays out, and which state a frame showed would depend on how
    /// many passes ran before it. The node keeps the hover until a pointer
    /// event moves it, which makes the hover a function of the layout and
    /// the pointer events alone. A node inside a hidden or fading subtree
    /// loses the hover anyway, since no pointer can hit it again, and an
    /// ancestor outside the subtree that the rule keeps hovered keeps the
    /// hover alone.
    pub(super) fn refresh_hover(&mut self) -> bool {
        if self.retained.applying_updates || self.hover_updates_wait_for_layout() {
            self.hover_retarget = self.hover_retarget.max(HoverRetarget::Layout);
            return false;
        }
        self.refresh_hover_layout(false, None, None, false)
    }

    fn hover_updates_wait_for_layout(&self) -> bool {
        self.hover_retarget != HoverRetarget::None
            || self.hover_membership_dirty
            || !self.eligibility_clip_observations.is_empty()
            || !self.hover_clip_roots.is_empty()
            || !self.hover_response_changes.is_empty()
    }

    fn refresh_hover_layout(
        &mut self,
        removed_target: bool,
        eligibility: Option<&ClipCauses>,
        responses: Option<&HoverResponseChanges>,
        require_eligible_change: bool,
    ) -> bool {
        if self.hover_retarget != HoverRetarget::None {
            self.hover_retarget = self.hover_retarget.max(HoverRetarget::Layout);
            return false;
        }
        if let Some(pick) = self.layout_hover_target(
            self.pointer,
            eligibility,
            responses,
            require_eligible_change,
        ) {
            self.refresh_hover_from_hit(pick, removed_target, responses);
            true
        } else {
            false
        }
    }

    pub(super) fn refresh_hover_from_hit(
        &mut self,
        pick: super::interaction::HoverPick,
        removed_target: bool,
        responses: Option<&HoverResponseChanges>,
    ) {
        let target = pick.target;
        if target == self.hovered {
            self.hover_layout_pinned = false;
            self.hover_hit = pick.raw;
            self.remember_hover_regions(false);
            self.apply_hover_clip_samples();
            self.unacknowledged_clips.clear();
            if self.hover_membership_dirty {
                self.set_hover_target(target);
            }
            return;
        }
        if self.hover_membership_dirty
            && !removed_target
            && self.cascade_active()
            && std::iter::successors(target, |&id| self.pointer_parent(id))
                .any(|id| self.hovered == Some(id))
        {
            self.hover_layout_pinned = false;
            self.apply_hover_clip_samples();
            self.accept_hover_pick(pick, false);
            return;
        }
        let boundary = self.outside_withdrawn(self.hovered);
        let leaving = boundary != self.hovered;
        let target_unavailable = removed_target
            || self.hovered.is_some_and(|id| {
                self.nodes
                    .get(id)
                    .is_some_and(|node| node.interaction.has(Interaction::DISABLED))
            });
        let response_lost_at = |id| {
            responses
                .is_some_and(|changes| changes.recheck_cached || changes.responders.contains(id))
                && !self.pinned_hover_can_respond(id)
        };
        let mut response_lost = None;
        let mut inside = leaving;
        let mut next = self.hovered;
        while let Some(id) = next {
            if !self.nodes.contains_key(id) {
                break;
            }
            if Some(id) == boundary {
                inside = false;
            }
            let stays = std::iter::successors(target, |&node| self.pointer_parent(node))
                .any(|ancestor| ancestor == id);
            if !stays && !inside && self.hover_moves_layout(id) {
                let response_lost = *response_lost.get_or_insert_with(|| {
                    !target_unavailable && self.hovered.is_some_and(response_lost_at)
                });
                if leaving || target_unavailable || response_lost {
                    let candidate_lost = if !target_unavailable && self.hovered == Some(id) {
                        response_lost
                    } else {
                        response_lost_at(id)
                    };
                    if candidate_lost {
                        next = self.pointer_parent(id);
                        continue;
                    }
                    self.set_hover_target(Some(id));
                } else if self.hover_membership_dirty {
                    self.set_hover_target(self.hovered);
                }
                self.hover_layout_pinned = true;
                return;
            }
            next = self.pointer_parent(id);
        }
        self.apply_hover_clip_samples();
        self.accept_hover_pick(pick, false);
    }

    /// Returns whether the active hover of `id` changes its layout.
    fn hover_moves_layout(&self, id: WidgetId) -> bool {
        let Some(node) = self
            .nodes
            .get(id)
            .filter(|node| node.interaction.has(Interaction::HOVERED))
        else {
            return false;
        };
        let variants = node
            .variants
            .as_deref()
            .filter(|variants| variants.hovered.is_some());
        if self.cascade_active() {
            return self.stylesheet_retains_hover(id, variants.is_some());
        }
        let Some(variants) = variants else {
            return false;
        };
        let initial = crate::style::ComputedText::initial(&self.theme);
        let parent_text = node
            .parent
            .and_then(|parent| self.nodes.get(parent))
            .map_or(&initial, |parent| &parent.text);
        let font = self.font_below(node.parent);
        let compute = |state| {
            let mut style = crate::variants::resolve(&node.base, variants, state);
            let text = style.compute_text(parent_text, font, &node.theme);
            style.layout.compute_lengths(&text);
            self.take_window_size(id, &mut style);
            (style.layout, text)
        };
        let (with_layout, with_text) = compute(node.interaction);
        let mut without_hover = node.interaction;
        without_hover.set(Interaction::HOVERED, false);
        let (without_layout, without_text) = compute(without_hover);
        !with_text.same_metrics(&without_text)
            || (with_layout != without_layout
                && with_layout.to_taffy(node.resolved_direction, &node.theme)
                    != without_layout.to_taffy(node.resolved_direction, &node.theme))
    }
}

/// The end of a view's flowing content. Its paint-space viewport keeps the
/// same dimensions when an enclosing scroll translates it in the window.
fn scroll_end(nodes: &SlotMap<WidgetId, Node>, node: &Node, limit: usize) -> Point {
    let layout = &node.layout;
    let top = layout.border.top + layout.padding.top;
    let left = layout.border.left + layout.padding.left;
    let mut min_x = left;
    let (mut right, mut bottom) = (0.0f32, 0.0f32);
    for &child in node.children.iter().take(limit) {
        let child = &nodes[child];
        if !child.flows() {
            continue;
        }
        let layout = &child.layout;
        min_x = min_x.min(layout.location.x);
        bottom = bottom.max(layout.location.y + layout.size.height);
        right = right.max(layout.location.x + layout.size.width);
    }
    let (horizontal, vertical) = node.with_widget(|widget| widget.scroll_axes());
    Point {
        x: if !horizontal {
            0.0
        } else if node.resolved_direction == WritingDirection::RightToLeft {
            min_x - left
        } else {
            (right - left - node.paint_content.width()).max(0.0)
        },
        y: if vertical {
            (bottom - top - node.paint_content.height()).max(0.0)
        } else {
            0.0
        },
    }
}

/// The most boxes of a fixed size that one pass lays out on their own. More of
/// them are not worth telling apart from the whole tree.
const MAX_DIRTY_BOXES: usize = 64;

/// Lets a node whose layout ended keep the measure of its final width, and
/// returns whether its widget laid itself out again for it.
fn settle(engine: &taffy::TaffyTree<WidgetId>, node: &mut Node) -> bool {
    let layout = engine
        .layout(node.taffy)
        .expect("every node has a live layout node");
    let exact = finite(*layout).content_box_width();
    node.settle_measure(exact)
}

/// Takes the layout mark off a node that is laid out, which still has to
/// paint. Returns how many children its widget measures its range by, when it
/// does.
fn end_layout(node: &mut Node) -> Option<usize> {
    if node.dirty == Dirty::Layout {
        node.dirty = Dirty::Paint;
    }
    (node.handlers.on_reveal.is_some() && !node.owner.data().cleaned.get())
        .then(|| node.widget.scroll_range_child_limit())
        .flatten()
}

/// Where the walk places the children of one node, what it clips them to and
/// what paint shift they inherit.
struct ChildFrame {
    /// The origin every child is placed from, in paint coordinates.
    ///
    /// A scroll offset moves the flowing children in the window and adds to
    /// their shift by the same amount, so in paint coordinates they start
    /// where the absolutely positioned ones do.
    origin: Point,
    /// The clip every child inherits, in window coordinates.
    clip: Rect,
    /// The paint shift a child in the flow inherits: the node's own shift
    /// plus its scroll offset, because the child paints inside the offset
    /// scope the node's scroll produces.
    flow_shift: Shift,
    /// The paint shift an absolutely positioned child inherits, which is the
    /// node's own shift: a scroll offset does not move it.
    absolute_shift: Shift,
}

impl ChildFrame {
    /// Builds the frame of a node from its rectangle in paint and in window
    /// coordinates, its clip, its overflow, its border widths, its scroll
    /// offset and its paint shift.
    ///
    /// A node that clips its children clips them to the area inside its
    /// border, so content that scrolls or overflows never covers the border.
    fn new(
        paint_rect: Rect,
        rect: Rect,
        clip: Rect,
        overflow: Overflow,
        border: taffy::Rect<f32>,
        scroll: Point,
        shift: Shift,
    ) -> ChildFrame {
        ChildFrame {
            origin: paint_rect.origin(),
            clip: if overflow.clips() {
                clip.intersect(inset(rect, border))
            } else {
                clip
            },
            flow_shift: Shift {
                place: shift.place,
                offset: Point {
                    x: shift.offset.x - scroll.x,
                    y: shift.offset.y - scroll.y,
                },
            },
            absolute_shift: shift,
        }
    }

    /// Returns the origin and the paint shift of `child`, where `pins` tells
    /// whether the node pins one of its children.
    ///
    /// A row of a pinning column keeps its own coordinates while the rows
    /// around it come and go, so only its place changes then, and nothing in
    /// it paints again.
    fn child(&self, child: &Node, pins: bool) -> (Point, Shift) {
        if child.resolved.layout.position == Position::Absolute {
            return (self.origin, self.absolute_shift);
        }
        let (mut origin, mut shift) = (self.origin, self.flow_shift);
        if pins {
            let top = child.layout.location.y;
            shift.place.y += origin.y + top;
            origin.y = -top;
        }
        (origin, shift)
    }
}

/// Shrinks `rect` by `edges` on each side, never past an empty rectangle.
fn inset(rect: Rect, edges: taffy::Rect<f32>) -> Rect {
    let x0 = rect.x0 + edges.left;
    let y0 = rect.y0 + edges.top;
    Rect::new(
        x0,
        y0,
        (rect.x1 - edges.right).max(x0),
        (rect.y1 - edges.bottom).max(y0),
    )
}

/// A place before rounding, from the top left of the layout root.
///
/// It adds up in single precision like the places of the engine, so the end of
/// one box is the same number as the start of the next. Inside a row of a
/// pinning column it counts from the top of the row, whose own place is exact.
#[derive(Copy, Clone, Default)]
pub(super) struct Place {
    x: f32,
    /// The top of the innermost row of a pinning column around the place, or
    /// zero outside of one.
    row: f64,
    /// How far below that top the place lies.
    y: f32,
}

impl Place {
    /// Returns the place this far to the right and down.
    fn plus(self, x: f32, y: f32) -> Place {
        Place {
            x: self.x + x,
            y: self.y + y,
            ..self
        }
    }

    /// Returns how far down the place lies.
    fn down(self) -> f64 {
        self.row + f64::from(self.y)
    }

    /// Returns how many whole pixels `to` lies to the right and down of this.
    fn pixels_to(self, to: Place) -> (f32, f32) {
        let right = round(to.x.into()) - round(self.x.into());
        (right as f32, (round(to.down()) - round(self.down())) as f32)
    }
}

/// Rounds the place of an edge to a whole pixel, and up from the middle of two.
///
/// Every edge of the layout rounds here, so boxes that touch at one place
/// still touch.
fn round(place: f64) -> f64 {
    (place + 0.5).floor()
}

/// Returns how far two lengths of the engine's layout may lie apart at `place`
/// and still stand for the same.
fn slack(place: f32) -> f32 {
    (place.abs() * 1e-6).max(0.01)
}

/// Returns `layout` with the position, size, border and padding held within
/// [`LAYOUT_LIMIT`](crate::style::LAYOUT_LIMIT) either way, and a value that is not a number as zero, so
/// the rectangles a node gets from it are finite whatever the engine
/// computed from nested percentages or a widget's measured size.
fn finite(mut layout: taffy::Layout) -> taffy::Layout {
    let bound = |value: &mut f32| *value = bounded_or(*value, 0.0);
    bound(&mut layout.location.x);
    bound(&mut layout.location.y);
    bound(&mut layout.size.width);
    bound(&mut layout.size.height);
    for edges in [&mut layout.border, &mut layout.padding] {
        bound(&mut edges.left);
        bound(&mut edges.right);
        bound(&mut edges.top);
        bound(&mut edges.bottom);
    }
    layout
}

/// Notes that `id` scrolls away from the offset `from`, and returns the number of
/// its scroll, or 0 when more scroll than are kept.
fn note_scroll(scrolls: &mut Vec<Scroll>, id: WidgetId, from: Point) -> u8 {
    if !moves::FOUND {
        return 0;
    }
    let known = scrolls.iter().position(|scroll| scroll.id == id);
    if let Some(at) = known {
        scrolls[at].again = true;
        return at as u8 + 1;
    }
    if scrolls.len() == moves::MOST {
        return 0;
    }
    scrolls.push(Scroll {
        id,
        from,
        again: false,
    });
    scrolls.len() as u8
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
