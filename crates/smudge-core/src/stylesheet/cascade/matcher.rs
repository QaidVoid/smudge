use crate::geometry::Size;
use crate::semantics::Checked;
use crate::stylesheet::media::SizeFeature;
use crate::stylesheet::selector::{Combinator, Compound, Condition, InteractionState, Selector};
use crate::tree::WidgetId;
use crate::tree::interaction::Interaction;

pub(crate) fn state_bits(state: Interaction) -> u8 {
    ((state.has(Interaction::HOVERED) as u8) * InteractionState::Hover as u8)
        | ((state.has(Interaction::DROP) as u8) * InteractionState::DropTarget as u8)
        | ((state.has(Interaction::INVALID) as u8) * InteractionState::Invalid as u8)
        | ((state.has(Interaction::KEYBOARD_FOCUS) as u8) * InteractionState::FocusVisible as u8)
        | ((state.has(Interaction::PRESSED) as u8) * InteractionState::Active as u8)
        | ((state.has(Interaction::DISABLED) as u8) * InteractionState::Disabled as u8)
}

pub(crate) fn condition_bits(checked: Option<Checked>, selected: bool, expanded: bool) -> u8 {
    ((checked == Some(Checked::True)) as u8 * Condition::Checked as u8)
        | ((checked == Some(Checked::Mixed)) as u8 * Condition::Indeterminate as u8)
        | (selected as u8 * Condition::Selected as u8)
        | (expanded as u8 * Condition::Expanded as u8)
}

/// Returns the conditions that the tree keeps with the interaction state.
pub(crate) fn place_bits(state: Interaction) -> u8 {
    ((state.has(Interaction::FOCUS_WITHIN) as u8) * Condition::FocusWithin as u8)
        | ((state.has(Interaction::FIRST_CHILD) as u8) * Condition::FirstChild as u8)
        | ((state.has(Interaction::LAST_CHILD) as u8) * Condition::LastChild as u8)
}

/// The size of a container, on the axes that do not follow its content.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Contained {
    /// Whether it contains its width.
    pub(crate) inline: bool,
    /// Whether it contains its height.
    pub(crate) block: bool,
    /// Its content box, once it was laid out.
    pub(crate) size: Option<Size>,
}

impl Contained {
    /// Returns whether it contains its height, or its width without `height`.
    #[cfg(debug_assertions)]
    pub(super) fn contains(self, height: bool) -> bool {
        if height { self.block } else { self.inline }
    }

    /// Returns the side that `bound` asks for, unless it follows the content.
    pub(crate) fn side(self, bound: &SizeFeature) -> Option<f32> {
        let size = self.size?;
        if bound.height {
            self.block.then_some(size.height)
        } else {
            self.inline.then_some(size.width)
        }
    }
}

pub(crate) struct Subject<'a> {
    pub(crate) parent: Option<WidgetId>,
    pub(crate) name: Option<&'static str>,
    pub(crate) slot: Option<&'static str>,
    pub(crate) classes: &'a [&'static str],
    pub(crate) root: bool,
    pub(crate) states: u8,
    pub(crate) conditions: u8,
    /// The name and the size of the node as a container.
    pub(crate) container: Option<(&'static str, Contained)>,
}

impl Subject<'_> {
    pub(super) fn has_name(&self, name: &str) -> bool {
        self.name == Some(name) || self.slot == Some(name)
    }
}

pub(super) fn matches<'a>(
    selector: &Selector,
    id: WidgetId,
    lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
) -> bool {
    let Some((subject, prefix)) = selector.compounds.split_last() else {
        return false;
    };
    lookup(id).is_some_and(|node| {
        compound(subject, &node, false, lookup)
            && ancestors(prefix, &selector.combinators, node.parent, lookup)
    })
}

fn compound<'a>(
    rule: &Compound,
    node: &Subject<'_>,
    check_state: bool,
    lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
) -> bool {
    !rule.impossible
        && (!rule.root || node.root)
        && rule.name.as_deref().is_none_or(|name| node.has_name(name))
        && rule
            .classes
            .iter()
            .all(|test| node.classes.contains(&test.as_ref()))
        && node.conditions & rule.conditions == rule.conditions
        && (!check_state
            || (node.states & rule.interactions == rule.interactions
                && node.states & rule.absent == 0))
        && !rule
            .excluded
            .iter()
            .any(|test| compound(test, node, false, lookup))
        && rule
            .additional_ancestors
            .iter()
            .all(|chain| ancestors(&chain.compounds, &chain.combinators, node.parent, lookup))
}

/// Walk the ancestors once, keeping each still-possible matching cursor.
/// A descendant link may skip the current ancestor even when it matches.
fn ancestors<'a>(
    compounds: &[Compound],
    combinators: &[Combinator],
    mut parent: Option<WidgetId>,
    lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
) -> bool {
    let Some(last) = compounds.len().checked_sub(1) else {
        return true;
    };
    if last == 0 {
        while let Some(node) = parent.and_then(lookup) {
            if compound(&compounds[0], &node, true, lookup) {
                return true;
            }
            if combinators[0] == Combinator::Child {
                break;
            }
            parent = node.parent;
        }
        return false;
    }
    let mut current = vec![last];
    let mut next = Vec::new();
    while let Some(node) = parent.and_then(lookup) {
        for &index in &current {
            if combinators[index] == Combinator::Descendant && next.last() != Some(&index) {
                next.push(index);
            }
            if compound(&compounds[index], &node, true, lookup) {
                let Some(previous) = index.checked_sub(1) else {
                    return true;
                };
                if next.last() != Some(&previous) {
                    next.push(previous);
                }
            }
        }
        if next.is_empty() {
            return false;
        }
        parent = node.parent;
        std::mem::swap(&mut current, &mut next);
        next.clear();
    }
    false
}
