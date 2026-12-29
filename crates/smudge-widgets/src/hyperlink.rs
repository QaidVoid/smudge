//! The hyperlink: a label that runs an action on a press, Enter or Space.

use smudge_core::element::Value;
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_core::window::Cursor;
use smudge_core::{element::Element, semantics::Role};
use smudge_text::{Label, LabelExt, Truncate, label};

/// Creates a hyperlink that runs `on_press` when a press releases over it
/// or when Enter or Space is pressed while it holds the focus.
///
/// Its style name is `hyperlink`. Its `own-ink` class keeps the `--link`
/// color even at the app root. The default sheet underlines the link on
/// `:hover` and `:focus-visible`.
///
/// The link shows the pointing cursor while the pointer is over it. It is a
/// Tab stop, and a screen reader hears it as a link named by its text.
///
/// The link opens nothing itself: `on_press` runs and the application
/// decides what following the link means, since opening a URL is a service
/// of the platform the app runs on. [`HyperlinkExt::destination`] shows where
/// it leads.
///
/// The text can be fixed or read from signals:
///
/// ```
/// use smudge_core::reactive::{prelude::*, signal_local};
/// use smudge_widgets::hyperlink;
///
/// let (opens, set_opens) = signal_local(0u32);
/// let link = hyperlink("Read the guide", move || {
///     set_opens.set(opens.get() + 1);
/// });
/// ```
#[track_caller]
pub fn hyperlink(
    text: impl Into<Value<String>>,
    on_press: impl FnMut() + 'static,
) -> Element<Label> {
    label(text)
        .style_name("hyperlink")
        .class("own-ink")
        .default_stylesheet(crate::default_stylesheet())
        .cursor(Cursor::Pointer)
        .activate_on_keys()
        .on_press(on_press)
        .role(Role::Link)
}

/// The most room that a tooltip gives to a destination, in logical pixels.
const DESTINATION: f32 = 320.0;

/// The builder of a [`hyperlink`] that shows where it leads.
pub trait HyperlinkExt: Sized {
    /// Shows `destination` in a tooltip while the pointer rests on the link and
    /// while the keyboard focuses it, so the person can tell where the link
    /// leads before following it.
    ///
    /// One too long for the tooltip loses its middle, so the host and the end of
    /// the path show. A screen reader hears all of it as the description of the
    /// link. The tooltip has the style name `tooltip`.
    ///
    /// ```
    /// use smudge_widgets::{HyperlinkExt, hyperlink};
    ///
    /// let link = hyperlink("Read the guide", || {})
    ///     .destination("https://smudge.example/guide");
    /// ```
    fn destination(self, destination: impl Into<Value<String>>) -> Self;
}

impl HyperlinkExt for Element<Label> {
    fn destination(self, destination: impl Into<Value<String>>) -> Self {
        let destination = destination.into();
        self.accessible_description(destination.clone())
            .tooltip(move || {
                panel()
                    .row()
                    .role(Role::Tooltip)
                    .style_name("tooltip")
                    .default_stylesheet(smudge_text::default_stylesheet())
                    .max_width(px(DESTINATION))
                    .child(label(destination.clone()).truncate(Truncate::Middle))
            })
            .tooltip_on_focus()
    }
}
