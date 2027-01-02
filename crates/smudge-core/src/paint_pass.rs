//! The paint pass.
//!
//! The pass regenerates the cached operations of every node whose layout or
//! paint properties changed, and reports the pixels each one may have changed
//! as damage. Regenerating one node's operations touches no other node, so a
//! frame that changes a single box repaints that box and nothing else.
//!
//! Widgets paint in paint coordinates, which leave out the scroll offsets of
//! the enclosing scroll views. A scrolled subtree keeps its operations while
//! it scrolls, and the display list pass wraps the moving children in an
//! offset scope so renderers land them in the window. Damage, which renderers
//! consume in window coordinates, translates the painted bounds back with the
//! shift each bounds record carries.
//!
//! Damage has to cover the area a node painted last frame as well as the area
//! it paints now. The first is where stale pixels have to be cleared, and the
//! second is where new pixels appear. A node that moved therefore damages both
//! of its rectangles, and a node that only changed color damages one.

use std::cell::RefCell;
use std::collections::HashSet;

use crate::animation::{ClipCorners, ClipSource};
use crate::damage::DamageAccumulator;
use crate::geometry::{Corners, Rect};
use crate::paint::PaintOp;
use crate::style::{FontSize, Moved, Part, shown_opacity};
use crate::stylesheet::Ink;
use crate::stylesheet::cascade::Parent;
use crate::theme::ColorValue;
use crate::widget::{PaintCx, PaintExternals, Widget};

use super::picture::Damages;
use super::turned::{Arriving, CENTER, Laid, pivot};
use super::{
    Backdrop, ClipFootprint, ClipRetest, Dirty, HoverRetarget, PaintedBounds, UnacknowledgedClip,
    WidgetId, WidgetTree, retain_inset_clip_outer,
};

pub(crate) enum LateClipRetest {
    Direction,
    Eligibility,
}

impl WidgetTree {
    #[cfg(debug_assertions)]
    fn missing_text_token(&self, mut id: WidgetId) -> Option<crate::theme::ColorToken> {
        if !self.nodes[id].missing_text {
            return None;
        }
        loop {
            let node = &self.nodes[id];
            match node.resolved.text.color {
                None => id = node.parent?,
                Some(ColorValue::Token(token)) => return Some(token),
                Some(ColorValue::Literal(_)) => return None,
            }
        }
    }

    /// A direct paint takes over an already moving ink at its live sample.
    /// Stationary ink is an ordinary new target, even if the paint it
    /// replaces is still moving. Sample without advancing the owner, since
    /// it might occur later in the queue.
    /// Straight inheritance and single-source expressions walk one
    /// ancestor chain. Only a branch needs storage to avoid revisiting
    /// shared parts of a mixed expression.
    pub(super) fn ink_moving(&self, owner: WidgetId) -> bool {
        let mut next = Some(owner);
        let mut pending = Vec::new();
        let mut visited = HashSet::new();
        while let Some(id) = next.take().or_else(|| pending.pop()) {
            if (!pending.is_empty() || !visited.is_empty()) && !visited.insert(id) {
                continue;
            }
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            let Some(target) = node.resolved.text.color else {
                next = node.parent;
                continue;
            };
            let ink = self
                .cascade
                .as_ref()
                .map_or(Ink::Independent, |cascade| cascade.text_ink(id));
            if let Some(spring) = node.resolved.paint.transition_of(Moved::Text)
                && let Some(transition) = node.transition.as_deref()
                && transition
                    .sample_text_color(
                        target.provisional(&node.theme),
                        self.now,
                        false,
                        spring,
                        &ink,
                    )
                    .1
            {
                return true;
            }
            ink.visit_sources(&mut |source| {
                if source != id && next != Some(source) {
                    if let Some(other) = next {
                        pending.push(other);
                    }
                    next = Some(source);
                }
            });
        }
        false
    }

    /// Advance inherited text before consuming any paint operations, so
    /// readers see the same sample regardless of paint queue order.
    fn sample_text_transitions(&mut self) {
        if !self.transitions_mounted || self.paint_queue.is_empty() {
            return;
        }
        for i in 0..self.paint_queue.len() {
            let id = self.paint_queue[i];
            if self.nodes.get(id).is_some_and(|node| !node.clip.is_empty()) {
                self.sample_text_transition(id);
            }
        }
        if !self.overlays.is_empty() {
            self.sample_overlay_text();
        }
    }

