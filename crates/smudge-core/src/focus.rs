//! Keyboard focus: which node holds it, how it moves, and how keys route.
//!
//! A key first travels from the top of the focused chain down to the
//! focused node, through the capture handlers, then the focused node hears
//! it before it bubbles to its ancestors.
//! Focus moves by a press on a focusable node or by Tab navigation, and the
//! keyboard navigation mode records which of the two moved it last, so a
//! focus ring can draw for keyboard users alone. A pointer press turns the
//! mode off again.

use std::collections::BinaryHeap;
use std::rc::{Rc, Weak};

use crate::element::{FocusTarget, GestureOrder, PreparationFlag, RevealOrder};
use crate::geometry::{Point, Rect};
use crate::input::{ClipboardAction, Handled, Key, KeyEvent, TextTouch, TouchSelection};
use crate::reactive::prelude::{Get, Set};
use crate::reactive::runtime::{ContextGuard, OwnerData};
use crate::style::{Position, WritingDirection};
use crate::widget::Widget;

use super::cascade::StyleChange;
use super::interaction::Interaction;
use super::overlay::Layer;
use super::{
    Dirty, FocusPoint, FocusTrap, MeasuredBounds, MeasuredReveal, RevealCandidate, RevealDistance,
    RevealOrigin, WidgetId, WidgetTree,
};

#[cfg(test)]
#[path = "focus_tests.rs"]
mod tests;

/// Returns whether `event` is a fresh press of Enter or Space, the keys that
/// activate a control.
///
/// Releases and key repeats activate nothing, so holding a key fires a button
/// once.
fn is_activation_key(event: &KeyEvent) -> bool {
    event.pressed && !event.repeat && matches!(event.key, Key::Enter | Key::Space)
}

enum RevealScroll<'a> {
    All,
    Measured,
    Nearest,
    Check(&'a mut Option<Rect>),
}

/// Keeps equal gestures in submission order. Ordering the reusable indices
/// with a heap saved 4,477 compressed bytes in the Web build over a slice sort.
fn order_candidates<T>(
    positions: &mut Vec<(bool, GestureOrder, usize)>,
    candidates: &mut [T],
    key: impl Fn(&T) -> (bool, GestureOrder),
) {
    if candidates.is_sorted_by_key(&key) {
        return;
    }
    positions.extend(candidates.iter().enumerate().map(|(i, candidate)| {
        let (measured, order) = key(candidate);
        (measured, order, i)
    }));
    *positions = BinaryHeap::from(std::mem::take(positions)).into_sorted_vec();
    for start in 0..positions.len() {
        let mut at = start;
        loop {
            let from = std::mem::replace(&mut positions[at].2, at);
            if from == start {
                break;
            }
            candidates.swap(at, from);
            at = from;
        }
    }
    positions.clear();
}

impl RevealOrigin {
    fn owner_live(&self) -> bool {
        self.owner
            .upgrade()
            .is_some_and(|owner| !owner.cleaned.get())
    }

    fn live(&self, tree: &WidgetTree) -> bool {
        self.owner_live() && self.view.is_none_or(|id| tree.can_hold_focus(id))
    }
}

impl super::ViewScroll {
    /// Credits the part of a bound write explained by these scroll limits.
    fn account_for_clamp(&mut self, to: Point, end: Point) {
        let accounted = |old: f32, new: f32, limit: f32| {
            if new == old.clamp(limit.min(0.0), limit.max(0.0)) {
                new
            } else {
                old
            }
        };
        let applied = Point {
            x: accounted(self.offset.x, to.x, end.x),
            y: accounted(self.offset.y, to.y, end.y),
        };
        self.account_for_scroll(self.offset, applied);
    }

    /// Replaces only the contribution made by this scroll on each changed axis.
    fn account_for_scroll(&mut self, from: Point, to: Point) {
        let apply = |shift: &mut f32, expected: &mut f32, old, new| {
            if old != new {
                *shift = (*shift - old) + new;
                *expected = new;
            }
        };
        apply(&mut self.shift.x, &mut self.offset.x, from.x, to.x);
        apply(&mut self.shift.y, &mut self.offset.y, from.y, to.y);
    }
}

impl WidgetTree {
    /// Routes a key event from the focused node through its ancestors.
    ///
    /// The capture handlers on the chain hear the key first, from the top
    /// down to the focused node, and one that takes it ends the routing
    /// before bubbling begins. Bubbling gives the key to the focused node,
    /// then its parent, and so on to the root, until a handler reports [`Handled::Yes`]. With nothing holding
    /// the focus, the key starts at the root, so a shortcut mounted there
    /// hears a key pressed anywhere in the window. While a focus trap is
    /// active, a key that would start outside it, because the focus is
    /// outside it or nothing holds the focus, starts at the trap instead and
    /// bubbles from there to the root. A press of Tab or an
    /// arrow key turns the keyboard navigation mode on, whether or not a
    /// handler took the key, and an unhandled Tab or Shift+Tab moves the focus
    /// to the next or previous focusable node in tree order, confined to the
    /// active focus trap when one is mounted. Releases and every other key
    /// only route.
    ///
    /// A focused node that became disabled or hidden since it took the focus
    /// loses it first, and its own handler does not run: a disabled button
    /// must not activate from the keyboard. The key still bubbles from it to
    /// the ancestors that can hear it, so shortcuts above it keep working.
    ///
    /// Returns whether a handler or the window itself acted on the key.
    pub(crate) fn key(&mut self, event: &KeyEvent) -> Handled {
        let order = GestureOrder::now();
        if event.pressed && event.key == Key::Escape && self.release_pointer_lock() {
            return Handled::Yes;
        }
        // A drag in the air ends before Escape can reach the overlays, so
        // cancelling a drag never dismisses one underneath it.
        if event.pressed && event.key == Key::Escape && self.cancel_dnd() {
            return Handled::Yes;
        }
        // A node that lost the focus by becoming disabled or hidden still
        // anchors the next key, so shortcuts above it keep working. The key
        // starts at its parent: the node itself no longer holds the focus,
        // even if it has been enabled again since. It starts higher when
        // that parent is inside a hidden or fading subtree, above the
        // subtree, whose handlers hear nothing. With no anchor either,
        // because nothing ever held the focus or a press consumed the last
        // one, the key starts at the root of the app, also inside a frame.
        let start = match self.focused() {
            Some(focused) => Some(focused),
            None => self
                .stale_focus
                .take()
                .filter(|anchor| Some(*anchor) != self.app_root())
                .and_then(|anchor| self.nodes.get(anchor)?.parent)
                .or(self.app_root()),
        };
        let start = self.outside_withdrawn(start);
        // An active trap holds the keyboard: a key that would start outside
        // it starts at the trap, so the trap's own handlers hear it before
        // the shortcuts above it, and a control behind it never does.
        let start = self.confine_to_trap(start);
        self.drop_invalid_focus();
        let handled = match self.capture_key(start, event) {
            Handled::Yes => Handled::Yes,
            Handled::No => {
                let handled = self.route_indexed_key(start, event);
                if handled == Handled::Yes {
                    handled
                } else {
                    self.route_key(start, event, order)
                }
            }
        };
        if !event.pressed {
            return handled;
        }
        if handled != Handled::Yes && self.context_menu_key(event) {
            return Handled::Yes;
        }
        if handled != Handled::Yes && self.dismiss_on_escape(event) {
            return Handled::Yes;
        }
        match event.key {
            Key::Tab => {
                self.set_keyboard_nav(true);
                if handled != Handled::Yes {
                    self.move_focus(event.modifiers.shift, order);
                }
                Handled::Yes
            }
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => {
                self.set_keyboard_nav(true);
                handled
            }
            _ => handled,
        }
    }

    fn route_indexed_key(&mut self, start: Option<WidgetId>, event: &KeyEvent) -> Handled {
        let Some(point) = self.focused.filter(|point| start == Some(point.id)) else {
            return Handled::No;
        };
        let (Some(index), Some(owner)) = (point.stop, self.owner(point.id).cloned()) else {
            return Handled::No;
        };
        let mut handled = Handled::No;
        owner.call(|| handled = self.nodes[point.id].widget.key_at_stop(index, event));
        handled
    }

    /// Delivers the event to the capture handlers on the path from the top
    /// of `start`'s chain down to `start`, top first, and returns whether
    /// one took it.
    ///
    /// The top is the active focus trap when one is mounted, so a dialog's
    /// shortcuts are not stolen by the window behind it. Otherwise it is the
    /// nearest dialog overlay above `start`, past which bubbling never
    /// reaches either, or the root. Disabled and hidden nodes are passed
    /// over, as bubbling passes over them. Nothing captures while the
    /// focused widget holds an open input-method composition.
    fn capture_key(&mut self, start: Option<WidgetId>, event: &KeyEvent) -> Handled {
        if self
            .focused()
            .and_then(|id| self.nodes.get(id))
            .is_some_and(|node| node.with_widget(Widget::composing))
        {
            return Handled::No;
        }
        let trap = self.active_focus_trap();
        let mut path = Vec::new();
        let mut next = start;
        while let Some(id) = next {
            let Some(node) = self.nodes.get(id) else {
                break;
            };
            path.push(id);
            let dialog = self
                .overlays
                .iter()
                .any(|overlay| overlay.root == id && overlay.layer == Layer::Dialog);
            next = if Some(id) == trap || dialog {
                None
            } else {
                node.parent
            };
        }
        for id in path.into_iter().rev() {
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            if node.withdrawn() || node.interaction.has(Interaction::DISABLED) {
                continue;
            }
            let Some(owner) = self.owner(id).cloned() else {
                continue;
            };
            let handled = owner.call(|| {
                self.nodes[id]
                    .handlers
                    .watchers
                    .as_mut()
                    .and_then(|watchers| watchers.on_key_capture.as_mut())
                    .is_some_and(|handler| handler(event) == Handled::Yes)
            });
            if handled {
                return Handled::Yes;
            }
        }
        Handled::No
    }

    /// Returns the active focus trap when `start` lies outside it or is
    /// `None`, and `start` otherwise, so routed input never starts behind an
    /// active trap.
    fn confine_to_trap(&self, start: Option<WidgetId>) -> Option<WidgetId> {
        match self.active_focus_trap() {
            Some(trap) if start.is_none_or(|start| !self.is_within(start, trap)) => Some(trap),
            _ => start,
        }
    }

    /// Delivers the event to `start` and its ancestors, deepest first, and
    /// returns whether a handler took it.
    ///
    /// `start` is the node the key routes from: the focused node, the parent
    /// of the node the focus fell off of, or the root when nothing anchors
    /// the key.
    fn route_key(
        &mut self,
        start: Option<WidgetId>,
        event: &KeyEvent,
        order: GestureOrder,
    ) -> Handled {
        let mut next = start;
        // Whether the key has bubbled out of an overlay into its host, past
        // which the arrows of the nodes around the host never move the focus
        // out of the overlay.
        let mut left_overlay = false;
        // Only the nearest container that navigates with the arrows decides,
        // so a nested one keeps its keys from the one around it. Inside an
        // overlay it takes them before they bubble on, so an open menu keeps
        // them from the shortcuts around its opener. Elsewhere it takes only
        // the keys no handler above it took.
        let mut arrows_seen = false;
        let mut deferred = None;
        let mut fallback = None;
        let live_press = event.pressed && start.is_some() && start == self.focused();
        let clipboard_action = ClipboardAction::from_key(event);
        while let Some(id) = next {
            next = self.nodes.get(id).and_then(|node| node.parent);
            let arrows_here = !left_overlay;
            left_overlay |= self.is_overlay_root(id);
            // A disabled or hidden node's handlers never run, but the key keeps
            // bubbling, so shortcuts above it still work.
            if self
                .nodes
                .get(id)
                .is_some_and(|node| node.interaction.has(Interaction::DISABLED) || node.withdrawn())
            {
                continue;
            }
            // A control that activates on Enter or Space fires its press
            // handler before any key handler of its own hears the key, and a
            // handler that ran takes the key.
            if is_activation_key(event)
                && self
                    .nodes
                    .get(id)
                    .is_some_and(|node| node.handlers.activate_on_keys)
                && self.run_press(id)
            {
                return Handled::Yes;
            }
            let Some(owner) = self.owner(id).cloned() else {
                continue;
            };
            let mut handled = Handled::No;
            owner.call(|| {
                if let Some(node) = self.nodes.get_mut(id)
                    && let Some(on_key) = node.handlers.on_key.as_mut()
                {
                    handled = on_key(event, node.resolved_direction);
                }
                if handled == Handled::No
                    && let Some(action) = clipboard_action
                {
                    handled = owner.with(|| self.deliver_clipboard(id, action));
                }
            });
            if handled == Handled::Yes {
                return Handled::Yes;
            }
            if live_press
                && arrows_here
                && fallback.is_none()
                && self.nodes[id]
                    .handlers
                    .watchers
                    .as_ref()
                    .is_some_and(|watchers| watchers.on_unhandled_key.is_some())
            {
                fallback = Some(id);
            }
            if arrows_here
                && !arrows_seen
                && let Some(nav) = self.nodes.get(id).and_then(|node| node.handlers.arrows)
            {
                arrows_seen = true;
                if !self.within_overlay(id) {
                    deferred = Some((id, nav));
                } else if self.navigate_in(id, nav, event, order) {
                    return Handled::Yes;
                }
            }
            // An Escape nothing inside an open overlay took closes it before
            // it reaches the nodes around the overlay's host.
            if event.pressed
                && event.key == Key::Escape
                && let Some(at) = self
                    .overlays
                    .iter()
                    .position(|overlay| overlay.root == id && overlay.dismissible())
                && self.overlays[at].open.get()
            {
                // A tooltip or a popup drawn above this overlay, which the
                // focus is not in, closes first, as Escape does in the tree.
                let open = self.overlays[at + 1..]
                    .iter()
                    .rev()
                    .find(|overlay| {
                        overlay.transient() && overlay.open.get() && self.overlay_shown(overlay)
                    })
                    .unwrap_or(&self.overlays[at])
                    .open
                    .clone();
                open.set(false);
                return Handled::Yes;
            }
            // Nothing behind a dialog hears a key the dialog left alone.
            if self
                .overlays
                .iter()
                .any(|overlay| overlay.root == id && overlay.layer == Layer::Dialog)
            {
                break;
            }
        }
        if self.route_unhandled_key(fallback, event) {
            self.set_keyboard_nav(true);
            return Handled::Yes;
        }
        if let Some((container, nav)) = deferred
            && self.navigate_in(container, nav, event, order)
        {
            return Handled::Yes;
        }
        Handled::No
    }

