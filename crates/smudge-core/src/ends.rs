//! The first and the last child of each element, which `:first-child` and
//! `:last-child` ask for.

use std::any::Any;

use slotmap::SecondaryMap;

use super::cascade::StyleChange;
use super::interaction::Interaction;
use super::{WidgetId, WidgetTree};
use crate::element::Slot;
use crate::sort::sort_by_key;
use crate::stylesheet::cascade::place_bits;

/// The ends of the elements, kept while the rules of a stylesheet ask for them.
#[derive(Default)]
pub(super) struct Ends {
    /// The first and the last child of each element with children.
    of: SecondaryMap<WidgetId, [WidgetId; 2]>,
    /// The nodes whose children changed since the last frame.
    changed: Vec<WidgetId>,
}

impl Ends {
    pub(super) fn forget(&mut self, id: WidgetId) {
        self.of.remove(id);
    }
}

impl WidgetTree {
    /// Notes that the list of children of `parent` is another one now.
    pub(super) fn children_changed(&mut self, parent: WidgetId) {
        if let Some(ends) = &mut self.ends
            && ends.changed.last() != Some(&parent)
        {
            ends.changed.push(parent);
        }
    }

    /// Starts to keep the ends once a rule asks for them, before the nodes are
    /// matched with that rule.
    pub(super) fn watch_ends(&mut self) {
        let mut asked = Interaction::default();
        asked.set(Interaction::FIRST_CHILD, true);
        asked.set(Interaction::LAST_CHILD, true);
        if self.ends.is_none() && self.style_conditions_tested() & place_bits(asked) != 0 {
            let parents = self.nodes.iter();
            let parents = parents.filter(|(_, node)| !node.children.is_empty());
            let changed = parents.map(|(id, _)| id).collect();
            self.ends = Some(Box::new(Ends {
                changed,
                ..Ends::default()
            }));
            self.mark_ends();
        }
    }

    /// Styles the nodes again that became the first or the last child, or that
    /// no longer are.
    pub(super) fn settle_ends(&mut self) {
        for (id, before) in self.mark_ends() {
            self.styles_changed(StyleChange::Conditions(id, before));
        }
    }

    /// Marks the first and the last child where children changed, and returns the
    /// nodes this concerns with the conditions they had.
    fn mark_ends(&mut self) -> Vec<(WidgetId, u8)> {
        let Some(mut ends) = self.ends.take_if(|ends| !ends.changed.is_empty()) else {
            return Vec::new();
        };
        let changed = ends.changed.drain(..);
        let mut boxes: Vec<_> = changed.filter_map(|id| self.box_around(id)).collect();
        sort_by_key(&mut boxes, |id| *id);
        boxes.dedup();
        let mut moved = Vec::new();
        for id in boxes {
            let old = ends.of.get(id).copied();
            let new = self.end_child(id, false).zip(self.end_child(id, true));
            let new = new.map(|(first, last)| [first, last]);
            if old == new {
                continue;
            }
            moved.push((old, new));
            match new {
                Some(new) => ends.of.insert(id, new),
                None => ends.of.remove(id),
            };
        }
        let children = moved.iter().flat_map(|(old, new)| [old, new]);
        let children = children.flatten().flatten();
        let mut concerned: Vec<_> = children
            .map(|&id| (id, self.style_conditions(id)))
            .collect();
        sort_by_key(&mut concerned, |(id, _)| *id);
        concerned.dedup();
        let old = moved.iter().map(|(old, _)| (old, false));
        let new = moved.iter().map(|(_, new)| (new, true));
        for (pair, on) in old.chain(new) {
            let bits = [Interaction::FIRST_CHILD, Interaction::LAST_CHILD];
            for (&id, bit) in pair.iter().flatten().zip(bits) {
                if let Some(node) = self.nodes.get_mut(id) {
                    node.interaction.set(bit, on);
                }
            }
        }
        self.ends = Some(ends);
        concerned
    }

    /// Returns whether `id` only holds the place of content that comes and goes,
    /// without a name or a class of its own.
    fn is_bare_slot(&self, id: WidgetId) -> bool {
        let Some(node) = self.nodes.get(id) else {
            return false;
        };
        (&*node.widget as &dyn Any).is::<Slot>()
            && self.style_nodes.as_deref().is_none_or(|tags| {
                tags.tags(id) == (None, None, &[]) && tags.dynamic(id).is_empty()
            })
    }

    /// Returns the nearest element from `id` up whose children can be its ends.
    fn box_around(&self, mut id: WidgetId) -> Option<WidgetId> {
        loop {
            let parent = self.nodes.get(id)?.parent;
            match parent {
                Some(parent) if self.is_bare_slot(id) && !self.is_overlay_root(id) => id = parent,
                _ => return Some(id),
            }
        }
    }

    /// Returns the first or the last child of `id`, also from inside bare slots.
    fn end_child(&self, id: WidgetId, last: bool) -> Option<WidgetId> {
        let children = &self.nodes.get(id)?.children;
        let inside = |&child: &WidgetId| {
            if self.is_bare_slot(child) {
                self.end_child(child, last)
            } else {
                Some(child)
            }
        };
        if last {
            children.iter().rev().find_map(inside)
        } else {
            children.iter().find_map(inside)
        }
    }
}
