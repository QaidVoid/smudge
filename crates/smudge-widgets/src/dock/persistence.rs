use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use smudge_core::geometry::Rect;
use smudge_core::style::Direction;

use super::{DockError, DockLayout, DockNode, FloatingGroup, floating_rect};

#[derive(Deserialize)]
#[serde(rename = "DockLayout")]
pub(super) struct SavedLayout {
    root: Option<DockNode>,
    floating: Vec<FloatingGroup>,
}

impl TryFrom<SavedLayout> for DockLayout {
    type Error = DockError;

    fn try_from(saved: SavedLayout) -> Result<Self, Self::Error> {
        let mut layout = Self {
            root: saved.root,
            floating: saved.floating,
        };
        let mut seen = HashSet::new();
        if !layout.root.iter().all(|node| node.unique_panels(&mut seen))
            || !layout
                .floating
                .iter()
                .all(|group| seen.insert(&group.panel))
        {
            return Err(DockError::DuplicatePanel);
        }
        for group in &mut layout.floating {
            group.rect = floating_rect(group.rect)?;
        }
        layout.normalize();
        Ok(layout)
    }
}

// Preserve both enum variant indices and all legacy field positions. A
// third direction discriminant is meaningful only to new readers; old rows
// retain their exact wire form even in a positional format such as Bincode.
#[derive(Serialize, Deserialize)]
enum SavedDirection {
    Row,
    Column,
    InlineRow,
}

#[derive(Serialize, Deserialize)]
#[serde(rename = "DockNode")]
enum SavedNode<Node, Panels, Active> {
    Split {
        direction: SavedDirection,
        ratio: f32,
        first: Node,
        second: Node,
    },
    Group {
        panels: Panels,
        active: Active,
    },
}

impl Serialize for DockNode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let saved: SavedNode<&DockNode, &[String], &str> = match self {
            Self::Split {
                direction,
                inline_order,
                ratio,
                first,
                second,
            } => SavedNode::Split {
                direction: match (direction, inline_order) {
                    (Direction::Row, false) => SavedDirection::Row,
                    (Direction::Row, true) => SavedDirection::InlineRow,
                    (Direction::Column, _) => SavedDirection::Column,
                },
                ratio: *ratio,
                first,
                second,
            },
            Self::Group { panels, active } => SavedNode::Group { panels, active },
        };
        saved.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for DockNode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match SavedNode::deserialize(deserializer)? {
            SavedNode::Split {
                direction,
                ratio,
                first,
                second,
            } => {
                let (direction, inline_order) = match direction {
                    SavedDirection::Row => (Direction::Row, false),
                    SavedDirection::Column => (Direction::Column, false),
                    SavedDirection::InlineRow => (Direction::Row, true),
                };
                Self::Split {
                    direction,
                    inline_order,
                    ratio,
                    first,
                    second,
                }
            }
            SavedNode::Group { panels, active } => Self::Group { panels, active },
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "Rect")]
pub(super) struct SavedRect {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}
