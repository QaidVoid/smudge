//! Containers, whose size on some axes does not follow their content, so the
//! rules of a stylesheet can ask for it.
//!
//! A container is laid out twice. At first it is empty, which gives it the
//! size of its own styles and of what is around it. The rules that ask for this
//! size then style what is inside, and a second layout fills the container
//! while its size stays. So no answer can change the size it came from.

use crate::sort::sort_by_key;
use std::collections::HashMap;

use slotmap::SecondaryMap;

use crate::geometry::Size;
use crate::stylesheet::cascade::Contained;

use super::{WidgetId, WidgetTree};

/// The axes on which a [container](crate::element::Element::container) keeps
/// its size whatever is inside it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ContainerAxis {
    /// The width. The height still follows the content.
    Inline,
    /// The height. The width still follows the content.
    Block,
    /// The width and the height.
    Both,
}

/// Runs the layout engine over the parts of a tree that are laid out.
type Engine<'a> = &'a dyn Fn(&mut WidgetTree);

/// The containers of a tree.
pub(crate) struct Containers {
    /// Lays out a tree that has containers. An app without any leaves it out.
    pub(super) run: fn(&mut WidgetTree, bool, Engine<'_>),
    nodes: SecondaryMap<WidgetId, (&'static str, Contained)>,
}

impl Containers {
    /// Returns the name and the size of the node `id` as a container.
    pub(super) fn of(&self, id: WidgetId) -> Option<(&'static str, Contained)> {
        self.nodes.get(id).copied()
    }

    /// Returns every node that is a container.
    pub(super) fn ids(&self) -> impl Iterator<Item = WidgetId> + '_ {
        self.nodes.keys()
    }

    /// Drops what it knows of a removed node.
    pub(super) fn forget(&mut self, id: WidgetId) {
        self.nodes.remove(id);
    }
}

impl WidgetTree {
    /// Makes the node `id` a container of the `name`.
    pub(crate) fn set_container(&mut self, id: WidgetId, name: &'static str, axis: ContainerAxis) {
        let contained = Contained {
            inline: axis != ContainerAxis::Block,
            block: axis != ContainerAxis::Inline,
            size: None,
        };
        let containers = self.containers.get_or_insert_with(|| {
            Box::new(Containers {
                run,
                nodes: SecondaryMap::new(),
            })
        });
        containers.nodes.insert(id, (name, contained));
    }
}

/// Lays out with `inner`, the outer containers before those inside them.
fn run(tree: &mut WidgetTree, asks: bool, inner: Engine<'_>) {
    let all = tree.containers.as_ref().map(|all| all.nodes.clone());
    let all = all.unwrap_or_default();
    let mut order: Vec<_> = all
        .into_iter()
        .map(|(id, (name, contained))| {
            let above = std::iter::successors(tree.nodes[id].parent, |&id| tree.nodes[id].parent);
            let depth = above
                .filter(|id| {
                    tree.containers
                        .as_ref()
                        .is_some_and(|all| all.of(*id).is_some())
                })
                .count();
            (depth, id, name, contained)
        })
        .collect();
    sort_by_key(&mut order, |(depth, id, ..)| (*depth, *id));
    let mut inside = HashMap::with_capacity(order.len());
    for (_, id, ..) in &order {
        let node = tree.nodes[*id].taffy;
        let children = tree.taffy.children(node).expect("a live layout node");
        let emptied = tree.taffy.set_children(node, &[]);
        emptied.expect("a live layout node");
        inside.insert(*id, children);
    }
    tree.run_beside_covered(inner);
    for level in order.chunk_by(|one, other| one.0 == other.0) {
        for (_, id, name, contained) in level {
            let node = tree.nodes[*id].taffy;
            let layout = *tree.taffy.unrounded_layout(node);
            if asks {
                let (own, edge) = (layout.padding, layout.border);
                let width = layout.size.width - own.left - own.right - edge.left - edge.right;
                let height = layout.size.height - own.top - own.bottom - edge.top - edge.bottom;
                let after = Contained {
                    size: Some(Size {
                        width: width.max(0.0),
                        height: height.max(0.0),
                    }),
                    ..*contained
                };
                tree.resize_container(*id, name, *contained, after);
            }
            let children = inside.remove(id).unwrap_or_default();
            let filled = tree.taffy.set_children(node, &children);
            filled.expect("live layout nodes");
            tree.pin_container(*id, *contained, layout.size);
        }
        tree.run_beside_covered(inner);
    }
    for (_, id, ..) in &order {
        let style = tree.node_taffy_style(*id);
        tree.set_engine_style(tree.nodes[*id].taffy, style);
    }
}

impl WidgetTree {
    /// Notes the size of a container, and styles what is inside again when
    /// other rules count at that size.
    fn resize_container(
        &mut self,
        id: WidgetId,
        name: &'static str,
        before: Contained,
        after: Contained,
    ) {
        if before == after {
            return;
        }
        if let Some(containers) = &mut self.containers {
            containers.nodes.insert(id, (name, after));
        }
        let cascade = self.cascade.as_deref();
        if cascade.is_some_and(|cascade| cascade.crosses(Some(name), before, after)) {
            self.restyle_sized(vec![id]);
        }
    }

    /// Fixes the `size` of a container on the axes it contains until its
    /// content was laid out.
    fn pin_container(&mut self, id: WidgetId, contained: Contained, size: taffy::Size<f32>) {
        let node = &self.nodes[id];
        let parent = node.parent.map(|parent| self.nodes[parent].taffy);
        let parent = parent.map(|parent| self.engine_style(parent));
        let is_row = parent.is_some_and(|parent| {
            use taffy::FlexDirection::{Row, RowReverse};
            parent.display == taffy::Display::Flex
                && matches!(parent.flex_direction, Row | RowReverse)
        });
        let (taffy, mut style) = (node.taffy, self.node_taffy_style(id));
        let none = taffy::LengthPercentageAuto::auto();
        if contained.inline {
            style.size.width = taffy::Dimension::length(size.width);
            (style.min_size.width, style.max_size.width) = (none, none);
        }
        if contained.block {
            style.size.height = taffy::Dimension::length(size.height);
            (style.min_size.height, style.max_size.height) = (none, none);
        }
        let along_parent = if is_row {
            contained.inline
        } else {
            contained.block
        };
        if along_parent {
            (style.flex_grow, style.flex_shrink) = (0.0, 0.0);
            style.flex_basis = taffy::Dimension::auto();
        }
        self.set_engine_style(taffy, style);
    }
}
