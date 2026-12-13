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

use crate::damage::DamageAccumulator;
use crate::geometry::{Corners, Rect};
use crate::paint::PaintOp;
use crate::style::{Part, shown_opacity};
use crate::stylesheet::Ink;
use crate::stylesheet::cascade::Parent;
use crate::theme::ColorValue;
use crate::widget::{PaintCx, PaintExternals};

use super::{DirectionClip, Dirty, PaintedBounds, WidgetId, WidgetTree};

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
            if let Some(spring) = node.resolved.paint.transition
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
        if node.resolved.paint.transition.is_some()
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
    /// to `damage`.
    ///
    /// A node is painted when it is still live and its flag is not
    /// [`Dirty::Clean`], which means its layout or its paint properties
    /// changed. The pass adds the bounds the node painted last frame to
    /// `damage`, regenerates the node's operations, and adds the bounds it
    /// paints now unless they equal the old ones, which already cover them. A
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
    /// added to `damage` as well.
    ///
    /// The pass reuses the queue and every node's operation buffer, so it
    /// allocates nothing once those buffers have grown to the size they need.
    ///
    /// Returns the count and whether the pointer needs a late retest.
    pub(crate) fn paint(&mut self, damage: &mut DamageAccumulator) -> (u32, bool) {
        self.sample_text_transitions();
        let mut painted = 0u32;
        let mut direction_clip_arrived = false;
        // The queue is taken out while it is walked, because finding a
        // node's rectangle inside its border reads the tree, and it is put
        // back cleared so its capacity is reused.
        let mut queue = std::mem::take(&mut self.paint_queue);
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
                        && node.widget.uses_parent_text_color()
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
            if let Some(bounds) = old {
                bounds.damage(damage);
            }

            self.externals.repaint_widget(id);
            node.ops.clear();
            node.inner_ops.clear();
            let mut animating = false;
            if !node.clip.is_empty() {
                node.theme.reset_consulted();
                let (style, radius_settled) = match node.transition.as_deref_mut() {
                    Some(transition) => {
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
                        if node.resolved.paint.transition.is_some() {
                            (transition.animated(), radius_settled)
                        } else {
                            (&node.resolved, true)
                        }
                    }
                    None => (&node.resolved, true),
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
                let clip_radii = if style.layout.overflow.clips() {
                    inner_radii(
                        style
                            .paint
                            .corner_radius
                            .resolve(node.resolved_direction, &node.theme),
                        node.paint_rect,
                        inside,
                    )
                } else {
                    Corners::ZERO
                };
                if clip_radii != node.clip_radii {
                    node.clip_radii = clip_radii;
                    self.subtree_changed.push(id);
                    if node.direction_clip != DirectionClip::Idle {
                        node.direction_clip = DirectionClip::Changed;
                    }
                }
                if node.direction_clip != DirectionClip::Idle
                    && (!style.layout.overflow.clips() || radius_settled)
                {
                    direction_clip_arrived |= node.direction_clip == DirectionClip::Changed;
                    node.direction_clip = DirectionClip::Idle;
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
                if let Some(layers) = &style.paint.shadows {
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
                node.widget.paint(&cx, &mut node.ops);
                node.widget.paint_inside(&cx, &mut node.inner_ops);
                animating = node.widget.animating(&cx);
                node.uses_tokens = node.theme.consulted();
                let mut cache = cx.parts;
                let measured = node.widget.measured_parts();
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
            let bounds = union(&node.ops);
            let inner = union(&node.inner_ops);
            node.painted = if bounds.is_empty() && inner.is_empty() {
                None
            } else {
                Some(PaintedBounds {
                    bounds,
                    inner,
                    inside,
                    clip: node.clip,
                    shift: node.paint_shift,
                })
            };
            if let Some(bounds) = node.painted
                && node.painted != old
            {
                bounds.damage(damage);
            }
            node.stalled = animating && !node.shows();
            if animating && !node.stalled {
                self.animating.push(id);
            }
            node.dirty = Dirty::Clean;
            painted += 1;
        }
        queue.clear();
        self.paint_queue = queue;

        // A node drawn at a new opacity, or clipping its children to new
        // corners, changes the pixels of its whole subtree, whose operations
        // stay as they are, so every descendant's painted bounds are damage.
        let mut changed = std::mem::take(&mut self.subtree_changed);
        for root in changed.drain(..) {
            self.damage_descendants(root, damage);
        }
        self.subtree_changed = changed;

        for bounds in self.pending_damage.drain(..) {
            bounds.damage(damage);
        }

        (painted, direction_clip_arrived && self.pointer_inside)
    }

    /// Retests a stationary pointer after the frame has frozen its display
    /// list. An interaction patch is work for the next frame, not this one.
    /// Only retest a direction-driven clip once, after any spring lands:
    /// retesting on every radius paint could make hover round its own target
    /// and then immediately invalidate itself.
    pub(crate) fn retest_pointer_after_direction_clip(&mut self) {
        if !self.holds_pointer() {
            self.refresh_hover();
        }
        self.deliver_drag_over();
        self.redeliver_dnd();
    }
}

impl WidgetTree {
    /// Adds the painted bounds of every descendant of `root` to `damage`.
    fn damage_descendants(&mut self, root: WidgetId, damage: &mut DamageAccumulator) {
        let mut walk = std::mem::take(&mut self.walk);
        walk.clear();
        if let Some(node) = self.nodes.get(root) {
            walk.extend_from_slice(&node.children);
        }
        while let Some(id) = walk.pop() {
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            if let Some(bounds) = node.painted {
                bounds.damage(damage);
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
