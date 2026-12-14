//! The button: a focusable panel with a label that presses and that Enter and
//! Space activate.

use smudge_core::element::{Element, Value};
use smudge_core::semantics::Role;
use smudge_core::widget::{Panel, panel};
use smudge_text::label;

/// Creates a push button that shows `label_text`.
///
/// The button is focusable and can be pressed with
/// [`on_press`](Element::on_press), which is chained on the element it
/// returns. While it holds the keyboard focus, a press of Enter or Space
/// fires the same handler; the activation is what
/// [`activate_on_keys`](Element::activate_on_keys) provides, and a key repeat
/// fires nothing. The focus ring draws only while the focus last moved by
/// keyboard navigation, so a press on the button draws none.
///
/// A `button` contains a `label.caption`. The default sheet uses surface
/// colors at rest, on `:hover` and while `:active`. A two-pixel
/// border reserves room for the `:focus-visible` ring without moving the
/// label. [`ButtonExt::primary`] adds the `.primary` class.
///
/// A plain caption inherits the button's text color. For a primary button
/// the sheet colors the caption itself, so a popup on the button does not
/// take the accent text color. Target `button.primary > label.caption` to
/// change the primary caption without recoloring a popup.
///
/// ```
/// use smudge_core::reactive::{prelude::*, signal_local};
/// use smudge_widgets::button;
///
/// let (clicks, set_clicks) = signal_local(0u32);
/// let ok = button("OK").on_press(move || {
///     set_clicks.set(clicks.get() + 1);
/// });
/// ```
#[track_caller]
pub fn button(label_text: impl Into<Value<String>>) -> Element<Panel> {
    let label_text = label_text.into();
    panel()
        .style_name("button")
        .default_stylesheet(crate::default_stylesheet())
        .focusable()
        .activate_on_keys()
        .role(Role::Button)
        .accessible_label(label_text.clone())
        .child(label(label_text).class("caption"))
}

/// The appearance variants of a [`button`].
///
/// Import the trait to use them:
///
/// ```
/// use smudge_widgets::ButtonExt;
/// use smudge_widgets::button;
///
/// let save = button("Save").primary();
/// ```
pub trait ButtonExt: Sized {
    /// Styles the button as the primary action of its context.
    ///
    /// Adds the `.primary` class. By default `button.primary` uses the
    /// accent colors at rest and on hover or press. Its `label.caption`
    /// and keyboard focus ring use the contrasting accent text color.
    /// Give an extra direct label `.class("caption")` to match. Other
    /// children inherit the button's text color as usual.
    fn primary(self) -> Self;
}

impl ButtonExt for Element<Panel> {
    fn primary(self) -> Self {
        self.class("primary")
    }
}
