//! The types an application names most often, in one glob import.
//!
//! Set a font on a container and override just the properties a child needs:
//!
//! ```
//! use smudge::prelude::*;
//!
//! let section = column()
//!     .font_family(FontFamily::SansSerif)
//!     .font_size(16.0)
//!     .child(label("Account").font_size(em(1.5)).font_weight(600));
//! ```

//! A helper can name the widget type in its return signature. The caller
//! can then keep styling the element and use its widget-specific methods.
//!
//! ```
//! use smudge::prelude::*;
//!
//! fn email_field(email: RwSignal<String>) -> Element<TextInput> {
//!     text_input(email).placeholder("name@example.com")
//! }
//! # fn email_with_hint(email: RwSignal<String>) -> Element<Field> {
//! #     field("Email", email_field(email)).hint("Use a work address").error("")
//! # }
//! # fn address(value: RwSignal<String>) -> Element<TextArea> {
//! #     text_area(value).placeholder("Street address")
//! # }
//! # fn title() -> Element<Label> {
//! #     label("Account").font_size(22.0)
//! # }
//! # fn summary() -> Element<RichText> {
//! #     rich_text(|| vec![Span::new("Summary", SpanStyle::default())].into()).font_size(16.0)
//! # }
//! # fn save() -> Element<Panel> { button("Save").primary() }
//! # fn surface() -> Element<Panel> { panel() }
//! # fn actions() -> Element<Panel> { row().child(save()) }
//! # fn form() -> Element<Panel> { column().child(actions()) }
//! # fn overlay() -> Element<Panel> { stack().child(form()) }
//! # #[cfg(feature = "grid")]
//! # fn fields() -> Element<Panel> {
//! #     grid([Track::MinMax(TrackSize::Px(80.0), TrackSize::Auto), Track::Fr(1.0)])
//! # }
//! # fn flexible_space() -> Element<Panel> { spacer() }
//! # fn divider() -> Element<Panel> { separator() }
//! # fn help(open_help: impl FnMut() + 'static) -> Element<Label> {
//! #     hyperlink("Help", open_help)
//! # }
//! # fn accent(value: RwSignal<Color>) -> Element<Panel> { color_picker(value) }
//! # fn avatar() -> Element<ImageView> { image(None) }
//! # fn log(offset: RwSignal<f32>) -> Element<ScrollView> {
//! #     scroll(column()).axis(ScrollAxis::Vertical).offset(offset)
//! # }
//! # fn selectable_note() -> Element<Panel> {
//! #     selection_scope(|| [0_u8].into(), |_| "Note".into(), || label("Note").selectable(0_u8))
//! # }
//! # fn entries() -> Element<ScrollView> {
//! #     virtual_list(|| 100, 24.0, |index| label(index.to_string()))
//! # }
//! # fn drawing() -> Element<Canvas> { canvas(|_painter| {}) }
//! # fn panes() -> Element<Split> {
//! #     split(Direction::Row, panel(), panel()).min_first(120.0)
//! # }
//! # fn notices(toasts: &Toasts) -> Element<Panel> { toast_host(toasts) }
//! # fn advanced(open: RwSignal<bool>) -> Element<Panel> {
//! #     collapsible(open, label("Advanced"), form)
//! # }
//! # fn details(visible: RwSignal<bool>) -> Element<Slot> {
//! #     show(move || visible.get(), form)
//! # }
//! # fn names() -> Element<Slot> {
//! #     for_each(|| vec!["Ada", "Grace"], |name| *name, label)
//! # }
//! # fn completion() -> Element<Progress> { progress(0.5) }
//! # fn busy() -> Element<Spinner> { spinner() }
//! ```
//!
//! Some constructors return a builder rather than an `Element`. A helper
//! can name that builder and pass it to `child` as it would an element.
//!
//! ```
//! use smudge::prelude::*;
//!
//! fn plan(selected: RwSignal<u32>) -> RadioGroup<u32> {
//!     radio_group(selected).option(0, "Personal").option(1, "Team")
//! }
//! # fn filter(low: RwSignal<f64>, high: RwSignal<f64>) -> RangeSlider {
//! #     range_slider(low, high, 0.0..=100.0).step(5.0)
//! # }
//! # fn confirm(open: RwSignal<bool>) -> Modal<Panel> {
//! #     modal(open, || column().child(label("Save changes?")))
//! # }
//! # fn contacts() -> TableView<u32> {
//! #     table(
//! #         [Column::new("ID", 80.0, 48.0, Align::Start, false)],
//! #         || vec![1_u32, 2].into(),
//! #         |id| *id,
//! #         |id, _| label(id.to_string()),
//! #     )
//! # }
//! # fn folders() -> TreeView<u32> {
//! #     tree_view(
//! #         || vec![1_u32].into(),
//! #         |_| [].into(),
//! #         |id| *id,
//! #         24.0,
//! #         |id, _| label(id.to_string()),
//! #     )
//! # }
//! ```