    fn route_unhandled_key(&mut self, mut next: Option<WidgetId>, event: &KeyEvent) -> bool {
        while let Some(id) = next {
            let Some(node) = self.nodes.get(id) else {
                break;
            };
            next = if self.is_overlay_root(id) {
                None
            } else {
                node.parent
            };
            if node.withdrawn() || node.interaction.has(Interaction::DISABLED) {
                continue;
            }
            let Some(owner) = self.owner(id).cloned() else {
                continue;
            };
            let handled = owner.call(|| {
                self.nodes[id]
                    .handlers
                    .watchers
                    .as_mut()
                    .and_then(|watchers| watchers.on_unhandled_key.as_mut())
                    .is_some_and(|handler| handler(event) == Handled::Yes)
            });
            if handled {
                return true;
            }
        }
        false
    }

    /// Returns whether `id` lies inside an overlay, its top node included.
    fn within_overlay(&self, id: WidgetId) -> bool {
        let mut next = Some(id);
        while let Some(current) = next {
            if self.is_overlay_root(current) {
                return true;
            }
            next = self.nodes.get(current).and_then(|node| node.parent);
        }
        false
    }

    /// Returns whether an active focus trap holds the keyboard and `id`
    /// lies outside it, so a key meant for `id` would reach the trap.
    pub(crate) fn behind_trap(&self, id: WidgetId) -> bool {
        self.active_focus_trap()
            .is_some_and(|trap| !self.is_within(id, trap))
    }

    /// Delivers a clipboard action from the platform, without a key event.
    pub(crate) fn clipboard(&mut self, action: ClipboardAction) {
        self.route_from_focus(|tree, id| tree.deliver_clipboard(id, action) == Handled::Yes);
    }

    /// Runs the clipboard handler while the node's owner is current.
    fn deliver_clipboard(&mut self, id: WidgetId, action: ClipboardAction) -> Handled {
        self.nodes[id]
            .handlers
            .text
            .as_mut()
            .and_then(|text| text.clipboard.as_mut())
            .map_or(Handled::No, |handler| handler(action))
    }

