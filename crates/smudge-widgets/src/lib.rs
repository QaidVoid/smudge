//! The core widget set: layout containers, the button, the image, the scroll
//! view and the virtual list.
//!
//! The widgets here are built from the [`Panel`](smudge_core::widget::Panel)
//! the core provides, the [`Label`](smudge_text::Label) the text crate
//! provides, and the [`Widget`](smudge_core::widget::Widget) trait directly,
//! styled with theme tokens by default. A theme switch therefore repaints
//! what these widgets show without any extra code.
//!
//! ```
//! use smudge_core::geometry::Size;
//! use smudge_core::style::px;
//! use smudge_widgets::{ButtonExt, button, column, scroll, spacer};
//!
//! let toolbar = column()
//!     .width(px(200.0))
//!     .gap(Size {
//!         width: 8.0,
//!         height: 8.0,
//!     })
//!     .child(button("Save"))
//!     .child(button("Cancel").primary())
//!     .child(spacer())
//!     .child(scroll(column()).height(px(120.0)));
//! ```

use smudge_core::stylesheet::Stylesheet;
use smudge_core::text::text_scale;

mod activation;
mod button;
mod calendar;
mod canvas;
pub mod chart;
mod choices;
mod collapsible;
mod color_picker;
mod combobox;
mod command_palette;
mod containers;
mod controls;
mod date;
mod date_field;
pub mod dock;
mod dropdown;
mod field;
pub mod fuzzy;
mod height_index;
mod hyperlink;
mod image;
mod marks;
mod menu;
mod modal;
mod number_locale;
mod scroll;
mod separator;
mod split;
mod table;
mod tabs;
#[cfg(feature = "terminal")]
pub mod terminal;
mod toasts;
mod tree_view;
mod virtual_list;
mod virtual_list_keyed;
mod window_frame;

pub use button::{ButtonExt, button};
pub use calendar::{Calendar, CalendarExt, calendar};
pub use canvas::{Canvas, CanvasExt, Painter, canvas};
pub use collapsible::collapsible;
pub use color_picker::{color_panel, color_picker};
pub use combobox::{ComboboxExt, autocomplete, combobox};
pub use command_palette::{Command, CommandPalette, CommandPaletteExt, command, command_palette};
#[cfg(feature = "grid")]
pub use containers::grid;
pub use containers::{column, row, spacer, stack};
pub use controls::{
    NumberField, Progress, RadioGroup, RangeSlider, SliderArea, Spinner, checkbox, number_field,
    progress, radio_group, range_slider, slider, spinner, switch,
};
pub use date::{CalendarLocale, Date, HourCycle, Time, Weekday};
pub use date_field::{date_field, time_field};
pub use dock::{Dock, DockExt, DockPanel, dock};
pub use dropdown::{TooltipExt, dropdown};
pub use field::{Field, FieldExt, field};
pub use hyperlink::{HyperlinkExt, hyperlink};
pub use image::{ImageExt, ImageSizeExt, ImageView, image};
pub use menu::{
    ContextMenuExt, MenuBar, MenuItem, menu, menu_bar, menu_check_item, menu_item, menu_separator,
    submenu,
};
pub use modal::{Modal, modal};
pub use number_locale::{NumberExt, NumberLocale};
pub use scroll::{SCROLLBAR_WIDTH, ScrollAxis, ScrollExt, ScrollView, scroll};
pub use separator::separator;
pub use split::{Split, SplitExt, split};
pub use table::{Column, ROW_HEIGHT, TableView, table};
pub use tabs::{Tabs, tabs};
pub use toasts::{
    MAX_TOASTS, TOAST_ACTION_DURATION, TOAST_DURATION, Toast, ToastKind, Toasts, toast_host,
    toast_host_at,
};
pub use tree_view::{TreeView, tree_view};
pub use virtual_list::{LineHeights, virtual_lines, virtual_list, virtual_list_with_width};
pub use virtual_list_keyed::{
    ListScroll, reorderable_list, virtual_column_keyed, virtual_column_keyed_revealing,
    virtual_list_keyed, virtual_list_keyed_revealing, virtual_list_keyed_with_scroll,
};
pub use window_frame::{
    WindowButton, WindowFrame, title_area, title_bar, window_button, window_button_with_icon,
    window_frame,
};

/// Returns the default sheet that the controls register when they mount. A few,
/// such as the [`window_frame`] and the [`combobox`], have one of their own
/// beside it.
///
/// The sheet is parsed once per thread. Each call shares the same rules.
/// An app can override the controls' appearance with its own stylesheet.
///
/// # Panics
///
/// Panics if called during thread shutdown after that thread's sheet
/// has started being destroyed.
///
/// # Examples
///
/// ```
/// let defaults = smudge_widgets::default_stylesheet();
/// assert!(defaults.diagnostics().is_empty());
/// ```
#[inline(never)]
pub fn default_stylesheet() -> Stylesheet {
    thread_local! {
        static DEFAULTS: Stylesheet =
            Stylesheet::parse_default("smudge-widgets/default.css", include_str!("default.css"));
    }
    DEFAULTS.with(Clone::clone)
}

/// Returns how high a box around one line of text has to be that is `height`
/// logical pixels high while the person wants no larger text.
pub(crate) fn height_for_text(height: f32) -> f32 {
    height * text_scale().line_box_growth()
}

/// Creates a signal the library keeps for itself, such as a widget's own
/// state.
///
/// It passes no caller on, unlike the public constructors that call it, so
/// hot reload files the signal under this crate rather than under the
/// app's code, where it would take the place of one of the app's signals.
pub(crate) fn signal<T: 'static>(value: T) -> smudge_core::reactive::RwSignal<T> {
    smudge_core::reactive::RwSignal::new(value)
}

/// Interprets the horizontal arrows in reading order and leaves other keys alone.
pub(crate) fn reading_key(
    key: &smudge_core::input::Key,
    direction: smudge_core::style::WritingDirection,
) -> &smudge_core::input::Key {
    use smudge_core::input::Key;
    use smudge_core::style::WritingDirection::RightToLeft;
    match (key, direction) {
        (Key::ArrowLeft, RightToLeft) => &Key::ArrowRight,
        (Key::ArrowRight, RightToLeft) => &Key::ArrowLeft,
        _ => key,
    }
}