    fn sample_text_transition(&mut self, id: WidgetId) {
        let node = &self.nodes[id];
        if node.resolved.paint.transition_of(Moved::Text).is_some()
            && let Some(transition) = node.transition.as_deref()
            && let Some(color) = node.resolved.text.color
            && self.sample_text(
                id,
                &node.resolved,
                color.provisional(&node.theme),
                transition.text_ink(),
            ) != node.text.color
        {
            self.re_resolve(id);
        }
    }

    /// A shown overlay inherits through its host's clip. Advance only
    /// the ink on that path, including on the first frame after opening
    /// when the host itself might not be queued for paint.
    fn sample_overlay_text(&mut self) {
        let mut hosts = std::mem::take(&mut self.walk);
        for i in 0..self.overlays.len() {
            let root = &self.nodes[self.overlays[i].root];
            if root.clip.is_empty() {
                continue;
            }
            let prior = hosts.len();
            let mut parent = root.parent;
            while let Some(id) = parent {
                let node = &self.nodes[id];
                if !node.clip.is_empty() {
                    break;
                }
                parent = node.parent;
                if node.transition.is_some() {
                    if hosts[..prior].contains(&id) {
                        break;
                    }
                    hosts.push(id);
                    self.sample_text_transition(id);
                }
            }
        }
        for id in hosts.drain(..) {
            let jump = self.reduced_motion
                || self.nodes[id]
                    .transition
                    .as_deref()
                    .and_then(|transition| transition.joining_text(transition.text_ink()))
                    .is_some_and(|owner| self.ink_moving(owner));
            let node = &mut self.nodes[id];
            if let Some(transition) = node.transition.as_deref_mut()
                && transition.update_text(&node.resolved, &node.theme, self.now, jump)
            {
                self.animating.push(id);
            }
        }
        self.walk = hosts;
    }