    /// Delivers committed input method text to the focused node.
    ///
    /// The commit walks up from the focused node, like a key event, and the
    /// first `on_ime_commit` handler that runs takes it. A committed string
    /// can arrive with no key event at all: a commit is how an input method
    /// delivers the text the user composed, so an editor that reads keys
    /// alone would lose it. A focused node that lost the focus by becoming
    /// disabled or hidden does not hear the commit, but its ancestors still
    /// can.
    pub(crate) fn ime_commit(&mut self, text: &str) {
        self.route_from_focus(|tree, id| {
            let Some(on_ime_commit) = tree
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.text.as_mut())
                .and_then(|handlers| handlers.commit.as_mut())
            else {
                return false;
            };
            on_ime_commit(text);
            true
        });
    }

    /// Delivers a change of the composing text to the focused node.
    ///
    /// Non-empty text shows or updates the preedit, empty text clears it,
    /// which is how a canceled composition arrives. The routing is the
    /// commit's: the deepest `on_ime_preedit` handler in the focused chain
    /// takes it, and a node that can no longer hold the focus does not hear
    /// it while its ancestors still can. The input method is another program,
    /// so both ends of `cursor` move into the text and before the character
    /// they are in.
    pub(crate) fn ime_preedit(&mut self, text: &str, cursor: Option<(usize, usize)>) {
        let whole = |at| text.floor_char_boundary(at);
        let cursor = cursor.map(|(start, end)| (whole(start), whole(end)));
        self.route_from_focus(|tree, id| {
            let Some(on_ime_preedit) = tree
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.text.as_mut())
                .and_then(|handlers| handlers.preedit.as_mut())
            else {
                return false;
            };
            on_ime_preedit(text, cursor);
            true
        });
    }

    /// Runs `deliver` on the focused node and its ancestors, deepest first,
    /// and stops at the first handler that runs.
    ///
    /// The event starts at the node that held the focus when it arrived. A
    /// focused node that became disabled or hidden delivers nothing, but the
    /// event keeps bubbling past it, like a key does. While a focus trap is
    /// active, an event that would start outside it starts at the trap, as a
    /// key does, so text typed while a dialog is open never reaches an
    /// editor behind it.
    fn route_from_focus(&mut self, mut deliver: impl FnMut(&mut Self, WidgetId) -> bool) {
        let start = match self.focused() {
            Some(focused) => Some(focused),
            None => self
                .stale_focus
                .take()
                .and_then(|anchor| self.nodes.get(anchor)?.parent),
        };
        let start = self.outside_withdrawn(start);
        let start = self.confine_to_trap(start);
        self.drop_invalid_focus();
        let mut next = start;
        while let Some(id) = next {
            next = self.nodes.get(id).and_then(|node| node.parent);
            if self
                .nodes
                .get(id)
                .is_some_and(|node| node.interaction.has(Interaction::DISABLED) || node.withdrawn())
            {
                continue;
            }
            let Some(owner) = self.owner(id).cloned() else {
                continue;
            };
            let mut ran = false;
            owner.call(|| {
                ran = deliver(self, id);
            });
            if ran {
                return;
            }
        }
    }

    /// Moves the focus to the next focusable node in tree order, or to the
    /// previous one when `backwards` is set, wrapping at both ends.
    ///
    /// When the walk finds nothing to move to while a node holds the focus,
    /// which happens when the active focus trap holds no focusable node, the
    /// focus stays where it is. The node the focus lands on is scrolled into
    /// view by the next layout.
    fn move_focus(&mut self, backwards: bool, order: GestureOrder) {
        if let Some((next, wrapped)) = self.next_focusable(self.focused, backwards) {
            if self.left_window.is_none() && self.show_left_row(next, wrapped) {
                self.left_window = Some((backwards, order));
                return;
            }
            self.user_moved_focus(order);
            if self.enter_window(next, None, wrapped, backwards, order) {
                return;
            }
            if self.focused != Some(next) {
                self.focus_and_reveal(next, order);
            } else {
                self.wrapped_focus = true;
            }
        }
    }

    /// Scrolls the list that mounts only the rows near its view back to the
    /// focused row, when the focus is about to leave it for `next` from a row
    /// that does not show wholly, and returns whether it did. The rows after
    /// that one may not be mounted before that.
    fn show_left_row(&mut self, next: FocusPoint, wrapped: bool) -> bool {
        let Some(from) = self.focused else {
            return false;
        };
        let list = std::iter::successors(Some(from.id), |&id| self.nodes[id].parent)
            .find(|&id| self.nodes[id].with_widget(|widget| widget.mounts_rows_in_view(None)));
        let Some(id) = list.filter(|&id| wrapped || !self.is_within(next.id, id)) else {
            return false;
        };
        let (row, view) = (self.nodes[from.id].rect, self.nodes[id].content);
        let by = if row.y0 < view.y0 {
            row.y0 - view.y0
        } else {
            (row.y1 - view.y1).max(0.0)
        };
        if by == 0.0 || row.is_empty() {
            return false;
        }
        let at = self.nodes[id].scroll_offset;
        self.scroll_window(id, Point { y: at.y + by, ..at });
        true
    }

    /// Moves the focus on from a row that a Tab brought back into view, or
    /// finishes a Tab that entered a list, once the rows there are mounted.
    pub(crate) fn finish_tab(&mut self) {
        if let Some((backwards, order)) = self.left_window {
            self.move_focus(backwards, order);
            self.left_window = None;
        } else {
            self.finish_entering();
        }
    }

    /// Returns whether a Tab waits for rows that are not mounted yet.
    pub(crate) fn tab_waits(&self) -> bool {
        self.left_window.is_some() || self.entered_window.is_some()
    }

    /// Scrolls the outermost list around `next` that mounts only the rows near
    /// its view to the end where the focus comes in, and returns whether it
    /// moved. The first and the last row may not be mounted before that.
    /// Only the lists inside `within` count when it is given.
    ///
    /// The focus comes in when it is not in the list yet, or when it
    /// `wrapped`. A list inside a group that navigates with the arrows stays
    /// where it is, because the group chose the stop itself.
    fn enter_window(
        &mut self,
        next: FocusPoint,
        within: Option<WidgetId>,
        wrapped: bool,
        backwards: bool,
        order: GestureOrder,
    ) -> bool {
        let mut view = None;
        let mut at = Some(next.id);
        while let Some(id) = at.filter(|_| at != within) {
            let node = &self.nodes[id];
            if node.handlers.arrows.is_some() {
                return false;
            }
            if node.with_widget(|widget| widget.mounts_rows_in_view(None))
                && (wrapped || !self.focused.is_some_and(|from| self.is_within(from.id, id)))
            {
                view = Some(id);
            }
            at = node.parent;
        }
        let Some((id, end)) = view.and_then(|id| Some((id, self.scroll_end_offset(id)?))) else {
            return false;
        };
        let back = self.nodes[id].scroll_offset;
        let y = if backwards { end.y } else { 0.0 };
        if back.y == y {
            return false;
        }
        self.nodes[id].with_widget(|widget| widget.mounts_rows_in_view(Some(backwards)));
        self.scroll_window(id, Point { y, ..back });
        self.entered_window = Some((id, Some(back), backwards, order));
        true
    }

    fn scroll_window(&mut self, id: WidgetId, offset: Point) {
        self.set_scroll_offset(id, offset);
        self.run_reveal(id, offset);
    }

    /// Focuses the first or last stop of the list that a Tab entered, once
    /// the rows at that end are mounted. Without a stop there, the list goes
    /// back to where it was and the focus enters at the rows it showed.
    fn finish_entering(&mut self) {
        let Some((id, back, backwards, order)) = self.entered_window.take() else {
            return;
        };
        let mut stops = Vec::new();
        self.collect_tab_stops(id, true, &mut stops);
        let stop = if backwards {
            stops.last()
        } else {
            stops.first()
        };
        if let Some(&stop) = stop {
            if !self.enter_window(stop, Some(id), true, backwards, order) {
                self.focus_and_reveal(stop, order);
            }
        } else if let Some(back) = back {
            self.scroll_window(id, back);
            self.entered_window = Some((id, None, backwards, order));
        }
    }

    /// Focuses `id`, or clears the focus when `id` is `None`.
    ///
    /// The node that loses the focus clears its focused bit and hears
    /// `on_focus` with `false` before the node that gains it is marked and
    /// hears `on_focus` with `true`. A node that already holds the focus keeps
    /// it without hearing `on_focus` again. The keyboard focus bit follows the
    /// keyboard navigation mode. Any change consumes the key anchor a dropped
    /// focus left behind, because the focus has moved on purpose, and drops a
    /// pending request to scroll the focus into view, which a caller that
    /// wants the new focus revealed makes again.
    pub(super) fn set_focus(&mut self, id: Option<WidgetId>) {
        self.set_focus_point(id.map(FocusPoint::node));
    }

    fn set_focus_point(&mut self, point: Option<FocusPoint>) {
        if self.focused == point {
            return;
        }
        let before = self.focused;
        let old = before.map(|focus| focus.id);
        let new = point.map(|focus| focus.id);
        self.stale_focus = None;
        self.reveal_focus = false;
        self.wrapped_focus = false;
        if old != new
            && let Some(old) = old
        {
            self.set_bit(old, Interaction::FOCUSED, false);
            self.set_bit(old, Interaction::KEYBOARD_FOCUS, false);
        }
        self.focused = point;
        self.focus_revision = self.focus_revision.wrapping_add(1);
        self.editor_refocused();
        if old != new
            && let Some(new) = new
        {
            self.set_bit(new, Interaction::FOCUSED, true);
            if self.keyboard_nav {
                self.set_bit(new, Interaction::KEYBOARD_FOCUS, true);
            }
        }
        if let Some(old) = old {
            if before.is_some_and(|focus| focus.stop.is_some()) {
                self.mark(old, Dirty::Paint);
            }
            self.push_a11y(old);
        }
        if let Some(new) = new {
            if point.is_some_and(|focus| focus.stop.is_some()) {
                self.mark(new, Dirty::Paint);
            }
            self.push_a11y(new);
        }
        self.record_overlay_entry(before, new);
        self.run_focus_within(old, new, &[]);
    }

    /// Records the focus position an overlay was entered from.
    fn record_overlay_entry(&mut self, before: Option<FocusPoint>, new: Option<WidgetId>) {
        let Some(new) = new else {
            return;
        };
        for at in 0..self.overlays.len() {
            let top = self.overlays[at].root;
            if self.is_within(new, top) && before.is_none_or(|old| !self.is_within(old.id, top)) {
                self.overlays[at].entered_from = before;
            }
        }
    }

    /// Returns where the focus goes when the nodes that `leaves` names go,
    /// and whether the opener of an overlay among them has scrolled out of
    /// sight.
    ///
    /// The first active trap among them decides, and without one the overlay
    /// that the focus is in. A trap enabled again since the last layout pass
    /// counts as active, since only that pass records it.
    pub(super) fn focus_back_from(
        &self,
        leaves: impl Fn(WidgetId) -> bool,
    ) -> (Option<FocusPoint>, bool) {
        let back = self
            .focus_traps
            .iter()
            .find(|trap| leaves(trap.node) && (trap.active || self.can_hold_focus(trap.node)))
            .and_then(|trap| {
                self.trap_return(trap.node, trap.restore)
                    .filter(|back| !leaves(back.id))
                    .or(trap.restore)
            })
            .filter(|back| !leaves(back.id))
            .or_else(|| {
                let focused = self.focused().filter(|&focused| leaves(focused))?;
                self.overlay_return(focused, &leaves)
            });
        let opener_is_away = self
            .overlays
            .iter()
            .any(|overlay| leaves(overlay.root) && self.lost_its_opener(overlay));
        (back, opener_is_away)
    }

    /// Focuses the node that [`WidgetTree::focus_back_from`] returned, when
    /// nothing holds the focus and the node is not behind a trap.
    pub(super) fn give_focus_back(&mut self, (back, opener_is_away): (Option<FocusPoint>, bool)) {
        if self.focused.is_none()
            && let Some(back) = back.filter(|back| !self.behind_trap(back.id))
        {
            self.restore_focus_point(back);
            if opener_is_away {
                self.reveal_focus = false;
            }
        }
    }

    /// Ends every trap inside `id`, which fades out, so none gives the focus
    /// back later. While the focus is still inside, on kept content that may
    /// yet move, the next layout pass ends them.
    pub(super) fn end_focus_traps(&mut self, id: WidgetId) {
        if self
            .focused()
            .is_some_and(|focused| self.is_within(focused, id))
        {
            return;
        }
        for at in 0..self.focus_traps.len() {
            if self.is_within(self.focus_traps[at].node, id) {
                self.focus_traps[at].active = false;
            }
        }
    }

    /// Returns where the focus goes when `focused` goes with the nodes that
    /// `leaves` names: the node it came from into the innermost overlay
    /// around it that recorded one still alive, and otherwise none.
    fn overlay_return(
        &self,
        focused: WidgetId,
        leaves: impl Fn(WidgetId) -> bool,
    ) -> Option<FocusPoint> {
        let mut next = Some(focused);
        while let Some(current) = next {
            let back = self
                .overlays
                .iter()
                .find(|overlay| overlay.root == current)
                .and_then(|overlay| overlay.entered_from)
                .filter(|back| self.nodes.contains_key(back.id) && !leaves(back.id));
            if back.is_some() {
                return back;
            }
            next = self.nodes.get(current).and_then(|node| node.parent);
        }
        None
    }

    /// Runs `on_focus_within` of the nodes the focus left, with `false`,
    /// deepest first, and of the nodes it entered, with `true`, outermost
    /// first, as it moves from `old` to `new`, through the hosts of overlays.
    /// The nodes of `removed`, which are being removed, hear nothing.
    pub(super) fn run_focus_within(
        &mut self,
        old: Option<WidgetId>,
        new: Option<WidgetId>,
        removed: &[WidgetId],
    ) {
        let before = self
            .retained
            .focus_before
            .take()
            .unwrap_or_else(|| self.lineage(old));
        let after = self.lineage(new);
        if !self.focus_targets.is_empty() {
            for &id in &after {
                if let Some(last) = self.focus_targets.get_mut(&id) {
                    *last = self.focused;
                }
                if self.is_overlay_root(id) {
                    break;
                }
            }
        }
        let keeps = new.and_then(|new| self.selection_around(new));
        for &id in &before {
            if let Some(node) = self.nodes.get(id)
                && let Some(selection) = super::touch::touch_selection(&node.handlers)
                && Some(id) != keeps
                && !removed.contains(&id)
            {
                node.owner.call(|| selection.end(false));
            }
        }
        let left = before
            .iter()
            .filter(|id| !after.contains(id) && !removed.contains(id))
            .map(|&id| (id, false));
        let entered = after
            .iter()
            .rev()
            .filter(|id| !before.contains(id))
            .map(|&id| (id, true));
        let changes: Vec<(WidgetId, bool)> = left.chain(entered).collect();
        for &(id, inside) in &changes {
            let before = self.style_conditions(id);
            if let Some(node) = self.nodes.get_mut(id)
                && node.interaction.set(Interaction::FOCUS_WITHIN, inside)
            {
                self.styles_changed(StyleChange::Conditions(id, before));
            }
        }
        for (id, inside) in changes {
            let Some(owner) = self.owner(id).cloned() else {
                continue;
            };
            owner.call(|| {
                if let Some(handler) = self
                    .nodes
                    .get_mut(id)
                    .and_then(|node| node.handlers.on_focus_within.as_mut())
                {
                    handler(inside);
                }
            });
        }
    }

    /// Focuses `id` without a pointer press, as an accessibility action,
    /// autofocus or a restored focus does, and returns whether it took the
    /// focus.
    ///
    /// A node that is not focusable, or that cannot hold the focus because it
    /// is disabled or hidden, is left alone and `false` is returned. A node
    /// that already holds the focus keeps it. Either way a node that holds
    /// the focus afterwards is scrolled into view by the next layout.
    pub(crate) fn request_focus(&mut self, id: WidgetId) -> bool {
        if !self.valid_focus_point(FocusPoint::node(id)) {
            return false;
        }
        let order = GestureOrder::now();
        self.user_moved_focus(order);
        self.request_ordered_focus(id, order)
    }

    /// See [`App::focus_in_place`](crate::app::App::focus_in_place).
    pub(crate) fn focus_in_place(&mut self, id: WidgetId) -> bool {
        let point = FocusPoint::node(id);
        if !self.valid_focus_point(point) {
            return false;
        }
        self.user_moved_focus(GestureOrder::now());
        self.set_focus_point(Some(point));
        true
    }

    pub(crate) fn request_ordered_focus(&mut self, id: WidgetId, order: GestureOrder) -> bool {
        self.request_focus_point(FocusPoint::node(id), order)
    }

    pub(crate) fn request_focus_stop(&mut self, id: WidgetId, index: usize) -> bool {
        let point = FocusPoint::indexed(id, index);
        if !self.valid_focus_point(point) {
            return false;
        }
        self.set_keyboard_nav(true);
        let order = GestureOrder::now();
        self.user_moved_focus(order);
        self.request_focus_point(point, order)
    }

    fn request_focus_point(&mut self, point: FocusPoint, order: GestureOrder) -> bool {
        if !self.valid_focus_point(point) {
            return false;
        }
        self.focus_and_reveal(point, order);
        true
    }

    /// Prefer the recorded stop. If the widget still lives but no longer
    /// has that stop, restore its ordinary or first indexed stop instead.
    pub(super) fn restore_focus_point(&mut self, point: FocusPoint) -> bool {
        self.restore_point(point)
            .is_some_and(|point| self.request_focus_point(point, GestureOrder::now()))
    }

    fn restore_point(&self, point: FocusPoint) -> Option<FocusPoint> {
        if !self.can_hold_focus(point.id) {
            return None;
        }
        self.valid_focus_point(point)
            .then_some(point)
            .or_else(|| self.first_focus_point(point.id))
    }

    fn valid_focus_point(&self, point: FocusPoint) -> bool {
        self.can_hold_focus(point.id)
            && match point.stop {
                None => self.focusable(point.id),
                Some(index) => index < self.focus_stops(point.id),
            }
    }

    fn first_focus_point(&self, id: WidgetId) -> Option<FocusPoint> {
        if self.focusable(id) {
            Some(FocusPoint::node(id))
        } else if self.focus_stops(id) > 0 {
            Some(FocusPoint::indexed(id, 0))
        } else {
            None
        }
    }

    pub(crate) fn focus_stops(&self, id: WidgetId) -> usize {
        self.nodes
            .get(id)
            .map_or(0, |node| node.with_widget(Widget::focus_stops))
    }

    pub(crate) fn register_focus_target(&mut self, id: WidgetId) {
        if self.contains(id) {
            self.focus_targets.insert(id, None);
        }
    }

    /// Records the gesture that moved the focus, for
    /// [`RwSignal::written_since_focus_move`](crate::reactive::RwSignal::written_since_focus_move).
    /// A queued move that arrives after a newer one leaves the newer one.
    pub(super) fn user_moved_focus(&self, order: GestureOrder) {
        if let Some(owner) = self.root.and_then(|root| self.owner(root)) {
            let moved = &owner.data().scope.focus_moved;
            moved.set(moved.get().max(order.0));
        }
    }

    /// Delivers the requests of [`Element::focus_on_request`](crate::element::Element::focus_on_request)
    /// whose nodes are still mounted. A node that fades out keeps its request
    /// waiting, unspent, in case it returns before the fade ends.
    pub(super) fn resolve_focus_requests(&mut self) {
        for (id, claim, order) in std::mem::take(&mut self.pending_focus_requests) {
            let Some(owner) = self.owner(id).cloned() else {
                continue;
            };
            let lineage = self.lineage(Some(id));
            if lineage.iter().any(|&id| self.nodes[id].exit.is_some()) {
                self.pending_focus_requests.push((id, claim, order));
                continue;
            }
            if owner.call(|| claim()) && !self.behind_trap(id) {
                self.request_focus_point(FocusPoint::node(id), order);
            }
        }
    }

    pub(super) fn resolve_focus_target(&mut self) {
        let Some((primary, fallback, order)) = self.pending_focus_target.take() else {
            return;
        };
        let target = self.focus_destination(&primary).or_else(|| {
            fallback
                .as_ref()
                .and_then(|target| self.focus_destination(target))
        });
        if let Some(point) = target {
            self.focus_and_reveal(point, order);
        }
    }

    fn focus_destination(&self, target: &FocusTarget) -> Option<FocusPoint> {
        let (scope, app) = target.mounted()?;
        if !Rc::ptr_eq(&app, &self.owner(scope)?.data().scope) {
            return None;
        }
        let eligible =
            |point: FocusPoint| self.valid_focus_point(point) && !self.behind_trap(point.id);
        if let Some(last) = self.focus_targets.get(&scope).copied().flatten()
            && self.is_within(last.id, scope)
            && eligible(last)
        {
            return Some(last);
        }
        if let Some(point) = self
            .first_focus_point(scope)
            .filter(|&point| eligible(point))
        {
            return Some(point);
        }
        let mut order = Vec::new();
        self.collect_tab_stops(scope, false, &mut order);
        order.into_iter().find(|&point| eligible(point))
    }

    /// Turns the keyboard navigation mode on or off.
    ///
    /// The focused node carries the keyboard focus bit only while the mode is
    /// on, so a style can react to keyboard focus alone. A pointer press
    /// clears the mode, which clears the bit of a node that stays focused.
    pub(super) fn set_keyboard_nav(&mut self, on: bool) {
        if self.keyboard_nav == on {
            return;
        }
        self.keyboard_nav = on;
        if let Some(focused) = self.focused {
            self.set_bit(focused.id, Interaction::KEYBOARD_FOCUS, on);
            if focused.stop.is_some() {
                self.mark(focused.id, Dirty::Paint);
            }
        }
    }

    /// Returns the node that holds the keyboard focus, when one does.
    pub(crate) fn focused(&self) -> Option<WidgetId> {
        self.focused.map(|point| point.id)
    }

    pub(crate) fn focused_stop(&self) -> Option<(WidgetId, usize)> {
        let point = self.focused?;
        let stop = point.stop?;
        self.valid_focus_point(point).then_some((point.id, stop))
    }

    /// Clears the focus when the node that holds it can no longer keep it.
    ///
    /// A node that became disabled or hidden loses the focus at once, so a
    /// focus style never draws on a control that is switched off, instead of
    /// holding it until the next key event notices. The node hears
    /// `on_focus` with `false` as it goes. The node stays as the anchor the
    /// next key event bubbles from, so a shortcut above it keeps working.
    pub(super) fn drop_invalid_focus(&mut self) {
        let Some(point) = self.focused else {
            return;
        };
        if self.can_hold_focus(point.id) {
            if point.stop.is_none() || self.valid_focus_point(point) {
                return;
            }
            if self.restore_focus_point(point) {
                return;
            }
        }
        self.set_focus_point(None);
        self.stale_focus = Some(point.id);
    }

    /// Clears the focus, or moves it to the active focus trap while one is
    /// active, and drops a pending focus request and the key anchor a dropped
    /// focus left behind.
    pub(crate) fn clear_focus(&mut self, order: GestureOrder) {
        self.user_moved_focus(order);
        self.pending_focus_target = None;
        self.stale_focus = None;
        let trap = self.active_focus_trap();
        if self.focused != trap.map(FocusPoint::node)
            && trap.is_none_or(|id| !self.nodes[id].owner.data().cleaned.get())
        {
            self.activate_reveal(order);
            self.set_focus(trap);
        }
    }

    /// Returns whether the keyboard navigation mode is on.
    pub(crate) fn keyboard_nav(&self) -> bool {
        self.keyboard_nav
    }

    /// Returns the area the focused widget reports to the input method, when
    /// it reports one.
    ///
    /// The widget paints in paint coordinates, so the rectangle it reports is
    /// in paint coordinates too, and this translates it back into window
    /// coordinates with the node's shift. A focused node that has since
    /// become disabled or hidden reports none, as it would hear no key, and
    /// so does one outside an active focus trap, which hears no text.
    pub(crate) fn ime_area(&self) -> Option<Rect> {
        let focused = self.focused().filter(|&id| self.can_hold_focus(id))?;
        if self
            .active_focus_trap()
            .is_some_and(|trap| !self.is_within(focused, trap))
        {
            return None;
        }
        let node = self.nodes.get(focused)?;
        let area = node.with_widget(Widget::ime_area)?;
        Some(self.window_rect(focused, node.paint_shift.rect(area)))
    }

    /// Returns what the focused widget's text is for, as
    /// [`WidgetTree::ime_area`] gates it: ordinary text when no widget that
    /// takes keys holds the focus.
    pub(crate) fn ime_purpose(&self) -> crate::input::ImePurpose {
        let Some(focused) = self.focused().filter(|&id| self.can_hold_focus(id)) else {
            return crate::input::ImePurpose::Normal;
        };
        if self
            .active_focus_trap()
            .is_some_and(|trap| !self.is_within(focused, trap))
        {
            return crate::input::ImePurpose::Normal;
        }
        self.nodes
            .get(focused)
            .map_or(crate::input::ImePurpose::Normal, |node| {
                node.with_widget(Widget::ime_purpose)
            })
    }

    /// Returns what a finger does to the text of the focused widget, gated
    /// like [`WidgetTree::ime_area`].
    pub(crate) fn text_touch(&self) -> TextTouch {
        if let Some(selection) = self.touch_selection() {
            return selection.touch();
        }
        self.focused()
            .filter(|&id| self.can_hold_focus(id) && !self.behind_trap(id))
            .and_then(|id| self.nodes.get(id))
            .map_or(TextTouch::Idle, |node| node.with_widget(Widget::text_touch))
    }

    /// Returns the selection over many texts that has the focus.
    pub(crate) fn touch_selection(&self) -> Option<&Rc<dyn TouchSelection>> {
        let focused = self
            .focused()
            .filter(|&id| self.can_hold_focus(id) && !self.behind_trap(id))?;
        let owner = self.nodes.get(self.selection_around(focused)?)?;
        super::touch::touch_selection(&owner.handlers)
    }

    /// Returns the nearest node around `focused` that has a selection over many
    /// texts, or `None` when `focused` is an editor.
    fn selection_around(&self, focused: WidgetId) -> Option<WidgetId> {
        let edits = self
            .nodes
            .get(focused)?
            .with_widget(|widget| widget.text_editable() || widget.editor_state().is_some());
        if edits {
            return None;
        }
        std::iter::successors(Some(focused), |&id| self.pointer_parent(id)).find(|&id| {
            self.nodes
                .get(id)
                .is_some_and(|node| super::touch::touch_selection(&node.handlers).is_some())
        })
    }

    /// Returns the part of the selection over many texts that shows, its first
    /// text that does, and the origin of that one, both on the surface.
    pub(crate) fn touch_selection_place(&self) -> Option<(Rect, WidgetId, Point)> {
        let rows = |id: WidgetId| {
            let node = self.nodes.get(id)?;
            let top = node.content.y0;
            let clip = self.clip_in(id);
            let shows = !node.content.intersect(clip).is_empty();
            shows.then_some((clip.y0 - top, clip.y1 - top))
        };
        let mut place: Option<(Rect, WidgetId, Point)> = None;
        for (id, part) in self.touch_selection()?.selected(&rows) {
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            let origin = node.content.origin();
            let part = self.shown_rect(id, part.translated(origin));
            let origin = self.window_point(id, origin);
            if part.is_empty() {
                continue;
            }
            place = Some(match place {
                Some((all, first, at)) if (at.y, at.x) <= (origin.y, origin.x) => {
                    (all.union(part), first, at)
                }
                Some((all, ..)) => (all.union(part), id, origin),
                None => (part, id, origin),
            });
        }
        place
    }

    /// Tells the focused widget that the menu over its text is closed.
    pub(crate) fn close_text_menu(&mut self) {
        if let Some(selection) = self.touch_selection() {
            return selection.close_menu();
        }
        if let Some(node) = self.focused().and_then(|id| self.nodes.get_mut(id)) {
            let owner = node.owner.clone();
            owner.call(|| node.widget.close_text_menu());
        }
    }

    /// Returns the next focusable node in tree order after `from`, or the
    /// previous one when `backwards` is set, wrapping at both ends, and
    /// whether it wrapped.
    ///
    /// Without a focused node, forward navigation starts at the first
    /// focusable node and backward navigation at the last. A hidden node and
    /// its subtree are skipped, and a disabled node is skipped while its
    /// children are still visited, matching hit testing. While a focus trap
    /// is mounted, the order holds only the focusable nodes inside it, so a
    /// Tab press from outside the trap enters it and one inside it never
    /// leaves. The tree's top collapses like any container that navigates
    /// with the arrows, so a tree that is one radio group Tab enters at its
    /// chosen node, while the top of a trap and of an overlay keeps walking
    /// its own nodes, so an open menu keeps cycling.
    fn next_focusable(
        &self,
        from: Option<FocusPoint>,
        backwards: bool,
    ) -> Option<(FocusPoint, bool)> {
        let order = self.tab_order();
        let at = from.and_then(|id| order.iter().position(|&candidate| candidate == id));
        let next = at.and_then(|at| {
            let next = if backwards {
                at.checked_sub(1)?
            } else {
                at + 1
            };
            order.get(next)
        });
        let end = if backwards {
            order.last()
        } else {
            order.first()
        };
        Some((*next.or(end)?, next.is_none()))
    }

    /// Returns the stops of the Tab key in order, which lie inside the active
    /// focus trap while there is one.
    fn tab_order(&self) -> Vec<FocusPoint> {
        let mut order = Vec::new();
        let trap = self.active_focus_trap();
        if let Some(scope) = trap.or(self.root) {
            self.collect_tab_stops(scope, trap.is_some(), &mut order);
            for top in self.overlays_within(scope) {
                self.collect_tab_stops(top, true, &mut order);
            }
        }
        order
    }

    /// Returns the first widget after the focused one in the order of the Tab
    /// key whose text can be edited.
    pub(crate) fn next_editor(&self) -> Option<WidgetId> {
        let order = self.tab_order();
        let at = order.iter().position(|&stop| Some(stop) == self.focused)?;
        order[at + 1..].iter().map(|stop| stop.id).find(|&id| {
            self.nodes[id]
                .with_widget(|widget| widget.text_editable() && widget.editor_state().is_some())
        })
    }

    /// Adds the node-level stop, if explicitly focusable, followed by the
    /// widget's indexed stops in reading order.
    fn own_focus_points(&self, id: WidgetId, order: &mut Vec<FocusPoint>) {
        let node = &self.nodes[id];
        if node.interaction.has(Interaction::DISABLED) || node.owner.data().cleaned.get() {
            return;
        }
        if node.interaction.has(Interaction::FOCUSABLE) {
            order.push(FocusPoint::node(id));
        }
        order.extend(
            (0..node.with_widget(Widget::focus_stops)).map(|index| FocusPoint::indexed(id, index)),
        );
    }

    /// Appends all of the subtree's stops in paint order.
    fn collect_focusable(&self, id: WidgetId, order: &mut Vec<FocusPoint>) {
        let Some(node) = self.nodes.get(id).filter(|node| !node.withdrawn()) else {
            return;
        };
        self.own_focus_points(id, order);
        for &child in &node.children {
            self.collect_focusable(child, order);
        }
    }

    /// Appends the positions Tab visits. A group that navigates with the
    /// arrows takes one Tab entry, represented by the focused or selected
    /// eligible descendant position, the one that a focus target on the group
    /// remembers, the first one that shows, or the first one.
    pub(super) fn collect_tab_stops(&self, id: WidgetId, top: bool, order: &mut Vec<FocusPoint>) {
        let Some(node) = self.nodes.get(id).filter(|node| !node.withdrawn()) else {
            return;
        };
        self.own_focus_points(id, order);
        if !top && node.handlers.arrows.is_some() {
            let mut inside = Vec::new();
            for &child in &node.children {
                self.collect_focusable(child, &mut inside);
            }
            let selected = |point: &FocusPoint| {
                self.nodes[point.id]
                    .a11y_extra
                    .as_ref()
                    .and_then(|extra| extra.selected)
                    == Some(true)
            };
            let stop = inside
                .iter()
                .find(|&&point| Some(point) == self.focused)
                .or_else(|| inside.iter().find(|point| selected(point)))
                .or_else(|| {
                    let last = (*self.focus_targets.get(&id)?)?;
                    inside.iter().find(|&&point| point == last)
                })
                .or_else(|| {
                    inside.iter().find(|&&point| {
                        let clip = self.nodes[point.id].clip;
                        self.focus_rect(point)
                            .is_some_and(|rect| !rect.intersect(clip).is_empty())
                    })
                })
                .or_else(|| inside.first());
            order.extend(stop);
            return;
        }
        for &child in &node.children {
            self.collect_tab_stops(child, false, order);
        }
    }

    /// Only a live, enabled node outside a hidden subtree can hold focus.
    ///
    /// A node only clipped out of view, for example scrolled away, keeps it.
    pub(super) fn can_hold_focus(&self, id: WidgetId) -> bool {
        self.can_receive_input(id) && !self.nodes[id].owner.data().cleaned.get()
    }

    /// Returns the position of each node in its parent's children, from the
    /// root's child down to the focused node, together with its optional
    /// stop index. The focused root gives an empty path. With no focus,
    /// returns `None`.
    pub(crate) fn focus_path(&self) -> Option<(Vec<usize>, Option<usize>)> {
        let point = self.focused?;
        let mut current = point.id;
        let mut path = Vec::new();
        while let Some(parent) = self.nodes.get(current)?.parent {
            let children = &self.nodes.get(parent)?.children;
            path.push(children.iter().position(|&child| child == current)?);
            current = parent;
        }
        path.reverse();
        Some((path, point.stop))
    }

    /// Focuses the node that `path`, as [`WidgetTree::focus_path`] gives it,
    /// leads to from the root.
    ///
    /// The node takes it when it is focusable, can hold the focus and lies
    /// inside the active focus trap, if one is mounted. Then the autofocus
    /// requests of every node that is visible now are dropped, so the next
    /// layout pass does not move the focus away again. A request whose node
    /// is hidden stays queued, to resolve when the node shows. Returns
    /// whether the node took the focus.
    pub(crate) fn restore_focus(&mut self, (path, stop): &(Vec<usize>, Option<usize>)) -> bool {
        let Some(mut id) = self.root else {
            return false;
        };
        for &index in path {
            let Some(&child) = self.nodes.get(id).and_then(|node| node.children.get(index)) else {
                return false;
            };
            id = child;
        }
        if self
            .active_focus_trap()
            .is_some_and(|trap| !self.is_within(id, trap))
            || !self.restore_focus_point(FocusPoint { id, stop: *stop })
        {
            return false;
        }
        let mut pending = std::mem::take(&mut self.pending_autofocus);
        pending.retain(|&request| self.hidden_in_tree(request));
        self.pending_autofocus = pending;
        true
    }

    /// Queues an autofocus request for the node `id`, to resolve once a
    /// layout pass has laid it out visible.
    ///
    /// A node's element calls this at mount. The request is resolved once,
    /// when [`WidgetTree::resolve_autofocus`] runs and finds the node
    /// visible, and a later frame never asks again.
    pub(crate) fn queue_autofocus(&mut self, id: WidgetId) {
        self.pending_autofocus.push(id);
        self.autofocused.push(id);
    }

    /// Queues a request to focus the first focusable node inside `id`, as
    /// [`Element::autofocus_first`](crate::element::Element::autofocus_first)
    /// asks, to resolve once a layout pass has laid it out visible.
    pub(crate) fn queue_focus_first(&mut self, id: WidgetId) {
        self.pending_focus_first.push(id);
        self.focus_first.push(id);
    }

    /// Asks again for the focus every node inside `top` asked for when it
    /// mounted, for itself or for the first focusable node inside it, as an
    /// overlay that shows again after it began to fade out does.
    pub(crate) fn requeue_focus_first(&mut self, top: WidgetId) {
        for at in 0..self.autofocused.len() {
            let id = self.autofocused[at];
            if self.is_within(id, top) && !self.pending_autofocus.contains(&id) {
                self.pending_autofocus.push(id);
            }
        }
        for at in 0..self.focus_first.len() {
            let id = self.focus_first[at];
            if self.is_within(id, top) && !self.pending_focus_first.contains(&id) {
                self.pending_focus_first.push(id);
            }
        }
    }

    /// Focuses the first focusable node inside each node that asked for it
    /// and has been laid out visible, unless the focus is already inside
    /// it. It runs after the autofocus requests of the frame, so a node
    /// that asked for the focus itself keeps it.
    fn resolve_focus_first(&mut self) {
        if self.pending_focus_first.is_empty() {
            return;
        }
        let mut pending = std::mem::take(&mut self.pending_focus_first);
        let mut ready = Vec::new();
        pending.retain(|&id| {
            let hidden = self.hidden_in_tree(id);
            if !hidden {
                ready.push(id);
            }
            hidden
        });
        self.pending_focus_first = pending;
        for id in ready {
            if self
                .focused()
                .is_some_and(|focused| self.is_within(focused, id))
            {
                continue;
            }
            let mut order = Vec::new();
            self.collect_tab_stops(id, false, &mut order);
            for top in self.overlays_within(id) {
                self.collect_tab_stops(top, true, &mut order);
            }
            if let Some(&first) = order.iter().find(|point| point.id != id) {
                self.request_focus_point(first, GestureOrder::now());
            }
        }
    }

    /// Focuses the node that mounted with autofocus and has been laid out
    /// visible.
    ///
    /// A request whose node is hidden, or sits under a hidden ancestor,
    /// stays queued until a layout pass finds it visible. The other requests
    /// are walked in paint order, and the last one that can hold the focus
    /// wins, so when several nodes show in one frame the node painted last
    /// takes it. While a focus trap is mounted, only a node inside it can
    /// win, so a node that mounts elsewhere cannot pull the focus out of the
    /// trap. A visible request that cannot hold the focus, because its node
    /// is disabled, is skipped and an earlier node then wins; a skipped
    /// request is dropped and never asked again.
    pub(super) fn resolve_autofocus(&mut self) {
        self.resolve_requested_autofocus();
        self.resolve_focus_first();
    }

    /// Resolves the autofocus requests, as
    /// [`WidgetTree::resolve_autofocus`] describes.
    fn resolve_requested_autofocus(&mut self) {
        if self.pending_autofocus.is_empty() {
            return;
        }
        let mut pending = std::mem::take(&mut self.pending_autofocus);
        let mut ready = Vec::new();
        pending.retain(|&id| {
            let hidden = self.hidden_in_tree(id);
            if !hidden {
                ready.push(id);
            }
            hidden
        });
        self.pending_autofocus = pending;
        if ready.is_empty() {
            return;
        }
        let Some(root) = self.root else {
            return;
        };
        let trap = self.active_focus_trap();
        let mut order = Vec::new();
        self.collect_pending(root, &ready, &mut order);
        for top in self.overlays_within(root) {
            self.collect_pending(top, &ready, &mut order);
        }
        for id in order.into_iter().rev() {
            if trap.is_some_and(|trap| !self.is_within(id, trap)) {
                continue;
            }
            if self
                .first_focus_point(id)
                .is_some_and(|point| self.request_focus_point(point, GestureOrder::now()))
            {
                return;
            }
        }
    }

    /// Returns `id`, or the parent of the outermost node from `id` up that
    /// is withdrawn, so an event that would start inside a hidden or fading
    /// subtree starts above it and no handler inside it hears the event.
    pub(super) fn outside_withdrawn(&self, id: Option<WidgetId>) -> Option<WidgetId> {
        let mut start = id;
        let mut next = id;
        while let Some(current) = next {
            let Some(node) = self.nodes.get(current) else {
                break;
            };
            next = node.parent;
            if node.withdrawn() {
                start = node.parent;
            }
        }
        start
    }

    /// Returns whether the node `id` is mounted and neither it nor one of its
    /// ancestors is hidden or fading out.
    pub(crate) fn shown(&self, id: WidgetId) -> bool {
        self.nodes.contains_key(id) && !self.hidden_in_tree(id)
    }

    /// Returns whether the live node `id` or one of its ancestors is hidden.
    ///
    /// A stale id counts as visible, so a caller that resolves it finds
    /// nothing there.
    fn hidden_in_tree(&self, id: WidgetId) -> bool {
        let mut next = Some(id);
        while let Some(current) = next {
            let Some(node) = self.nodes.get(current) else {
                return false;
            };
            if node.withdrawn() {
                return true;
            }
            next = node.parent;
        }
        false
    }

    /// Marks the mounted node `id` as a focus trap.
    ///
    /// While a trap is the last one mounted and not hidden, Tab movement is
    /// confined to its subtree, keys start there when the focus is outside
    /// it, and a press outside it does not move the focus out. Removing the
    /// node ends the trap, restores the one mounted before it, and returns
    /// the focus to the node that held it when the trap became active.
    /// Hiding the trap returns the focus the same way, and showing it again
    /// records the focus anew; see [`WidgetTree::resolve_focus_traps`].
    pub(crate) fn push_focus_trap(&mut self, id: WidgetId) {
        let active = self.can_hold_focus(id);
        self.focus_traps.push(FocusTrap {
            node: id,
            restore: if active { self.focused } else { None },
            active,
        });
    }

    /// Records the focus of every trap that became able to hold it since the
    /// last look, and gives it back for every trap that stopped being able
    /// to.
    ///
    /// A trap that shows, or whose disabled state or hidden ancestor no
    /// longer keeps it from the focus, records the node that holds the focus
    /// now. A trap that hides, or becomes disabled, returns the focus to the
    /// node it recorded, when the focus sits inside the trap or nowhere and
    /// that node can still take it, except behind a dialog that still
    /// shows: then it waits, so the focus goes back once the dialog closes.
    /// The layout pass calls this, because that is where a hidden state
    /// lands, before an autofocus request inside a trap that just showed
    /// moves the focus in.
    pub(super) fn resolve_focus_traps(&mut self) {
        for at in 0..self.focus_traps.len() {
            let trap = self.focus_traps[at];
            let active = self.can_hold_focus(trap.node);
            if active == trap.active {
                continue;
            }
            let focus_inside = self
                .focused()
                .is_none_or(|focused| self.is_within(focused, trap.node));
            if active {
                self.focus_traps[at].active = true;
                self.focus_traps[at].restore = self.focused;
                continue;
            }
            let back = self
                .trap_return(trap.node, trap.restore)
                .filter(|_| focus_inside);
            // A trap that turned disabled under a dialog still showing gives
            // nothing back behind the dialog: it stays active, so the focus
            // goes back once the dialog closes.
            if back.is_some_and(|back| self.behind_trap(back.id)) {
                continue;
            }
            self.focus_traps[at].active = false;
            if let Some(back) = back {
                self.restore_focus_point(back);
            }
        }
    }

    /// Returns the trap that keyboard movement is confined to, when one is
    /// active.
    ///
    /// The last mounted trap wins. A trap that cannot hold the focus,
    /// because it became disabled or hidden or sits under a hidden ancestor,
    /// yields to the one mounted before it, and so does one that a dialog
    /// drawn above it hides. Without one, the topmost dialog that shows
    /// confines movement, as one whose content is disabled does, and with
    /// no dialog either, movement ranges the whole tree. The hidden trap's
    /// own subtree is out of reach either way.
    pub(super) fn active_focus_trap(&self) -> Option<WidgetId> {
        self.focus_traps
            .iter()
            .rev()
            .map(|trap| trap.node)
            .find(|&trap| self.can_hold_focus(trap) && self.within_reach(trap))
            .or_else(|| {
                self.a11y_tops()
                    .next()
                    .filter(|&top| Some(top) != self.root)
            })
    }

    /// Returns whether `id` is `ancestor` or one of its descendants.
    pub(super) fn is_within(&self, id: WidgetId, ancestor: WidgetId) -> bool {
        let mut next = Some(id);
        while let Some(current) = next {
            if current == ancestor {
                return true;
            }
            next = self.nodes.get(current).and_then(|node| node.parent);
        }
        false
    }

    /// Moves the focus among the focusable nodes inside `container` as
    /// `nav` and `event` ask, and returns whether it moved.
    ///
    /// Along an [`ArrowNav::Axis`] the arrows of that axis step to the next
    /// or the previous focusable node inside it; with
    /// [`ArrowNav::Linear`] every arrow steps: Down and Right to the next,
    /// Up and Left to the previous. Left and Right swap in a right-to-left
    /// container. Both modes wrap at the ends. Home and End go to the first
    /// and last, and a letter goes to the next node whose accessible name
    /// starts with it. Page Up and Page Down step through a column by what the
    /// scroll view that `container` is or lies in shows. With the focus outside
    /// the container, as on the node that opened a menu, the first step goes to
    /// the first node or the last. Disabled and hidden nodes are passed
    /// over, and so are the overlays the container's content opened. An
    /// [`on_arrow_focus`](crate::element::Element::on_arrow_focus) handler
    /// of the node each landing resolves to runs before the focus moves,
    /// even when it already holds the focus.
    fn navigate_in(
        &mut self,
        container: WidgetId,
        nav: super::interaction::ArrowNav,
        event: &KeyEvent,
        activation: GestureOrder,
    ) -> bool {
        use super::interaction::ArrowNav;
        use crate::style::Direction;
        if !event.pressed {
            return false;
        }
        let focused = self.focused;
        let mut order = Vec::new();
        self.collect_focusable(container, &mut order);
        order.retain(|point| point.id != container);
        if order.is_empty() {
            return false;
        }
        let at = order.iter().position(|&id| Some(id) == focused);
        let last = order.len() - 1;
        let step = |forward: bool| match at {
            Some(at) if forward => (at + 1) % order.len(),
            Some(at) => (at + last) % order.len(),
            None if forward => 0,
            None => last,
        };
        let rtl = self.nodes[container].resolved_direction == WritingDirection::RightToLeft;
        let target = match &event.key {
            Key::ArrowDown => match nav {
                ArrowNav::Axis(Direction::Column) | ArrowNav::Linear => Some(step(true)),
                ArrowNav::Axis(Direction::Row) => None,
            },
            Key::ArrowUp => match nav {
                ArrowNav::Axis(Direction::Column) | ArrowNav::Linear => Some(step(false)),
                ArrowNav::Axis(Direction::Row) => None,
            },
            Key::ArrowRight => match nav {
                ArrowNav::Axis(Direction::Row) | ArrowNav::Linear => Some(step(!rtl)),
                ArrowNav::Axis(Direction::Column) => None,
            },
            Key::ArrowLeft => match nav {
                ArrowNav::Axis(Direction::Row) | ArrowNav::Linear => Some(step(rtl)),
                ArrowNav::Axis(Direction::Column) => None,
            },
            Key::Home => Some(0),
            Key::End => Some(last),
            Key::PageUp | Key::PageDown if nav == ArrowNav::Axis(Direction::Column) => {
                at.and_then(|at| self.page_from(container, &order, at, event.key == Key::PageDown))
            }
            Key::Character(text)
                if !event.modifiers.control && !event.modifiers.alt && !event.modifiers.meta =>
            {
                let mut letters = text.chars();
                let (Some(letter), None) = (letters.next(), letters.next()) else {
                    return false;
                };
                let starts = |id: WidgetId| {
                    self.nodes
                        .get(id)
                        .and_then(|node| node.a11y_label.as_deref())
                        .and_then(|label| label.chars().next())
                        .is_some_and(|first| first.to_lowercase().eq(letter.to_lowercase()))
                };
                let from = at.map_or(0, |at| at + 1);
                (0..order.len())
                    .map(|offset| (from + offset) % order.len())
                    .find(|&index| starts(order[index].id))
            }
            _ => None,
        };
        let Some(target) = target else {
            return false;
        };
        let landing = order[target];
        if let Some(owner) = self.owner(landing.id).cloned() {
            owner.call(|| {
                if let Some(on_arrow_focus) = self
                    .nodes
                    .get_mut(landing.id)
                    .and_then(|node| node.handlers.on_arrow_focus.as_mut())
                {
                    on_arrow_focus();
                }
            });
        }
        self.set_keyboard_nav(true);
        self.user_moved_focus(activation);
        self.request_focus_point(landing, activation)
    }

    /// Returns the last of `order` that the scroll view which `container` is or
    /// lies in can show together with the one at `at`, after it with `forward`
    /// and before it otherwise. It is the one beside it where the view shows no
    /// more, and `None` without such a view.
    fn page_from(
        &self,
        container: WidgetId,
        order: &[FocusPoint],
        at: usize,
        forward: bool,
    ) -> Option<usize> {
        let page = std::iter::successors(Some(container), |&id| self.pointer_parent(id))
            .map(|id| &self.nodes[id])
            .find(|node| node.handlers.on_reveal.is_some())
            .map(|node| self.uncovered(node.content.intersect(node.clip)))?
            .height();
        let from = self.focus_rect(order[at])?;
        let shown = |to: usize| {
            self.focus_rect(order[to])
                .is_some_and(|to| to.y1.max(from.y1) - to.y0.min(from.y0) <= page)
        };
        let last = order.len() - 1;
        Some(if forward {
            (at + 1..=last)
                .take_while(|&to| shown(to))
                .last()
                .unwrap_or((at + 1).min(last))
        } else {
            (0..at)
                .rev()
                .take_while(|&to| shown(to))
                .last()
                .unwrap_or(at.saturating_sub(1))
        })
    }

    /// Returns where the focus goes when the trap at `node` ends: the node
    /// that opened the overlay the trap sits in, when it can take the focus,
    /// and otherwise `restore`, the node that held the focus when the trap
    /// began. An overlay opened from another one, as a menu of a menu bar
    /// opened while the one beside it closed, so goes back to its own
    /// opener.
    pub(super) fn trap_return(
        &self,
        node: WidgetId,
        restore: Option<FocusPoint>,
    ) -> Option<FocusPoint> {
        let mut next = Some(node);
        while let Some(id) = next {
            if self.is_overlay_root(id) {
                let host = self.nodes.get(id).and_then(|node| node.parent);
                if let Some(host) = host.filter(|&host| self.can_hold_focus(host)) {
                    if let Some(saved) = restore.filter(|point| point.id == host) {
                        return Some(saved);
                    }
                    if let Some(point) = self.first_focus_point(host) {
                        return Some(point);
                    }
                }
                break;
            }
            next = self.nodes.get(id).and_then(|node| node.parent);
        }
        restore
    }

    /// Returns the top nodes of the overlays that show and that a node inside
    /// `scope` opened, in the order they draw, which follow the scope's
    /// own nodes in the focus order.
    pub(super) fn overlays_within(&self, scope: WidgetId) -> Vec<WidgetId> {
        self.overlays
            .iter()
            .filter(|overlay| self.overlay_shown(overlay))
            .map(|overlay| overlay.root)
            .filter(|&top| top != scope && self.is_within(top, scope))
            .collect()
    }

    /// Appends the nodes of `pending` that the subtree holds, in paint order.
    ///
    /// A hidden node and its subtree are skipped, because a hidden node
    /// cannot hold the focus.
    fn collect_pending(&self, id: WidgetId, pending: &[WidgetId], order: &mut Vec<WidgetId>) {
        let Some(node) = self.nodes.get(id) else {
            return;
        };
        if node.withdrawn() {
            return;
        }
        if pending.contains(&id) {
            order.push(id);
        }
        for &child in &node.children {
            self.collect_pending(child, pending, order);
        }
    }

    /// Moves focus and asks the next layout to scroll it into view.
    ///
    /// The request waits for the layout because the rectangles it reads are
    /// only current once the frame has laid out the move that came with it,
    /// such as a node an autofocus request just showed. See
    /// [`WidgetTree::resolve_reveal`].
    fn focus_and_reveal(&mut self, point: FocusPoint, order: GestureOrder) {
        let reveal = self.activate_reveal(order) || !self.measured_reveal_pending();
        self.set_focus_point(Some(point));
        self.reveal_focus = reveal;
        self.reveal_pending |= reveal;
    }

    /// Scrolls the ancestors of the focused node that asked for it so the
    /// node is in view, when a focus move requested it, and then the
    /// ancestors of a node that asked to show a rectangle of itself through
    /// [`Element::reveal`](crate::element::Element::reveal) so that rectangle
    /// is in view.
    ///
    /// The walk goes up from the focused node. Every ancestor with an
    /// `on_reveal` handler that the node flows in, rather than sits in
    /// absolutely positioned, moves its offset on each axis by the least
    /// that brings the target inside its content box. An oversized target
    /// aligns to the box's top or horizontal reading start, with the offset
    /// clamped to the scroll range. What the system's bars and the on-screen
    /// keyboard cover does not count as part of the box. The target starts as
    /// the focused node's rectangle. After each scroll, the next ancestor
    /// reveals only the part the inner ancestor shows. Each ancestor's handler
    /// runs in its owner with the new offset, and only if that offset changed.
    ///
    /// A focused node that cannot hold the focus, because it or an ancestor
    /// is hidden or it is disabled, scrolls nothing. A later pass in this
    /// frame can reapply the reveals if layout changed the geometry.
    pub(super) fn resolve_reveal(&mut self) {
        if self.reveal_focus {
            self.scroll_to_focus();
        }
        for index in 0..self.nearest_reveals.len() {
            let (id, rect, order) = self.nearest_reveals[index];
            if self.can_hold_focus(id) {
                self.activate_reveal(order);
                self.reveal_local_rect(id, rect, RevealScroll::Nearest);
            }
        }
        if let Some((id, rect, order)) = self.fixed_reveal
            && self.can_hold_focus(id)
        {
            if let Some(order) = order {
                self.activate_reveal(order);
            }
            self.reveal_local_rect(id, rect, RevealScroll::All);
        }
    }

    fn scroll_to_focus(&mut self) {
        if let Some(focused) = self.focused.filter(|point| self.can_hold_focus(point.id))
            && let Some(target) = self.focus_rect(focused)
        {
            self.reveal_rect(focused.id, target, RevealScroll::All);
        }
    }

    fn deliver_measured_reveal(&mut self) {
        let Some(mut request) = self.measured_reveal.take() else {
            return;
        };
        let (id, query, geometry) = &mut request;
        if let MeasuredBounds::Applied { rect, moved, .. } = geometry.bounds {
            if !geometry.tracking_offsets
                && moved
                && self.can_measure_reveal(*id, geometry.origin.as_ref())
            {
                self.apply_measured_rect(*id, rect, geometry, false);
            }
        } else {
            let moved =
                geometry.tracking_offsets && self.update_reveal_views(*id, geometry, false).0;
            if moved && matches!(geometry.bounds, MeasuredBounds::Pending) {
                return;
            }
            let Some(rect) = self.measure_reveal(*id, &**query, geometry.origin.as_ref()) else {
                return;
            };
            self.apply_measured_rect(*id, rect, geometry, moved);
        }
        self.measured_reveal = Some(request);
    }

    /// Records the offsets before a bound write so delivery can distinguish a
    /// rejection from a clamp, including one explained only after reflow.
    ///
    /// The binding also writes an offset that stayed when only the range
    /// changed, which changes how far a reader can scroll the node.
    pub(crate) fn set_bound_scroll_offset(&mut self, id: WidgetId, offset: Point) {
        if let Some((target, _, _)) = &self.measured_reveal
            && self
                .nodes
                .get(id)
                .is_some_and(|node| node.scroll_offset != offset)
            && self.is_within(*target, id)
            && let Some(mut request) = self.measured_reveal.take()
        {
            let (target, _, geometry) = &mut request;
            if !geometry.tracking_offsets {
                self.update_reveal_views(*target, geometry, false);
            }
            if let Some(view) = geometry.tracked_view(id)
                && let Some(end) = self.scroll_end_offset(id)
            {
                view.account_for_clamp(offset, end);
            }
            self.measured_reveal = Some(request);
        }
        self.mark_scroll_room(id);
        self.set_scroll_offset(id, offset);
    }

    fn can_measure_reveal(&self, id: WidgetId, origin: Option<&RevealOrigin>) -> bool {
        self.can_hold_focus(id) && origin.is_none_or(|origin| origin.live(self))
    }

    fn measure_reveal(
        &self,
        id: WidgetId,
        query: &super::RevealQuery,
        origin: Option<&RevealOrigin>,
    ) -> Option<Rect> {
        let live = || self.can_measure_reveal(id, origin);
        if !live() {
            return None;
        }
        let mut height = f32::INFINITY;
        let mut child = id;
        while let Some(parent) = self.pointer_parent(child) {
            let view = &self.nodes[parent];
            if self.nodes[child].resolved.layout.position != Position::Absolute
                && view.handlers.on_reveal.is_some()
            {
                height = height.min(view.content.height());
            }
            child = parent;
        }
        let rect = self.nodes[id].with_widget(|widget| query(widget, height))?;
        live().then_some(rect)
    }

    fn apply_measured_rect(
        &mut self,
        id: WidgetId,
        rect: Rect,
        geometry: &mut MeasuredReveal,
        rejected: bool,
    ) {
        if !rejected {
            geometry.tracking_offsets = false;
        }
        let partial = rejected
            || self
                .reveal_local_rect(id, rect, RevealScroll::Measured)
                .beyond
                != Point::default();
        geometry.bounds = MeasuredBounds::Applied {
            rect,
            moved: false,
            partial,
        };
    }

    pub(crate) fn focus_stop_rect(&self, id: WidgetId, index: usize) -> Option<Rect> {
        if index >= self.focus_stops(id) {
            return None;
        }
        self.shown_focus_rect(FocusPoint::indexed(id, index))
    }

    /// Returns an upright rectangle in the window around what
    /// [`WidgetTree::focus_rect`] returns.
    pub(super) fn shown_focus_rect(&self, point: FocusPoint) -> Option<Rect> {
        let rect = self.focus_rect(point)?;
        Some(self.window_rect(point.id, rect))
    }

    /// Returns the rectangle of the focus point in the coordinates that the
    /// rectangle of its node has.
    pub(super) fn focus_rect(&self, point: FocusPoint) -> Option<Rect> {
        let node = self.nodes.get(point.id)?;
        match point.stop {
            None => Some(node.rect),
            Some(index) => node
                .with_widget(|widget| widget.stop_rect(index))
                .map(|rect| rect.translated(node.content.origin())),
        }
    }

    /// Asks the tree to show `rect`, relative to the content box of `id`, in
    /// the scroll views around the node, as [`WidgetTree::resolve_reveal`]
    /// does for the focused node. A later request replaces it.
    pub(crate) fn request_rect_reveal(&mut self, id: WidgetId, rect: Rect, order: GestureOrder) {
        self.stage_ordered_reveal(id, order, RevealCandidate::Fixed(rect));
    }

    /// Scanning the batch at each submission took 50 ms for 16,000 fixed
    /// rectangles. Only a batch containing a caret needs per-binding arbitration.
    pub(crate) fn stage_ordered_reveal(
        &mut self,
        id: WidgetId,
        order: GestureOrder,
        bounds: RevealCandidate,
    ) {
        if matches!(
            bounds,
            RevealCandidate::Measured {
                caret: false,
                origin: None,
                ..
            }
        ) {
            if self.draining_before <= Some(order) {
                self.draining_before = None;
            }
            self.reveals_ordered &=
                self.reveal_order < Some(order) && self.last_measured_order() <= Some(order);
        } else {
            self.draining_before = None;
            self.reveals_ordered = false;
        }
        self.staged_reveals.push((id, order, bounds));
    }

    fn last_measured_order(&self) -> Option<GestureOrder> {
        let (_, order, bounds) = self.staged_reveals.last()?;
        matches!(bounds, RevealCandidate::Measured { .. }).then_some(*order)
    }

    pub(crate) fn request_measured_reveal(
        &mut self,
        id: WidgetId,
        order: RevealOrder,
        query: Box<super::RevealQuery>,
    ) {
        if !order.retired.replace(true) {
            let origin = self
                .prepared_reveal
                .take_if(|_| self.reveal_order == Some(order.gesture))
                .map(|(_, origin)| origin);
            if self.nodes.contains_key(id) {
                self.stage_ordered_reveal(
                    id,
                    order.gesture,
                    RevealCandidate::Measured {
                        caret: false,
                        query,
                        origin,
                    },
                );
            }
        } else if self.reveal_order == Some(order.gesture)
            && let Some((target, active, _)) = &mut self.measured_reveal
            && *target == id
        {
            *active = query;
        } else if let Some((target, _, RevealCandidate::Measured { query: staged, .. })) = self
            .staged_reveals
            .iter_mut()
            .find(|(target, gesture, bounds)| {
                *gesture == order.gesture
                    && matches!(bounds, RevealCandidate::Measured { origin, .. }
                        if *target == id || (origin.is_some() && self.nodes.contains_key(id)))
            })
        {
            *target = id;
            *staged = query;
        }
    }

    pub(crate) fn withdraw_reveal(&mut self, id: WidgetId, order: GestureOrder) {
        if !self.reveals_ordered || self.last_measured_order() >= Some(order) {
            self.staged_reveals
                .retain(|(target, gesture, ..)| *target != id || *gesture != order);
        }
        if self.reveal_order == Some(order) {
            self.measured_reveal.take_if(|(target, _, _)| *target == id);
        }
    }

    /// Asks only the nearest containing scroll view to show the rectangle.
    /// A later request for the same node replaces and reorders it.
    pub(crate) fn request_nearest_reveal(
        &mut self,
        id: WidgetId,
        request: Option<(Rect, GestureOrder)>,
    ) {
        self.nearest_reveals.retain(|(other, ..)| *other != id);
        if let Some((rect, order)) = request {
            self.nearest_reveals.push((id, rect, order));
            self.reveal_pending = true;
        }
    }

    /// Retires requests applied by this frame. A hidden local target waits
    /// for the layout that shows it instead of polling while hidden.
    pub(super) fn retire_nearest_reveals(&mut self) {
        let mut nearest = std::mem::take(&mut self.nearest_reveals);
        nearest.retain(|(id, ..)| self.hidden_in_tree(*id));
        self.nearest_reveals = nearest;
    }

    /// Whether an unapplied reveal has a target this frame could show.
    pub(super) fn has_reveal_request(&self) -> bool {
        self.wrapped_focus
            || self.has_staged_destinations()
            || !self.reveal_preparations.is_empty()
            || self.fixed_reveal.is_some()
            || self.measured_reveal.is_some()
            || self
                .nearest_reveals
                .iter()
                .any(|(id, ..)| self.can_hold_focus(*id))
    }

    /// Replaces a queued wrap when a newer gesture claims a destination.
    pub(super) fn activate_reveal(&mut self, order: GestureOrder) -> bool {
        if self.reserve_reveal_order(order) {
            self.wrapped_focus = false;
            return true;
        }
        false
    }

    /// Retires older measured navigation while preserving an independent focus reveal.
    pub(crate) fn reserve_reveal_order(&mut self, order: GestureOrder) -> bool {
        let claim = Some(order);
        if self.reveal_order >= claim {
            return false;
        }
        self.fixed_reveal.take_if(|(_, _, order)| order.is_none());
        self.draining_before = None;
        self.recheck_reveals = true;
        self.wrapped_focus = self.wrapped_focus && !self.measured_reveal_pending();
        self.reveal_order = claim;
        self.reveal_accepted = false;
        if let Some((pending, _)) = self.prepared_reveal.take() {
            pending.retire();
        }
        self.measured_reveal = None;
        true
    }

    pub(crate) fn prepare_reveal(
        &mut self,
        order: GestureOrder,
        flag: PreparationFlag,
        owner: Weak<OwnerData>,
        view: Option<WidgetId>,
        prepare: Box<dyn FnOnce() -> bool>,
    ) {
        let origin = RevealOrigin { owner, view };
        if !origin.owner_live() {
            flag.retire();
        } else if flag.waiting() {
            self.draining_before = None;
            self.reveals_ordered = false;
            self.reveal_preparations
                .push((order, flag, origin, prepare));
        }
    }

    /// A newer callback can still change visibility before an earlier request runs.
    pub(crate) fn retire_stale_reveals(&mut self) {
        let attached = |origin: &RevealOrigin| {
            origin.owner_live() && origin.view.is_none_or(|id| self.nodes.contains_key(id))
        };
        if let Some((pending, origin)) = &self.prepared_reveal
            && (!pending.waiting() || !attached(origin))
        {
            pending.retire();
            self.prepared_reveal = None;
        }
        if let Some((_, _, geometry)) = &self.measured_reveal
            && let Some(origin) = &geometry.origin
            && !attached(origin)
        {
            self.measured_reveal = None;
        }
        if self.reveals_ordered && !self.recheck_reveals && !self.layout_is_dirty() {
            return;
        }
        self.recheck_reveals = false;
        let current = |order, reserved| {
            if reserved {
                !self.reveal_accepted && self.reveal_order == Some(order)
            } else {
                self.reveal_order < Some(order)
            }
        };
        self.reveal_preparations
            .retain(|(order, flag, origin, ..)| {
                if !attached(origin) {
                    flag.retire();
                    return false;
                }
                flag.waiting() && current(*order, flag.caret)
            });
        let staged = &mut self.staged_reveals;
        let latest = &mut self.caret_submissions;
        if staged
            .iter()
            .any(|(_, _, bounds)| matches!(bounds, RevealCandidate::Measured { caret: true, .. }))
        {
            for (index, (id, order, candidate)) in staged.iter().enumerate() {
                if !matches!(candidate, RevealCandidate::Measured { caret: false, .. }) {
                    let last = latest.entry(*id).or_insert(index);
                    if staged[*last].1 <= *order {
                        *last = index;
                    }
                }
            }
        }
        let mut index = 0;
        staged.retain(|(id, order, candidate)| {
            let current_index = index;
            index += 1;
            if !matches!(candidate, RevealCandidate::Measured { caret: false, .. })
                && latest.get(id).is_some_and(|&i| i != current_index)
            {
                return false;
            }
            match candidate {
                RevealCandidate::Fixed(_) => true,
                RevealCandidate::Measured { caret, origin, .. } => {
                    current(*order, *caret || origin.is_some())
                        && origin.as_ref().is_none_or(attached)
                        && self.nodes.contains_key(*id)
                }
            }
        });
        latest.clear();
    }

    pub(crate) fn has_staged_destinations(&self) -> bool {
        !self.staged_reveals.is_empty()
    }

    pub(crate) fn has_deferred_reveals(&mut self) -> bool {
        self.has_staged_destinations() || self.awaiting_measured_reveal()
    }

    fn awaiting_measured_reveal(&mut self) -> bool {
        self.prepared_reveal
            .take_if(|(order, _)| order.retired.strong_count() == 0);
        !self.reveal_preparations.is_empty()
            || self.prepared_reveal.is_some()
            || self.measured_reveal.is_some()
    }

    /// Ordinary rectangles replace one another before layout, including a last
    /// target that focus may still show. Leave competing destinations staged
    /// until layout and its handlers have settled.
    pub(crate) fn take_ordinary_batch(&mut self) -> bool {
        if self.awaiting_measured_reveal() {
            return false;
        }
        let Some(mut latest) = self.staged_reveals.last() else {
            return true;
        };
        for request in self.staged_reveals.iter().rev() {
            if !matches!(request.2, RevealCandidate::Fixed(_)) {
                return false;
            }
            if request.1 > latest.1 {
                latest = request;
            }
            if self.reveals_ordered {
                break;
            }
        }
        if let &(id, order, RevealCandidate::Fixed(rect)) = latest {
            self.fixed_reveal = Some((id, rect, Some(order)));
            self.reveal_pending = true;
            self.staged_reveals.clear();
        }
        true
    }

    /// Orders the settled batch once so missing destinations can fall back
    /// by popping the next candidate. Dropping a callback can enqueue updates.
    pub(crate) fn order_reveals(&mut self, mut end: usize) -> usize {
        self.retire_stale_reveals();
        if !self.reveals_ordered {
            order_candidates(
                &mut self.reveal_sort,
                &mut self.reveal_preparations,
                |(order, ..)| (false, *order),
            );
            order_candidates(
                &mut self.reveal_sort,
                &mut self.staged_reveals,
                |(_, order, bounds)| (matches!(bounds, RevealCandidate::Measured { .. }), *order),
            );
            end = self.staged_reveals.len();
            self.reveals_ordered = true;
        }
        self.staged_reveals[..end.min(self.staged_reveals.len())]
            .partition_point(|(_, _, bounds)| matches!(bounds, RevealCandidate::Fixed(_)))
    }

    /// Runs one decision. Measured requests pop from the end. Fixed targets
    /// remain in place while callbacks can reject or release another owner.
    /// Across yields only skip a suffix of layout-hidden nodes until layout or
    /// reordering. Rescanning 4,000 such rectangles for 4,000 rejections took 37 ms.
    pub(crate) fn deliver_reveals(&mut self, fixed: &mut usize, fixed_end: &mut usize) -> bool {
        let last = self.staged_reveals.last();
        let measured =
            last.filter(|(_, _, bounds)| matches!(bounds, RevealCandidate::Measured { .. }));
        let preparation = self
            .reveal_preparations
            .last()
            .filter(|(order, ..)| measured.is_none_or(|m| m.1 < *order));
        self.draining_before = preparation.map(|p| p.0).or_else(|| measured.map(|m| m.1));
        if let Some((_, flag, origin, ..)) = preparation {
            if !flag.waiting() || !origin.live(self) {
                flag.retire();
                self.reveal_preparations.pop();
                return true;
            }
        } else if let Some((id, _, RevealCandidate::Measured { origin, .. })) = measured
            && !self.can_measure_reveal(*id, origin.as_ref())
        {
            self.staged_reveals.pop();
            return true;
        }
        let pending = self.measured_reveal_pending();
        let mut prepare_next = preparation.is_some();
        let last_index = self.staged_reveals.len().checked_sub(1);
        let destination = if measured.is_none() && !prepare_next && !pending {
            last.filter(|(id, ..)| self.can_hold_focus(*id))
                .and(last_index)
        } else {
            let mut destination = measured.and(last_index);
            while let Some(i) = fixed.checked_sub(1) {
                let order = self.staged_reveals[i].1;
                if (pending && self.reveal_order > Some(order))
                    || measured.is_some_and(|m| m.1 >= order)
                    || preparation.is_some_and(|p| p.0 > order)
                {
                    break;
                }
                #[cfg(test)]
                {
                    self.fixed_candidate_checks += 1;
                }
                let id = self.staged_reveals[i].0;
                if *fixed == *fixed_end
                    && self
                        .nodes
                        .get(id)
                        .is_some_and(|node| node.resolved.layout.hidden)
                {
                    *fixed_end = i;
                } else if self.can_hold_focus(id) {
                    prepare_next = false;
                    destination = Some(i);
                    break;
                }
                *fixed = i;
            }
            destination
        };
        if let Some((order, flag, origin, prepare)) =
            self.reveal_preparations.pop_if(|_| prepare_next)
        {
            if let Some(_context) = ContextGuard::enter_live(&origin.owner)
                && prepare()
                && origin.live(self)
            {
                self.activate_reveal(order);
                self.prepared_reveal = Some((flag, origin));
            } else {
                flag.retire();
                return true;
            }
        } else if let Some(i) = destination {
            let (id, order, bounds) = self.staged_reveals.swap_remove(i);
            match bounds {
                RevealCandidate::Fixed(rect) => {
                    self.activate_reveal(order);
                    self.fixed_reveal = Some((id, rect, None));
                    self.reveal_local_rect(id, rect, RevealScroll::All);
                }
                RevealCandidate::Measured { query, origin, .. } => {
                    if let Some(rect) = self.measure_reveal(id, &*query, origin.as_ref()) {
                        let mut geometry = MeasuredReveal {
                            origin,
                            ..Default::default()
                        };
                        self.activate_reveal(order);
                        self.reveal_accepted = true;
                        self.apply_measured_rect(id, rect, &mut geometry, false);
                        self.measured_reveal = Some((id, query, geometry));
                    } else if origin.is_none() {
                        return true;
                    }
                }
            }
        } else {
            if self.wrapped_focus && !pending {
                self.scroll_to_focus();
            }
            self.deliver_measured_reveal();
        }
        if !pending
            && let Some((pending, origin)) = &self.prepared_reveal
            && !origin.live(self)
        {
            pending.retire();
            self.prepared_reveal = None;
        }
        self.wrapped_focus = false;
        self.reveal_preparations.clear();
        self.staged_reveals.clear();
        false
    }

    pub(super) fn measured_reveal_pending(&self) -> bool {
        self.prepared_reveal
            .as_ref()
            .is_some_and(|(order, origin)| order.retired.strong_count() != 0 && origin.live(self))
            || matches!(&self.measured_reveal, Some((id, _, geometry))
                if self.can_measure_reveal(*id, geometry.origin.as_ref()))
    }

    fn indexed_row(&self, row: WidgetId, parent: WidgetId) -> Option<(WidgetId, f32)> {
        let (anchor, _) = self.active_pin(parent)?;
        let node = &self.nodes[row];
        if node.resolved.layout.position == Position::Absolute {
            return None;
        }
        Some((
            anchor,
            node.with_widget(|widget| widget.indexed_row_height())?,
        ))
    }

    /// Groups a row's pin and its containing view so anchor compensation
    /// stays local even when two nested views scroll in opposite directions.
    fn next_reveal_view(&self, child: &mut WidgetId) -> Option<super::ViewScroll> {
        let mut shift = Point::default();
        let mut rows = 0.0;
        while let Some(id) = self.pointer_parent(*child) {
            let row = &self.nodes[*child];
            *child = id;
            let node = &self.nodes[id];
            if row.resolved.layout.position != Position::Absolute {
                shift.x += node.scroll_offset.x;
                shift.y += node.scroll_offset.y;
                if self.active_pin(id).is_some() {
                    rows += row.paint_rect.translated(row.paint_shift.place).y0
                        - node.paint_content.translated(node.paint_shift.place).y0;
                }
                if node.handlers.on_reveal.is_some() || self.pointer_parent(id).is_none() {
                    return Some(super::ViewScroll {
                        painted_limit: None,
                        view: id,
                        offset: node.scroll_offset,
                        shift,
                        rows,
                    });
                }
            }
        }
        None
    }

    /// Takes the initial snapshot, compares it at delivery, and refreshes it at
    /// paint. A bound write may reflect either the current or last painted limit.
    fn update_reveal_views(
        &self,
        mut child: WidgetId,
        geometry: &mut MeasuredReveal,
        at_paint: bool,
    ) -> (bool, bool) {
        let tracking = geometry.tracking_offsets;
        let record = at_paint || !tracking;
        let mut moved = false;
        let mut stale_limit = false;
        let mut count = 0;
        while let Some(mut current) = self.next_reveal_view(&mut child) {
            let mut previous = geometry.views.get_mut(count);
            if at_paint {
                current.painted_limit = self.scroll_end_offset(current.view);
            }
            if let Some(last) = previous
                .as_deref_mut()
                .filter(|last| last.view == current.view)
            {
                if tracking && last.offset != current.offset {
                    let end = current
                        .painted_limit
                        .or_else(|| self.scroll_end_offset(current.view));
                    if let Some(end) = end {
                        last.account_for_clamp(current.offset, end);
                    }
                    if at_paint && let Some(limit) = last.painted_limit {
                        let before = last.offset;
                        last.account_for_clamp(current.offset, limit);
                        stale_limit |= before != last.offset;
                    }
                }
                moved |= tracking
                    && (last.shift.x != current.shift.x
                        || (last.shift.y != current.shift.y
                            && last.shift.y - last.rows != current.shift.y - current.rows));
                if !at_paint {
                    current.painted_limit = last.painted_limit;
                }
            } else {
                moved |= tracking;
            }
            if record {
                if let Some(last) = previous {
                    *last = current;
                } else {
                    geometry.views.push(current);
                }
            }
            count += 1;
        }
        moved |= tracking && count != geometry.views.len();
        if record {
            geometry.views.truncate(count);
            geometry.tracking_offsets = count != 0;
        }
        (moved, stale_limit)
    }

    /// Keeps a clipped target through paint while its geometry or visibility
    /// improves. An unchanged, rejected offset gets one more attempt.
    pub(super) fn continue_measured_reveal(
        &mut self,
        id: WidgetId,
        geometry: &mut MeasuredReveal,
    ) -> bool {
        let MeasuredBounds::Applied {
            rect,
            moved,
            partial,
        } = std::mem::take(&mut geometry.bounds)
        else {
            return false;
        };
        if !partial && !moved && !geometry.tracking_offsets {
            return false;
        }
        if !self.can_measure_reveal(id, geometry.origin.as_ref()) {
            return false;
        }
        let mut row = None;
        let mut distance = self.reveal_local_rect(id, rect, RevealScroll::Check(&mut row));
        if distance.clipped == Point::default() {
            return false;
        }
        let node = &self.nodes[id];
        let content = node.paint_content.translated(node.paint_shift.place);
        let bounds = row.unwrap_or(content);
        let bottom = content.y0 + rect.y1;
        let shift = node.paint_shift.offset;
        let position = rect.translated(content.origin()).origin();
        let (moved, stale_limit) = self.update_reveal_views(id, geometry, true);
        if let Some((previous_shift, best)) = geometry.last
            && (moved
                || (!stale_limit
                    && (previous_shift == shift || geometry.position == position)
                    && !geometry.reaches_new_height(bottom, bounds)))
        {
            distance.clipped.x = distance.clipped.x.min(best.clipped.x);
            distance.clipped.y = distance.clipped.y.min(best.clipped.y);
            distance.beyond.x = distance.beyond.x.min(best.beyond.x);
            distance.beyond.y = distance.beyond.y.min(best.beyond.y);
            if distance == best {
                return false;
            }
        }
        geometry.position = position;
        geometry.previous_height = bounds.height();
        geometry.last = Some((shift, distance));
        true
    }

    fn reveal_local_rect(
        &mut self,
        id: WidgetId,
        rect: Rect,
        scroll: RevealScroll<'_>,
    ) -> RevealDistance {
        let target = rect.translated(self.nodes[id].content.origin());
        self.reveal_rect(id, target, scroll)
    }

    /// Scrolls the ancestors of `from` that asked for it so `target`, in the
    /// coordinates that the rectangle of `from` has, is in view, as [`WidgetTree::resolve_reveal`]
    /// describes.
    fn reveal_rect(
        &mut self,
        from: WidgetId,
        target: Rect,
        mut mode: RevealScroll<'_>,
    ) -> RevealDistance {
        let mut remaining = RevealDistance::default();
        let mut target = target;
        let mut child = from;
        let mut indexed_span = None;
        // An overlay is not inside the views around its host, so they never
        // scroll to bring it into view.
        let mut next = self.pointer_parent(from);
        while let Some(id) = next {
            target = self.stepped_out(child, target);
            let node = &self.nodes[id];
            next = self.pointer_parent(id);
            let flows = self.nodes[child].resolved.layout.position != Position::Absolute;
            if matches!(mode, RevealScroll::Measured | RevealScroll::Check(_))
                && let Some((anchor, height)) = self.indexed_row(child, id)
            {
                if let RevealScroll::Check(bounds) = &mut mode {
                    let row = &self.nodes[child];
                    bounds.get_or_insert(row.paint_rect.translated(row.paint_shift.place));
                }
                let row = self.nodes[child].rect;
                if row.height() > height {
                    let top = if row.y0 < self.nodes[anchor].rect.y0 {
                        row.y1 - height
                    } else {
                        row.y0
                    };
                    indexed_span = Some((top, top + height));
                }
            }
            child = id;
            if !flows || node.handlers.on_reveal.is_none() {
                continue;
            }
            if matches!(mode, RevealScroll::Nearest) {
                next = None;
            }
            let row_span = indexed_span.take();
            let mut view = if self.is_turned(id) {
                node.content
            } else {
                self.uncovered(node.content)
            };
            if let Some(beside) = self.beside_sticky {
                view = beside(self, id, from, target, view);
            }
            if matches!(mode, RevealScroll::Check(_))
                && !target.is_empty()
                && target.intersect(view) == target
            {
                continue;
            }
            let current = node.scroll_offset;
            let delta_x = if node.resolved_direction == WritingDirection::RightToLeft {
                -reveal_delta(-target.x1, -target.x0, -view.x1, -view.x0)
            } else {
                reveal_delta(target.x0, target.x1, view.x0, view.x1)
            };
            let delta_y = reveal_delta(target.y0, target.y1, view.y0, view.y1);
            let desired = Point {
                x: current.x + delta_x,
                y: current.y + delta_y,
            };
            let Some(end) = self.scroll_end_offset(id) else {
                continue;
            };
            if ![
                view.x0, view.x1, view.y0, view.y1, current.x, current.y, end.x, end.y,
            ]
            .iter()
            .all(|value| value.is_finite())
            {
                continue;
            }
            let mut y = desired.y;
            if let Some((top, bottom)) = row_span
                && ((delta_y > 0.0 && view.y0 + delta_y >= bottom)
                    || (delta_y < 0.0 && view.y1 + delta_y <= top))
            {
                let step = if delta_y > 0.0 {
                    (bottom - view.y1).max(0.0)
                } else {
                    (top - view.y0).min(0.0)
                };
                y = current.y + step;
                target.y0 = top;
                target.y1 = bottom;
            }
            let wanted = Point {
                x: desired.x.clamp(end.x.min(0.0), end.x.max(0.0)),
                y: y.clamp(0.0, end.y),
            };
            remaining.beyond.x += (desired.x - wanted.x).abs();
            remaining.beyond.y += (desired.y - wanted.y).abs();
            if matches!(mode, RevealScroll::Check(_)) {
                remaining.clipped.x += delta_x.abs();
                remaining.clipped.y += delta_y.abs();
            } else if wanted != current && wanted.x.is_finite() && wanted.y.is_finite() {
                if let Some((_, _, geometry)) = &mut self.measured_reveal
                    && let Some(view) = geometry.tracked_view(id)
                {
                    view.account_for_clamp(current, end);
                    view.account_for_scroll(current, wanted);
                }
                self.set_scroll_offset(id, wanted);
                self.run_reveal(id, wanted);
                target = target.translated(Point {
                    x: current.x - wanted.x,
                    y: current.y - wanted.y,
                });
            }
            target = Rect::new(
                target.x0.max(view.x0).min(view.x1),
                target.y0.max(view.y0).min(view.y1),
                target.x1.max(view.x0).min(view.x1),
                target.y1.max(view.y0).min(view.y1),
            );
        }
        remaining
    }

    /// Runs the `on_reveal` handler of `id` with `offset`, inside the node's
    /// owner.
    fn run_reveal(&mut self, id: WidgetId, offset: Point) {
        let Some(owner) = self.owner(id).cloned() else {
            return;
        };
        owner.call(|| {
            if let Some(on_reveal) = self
                .nodes
                .get_mut(id)
                .and_then(|node| node.handlers.on_reveal.as_mut())
            {
                on_reveal(offset);
            }
        });
    }
}

/// Returns how far a view whose visible span along one axis runs from
/// `view_start` to `view_end` scrolls forward to show a target spanning
/// `start` to `end` along that axis, negative to scroll back. The input
/// coordinates increase from the start of the axis, so a right-to-left
/// horizontal caller negates physical x coordinates.
///
/// A target that fits is brought in by the nearest edge. An oversized
/// target aligns its start with the view's start. A target already inside
/// needs nothing.
fn reveal_delta(start: f32, end: f32, view_start: f32, view_end: f32) -> f32 {
    if start < view_start || end - start > view_end - view_start {
        start - view_start
    } else if end > view_end {
        end - view_end
    } else {
        0.0
    }
}
