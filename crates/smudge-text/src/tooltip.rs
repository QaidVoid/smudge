//! Tooltips with text.

use smudge_core::element::{Element, Value};
use smudge_core::semantics::Role;
use smudge_core::widget::{Panel, Widget, panel};

use crate::label::label;

/// The builder of a tooltip with text.
pub trait TooltipExt: Sized {
    /// Shows `text` in a tooltip below the node once the pointer rests on
    /// it, as [`Element::tooltip`] describes, and gives the node `text` as
    /// its accessible description, which a screen reader announces.
    ///
    /// Style the popup with `tooltip` and its caption with `tooltip > label`.
    /// Rich text link hints use the same popup.
    fn tooltip_text(self, text: impl Into<String>) -> Self;
}

impl<W: Widget + 'static> TooltipExt for Element<W> {
    fn tooltip_text(self, text: impl Into<String>) -> Self {
        let text = text.into();
        let shown = text.clone();
        self.accessible_description(text)
            .tooltip(move || tooltip_box(shown.clone()))
    }
}

/// The box a tooltip with text shows: `text` in a small label on the
/// surface color, with a border and the small radius.
pub(crate) fn tooltip_box(text: impl Into<Value<String>>) -> Element<Panel> {
    panel()
        .row()
        .role(Role::Tooltip)
        .style_name("tooltip")
        .default_stylesheet(crate::default_stylesheet())
        .child(label(text))
}
