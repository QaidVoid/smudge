//! Tooltips with text.

use smudge_core::element::{Element, Value};
use smudge_core::geometry::Size;
use smudge_core::semantics::Role;
use smudge_core::style::px;
use smudge_core::theme::{ColorToken, RadiusToken};
use smudge_core::widget::{Panel, Widget, panel};

use crate::label::{LabelExt, label};

/// The builder of a tooltip with text.
pub trait TooltipExt: Sized {
    /// Shows `text` in a tooltip below the node once the pointer rests on
    /// it, as [`Element::tooltip`] describes, and gives the node `text` as
    /// its accessible description, which a screen reader announces.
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
        .padding_xy(Size {
            width: 8.0,
            height: 4.0,
        })
        .margin(px(4.0))
        .background(ColorToken::SURFACE)
        .border(1.0)
        .border_color(ColorToken::BORDER)
        .corner_radius(RadiusToken::SMALL)
        .child(label(text).text_size(12.0))
}
