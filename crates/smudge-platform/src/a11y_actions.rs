//! Dispatches native accessibility requests without depending on a window.

use accesskit::{Action, ActionData, ActionRequest, TreeId};
use smudge_a11y::Projection;
use smudge_core::app::App;
use smudge_core::semantics::{ScrollDirection, TextSelection};
use smudge_core::tree::WidgetId;

pub(crate) fn dispatch(app: &mut App, projection: &Projection, request: ActionRequest) -> bool {
    if request.target_tree != TreeId::ROOT {
        return false;
    }
    app.apply_updates();
    let id = WidgetId::from_u64(request.target_node.0);
    match request.action {
        Action::Click => {
            if let Some((owner, index)) = projection.link_target(request.target_node) {
                app.press_link(owner, index)
            } else {
                app.press(id)
            }
        }
        Action::Focus => {
            if let Some((owner, index)) = projection.link_target(request.target_node) {
                app.request_focus_stop(owner, index)
            } else {
                app.request_focus(id)
            }
        }
        Action::Expand => app.set_expanded(id, true),
        Action::Collapse => app.set_expanded(id, false),
        Action::Increment => app.step_value(id, true),
        Action::Decrement => app.step_value(id, false),
        Action::ScrollUp => app.scroll(id, ScrollDirection::Up),
        Action::ScrollDown => app.scroll(id, ScrollDirection::Down),
        Action::ScrollLeft => app.scroll(id, ScrollDirection::Left),
        Action::ScrollRight => app.scroll(id, ScrollDirection::Right),
        Action::SetTextSelection => {
            let Some(ActionData::SetTextSelection(selection)) = request.data else {
                return false;
            };
            let Some((anchor_owner, anchor)) = projection.text_offset(selection.anchor) else {
                return false;
            };
            let Some((focus_owner, focus)) = projection.text_offset(selection.focus) else {
                return false;
            };
            if anchor_owner != id || focus_owner != id {
                return false;
            }
            app.set_text_selection(id, TextSelection { anchor, focus })
        }
        Action::ReplaceSelectedText => {
            let Some(ActionData::Value(text)) = request.data else {
                return false;
            };
            app.replace_selected_text(id, &text)
        }
        Action::SetValue => {
            let Some(ActionData::Value(text)) = request.data else {
                return false;
            };
            app.set_text_value(id, &text)
        }
        _ => false,
    }
}

#[cfg(test)]
#[path = "a11y_actions_tests.rs"]
mod tests;