    /// Paints every queued node and adds the pixels each one may have changed
    /// to `window`.
    ///
    /// A node is painted when it is still live and its flag is not
    /// [`Dirty::Clean`], which means its layout or its paint properties
    /// changed. The pass regenerates the node's operations. A node that has the
    /// same clip and place as before, and as many operations, adds the old and
    /// the new bounds of each operation that changed to it. Any other node
    /// adds the bounds it painted last frame and the ones it paints now. A
    /// node's painted bounds are the union of its operations' bounds in the
    /// node's paint coordinates, kept together with the clip the layout pass
    /// gave it and the shift the bounds are relative to, and the two are
    /// intersected in physical pixels when the damage is finished. The
    /// operations of [`Widget::paint_inside`](crate::widget::Widget::paint_inside)
    /// keep a union of their own, which is also intersected with the node's
    /// rectangle inside its border, again in physical pixels. A child
    /// that overflows a clipping parent therefore damages only the part inside
    /// the clip, including the pixels the clip edge passes through. A node
    /// whose clip is empty, such as a hidden node, keeps no operations and its
    /// widget is not asked to paint.
    ///
    /// A node with a transition paints with the values its springs have
    /// reached at the frame's time, and one whose springs are still moving
    /// is kept for the next frame to paint again.
    ///
    /// A node drawn at a new opacity damages the painted bounds of its whole
    /// subtree, since the group the subtree is blended in changed, and so
    /// does a clipping node whose corner radii changed.
    ///
    /// Before a widget paints, the pass clears the theme's consultation flag,
    /// and after it paints, the node's `uses_tokens` flag records whether the
    /// widget resolved a token. That is how a theme switch finds the nodes
    /// that have to repaint, including widgets that resolve tokens inside
    /// their own paint.
    ///
    /// Every painted node ends [`Dirty::Clean`]. The bounds of nodes removed
    /// since the last frame, and of the subtrees a reorder restacked, are
    /// added as well.
    ///
    /// The pass reuses the queue and every node's operation buffer, so it
    /// allocates nothing once those buffers have grown to the size they need.
    ///
    /// Returns the count and any late pointer retest.
    pub(crate) fn paint(
        &mut self,
        window: &mut DamageAccumulator,
    ) -> (u32, Option<LateClipRetest>) {
        self.open_planes();
        let mut pictures = std::mem::take(&mut self.pictures);
        let mut damage = Damages {
            window: &mut *window,
            pictures: &mut pictures,
            planes: std::mem::take(&mut self.planes),
            scale: self.scale,
        };
        self.sample_text_transitions();
        self.projected_eligibility_clips.get_mut().clear();
        if !self.pending_clip_sources.is_empty() {
            self.pending_clip_sources.retain(|&id, _| {
                self.nodes
                    .get(id)
                    .is_some_and(|node| node.clip.is_empty() && !node.children.is_empty())
            });
        }
        self.hover_clip_samples.get_mut().clear();
        self.pair_eligibility_clips = false;
        if !self.holds_pointer() {
            self.eligibility_clip_observations.clear();
            self.hover_enabled_enters.clear();
        }
        self.settled_eligibility_clips.clear();
        let track_external_motion = self.pointer_inside() || self.holds_pointer();
        let mut painted = 0u32;
        let mut direction_settled = false;
        // The queue is taken out while it is walked, because finding a
        // node's rectangle inside its border reads the tree, and it is put
        // back cleared so its capacity is reused.
        let mut queue = std::mem::take(&mut self.paint_queue);
        let (mut old_ops, mut old_inner) = std::mem::take(&mut self.replaced_ops);
        for &id in &queue {
            if !self.nodes.contains_key(id) {
                continue;
            }
            let inside = self.inside_border(id);
            let parent_text_color = self
                .nodes
                .get(id)
                .filter(|node| {
                    !node.clip.is_empty()
                        && node.with_widget(Widget::uses_parent_text_color)
                        && !self.is_overlay_root(id)
                })
                .and_then(|node| node.parent)
                .map(|parent| {
                    #[cfg(debug_assertions)]
                    if let Some(token) = self.missing_text_token(parent) {
                        panic!("the theme defines no color token named {:?}", token.0);
                    }
                    ColorValue::Literal(self.nodes[parent].text.color)
                });
            #[cfg(debug_assertions)]
            let missing_text = self.missing_text_token(id);
            let joins = self
                .nodes
                .get(id)
                .filter(|node| {
                    !self.reduced_motion
                        && !node.clip.is_empty()
                        && node.resolved.paint.transition.is_some()
                })
                .and_then(|node| node.transition.as_deref())
                .map_or([false; 3], |transition| {
                    transition
                        .joining_inks()
                        .map(|source| source.is_some_and(|owner| self.ink_moving(owner)))
                });
            let Some(node) = self.nodes.get_mut(id) else {
                continue;
            };
            if node.dirty == Dirty::Clean {
                continue;
            }

            let old = node.painted.take();
            old_ops.append(&mut node.ops);
            old_inner.append(&mut node.inner_ops);

            self.externals.repaint_widget(id);
            let mut animating = false;
            if node.clip_retest.get().is_eligibility() {
                let armed = self.armed_clip_footprints.get_mut();
                if node.can_watch_clip() {
                    armed.entry(id).or_insert_with(|| ClipFootprint {
                        inside: node.paint_shift.rect(inside),
                        radii: node.clip_radii,
                    });
                } else {
                    armed.remove(&id);
                }
            }
            if node.clip.is_empty()
                && !node.children.is_empty()
                && let Some(motion) = node.transition.as_deref()
            {
                let moving = motion.radius_motion();
                if !moving.is_empty() {
                    let external = motion.external_radius_motion();
                    let resting = motion.resting_radius_motion();
                    let feedback = moving.without(external).without(resting);
                    let before = crate::animation::provisional_corners(
                        motion.animated(),
                        &node.theme,
                        node.resolved_direction,
                    );
                    let sources =
                        self.pending_clip_sources
                            .entry(id)
                            .or_insert(super::PendingClipSources {
                                before,
                                seen: ClipCorners::default(),
                                ordinary: ClipCorners::default(),
                                resting: ClipCorners::default(),
                            });
                    sources.record(external, before, ClipSource::External);
                    sources.record(feedback, before, ClipSource::HoverFeedback);
                    sources.record(resting, before, ClipSource::HoverResting);
                }
            }
            let mut backdrop = None;
            if !node.clip.is_empty() {
                node.theme.reset_consulted();
                let sample_external = track_external_motion
                    && node.can_watch_clip()
                    && (damage.planes).hold(node.plane, node.clip, self.pointer);
                let before_turn = damage.planes.turned(node.plane, id);
                let mut turn = node.resolved.paint.transform();
                let mut filter = node.resolved.paint.filter();
                let mut behind = node.resolved.paint.backdrop_filter();
                let (style, radius_settled, external_motion) = match node.transition.as_deref_mut()
                {
                    Some(transition) => {
                        let before = if sample_external {
                            transition.external_radius_motion()
                        } else {
                            ClipCorners::default()
                        };
                        let (moving, radius_settled) = transition.update_direction(
                            &node.resolved,
                            &node.theme,
                            self.now,
                            self.reduced_motion,
                            node.resolved_direction,
                            joins,
                        );
                        if moving {
                            self.animating.push(id);
                        }
                        let external = if sample_external {
                            before.union(transition.external_radius_motion())
                        } else {
                            before
                        };
                        if node.resolved.paint.transition.is_some() {
                            turn = transition.turned(self.now);
                            filter = transition.filtered(self.now);
                            behind = transition.filtered_behind(self.now);
                            (transition.animated(), radius_settled, external)
                        } else {
                            (&node.resolved, true, external)
                        }
                    }
                    None => (&node.resolved, true, ClipCorners::default()),
                };
                let mut opacity = shown_opacity(style.paint.opacity);
                if let Some(presence) = node.presence.as_deref_mut() {
                    let (factor, moving) = presence.update(self.now, self.reduced_motion);
                    opacity *= factor;
                    if moving {
                        self.animating.push(id);
                    } else if presence.exiting() {
                        self.exited.push(id);
                    }
                }
                if opacity != node.opacity {
                    node.opacity = opacity;
                    self.subtree_changed.push(id);
                }
                let filter = filter.filter(|filter| !filter.is_identity());
                let refiltered = (filter.is_some() || !self.filters.is_empty())
                    && self.filters.get(id) != filter.as_ref();
                if refiltered {
                    match filter {
                        Some(filter) => drop(self.filters.insert(id, filter)),
                        None => drop(self.filters.remove(id)),
                    }
                    if before_turn.is_none() {
                        self.subtree_changed.push(id);
                    }
                }
                backdrop = behind
                    .filter(|filter| !filter.is_identity())
                    .map(|filter| Backdrop {
                        filter,
                        rect: node.paint_rect,
                        radii: style
                            .paint
                            .corner_radius
                            .resolve(node.resolved_direction, &node.theme),
                    });
                if let Some(before) = before_turn {
                    let rect = node.paint_rect;
                    let origin = node.resolved.paint.transform_origin();
                    let by = turn
                        .unwrap_or_default()
                        .around(pivot(rect, origin.unwrap_or(CENTER)));
                    let blur = filter.map_or(0.0, |filter| filter.parts[0].max(0.0));
                    let laid = Laid { by, blur };
                    if !self.arriving.is_empty() {
                        self.arriving.retain(|one| one.id != id);
                    }
                    if let Some(from) = node.resolved.paint.fade_transform() {
                        self.arriving.push(Arriving {
                            id,
                            from,
                            at_rest: laid,
                            is_changed: refiltered,
                        });
                    } else if laid != before || refiltered {
                        self.turning.push((id, laid));
                    }
                }
                let clip_radii = if style.layout.overflow.clips() {
                    let outer = style
                        .paint
                        .corner_radius
                        .resolve(node.resolved_direction, &node.theme);
                    let inner = inner_radii(outer, node.paint_rect, inside);
                    retain_inset_clip_outer(&mut self.inset_clip_outer_radii, id, outer, inner);
                    inner
                } else {
                    Corners::ZERO
                };
                if clip_radii != node.clip_radii {
                    if !external_motion.is_empty() {
                        let before = self
                            .armed_clip_footprints
                            .get_mut()
                            .get(&id)
                            .map_or(node.clip_radii, |sample| sample.radii);
                        let changed =
                            external_motion.intersect(ClipCorners::between(before, clip_radii));
                        UnacknowledgedClip::record(
                            &mut self.unacknowledged_clips,
                            id,
                            changed,
                            before,
                        );
                    }
                    node.clip_radii = clip_radii;
                    self.subtree_changed.push(id);
                    node.clip_retest.set(node.clip_retest.get().changed());
                }
                if node.clip_retest.get() != ClipRetest::Idle
                    && (!style.layout.overflow.clips() || radius_settled)
                {
                    let original = self.armed_clip_footprints.get_mut().remove(&id);
                    let corners = node.eligibility_clip_corners.take();
                    match node.clip_retest.replace(ClipRetest::Idle) {
                        ClipRetest::DirectionChanged => direction_settled = true,
                        ClipRetest::EligibilityChanged => {
                            let completed = ClipFootprint {
                                inside: node.paint_shift.rect(inside),
                                radii: clip_radii,
                            };
                            let pointer = damage.planes.back(node.plane, self.pointer);
                            if (original.zip(pointer)).is_some_and(|(start, pointer)| {
                                start.crossed(completed, pointer, corners)
                            }) {
                                self.settled_eligibility_clips.insert(id);
                            }
                        }
                        _ => {}
                    }
                }
                let externals = RefCell::new(&mut self.externals);
                let register = |content| externals.borrow_mut().insert_for_widget(id, content);
                let resolve_part = |part| {
                    let cascade = self
                        .cascade
                        .as_deref()
                        .expect("the core stylesheet is installed");
                    let parent = Parent {
                        id,
                        style: &node.resolved,
                        text: &node.text,
                        font: FontSize {
                            parent: node.font_size,
                            scale: self.text_scale,
                        },
                        direction: node.resolved_direction,
                        theme: &node.theme,
                    };
                    cascade.resolve_part(part, parent, node.interaction, &self.theme)
                };
                let parts = self
                    .part_styles
                    .get_mut(&id)
                    .map(std::mem::take)
                    .unwrap_or_default();
                parts.read.set(0);
                let cx = PaintCx {
                    parts,
                    resolve_part: Some(&resolve_part),
                    rect: node.paint_rect,
                    content: node.paint_content,
                    style,
                    writing_direction: node.resolved_direction,
                    parent_text_color,
                    text: node.text.clone(),
                    text_read: Default::default(),
                    #[cfg(debug_assertions)]
                    missing_text,
                    theme: &node.theme,
                    now: self
                        .now
                        .checked_duration_since(self.started)
                        .unwrap_or_default()
                        .as_secs_f64(),
                    reduced_motion: self.reduced_motion,
                    focused_stop: self
                        .focused
                        .filter(|point| self.keyboard_nav && point.id == id)
                        .and_then(|point| point.stop),
                    externals: PaintExternals::Widget(&register),
                };
                #[cfg(not(target_arch = "wasm32"))]
                let shapes_window = self.framed.is_some() && self.root == Some(id);
                #[cfg(target_arch = "wasm32")]
                let shapes_window = false;
                #[cfg(not(target_arch = "wasm32"))]
                if shapes_window {
                    super::framing::reshape(
                        &mut self.shape.borrow_mut(),
                        style
                            .paint
                            .corner_radius
                            .resolve(node.resolved_direction, &node.theme),
                        style.paint.shadows.as_deref().unwrap_or_default(),
                        &node.theme,
                    );
                }
                if let Some(layers) = style.paint.shadows.as_ref().filter(|_| !shapes_window) {
                    let corners = style
                        .paint
                        .corner_radius
                        .resolve(node.resolved_direction, &node.theme);
                    let radius = corners
                        .top_left
                        .max(corners.top_right)
                        .max(corners.bottom_right)
                        .max(corners.bottom_left)
                        .max(0.0);
                    for layer in layers.iter() {
                        let rect = cx.rect.translated(layer.offset);
                        let spread = if layer.spread.is_finite() {
                            layer.spread
                        } else {
                            0.0
                        };
                        let rect = Rect::new(
                            rect.x0 - spread,
                            rect.y0 - spread,
                            rect.x1 + spread,
                            rect.y1 + spread,
                        );
                        if !rect.is_empty() {
                            node.ops.push(PaintOp::Shadow {
                                rect,
                                radius: (radius + spread).max(0.0),
                                blur: layer.blur,
                                color: layer.color.resolve(&node.theme),
                            });
                        }
                    }
                }
                node.owner.with(|| node.widget.paint(&cx, &mut node.ops));
                node.owner
                    .with(|| node.widget.paint_inside(&cx, &mut node.inner_ops));
                animating = node.owner.with(|| node.widget.animating(&cx));
                node.uses_tokens = node.theme.consulted();
                let mut cache = cx.parts;
                let measured = node.owner.with(|| node.widget.measured_parts());
                if cache.read.get() == 0 && measured.is_empty() {
                    self.part_styles.remove(&id);
                } else {
                    for part in Part::ALL {
                        if cache.read.get() & (1 << part as u8) == 0 && !measured.contains(&part) {
                            cache.styles[part as usize].take();
                        }
                    }
                    self.part_styles.insert(id, cache);
                }
                node.uses_text = cx.text_read.get();
            } else {
                // A node that paints nothing shows no theme value, and one
                // that fades out unseen is done fading.
                node.uses_tokens = false;
                node.uses_text = false;
                if node
                    .presence
                    .as_ref()
                    .is_some_and(|presence| presence.exiting())
                {
                    self.exited.push(id);
                }
            }

            let union = |ops: &[PaintOp]| {
                ops.iter()
                    .fold(Rect::default(), |bounds, op| bounds.union(op.bounds()))
            };
            let mut bounds = union(&node.ops);
            let backed = (backdrop.is_some() || !self.backdrops.is_empty())
                && self.backdrops.get(id) != backdrop.as_ref();
            if backed {
                match backdrop {
                    Some(backdrop) => drop(self.backdrops.insert(id, backdrop)),
                    None => drop(self.backdrops.remove(id)),
                }
            }
            if let Some(backdrop) = backdrop {
                bounds = bounds.union(backdrop.rect);
            }
            let inner = union(&node.inner_ops);
            node.painted = if bounds.is_empty() && inner.is_empty() {
                None
            } else {
                Some(PaintedBounds {
                    bounds,
                    inner,
                    inside: node.widget.paint_inside_clip(inside),
                    clip: node.clip,
                    shift: node.paint_shift,
                    canvas: node.canvas,
                    plane: node.plane,
                })
            };
            let place = |of: PaintedBounds| PaintedBounds {
                bounds: Rect::default(),
                inner: Rect::default(),
                ..of
            };
            let pairs = !backed
                && old.map(place) == node.painted.map(place)
                && old_ops.len() == node.ops.len()
                && old_inner.len() == node.inner_ops.len();
            if let Some(mut part) = node.painted.filter(|_| pairs) {
                for (is_inner, old, new) in [
                    (false, &old_ops, &node.ops),
                    (true, &old_inner, &node.inner_ops),
                ] {
                    part = place(part);
                    for (old, new) in old.iter().zip(new) {
                        if old == new {
                            continue;
                        }
                        let (old, new) = (old.bounds(), new.bounds());
                        let apart = old.intersect(new).is_empty();
                        let first = if apart { old } else { old.union(new) };
                        for covered in [first, new] {
                            *(if is_inner {
                                &mut part.inner
                            } else {
                                &mut part.bounds
                            }) = covered;
                            damage.add(&part);
                            if !apart {
                                break;
                            }
                        }
                    }
                }
            } else {
                for bounds in old
                    .iter()
                    .chain(node.painted.iter().filter(|_| node.painted != old))
                {
                    damage.add(bounds);
                }
            }
            old_ops.clear();
            old_inner.clear();
            node.stalled = animating && !node.shows();
            if animating && !node.stalled {
                self.animating.push(id);
            }
            let extends = node.painted != old;
            node.dirty = Dirty::Clean;
            painted += damage.painted(node.canvas);
            if extends {
                self.forget_extent(id);
            }
            self.redrawn(id);
        }
        queue.clear();
        self.paint_queue = queue;
        self.replaced_ops = (old_ops, old_inner);

        // A node drawn at a new opacity, or clipping its children to new
        // corners, changes the pixels of its whole subtree, whose operations
        // stay as they are, so the painted bounds of all of it are damage.
        let mut changed = std::mem::take(&mut self.subtree_changed);
        for root in changed.drain(..) {
            self.damage_subtree(root, &mut damage);
        }
        self.subtree_changed = changed;

        for (bounds, scroll) in self.pending_damage.drain(..) {
            damage.add_scrolled(&bounds, scroll);
        }

        if !self.arriving.is_empty() {
            self.move_arriving(&damage.planes);
        }
        let mut turning = std::mem::take(&mut self.turning);
        for &(id, _) in &turning {
            self.damage_subtree(id, &mut damage);
        }
        for &(id, laid) in &turning {
            damage.planes.turn(self.nodes[id].plane, laid);
        }
        for &(id, _) in &turning {
            self.damage_subtree(id, &mut damage);
        }
        self.planes = damage.planes;
        self.pictures = pictures;
        let turned = !turning.is_empty();
        for (id, _) in turning.drain(..) {
            self.has_turned(id);
        }
        self.turning = turning;
        // A popup that hangs on what turned shows beside it in this frame.
        if turned && self.place_overlays(false) {
            painted += self.paint(window).0;
        }

        let retest = if !self.pointer_inside() {
            None
        } else if direction_settled {
            Some(LateClipRetest::Direction)
        } else if !self.settled_eligibility_clips.is_empty() {
            Some(LateClipRetest::Eligibility)
        } else {
            None
        };
        (painted, retest)
    }

