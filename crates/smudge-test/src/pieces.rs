//! The pieces of display lists.

use std::collections::HashMap;

use smudge_core::paint::{DisplayItem, DisplayList, PaintOp};
use smudge_core::tree::WidgetId;

/// Remembers every piece of the lists of one surface, as a renderer that
/// keeps what it made of them does.
#[derive(Default)]
pub struct Pieces {
    seen: HashMap<(WidgetId, u64), Vec<DisplayItem>>,
}

impl Pieces {
    /// Returns the nodes and versions of the pieces of `list`, in paint order.
    ///
    /// # Panics
    ///
    /// Panics when a piece is empty, holds another piece or external content, or
    /// differs from an earlier one of the same node and version.
    pub fn check(&mut self, list: &DisplayList) -> Vec<(WidgetId, u64)> {
        let mut found = Vec::new();
        let mut items = list.items();
        while let Some((item, rest)) = items.split_first() {
            items = rest;
            let DisplayItem::Piece { id, version, len } = item else {
                continue;
            };
            let (piece, rest) = items.split_at(*len);
            items = rest;
            assert!(!piece.is_empty(), "a piece holds nothing");
            for item in piece {
                let part = !matches!(
                    item,
                    DisplayItem::Piece { .. } | DisplayItem::Op(PaintOp::External { .. })
                );
                assert!(part, "a piece holds {item:?}");
            }
            let first = self.seen.entry((*id, *version));
            let first = first.or_insert_with(|| piece.to_vec());
            assert_eq!(first, piece, "{id:?} draws something else as {version}");
            found.push((*id, *version));
        }
        found
    }
}

/// Returns `list` without the items that announce its pieces.
///
/// # Panics
///
/// Panics on an item it does not know, which must be added here.
pub fn without_pieces(list: &DisplayList) -> DisplayList {
    let mut plain = DisplayList::new();
    for item in list.items() {
        match item {
            DisplayItem::Op(op) => plain.push_op(op.clone()),
            DisplayItem::PushClip(rect) => plain.push_clip(*rect),
            DisplayItem::PushRoundedClip { rect, radii } => plain.push_rounded_clip(*rect, *radii),
            DisplayItem::PopClip => plain.pop_clip(),
            DisplayItem::PushOffset(by) => plain.push_offset(*by),
            DisplayItem::PopOffset => plain.pop_offset(),
            DisplayItem::PushPlace(by) => plain.push_place(*by),
            DisplayItem::PopPlace => plain.pop_place(),
            DisplayItem::PushGroup(opacity) => plain.push_group(*opacity),
            DisplayItem::PopGroup => plain.pop_group(),
            DisplayItem::PushTransform(map) => plain.push_transform(*map),
            DisplayItem::PopTransform => plain.pop_transform(),
            DisplayItem::PushFilter(filter) => plain.push_filter(*filter),
            DisplayItem::Backdrop(filter) => plain.push_backdrop(*filter),
            DisplayItem::PopFilter => plain.pop_filter(),
            DisplayItem::Piece { .. } => {}
            item => panic!("no copy is known for {item:?}"),
        }
    }
    plain
}
