use crate::sort::sort_by_key;
use std::collections::HashMap;
use std::rc::Rc;

use slotmap::SecondaryMap;

use super::{Cascade, Matched, Part, Subject, WidgetId};

/// A parent id describes its whole selector path, including unnamed
/// wrappers. Only ancestor tests read interaction state while matching.
/// The rightmost compound's states remain masks on the ordered rules.
#[derive(Eq, Hash, PartialEq)]
struct Signature {
    parent: u64,
    name: Option<&'static str>,
    slot: Option<&'static str>,
    classes: Box<[&'static str]>,
    root: bool,
    conditions: u8,
    states: u8,
    /// Which of the sizes that rules ask for hold.
    sizes: Box<[bool]>,
}

struct Group {
    id: u64,
    signature: Rc<Signature>,
    node: Option<Matched>,
    parts: Vec<(Part, Matched)>,
    /// All its rows, while a size decides about some.
    rows: Vec<super::index::RowId>,
}

/// A node retains a share of the matching work, never the resolved style.
/// Branches with the same signature share even an empty list.
#[derive(Default)]
pub(super) struct Matches {
    last: u64,
    groups: HashMap<Rc<Signature>, Rc<Group>>,
    nodes: SecondaryMap<WidgetId, Rc<Group>>,
}

impl Matches {
    pub(super) fn node(&self, id: WidgetId) -> Option<&Matched> {
        self.nodes.get(id)?.node.as_ref()
    }

    pub(super) fn parts(&self, id: WidgetId) -> &[(Part, Matched)] {
        self.nodes.get(id).map_or(&[], |group| &group.parts)
    }

    pub(super) fn clear(&mut self) {
        self.nodes.clear();
        self.groups.clear();
        self.last = 0;
    }

    pub(super) fn forget(&mut self, id: WidgetId) {
        if let Some(old) = self.nodes.remove(id) {
            self.release(old);
        }
    }

    /// The final two references are the table and the node just removed.
    fn release(&mut self, group: Rc<Group>) {
        if Rc::strong_count(&group) == 2 {
            self.groups.remove(&group.signature);
        }
    }

    /// A class change irrelevant to descendants may leave their old parent
    /// id in use. Never recycle that number until every signature is gone.
    fn fresh_id(&mut self) -> u64 {
        self.last = self
            .last
            .checked_add(1)
            .expect("signature ids fit in 64 bits");
        self.last
    }

    fn signature(
        &mut self,
        node: Subject<'_>,
        ancestor_states: u8,
        conditions: u8,
        sizes: Box<[bool]>,
    ) -> Signature {
        let parent = match node.parent {
            None => 0,
            Some(id) => match self.nodes.get(id) {
                Some(group) => group.id,
                None => self.fresh_id(),
            },
        };
        let mut classes: Box<[_]> = Box::from(node.classes);
        sort_by_key(&mut classes, |class| *class);
        Signature {
            parent,
            name: node.name,
            slot: node.slot,
            classes,
            root: node.root,
            conditions: node.conditions & conditions,
            states: node.states & ancestor_states,
            sizes,
        }
    }
}

impl Cascade {
    /// Matches the node `id` again, and returns whether other rules match it
    /// than before where a size decides about some.
    pub(super) fn rematch<'a>(
        &mut self,
        id: WidgetId,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> bool {
        let Some(node) = lookup(id) else {
            return false;
        };
        let sizes = self.index.answers(id, lookup);
        #[cfg(debug_assertions)]
        if !sizes.is_empty() {
            for row in self.index.uncontained(id, lookup) {
                if let Some(first) = self.index.get(row).declarations().first() {
                    self.warn_once(first, "the container does not contain the side it asks for");
                }
            }
        }
        let key = self.matches.signature(
            node,
            self.index.ancestor_states,
            self.index.conditions,
            sizes,
        );
        let group = if let Some(group) = self.matches.groups.get(&key) {
            Rc::clone(group)
        } else {
            let mut rows = self.index.compute_matches(id, lookup);
            let all = if key.sizes.is_empty() {
                Vec::new()
            } else {
                rows.clone()
            };
            let mut scoped = Vec::new();
            rows.retain(|&row| {
                if let Some(part) = self.index.get(row).part() {
                    scoped.push((part, row));
                    false
                } else {
                    true
                }
            });
            let parts = if scoped.is_empty() {
                Vec::new()
            } else {
                Part::ALL
                    .into_iter()
                    .filter_map(|part| {
                        let rows = scoped.iter().filter_map(|&(p, r)| (p == part).then_some(r));
                        self.prepare_part(part, rows).map(|m| (part, m))
                    })
                    .collect()
            };
            let group = Rc::new(Group {
                id: self.matches.fresh_id(),
                signature: Rc::new(key),
                node: self.prepare(rows),
                parts,
                rows: all,
            });
            self.matches
                .groups
                .insert(group.signature.clone(), group.clone());
            group
        };
        let new = Rc::clone(&group);
        let Some(old) = self.matches.nodes.insert(id, group) else {
            return true;
        };
        let changed = new.rows != old.rows;
        drop(new);
        self.matches.release(old);
        changed
    }
}

#[cfg(test)]
#[path = "sharing_tests.rs"]
mod tests;