    /// Retests a stationary pointer after the frame has frozen its display
    /// list. An interaction patch is work for the next frame, not this one.
    /// Retest a clip changed by direction or disabled eligibility once its
    /// spring settles. Ordinary hover-induced radius changes do not retest
    /// the pointer, so rounding a target cannot invalidate its own hover.
    pub(crate) fn retest_pointer_after_clip(&mut self, retest: LateClipRetest) {
        match retest {
            LateClipRetest::Direction => {
                if !self.holds_pointer() && self.refresh_hover() {
                    self.follow_cached_stylesheet_hover();
                }
                self.deliver_drag_over();
                self.redeliver_dnd();
            }
            LateClipRetest::Eligibility => {
                if !self.holds_pointer()
                    && self.hover_retarget == HoverRetarget::None
                    && let Some(target) = self
                        .settled_clip_hover_target(self.pointer, &self.settled_eligibility_clips)
                {
                    self.refresh_hover_from_hit(target, false, None);
                    self.follow_cached_stylesheet_hover();
                }
            }
        }
        self.settled_eligibility_clips.clear();
    }
}

impl WidgetTree {
    /// Adds the painted bounds of `root` and every node below it to `damage`.
    fn damage_subtree(&mut self, root: WidgetId, damage: &mut Damages<'_>) {
        let mut walk = std::mem::take(&mut self.walk);
        walk.clear();
        walk.push(root);
        while let Some(id) = walk.pop() {
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            if let Some(bounds) = node.painted {
                damage.add(&bounds);
            }
            walk.extend_from_slice(&node.children);
        }
        self.walk = walk;
    }
}

/// Returns the radii of the clip inside a border: each corner's radius less
/// the wider of the two border sides that meet there, clamped at zero.
///
/// `rect` is the node's rectangle and `inside` the rectangle inside its
/// border, so their difference is the border on each side.
pub(super) fn inner_radii(outer: Corners, rect: Rect, inside: Rect) -> Corners {
    let (left, top) = (inside.x0 - rect.x0, inside.y0 - rect.y0);
    let (right, bottom) = (rect.x1 - inside.x1, rect.y1 - inside.y1);
    let shrink = |radius: f32, across: f32, down: f32| {
        let radius = radius - across.max(down);
        if radius > 0.0 { radius } else { 0.0 }
    };
    Corners {
        top_left: shrink(outer.top_left, left, top),
        top_right: shrink(outer.top_right, right, top),
        bottom_right: shrink(outer.bottom_right, right, bottom),
        bottom_left: shrink(outer.bottom_left, left, bottom),
    }
}

#[cfg(test)]
#[path = "paint_pass_tests.rs"]
mod tests;
