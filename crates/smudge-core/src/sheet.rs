//! Overlays that become sheets along the bottom of a narrow window.

use crate::reactive::{Read, RwSignal, Set};
use crate::style::{Length, Style};
use crate::stylesheet::token_length;

use super::overlay::Placement;
use super::{WidgetId, WidgetTree};

/// The overlays that can become sheets.
pub(super) struct Sheets {
    /// Decides for each of them. An app without any leaves it out.
    pub(super) choose: fn(&mut WidgetTree),
    /// Gives a top node that is a sheet its width.
    pub(super) widen: fn(&WidgetTree, WidgetId, f32, &mut Style),
    tops: Vec<Top>,
}

/// The top node of an overlay that can become a sheet.
struct Top {
    id: WidgetId,
    /// Its own placement, while it is a sheet.
    own: Option<Placement>,
    /// Hears whether it is a sheet.
    is_sheet: Option<RwSignal<bool>>,
}

impl WidgetTree {
    /// Lets the overlay with the top node `id` become a sheet, which writes to
    /// `is_sheet` whether it is one.
    pub(crate) fn add_sheet(&mut self, id: WidgetId, is_sheet: Option<RwSignal<bool>>) {
        let sheets = self.sheets.get_or_insert_with(|| {
            Box::new(Sheets {
                choose,
                widen,
                tops: Vec::new(),
            })
        });
        sheets.tops.push(Top {
            id,
            own: None,
            is_sheet,
        });
    }
}

/// Makes the sheet with the top node `id` as wide between its margins as a
/// window of the width `window`.
fn widen(tree: &WidgetTree, id: WidgetId, window: f32, style: &mut Style) {
    let node = &tree.nodes[id];
    let margin = style.layout.margin.resolve(node.resolved_direction);
    let sides = [margin.left, margin.right].map(|side| match side.resolve(&node.theme) {
        Length::Px(side) => side,
        _ => 0.0,
    });
    style.layout.width = Length::px((window - sides[0] - sides[1]).max(0.0));
}

fn choose(tree: &mut WidgetTree) {
    let mut at = 0;
    while let (Some(viewport), Some(sheets)) = (tree.viewport, &mut tree.sheets) {
        let Some(&Top { id, own, .. }) = sheets.tops.get(at) else {
            return;
        };
        let Some(node) = tree.nodes.get(id) else {
            sheets.tops.swap_remove(at);
            continue;
        };
        at += 1;
        let overlay = tree.overlays.iter().find(|overlay| overlay.root == id);
        let Some(placement) = overlay.map(|overlay| overlay.placement) else {
            continue;
        };
        let breakpoint = node
            .theme
            .typed_raw("sheet-breakpoint", |raw| token_length(raw).ok());
        let is_sheet = breakpoint.is_some_and(|breakpoint| viewport.width < breakpoint);
        let moves = is_sheet && !matches!(placement, Placement::Cover | Placement::Sheet);
        if moves {
            sheets.tops[at - 1].own = Some(placement);
        } else if !is_sheet {
            sheets.tops[at - 1].own = None;
        }
        if let Some(told) = &sheets.tops[at - 1].is_sheet
            && told.read(|told| *told != is_sheet)
        {
            told.set(is_sheet);
        }
        tree.change_class(id, "sheet", is_sheet);
        if moves {
            tree.set_overlay_placement(id, Placement::Sheet);
        } else if is_sheet {
            tree.re_resolve(id);
        } else if let Some(own) = own {
            tree.set_overlay_placement(id, own);
        }
    }
}