pub use smudge_core::animation::Spring;
pub use smudge_core::brush::{BoxGradient, Brush, Gradient};
pub use smudge_core::dropped_file::DroppedFile;
pub use smudge_core::dropped_text::DroppedText;
pub use smudge_core::element::{
    AnyElement, Element, IntoElement, Slot, catch_error, for_each, show,
};
pub use smudge_core::filter::Filter;
pub use smudge_core::geometry::{Color, Corners, Point, Rect, Size};
pub use smudge_core::path::{Dash, Path, PathPaint, Stroke};
pub use smudge_core::reactive::prelude::*;
pub use smudge_core::reactive::{Memo, Owner, ReadSignal, RenderEffect, RwSignal, WriteSignal};
pub use smudge_core::style::{
    Align, ComputedText, Direction, Edge, EdgeValues, FontFamilies, FontFamily, Justify, Length,
    Overflow, Shadow, TextAlign, TextProps, Track, TrackSize, WritingDirection, em, lh, pct, px,
};
pub use smudge_core::theme::{
    ColorScheme, ColorToken, CornerRadii, CornerValues, LengthValue, RadiusToken, SpaceToken,
    Spacing, Theme,
};
pub use smudge_core::transform::Transform;
pub use smudge_core::widget::{Panel, panel};
pub use smudge_core::window::{Cursor, WindowAttributes};
pub use smudge_text::{
    FontWeight, Label, LabelExt, RichText, RichTextExt, SelectableExt, Span, SpanStyle, TextArea,
    TextAreaExt, TextInput, TextInputExt, TextLayout, TextStyle, TextSystem, Truncate, label,
    rich_text, selection_scope, text_area, text_input,
};
pub use smudge_widgets::{
    ButtonExt, Canvas, CanvasExt, Column, Field, FieldExt, HyperlinkExt, ImageExt, ImageSizeExt,
    ImageView, Modal, Painter, Progress, RadioGroup, RangeSlider, ScrollAxis, ScrollExt,
    ScrollView, Spinner, Split, SplitExt, TableView, ToastKind, Toasts, TreeView, button, canvas,
    collapsible, color_picker, column, field, hyperlink, image, modal, progress, radio_group,
    range_slider, row, scroll, separator, spacer, spinner, split, stack, table, toast_host,
    tree_view, virtual_list, virtual_list_keyed, virtual_list_keyed_revealing,
};

#[cfg(feature = "grid")]
pub use smudge_widgets::grid;

#[cfg(any(feature = "wayland", feature = "x11"))]
pub use crate::window::{run, run_view, run_view_with, run_with};
#[cfg(any(feature = "wayland", feature = "x11"))]
pub use smudge_platform::{
    PlatformError, PresentStats, PresentStatsHandle, RendererChoice, RunUntil, WindowOptions,
};
