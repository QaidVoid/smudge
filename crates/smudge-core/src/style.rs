//! Layout, paint and inherited text properties for one node.
//!
//! The split is the mechanism that lets a paint-only change skip layout.
//! [`LayoutProps`] converts to the layout engine's style and is compared before
//! and after a change to decide whether the node needs layout again, while
//! [`PaintProps`] never reaches the layout engine.
//!
//! Each node carries its own [`Style`]. Text metrics can affect geometry,
//! while text color alone never invalidates a measurement. Widgets receive
//! [`ComputedText`] after inheritance. Writing direction is inherited separately.

use std::rc::Rc;
use std::time::Duration;

use crate::animation::Spring;
use crate::brush::{BoxGradient, Brush};
use crate::filter::Filter;
use crate::geometry::{Color, Point, Rect};
use crate::path::{LineCap, LineJoin, Path, PathPaint, Stroke};
use crate::text::{TextRole, TextScale};
use crate::theme::{ColorToken, ColorValue, CornerValues, LengthValue, Spacing, Theme};
use crate::transform::Transform;

/// A painted detail that is styled separately from its node.
///
/// Read it with [`PaintCx::part`](crate::widget::PaintCx::part). A selector
/// ending in a pseudo-element changes only that part of the matching node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// The `::selection` highlight behind selected text.
    Selection,
    /// The `::placeholder` shown by an empty editor.
    Placeholder,
    /// The `::link` text and decoration of an inline link.
    Link,
    /// The `::code` font and background of an inline code run.
    Code,
}

impl Part {
    pub(crate) const ALL: [Self; 4] = [Self::Selection, Self::Placeholder, Self::Link, Self::Code];
}

#[derive(PartialEq)]
pub(crate) struct ComputedPart {
    pub(crate) style: Style,
    #[cfg(debug_assertions)]
    pub(crate) inherits_color: bool,
}

/// A length along one axis.
///
/// Layout holds every length and every number of a node's layout within a
/// billion logical pixels either way, or a billion percent, so an infinite
/// or huge value lays out as that limit. A value that is not a number lays
/// out as the property's default: `auto` for a size, a bound or an inset,
/// and zero for padding and a margin. Whatever the lengths, every node's
/// rectangle is finite: the position and size layout gives a node are held
/// within the same limit.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Length {
    /// A fixed length in logical pixels.
    Px(f32),
    /// A multiple of this node's computed font size. For the font size
    /// itself, the multiplier applies to the parent's computed size.
    Em(f32),
    /// A multiple of the node's computed line height, for builder lengths
    /// such as a text field's minimum height. Not a stylesheet unit.
    Lh(f32),
    /// A percentage of the containing block's size, where `50.0` is half.
    Percent(f32),
    /// A length the layout algorithm computes from the content and the space
    /// available.
    Auto,
}

impl From<f32> for Length {
    fn from(value: f32) -> Self {
        Self::Px(value)
    }
}

impl Length {
    /// A length in multiples of the computed font size.
    pub const fn em(value: f32) -> Length {
        Length::Em(value)
    }

    /// A builder length in multiples of the node's computed line height.
    pub const fn lh(lines: f32) -> Length {
        Length::Lh(lines)
    }

    fn computed(self, text: &ComputedText) -> Self {
        match self {
            Self::Em(factor) => Self::Px(factor * text.size),
            Self::Lh(factor) => Self::Px(text.size * text.line_height * factor),
            other => other,
        }
    }

    /// A fixed length in logical pixels.
    pub const fn px(value: f32) -> Length {
        Length::Px(value)
    }

    /// A percentage of the containing block's size, where `50.0` is half.
    pub const fn pct(percent: f32) -> Length {
        Length::Percent(percent)
    }

    /// A length the layout algorithm computes.
    pub const fn auto() -> Length {
        Length::Auto
    }
}

/// A fixed length in logical pixels, for builders that take a [`Length`].
///
/// ```
/// use smudge_core::style::px;
///
/// assert_eq!(px(8.0), smudge_core::style::Length::px(8.0));
/// ```
pub const fn px(value: f32) -> Length {
    Length::px(value)
}

/// A length in multiples of the computed font size. When setting the
/// font size itself this is relative to the inherited size.
///
/// ```
/// use smudge_core::style::em;
/// use smudge_core::widget::panel;
///
/// let item = panel().font_size(em(1.5)).width(em(8.0));
/// ```
pub const fn em(factor: f32) -> Length {
    Length::em(factor)
}

/// A multiple of this node's line height for builders. Unlike [`em`],
/// this unit is only available to Rust builders, not stylesheets.
///
/// ```
/// use smudge_core::style::lh;
/// use smudge_core::widget::panel;
///
/// let reserve = panel().min_height(lh(3.0));
/// ```
pub const fn lh(lines: f32) -> Length {
    Length::lh(lines)
}

/// A length in percent of the containing block's size, for builders that take
/// a [`Length`].
///
/// ```
/// use smudge_core::style::{Length, pct};
///
/// assert_eq!(pct(50.0), Length::pct(50.0));
/// ```
pub const fn pct(percent: f32) -> Length {
    Length::pct(percent)
}

/// Four edge values, one per side of a box.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Edges<T> {
    /// Value for the top edge.
    pub top: T,
    /// Value for the right edge.
    pub right: T,
    /// Value for the bottom edge.
    pub bottom: T,
    /// Value for the left edge.
    pub left: T,
}

impl<T: Copy> Edges<T> {
    /// The same value on every edge.
    pub const fn all(value: T) -> Edges<T> {
        Edges {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }

    /// `x` on the left and right edges, `y` on the top and bottom edges.
    pub const fn xy(x: T, y: T) -> Edges<T> {
        Edges {
            top: y,
            right: x,
            bottom: y,
            left: x,
        }
    }
}

/// An edge that [`Element::sticky`](crate::element::Element::sticky) keeps a
/// node at.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Edge {
    /// The top.
    Top,
    /// The bottom.
    Bottom,
    /// Inline start: left in LTR and right in RTL.
    Start,
    /// Inline end: right in LTR and left in RTL.
    End,
}

/// Four box edges named either in physical coordinates or in reading order.
///
/// A style property keeps one whole set. A later value replaces that set;
/// it does not merge physical and logical names.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum EdgeValues<T> {
    /// The physical top, right, bottom and left.
    Physical(Edges<T>),
    /// A horizontal writing mode's top, bottom, start and end edges.
    Logical {
        /// The physical top.
        top: T,
        /// The physical bottom.
        bottom: T,
        /// Inline start: left in LTR and right in RTL.
        start: T,
        /// Inline end: right in LTR and left in RTL.
        end: T,
    },
}

impl<T> From<Edges<T>> for EdgeValues<T> {
    fn from(edges: Edges<T>) -> Self {
        Self::Physical(edges)
    }
}

impl<T> EdgeValues<T> {
    /// Converts to the physical sides against this node's writing direction.
    pub fn resolve(self, direction: WritingDirection) -> Edges<T> {
        match self {
            Self::Physical(edges) => edges,
            Self::Logical {
                top,
                bottom,
                start,
                end,
            } => {
                let (left, right) = match direction {
                    WritingDirection::LeftToRight => (start, end),
                    WritingDirection::RightToLeft => (end, start),
                };
                Edges {
                    top,
                    right,
                    bottom,
                    left,
                }
            }
        }
    }

    /// Changes the side value type without mixing or resolving the two forms.
    pub fn map<U>(self, mut map: impl FnMut(T) -> U) -> EdgeValues<U> {
        match self {
            Self::Physical(Edges {
                top,
                right,
                bottom,
                left,
            }) => EdgeValues::Physical(Edges {
                top: map(top),
                right: map(right),
                bottom: map(bottom),
                left: map(left),
            }),
            Self::Logical {
                top,
                bottom,
                start,
                end,
            } => EdgeValues::Logical {
                top: map(top),
                bottom: map(bottom),
                start: map(start),
                end: map(end),
            },
        }
    }
}

impl<T: Copy> EdgeValues<T> {
    /// Converts this value to physical edges before mutating a named side.
    pub fn make_physical(&mut self, direction: WritingDirection) -> &mut Edges<T> {
        if matches!(self, Self::Logical { .. }) {
            *self = Self::Physical(self.resolve(direction));
        }
        match self {
            Self::Physical(edges) => edges,
            Self::Logical { .. } => unreachable!("logical edges were converted"),
        }
    }
}

/// The main axis of a flex layout.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Direction {
    /// Children are placed in writing order and wrap onto new lines downwards.
    Row,
    /// Children are placed top to bottom and wrap onto new columns.
    Column,
}

/// The horizontal reading order of an interface.
///
/// Rows, start/end alignment and logical edges follow this direction.
/// Named left and right edges remain physical.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WritingDirection {
    /// Horizontal layout starts on the left. This is the application default.
    #[default]
    LeftToRight,
    /// Horizontal layout starts on the right.
    RightToLeft,
}

/// Where the lines of a text sit when the box has width to spare.
///
/// Start and end follow the writing direction of the element, whatever the
/// script of the text. A line wider than the box begins at the start edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAlign {
    /// Lines sit at the left edge in a left-to-right element and at the right
    /// edge in a right-to-left one.
    #[default]
    Start,
    /// Lines sit in the middle of the box.
    Center,
    /// Lines sit at the right edge in a left-to-right element and at the left
    /// edge in a right-to-left one.
    End,
}

/// Cross axis alignment of a node's children.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Align {
    /// Pack children against the start of the cross axis.
    Start,
    /// Pack children against the end of the cross axis.
    End,
    /// Center children on the cross axis.
    Center,
    /// Stretch children to fill the cross axis.
    Stretch,
}

/// Main axis distribution of a node's children.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Justify {
    /// Pack children against the start of the main axis.
    Start,
    /// Pack children against the end of the main axis.
    End,
    /// Center children on the main axis.
    Center,
    /// Place the first and last child at the ends of the main axis and spread
    /// the remaining space between them.
    SpaceBetween,
}

/// Whether a node takes part in normal flow.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Position {
    /// The node sits in normal flow. Insets move it from where the flow put it
    /// without moving its siblings, and the node becomes the containing block
    /// for its absolutely positioned children. This is the default, so an
    /// absolutely positioned child is placed against its own parent.
    Relative,
    /// The node leaves normal flow and is placed by its insets against the
    /// nearest positioned ancestor. Siblings are laid out as if it were not
    /// there.
    Absolute,
}

/// Which layout algorithm arranges a node's children.
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Display {
    /// Children are laid out as a flex row or column.
    Flex,
    /// Children are laid out one after another down the block axis.
    Block,
    /// Children are laid out in the rows and columns the node's
    /// [`LayoutProps::grid_columns`] and [`LayoutProps::grid_rows`] name.
    /// It needs the `grid` cargo feature, which is on by default.
    #[cfg(feature = "grid")]
    Grid,
}

/// One track of a grid template, as [`LayoutProps::grid_columns`] or
/// [`LayoutProps::grid_rows`] lists them.
///
/// A track is one sizing function, or a [`Track::MinMax`] pair where the
/// first is the smallest size the track accepts and the second the largest
/// it asks for. A [`TrackSize::Fr`] share is only ever a maximum, so one
/// written as a minimum is laid out as [`TrackSize::Auto`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Track {
    /// The track is this many logical pixels wide or tall, exactly.
    Px(f32),
    /// The track takes this share of the space left after every other track
    /// has taken what it needs, and shrinks with the space offered.
    Fr(f32),
    /// The track fits the content it holds, within the space offered.
    Auto,
    /// The track is never smaller than its content's smallest size without
    /// wrapping, and grows no further than it must.
    MinContent,
    /// The track is never smaller than its content's size with no wrapping,
    /// and grows no further than that.
    MaxContent,
    /// The track starts at what `min` accepts and may grow to what `max`
    /// asks for.
    MinMax(TrackSize, TrackSize),
}

/// One sizing function of a grid track: the smallest size a track accepts or
/// the largest it asks for, as [`Track::MinMax`] pairs them.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum TrackSize {
    /// The track is this many logical pixels wide or tall, exactly.
    Px(f32),
    /// The track takes this share of the space left after every other track
    /// has taken what it needs, and shrinks with the space offered.
    Fr(f32),
    /// The track fits the content it holds, within the space offered.
    Auto,
    /// The track is never smaller than its content's smallest size without
    /// wrapping, and grows no further than it must.
    MinContent,
    /// The track is never smaller than its content's size with no wrapping,
    /// and grows no further than that.
    MaxContent,
}

/// What happens to children that do not fit inside their parent.
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Overflow {
    /// Children paint outside the parent's bounds.
    Visible,
    /// Children are clipped to the parent's bounds.
    Clip,
    /// Children are clipped to the parent's bounds, and the parent is a
    /// scroll container in layout: as a flex item its automatic minimum
    /// size is zero rather than its content's size, so it shrinks to the
    /// space it is given and its content scrolls inside it. The scroll view
    /// and the virtual lists use this.
    Scroll,
}

impl Overflow {
    /// Whether children are clipped to the node's bounds.
    pub fn clips(self) -> bool {
        self != Overflow::Visible
    }
}

/// One authored field of the layout or paint style. A logical or physical
/// spelling of an edge writes the same field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum StyleField {
    Display,
    Hidden,
    Direction,
    Wrap,
    Grow,
    Shrink,
    Basis,
    Width,
    Height,
    MinWidth,
    MinHeight,
    MaxWidth,
    MaxHeight,
    Padding,
    Margin,
    Gap,
    AlignItems,
    AlignSelf,
    JustifyContent,
    Position,
    Inset,
    BorderWidth,
    Overflow,
    GridColumns,
    GridRows,
    ColumnSpan,
    RowSpan,
    Shadows,
    Background,
    BorderColor,
    BorderDash,
    StrokeCap,
    StrokeJoin,
    StrokeWidth,
    TextColor,
    FontSize,
    FontFamily,
    FontWeight,
    Italic,
    LineHeight,
    LetterSpacing,
    TextAlign,
    CornerRadius,
    /// The lines under and through the text, which one property sets.
    TextLines,
    Opacity,
    Transition,
    Transform,
    TransformOrigin,
    Filter,
    BackdropFilter,
}

/// Fields explicitly set by builders or by a patch, independent of value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PropSet(u64);

impl PropSet {
    pub(crate) fn insert(&mut self, field: StyleField) {
        self.0 |= 1 << field as u8;
    }

    pub(crate) fn remove(&mut self, field: StyleField) {
        self.0 &= !(1 << field as u8);
    }

    pub(crate) fn union(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub(crate) fn contains(self, field: StyleField) -> bool {
        self.0 & (1 << field as u8) != 0
    }

    pub(crate) fn apply(self, style: &mut Style, source: &Style) {
        macro_rules! copy {
            ($name:ident, $group:ident.$field:ident) => {
                if self.contains(StyleField::$name) {
                    style.$group.$field = source.$group.$field;
                }
            };
        }
        macro_rules! clone_field {
            ($name:ident, $group:ident.$field:ident) => {
                if self.contains(StyleField::$name) {
                    style.$group.$field.clone_from(&source.$group.$field);
                }
            };
        }
        copy!(Display, layout.display);
        copy!(Hidden, layout.hidden);
        copy!(Direction, layout.direction);
        copy!(Wrap, layout.wrap);
        copy!(Grow, layout.grow);
        copy!(Shrink, layout.shrink);
        copy!(Basis, layout.basis);
        copy!(Width, layout.width);
        copy!(Height, layout.height);
        copy!(MinWidth, layout.min_width);
        copy!(MinHeight, layout.min_height);
        copy!(MaxWidth, layout.max_width);
        copy!(MaxHeight, layout.max_height);
        copy!(Padding, layout.padding);
        copy!(Margin, layout.margin);
        copy!(Gap, layout.gap);
        copy!(AlignItems, layout.align_items);
        copy!(AlignSelf, layout.align_self);
        copy!(JustifyContent, layout.justify_content);
        copy!(Position, layout.position);
        copy!(Inset, layout.inset);
        copy!(BorderWidth, layout.border_width);
        copy!(Overflow, layout.overflow);
        clone_field!(GridColumns, layout.grid_columns);
        clone_field!(GridRows, layout.grid_rows);
        copy!(ColumnSpan, layout.column_span);
        copy!(RowSpan, layout.row_span);
        if self.contains(StyleField::Shadows) {
            style.paint.copy_shadows(&source.paint);
        }
        copy!(Background, paint.background);
        copy!(BorderColor, paint.border_color);
        for (field, slot) in [
            (StyleField::Background, GradientSlot::Background),
            (StyleField::BorderColor, GradientSlot::Border),
            (StyleField::TextColor, GradientSlot::Text),
        ] {
            if self.contains(field) {
                style
                    .paint
                    .set_gradient(slot, source.paint.gradient(slot).cloned());
            }
        }
        if self.contains(StyleField::BorderColor) {
            let sides = source.paint.border_side_colors();
            style.paint.set_border_side_colors(sides);
        }
        clone_field!(BorderDash, paint.border_dash);
        copy!(StrokeCap, paint.stroke_cap);
        copy!(StrokeJoin, paint.stroke_join);
        copy!(StrokeWidth, paint.stroke_width);
        copy!(TextColor, text.color);
        copy!(FontSize, text.size);
        if self.contains(StyleField::FontSize) {
            style.font_size_in_em = source.font_size_in_em;
        }
        clone_field!(FontFamily, text.family);
        copy!(FontWeight, text.weight);
        copy!(Italic, text.italic);
        copy!(LineHeight, text.line_height);
        if self.contains(StyleField::LetterSpacing) {
            style.set_letter_spacing(source.letter_spacing());
        }
        copy!(TextAlign, text.align);
        copy!(CornerRadius, paint.corner_radius);
        copy!(TextLines, paint.underline);
        copy!(TextLines, paint.strikethrough);
        copy!(Opacity, paint.opacity);
        if self.contains(StyleField::Transition) {
            style.paint.copy_transition(&source.paint);
        }
        if self.contains(StyleField::Transform) {
            style.paint.set_transform(source.paint.transform());
        }
        if self.contains(StyleField::Filter) {
            style.paint.set_filter(source.paint.filter());
        }
        if self.contains(StyleField::BackdropFilter) {
            style
                .paint
                .set_backdrop_filter(source.paint.backdrop_filter());
        }
        if self.contains(StyleField::TransformOrigin) {
            style
                .paint
                .set_transform_origin(source.paint.transform_origin());
        }
    }
}

/// The properties that take part in layout.
///
/// Every field here reaches the layout engine, so a change to any of them
/// requires a new layout pass. A change to [`PaintProps`] alone does not.
///
/// Layout holds every number here within a billion either way, as
/// [`Length`] describes for lengths. A number that is not a number lays out
/// as its default: zero for [`LayoutProps::grow`], the gap and the border
/// width, and one for [`LayoutProps::shrink`].
///
/// Start from the default and set the fields that differ, as with
/// [`PaintProps`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct LayoutProps {
    /// Which layout algorithm arranges this node's children.
    pub display: Display,
    /// Whether the node and its subtree are left out of layout and paint
    /// nothing. Hiding is kept apart from [`LayoutProps::display`], so showing
    /// the node again restores the layout algorithm it had.
    pub hidden: bool,
    /// The main axis of the flex layout.
    pub direction: Direction,
    /// Whether children that do not fit move to a new line instead of
    /// shrinking.
    pub wrap: bool,
    /// Share of the leftover main axis space this node takes when it is a flex
    /// child. Zero keeps the node at its basis.
    pub grow: f32,
    /// How readily this node gives up main axis space when flex children
    /// overflow. Zero never shrinks.
    pub shrink: f32,
    /// The main axis size this node starts from before growing or shrinking.
    pub basis: Length,
    /// Size on the horizontal axis.
    pub width: Length,
    /// Size on the vertical axis.
    pub height: Length,
    /// Lower bound for [`LayoutProps::width`].
    pub min_width: Length,
    /// Lower bound for [`LayoutProps::height`].
    pub min_height: Length,
    /// Upper bound for [`LayoutProps::width`].
    pub max_width: Length,
    /// Upper bound for [`LayoutProps::height`].
    pub max_height: Length,
    /// Space between the node's edge and its children.
    pub padding: EdgeValues<LengthValue>,
    /// Space around the node, outside its border.
    pub margin: EdgeValues<LengthValue>,
    /// Space between adjacent children.
    pub gap: Spacing,
    /// Cross axis alignment for this node's children. `None` leaves the layout
    /// engine's default, which stretches children across the cross axis.
    /// In a [`Display::Block`] node it lines the children up across the
    /// node's width, and any value but [`Align::Stretch`] sizes a child of
    /// automatic width to its content.
    pub align_items: Option<Align>,
    /// This node's own alignment on the cross axis of its parent, over the
    /// parent's [`LayoutProps::align_items`]. `None` follows the parent.
    pub align_self: Option<Align>,
    /// Main axis distribution of this node's children. `None` leaves the
    /// layout engine's default, which packs them against the start.
    pub justify_content: Option<Justify>,
    /// Whether the node stays in normal flow.
    pub position: Position,
    /// Offsets from the containing block's edges. They position an absolutely
    /// positioned node and shift a relatively positioned one from its flow
    /// position.
    pub inset: EdgeValues<Length>,
    /// Border thickness inside the node's edge. The border takes space away
    /// from the content and is painted in [`PaintProps::border_color`].
    pub border_width: EdgeValues<f32>,
    /// Whether content that does not fit is clipped. This also affects the
    /// automatic minimum size of a flex item, so it is a layout property.
    pub overflow: Overflow,
    /// The column tracks of a grid. They have an effect only when
    /// [`LayoutProps::display`] is [`Display::Grid`]. Rows the template does
    /// not name are sized to their content.
    pub grid_columns: Vec<Track>,
    /// The row tracks of a grid. They have an effect only when
    /// [`LayoutProps::display`] is [`Display::Grid`]. Rows the template does
    /// not name are sized to their content.
    pub grid_rows: Vec<Track>,
    /// How many columns a child of a grid reaches across, from one. More
    /// than one moves it out of the in-order flow of cells.
    pub column_span: u16,
    /// How many rows a child of a grid reaches across, from one. More than
    /// one moves it out of the in-order flow of cells.
    pub row_span: u16,
}

impl Default for LayoutProps {
    /// A flex row that is sized by its content, does not grow, shrinks freely
    /// and takes no space beyond its children. These are the layout engine's
    /// defaults, with the exception of [`Position::Relative`], which this crate
    /// uses so that every node is a containing block for its own children.
    fn default() -> LayoutProps {
        LayoutProps {
            display: Display::Flex,
            hidden: false,
            direction: Direction::Row,
            wrap: false,
            grow: 0.0,
            shrink: 1.0,
            basis: Length::Auto,
            width: Length::Auto,
            height: Length::Auto,
            min_width: Length::Auto,
            min_height: Length::Auto,
            max_width: Length::Auto,
            max_height: Length::Auto,
            padding: Edges::all(Length::px(0.0).into()).into(),
            margin: Edges::all(Length::px(0.0).into()).into(),
            gap: Spacing::all(Length::px(0.0)),
            align_items: None,
            align_self: None,
            justify_content: None,
            position: Position::Relative,
            inset: Edges::all(Length::auto()).into(),
            border_width: Edges::all(0.0).into(),
            overflow: Overflow::Visible,
            grid_columns: Vec::new(),
            grid_rows: Vec::new(),
            column_span: 1,
            row_span: 1,
        }
    }
}

impl LayoutProps {
    /// Resolve before projecting the layout or inheriting a length onto a
    /// node with a different font size. Authored lengths stay in the base.
    pub(crate) fn compute_lengths(&mut self, text: &ComputedText) {
        for length in [
            &mut self.basis,
            &mut self.width,
            &mut self.height,
            &mut self.min_width,
            &mut self.min_height,
            &mut self.max_width,
            &mut self.max_height,
        ] {
            *length = length.computed(text);
        }
        self.inset = self.inset.map(|length| length.computed(text));
        let spacing = |value: LengthValue| match value {
            LengthValue::Literal(length) => length.computed(text).into(),
            token => token,
        };
        self.padding = self.padding.map(spacing);
        self.margin = self.margin.map(spacing);
        self.gap.width = spacing(self.gap.width);
        self.gap.height = spacing(self.gap.height);
    }

    fn spacing_values(&self) -> [LengthValue; 10] {
        let padding = self.padding.resolve(WritingDirection::LeftToRight);
        let margin = self.margin.resolve(WritingDirection::LeftToRight);
        [
            padding.top,
            padding.right,
            padding.bottom,
            padding.left,
            margin.top,
            margin.right,
            margin.bottom,
            margin.left,
            self.gap.width,
            self.gap.height,
        ]
    }

    /// Whether any spacing token resolves to a different length in layout.
    pub(crate) fn spacing_changed(&self, old: &Theme, new: &Theme) -> bool {
        self.spacing_values().into_iter().any(|value| match value {
            LengthValue::Literal(_) => false,
            LengthValue::Token(token) => {
                bounded_or(old.space(token), 0.0) != bounded_or(new.space(token), 0.0)
            }
        })
    }

    /// Converts these properties to the layout engine's style.
    ///
    /// Percentages are divided by 100, so [`Length::pct`] with `50.0` becomes
    /// the engine's fraction `0.5`. [`Length::Auto`] in a property that has no
    /// automatic value, which is padding and gap, becomes zero. Every length
    /// and number is held within [`LAYOUT_LIMIT`], and one that is not a
    /// number becomes the property's default, as [`Length`] describes.
    pub(crate) fn to_taffy(&self, direction: WritingDirection, theme: &Theme) -> taffy::Style {
        let overflow = match self.overflow {
            Overflow::Visible => taffy::Overflow::Visible,
            Overflow::Clip => taffy::Overflow::Clip,
            Overflow::Scroll => taffy::Overflow::Scroll,
        };
        let mut style: taffy::Style = taffy::Style::DEFAULT;
        style.display = match (self.hidden, self.display) {
            (true, _) => taffy::Display::None,
            (false, Display::Flex) => taffy::Display::Flex,
            (false, Display::Block) => taffy::Display::Block,
            #[cfg(feature = "grid")]
            (false, Display::Grid) => taffy::Display::Grid,
        };
        style.direction = match direction {
            WritingDirection::LeftToRight => taffy::Direction::Ltr,
            WritingDirection::RightToLeft => taffy::Direction::Rtl,
        };
        style.flex_direction = match self.direction {
            Direction::Row => taffy::FlexDirection::Row,
            Direction::Column => taffy::FlexDirection::Column,
        };
        style.flex_wrap = if self.wrap {
            taffy::FlexWrap::Wrap
        } else {
            taffy::FlexWrap::NoWrap
        };
        style.flex_grow = bounded_or(self.grow, 0.0);
        style.flex_shrink = bounded_or(self.shrink, 1.0);
        style.flex_basis = to_dimension(self.basis);
        style.size = taffy::Size {
            width: to_dimension(self.width),
            height: to_dimension(self.height),
        };
        style.min_size = taffy::Size {
            width: to_length_percentage_auto(self.min_width),
            height: to_length_percentage_auto(self.min_height),
        };
        style.max_size = taffy::Size {
            width: to_length_percentage_auto(self.max_width),
            height: to_length_percentage_auto(self.max_height),
        };
        style.padding = to_taffy_edges(self.padding.resolve(direction), |value| {
            to_length_percentage(value.resolve(theme))
        });
        style.margin = to_taffy_edges(self.margin.resolve(direction), |value| {
            to_margin(value.resolve(theme))
        });
        style.gap = taffy::Size {
            width: to_length_percentage(self.gap.width.resolve(theme)),
            height: to_length_percentage(self.gap.height.resolve(theme)),
        };
        style.align_items = match self.align_items {
            None => taffy::AlignItems::NORMAL,
            Some(Align::Start) => taffy::AlignItems::START,
            Some(Align::End) => taffy::AlignItems::END,
            Some(Align::Center) => taffy::AlignItems::CENTER,
            Some(Align::Stretch) => taffy::AlignItems::STRETCH,
        };
        if self.display == Display::Block {
            style.justify_items = style.align_items;
        }
        style.align_self = self.align_self.map(|align| match align {
            Align::Start => taffy::AlignSelf::START,
            Align::End => taffy::AlignSelf::END,
            Align::Center => taffy::AlignSelf::CENTER,
            Align::Stretch => taffy::AlignSelf::STRETCH,
        });
        style.justify_content = match self.justify_content {
            None => taffy::JustifyContent::NORMAL,
            Some(Justify::Start) => taffy::JustifyContent::START,
            Some(Justify::End) => taffy::JustifyContent::END,
            Some(Justify::Center) => taffy::JustifyContent::CENTER,
            Some(Justify::SpaceBetween) => taffy::JustifyContent::SPACE_BETWEEN,
        };
        style.position = match self.position {
            Position::Relative => taffy::Position::Relative,
            Position::Absolute => taffy::Position::Absolute,
        };
        style.inset = to_taffy_edges(self.inset.resolve(direction), to_length_percentage_auto);
        style.border = to_taffy_edges(self.border_width.resolve(direction), |width| {
            taffy::LengthPercentage::length(bounded_or(width, 0.0))
        });
        style.overflow = taffy::Point {
            x: overflow,
            y: overflow,
        };
        #[cfg(feature = "grid")]
        {
            style.grid_template_columns = self
                .grid_columns
                .iter()
                .map(|track| taffy::GridTemplateComponent::Single(to_taffy_track(track)))
                .collect();
            style.grid_template_rows = self
                .grid_rows
                .iter()
                .map(|track| taffy::GridTemplateComponent::Single(to_taffy_track(track)))
                .collect();
            if self.column_span > 1 {
                style.grid_column = taffy::Line {
                    start: taffy::GridPlacement::Span(self.column_span),
                    end: taffy::GridPlacement::Auto,
                };
            }
            if self.row_span > 1 {
                style.grid_row = taffy::Line {
                    start: taffy::GridPlacement::Span(self.row_span),
                    end: taffy::GridPlacement::Auto,
                };
            }
        }
        style
    }
}

/// One shadow layer, beneath an element's own painting or
/// [inside of it](crate::element::Element::inner_shadows).
///
/// Layers use the element's largest corner radius when its corners differ.
/// Blur is approximated consistently by the renderers. Shadows affect paint
/// bounds and damage, but never layout or hit testing.
///
/// ```
/// use smudge_core::geometry::{Color, Point};
/// use smudge_core::style::Shadow;
///
/// let shadow = Shadow::new(Point { x: 0.0, y: 4.0 }, 12.0, Color::rgba(0, 0, 0, 80))
///     .with_spread(2.0);
/// assert_eq!(shadow.spread, 2.0);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Shadow {
    /// Translation from the element's border box, in logical pixels. A
    /// nonfinite offset draws nothing.
    pub offset: Point,
    /// Blur radius in logical pixels, twice the Gaussian standard deviation.
    /// Double a standard deviation to supply it here. A negative or nonfinite
    /// value draws without blur.
    pub blur: f32,
    /// Growth on every side before blurring, in logical pixels. Negative
    /// values shrink the rectangle and radius. An empty result draws nothing.
    pub spread: f32,
    /// Color resolved against the current theme when the element paints.
    pub color: ColorValue,
}

impl Shadow {
    /// Creates a shadow with no spread.
    ///
    /// ```
    /// use smudge_core::geometry::{Color, Point};
    /// use smudge_core::style::Shadow;
    /// let shadow = Shadow::new(Point { x: 0.0, y: 2.0 }, 8.0, Color::BLACK);
    /// assert_eq!(shadow.blur, 8.0);
    /// ```
    pub fn new(offset: Point, blur: f32, color: impl Into<ColorValue>) -> Self {
        Self {
            offset,
            blur,
            spread: 0.0,
            color: color.into(),
        }
    }

    /// Sets growth on every side and on the corner radius before blur.
    /// The radius never becomes negative.
    ///
    /// ```
    /// use smudge_core::geometry::{Color, Point};
    /// use smudge_core::style::Shadow;
    /// let shadow = Shadow::new(Point::default(), 8.0, Color::BLACK).with_spread(-2.0);
    /// assert_eq!(shadow.spread, -2.0);
    /// ```
    pub fn with_spread(mut self, spread: f32) -> Self {
        self.spread = spread;
        self
    }
}

/// The properties that are painted but never laid out.
///
/// Colors are [`ColorValue`]s and the corner radii a
/// [`CornerValues`], whose every corner is a
/// [`RadiusValue`](crate::theme::RadiusValue), so a style can name a theme
/// token. They resolve to concrete values when the node paints, against the
/// theme that is current then.
///
/// Start from the default and set the fields that differ:
///
/// ```
/// use smudge_core::path::LineCap;
/// use smudge_core::style::PaintProps;
///
/// let mut paint = PaintProps::default();
/// paint.stroke_cap = Some(LineCap::Butt);
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PaintProps {
    /// Outer shadow layers, in paint order with the first lowest, or `None`
    /// for no shadow.
    pub shadows: Option<Rc<[Shadow]>>,
    /// Fill painted behind the node's content, or `None` for no fill.
    pub background: Option<ColorValue>,
    /// Color of the border drawn inside the node's edge, or `None` for no
    /// border. Its thickness is [`LayoutProps::border_width`].
    pub border_color: Option<ColorValue>,
    /// Dash pattern of the border, or `None` for a solid border. A dashed
    /// border is as wide as its widest side.
    pub border_dash: Option<Rc<crate::path::Dash>>,
    /// How the lines the node's widget strokes end, or `None` for the ends
    /// each shape has of its own. See [`PaintProps::styled_stroke`].
    pub stroke_cap: Option<LineCap>,
    /// How the lines the node's widget strokes turn a corner, or `None` for
    /// the corners each shape has of its own.
    pub stroke_join: Option<LineJoin>,
    /// How wide the lines the node's widget strokes are, in logical pixels,
    /// or `None` for the width each shape has of its own. A width that is not
    /// finite and positive draws no line.
    pub stroke_width: Option<f32>,
    /// What a stylesheet sets on hardly any node, in one allocation.
    pub(crate) rare: Option<Rc<Rare>>,
    /// Corner radii of the background and the border, one per corner.
    pub corner_radius: CornerValues,
    /// Whether the node's text draws an underline. A widget's text paints
    /// the line in its text color under its glyph runs; a widget without
    /// text ignores it.
    pub underline: bool,
    /// Whether a line runs through the node's text, in its text color. A label
    /// paints it over its glyph runs; a widget without text ignores it.
    pub strikethrough: bool,
    /// How opaque the node and everything under it draw, from 0.0, which
    /// draws nothing, to 1.0, the default, which draws as usual. The subtree
    /// is drawn as one group and blended at this opacity, so overlapping
    /// children do not show through each other. It changes neither layout
    /// nor hit testing. A value outside that range draws at the nearest end
    /// of it, and one that is not a number draws as usual.
    pub opacity: f32,
    /// The spring used for changes to animated paint values. None applies
    /// changes immediately. A stylesheet can give some of them a spring of
    /// their own in its place.
    pub transition: Option<Spring>,
}

impl PaintProps {
    /// Returns what the box `area` of a node is filled with: the gradient of the
    /// style, or its color, or `None` for no fill.
    ///
    /// # Panics
    ///
    /// Panics in debug builds when `theme` does not define the token of a color,
    /// as [`ColorValue::resolve`] does.
    pub fn background_brush(&self, area: Rect, theme: &Theme) -> Option<Brush> {
        self.brush(self.background, GradientSlot::Background, area, theme)
    }

    /// Returns what the border inside `area` is painted with, or `None` for no
    /// border.
    ///
    /// # Panics
    ///
    /// Panics like [`PaintProps::background_brush`].
    pub fn border_brush(&self, area: Rect, theme: &Theme) -> Option<Brush> {
        self.brush(self.border_color, GradientSlot::Border, area, theme)
    }

    fn brush(
        &self,
        color: Option<ColorValue>,
        slot: GradientSlot,
        area: Rect,
        theme: &Theme,
    ) -> Option<Brush> {
        let color = color?;
        Some(match self.gradient(slot) {
            Some(gradient) => gradient.resolve(area, theme).into(),
            None => color.resolve(theme).into(),
        })
    }

    pub(crate) fn gradient(&self, slot: GradientSlot) -> Option<&Rc<BoxGradient>> {
        self.rare.as_ref()?.gradients[slot as usize].as_ref()
    }

    /// Sets the gradient that shows in the place of a color, which a new color
    /// takes away. It allocates only for a gradient.
    pub(crate) fn set_gradient(&mut self, slot: GradientSlot, gradient: Option<Rc<BoxGradient>>) {
        if gradient.is_some() || self.gradient(slot).is_some() {
            let rare = Rc::make_mut(self.rare.get_or_insert_default());
            rare.gradients[slot as usize] = gradient;
        }
    }

    /// Returns the colors that single sides of the border have in the place of
    /// [`PaintProps::border_color`], or `None` when no side has one.
    pub fn border_side_colors(&self) -> Option<Edges<Option<ColorValue>>> {
        self.rare.as_ref()?.border_sides
    }

    /// Sets what [`PaintProps::border_side_colors`] returns. It allocates only
    /// for a color.
    pub fn set_border_side_colors(&mut self, sides: Option<Edges<Option<ColorValue>>>) {
        if sides != self.border_side_colors() {
            Rc::make_mut(self.rare.get_or_insert_default()).border_sides = sides;
        }
    }

    /// Returns how the node is turned, scaled, skewed and moved, or `None` when
    /// it is drawn where the layout put it.
    pub fn transform(&self) -> Option<Transform> {
        self.rare.as_ref()?.transform
    }

    /// Sets what [`PaintProps::transform`] returns. It allocates only for a
    /// transform.
    pub fn set_transform(&mut self, transform: Option<Transform>) {
        if transform != self.transform() {
            Rc::make_mut(self.rare.get_or_insert_default()).transform = transform;
        }
    }

    /// Returns the point of the node that a transform leaves in place, as shares
    /// of its width and its height, or `None` for the center.
    pub fn transform_origin(&self) -> Option<Point> {
        self.rare.as_ref()?.origin
    }

    /// Sets what [`PaintProps::transform_origin`] returns.
    pub fn set_transform_origin(&mut self, origin: Option<Point>) {
        if origin != self.transform_origin() {
            Rc::make_mut(self.rare.get_or_insert_default()).origin = origin;
        }
    }

    /// Returns the filter that changes the picture of the node and everything in
    /// it, or `None` when it shows as it is drawn.
    pub fn filter(&self) -> Option<Filter> {
        self.rare.as_ref()?.filter
    }

    /// Sets what [`PaintProps::filter`] returns.
    pub fn set_filter(&mut self, filter: Option<Filter>) {
        if filter != self.filter() {
            Rc::make_mut(self.rare.get_or_insert_default()).filter = filter;
        }
    }

    /// Returns the filter that changes what lies behind the node, or `None` when
    /// that shows as it is.
    pub fn backdrop_filter(&self) -> Option<Filter> {
        self.rare.as_ref()?.backdrop_filter
    }

    /// Sets what [`PaintProps::backdrop_filter`] returns.
    pub fn set_backdrop_filter(&mut self, filter: Option<Filter>) {
        if filter != self.backdrop_filter() {
            Rc::make_mut(self.rare.get_or_insert_default()).backdrop_filter = filter;
        }
    }

    /// Returns `own`, the stroke a shape has without a style, with the width,
    /// the cap and the join this style sets. What the style leaves unset stays
    /// as it is in `own`.
    ///
    /// A widget passes each line through it that a theme may change.
    ///
    /// ```
    /// use smudge_core::geometry::Color;
    /// use smudge_core::path::{LineCap, Stroke};
    /// use smudge_core::style::PaintProps;
    ///
    /// let mut paint = PaintProps::default();
    /// paint.stroke_width = Some(3.0);
    /// let own = Stroke::new(1.5, Color::BLACK).with_cap(LineCap::Round);
    /// let shown = paint.styled_stroke(own);
    /// assert_eq!((shown.width, shown.cap), (3.0, LineCap::Round));
    /// ```
    pub fn styled_stroke(&self, own: Stroke) -> Stroke {
        Stroke {
            width: self.stroke_width.unwrap_or(own.width),
            cap: self.stroke_cap.unwrap_or(own.cap),
            join: self.stroke_join.unwrap_or(own.join),
            ..own
        }
    }

    /// Returns the shape a stylesheet sets with `mark-path`, or `None` for
    /// the one the widget has of its own. [`PaintProps::styled_mark`] draws it.
    #[doc(hidden)]
    pub fn mark_path(&self) -> Option<&Rc<MarkPath>> {
        self.rare.as_ref()?.mark.as_ref()
    }

    /// Returns the text a stylesheet sets with `content`, or `None` for the
    /// sign the widget has of its own.
    pub fn content(&self) -> Option<&str> {
        self.shared_content().map(|content| &**content)
    }

    /// Returns [`PaintProps::content`] as the nodes of a rule share it.
    pub(crate) fn shared_content(&self) -> Option<&Rc<str>> {
        self.rare.as_ref()?.content.as_ref()
    }

    /// Returns the time a stylesheet gives one round of the widget's repeated
    /// motion with `animation-duration`, or `None` for the time the widget has
    /// of its own.
    ///
    /// Zero asks the widget to rest, without a timer and without frames.
    pub fn animation_duration(&self) -> Option<Duration> {
        self.rare.as_ref()?.animation_duration
    }

    /// Returns the spring a stylesheet fades the node in and out under with
    /// `fade`, or `None` when it sets none.
    #[doc(hidden)]
    pub fn fade(&self) -> Option<Spring> {
        self.rare.as_ref()?.fade
    }

    /// Returns the shadows that the edge of the node casts into it, or `None`
    /// when it has none.
    pub fn inner_shadows(&self) -> Option<&Rc<[Shadow]>> {
        self.rare.as_ref()?.inner_shadows.as_ref()
    }

    /// Sets what [`PaintProps::inner_shadows`] returns. It allocates only for
    /// a shadow.
    pub fn set_inner_shadows(&mut self, layers: Option<Rc<[Shadow]>>) {
        let layers = layers.filter(|layers| !layers.is_empty());
        if layers.as_ref() != self.inner_shadows() {
            Rc::make_mut(self.rare.get_or_insert_default()).inner_shadows = layers;
        }
    }

    pub(crate) fn copy_shadows(&mut self, source: &PaintProps) {
        self.shadows.clone_from(&source.shadows);
        self.set_inner_shadows(source.inner_shadows().cloned());
    }

    /// Returns the spring that `moved` changes under, or `None` when it changes
    /// at once.
    pub(crate) fn transition_of(&self, moved: Moved) -> Option<Spring> {
        match self.springs() {
            Some(springs) => springs[moved as usize],
            None => self.transition,
        }
    }

    /// Returns the spring that the transform changes under, or `None` when it
    /// changes at once. A widget that slides a part of its own, as a switch does
    /// with its thumb, moves that part under it too.
    pub fn transform_transition(&self) -> Option<Spring> {
        self.transition_of(Moved::Transform)
    }

    pub(crate) fn springs(&self) -> Option<&Springs> {
        self.rare.as_ref()?.springs.as_deref()
    }

    /// Gives every property the spring that `springs` has for it.
    pub(crate) fn set_springs(&mut self, springs: Option<Rc<Springs>>) {
        if let Some(springs) = springs.as_deref() {
            self.transition = springs.iter().copied().flatten().next();
        }
        if springs.is_some() || self.springs().is_some() {
            Rc::make_mut(self.rare.get_or_insert_default()).springs = springs;
        }
    }

    pub(crate) fn copy_transition(&mut self, source: &PaintProps) {
        self.transition = source.transition;
        self.set_springs(source.rare.as_ref().and_then(|rare| rare.springs.clone()));
    }

    /// Returns what the pointer looks like over the node when a stylesheet says
    /// so with `cursor`.
    pub(crate) fn cursor(&self) -> Option<crate::window::Cursor> {
        self.rare.as_ref()?.cursor
    }

    /// Returns the transform that a stylesheet sets with `fade-transform`, from
    /// which the node comes while it fades in and to which it goes while it
    /// fades out, or `None` when it sets none.
    #[doc(hidden)]
    pub fn fade_transform(&self) -> Option<Transform> {
        self.rare.as_ref()?.fade_transform
    }

    /// Returns `own`, the shape a mark has without a style, or the shape of
    /// `mark-path` in its place, stretched from its box of 12 by 12 over
    /// `area`.
    ///
    /// The new shape is filled or stroked as `own` is, in the same color,
    /// unless the stylesheet names one of the two. A line in the place of a
    /// filled shape follows the stroke properties, and is 1.5 logical pixels
    /// wide with round ends and corners without them. An `area` whose left and
    /// right sides are swapped mirrors the shape.
    ///
    /// ```
    /// use smudge_core::geometry::{Color, Point, Rect};
    /// use smudge_core::path::{Path, PathPaint};
    /// use smudge_core::style::PaintProps;
    ///
    /// let area = Rect::new(0.0, 0.0, 12.0, 12.0);
    /// let dot = Path::circle(Point { x: 6.0, y: 6.0 }, 4.0);
    /// let own = PathPaint::filled(dot, Color::BLACK);
    /// let shown = PaintProps::default().styled_mark(area, own.clone());
    /// assert_eq!(shown, own);
    /// ```
    pub fn styled_mark(&self, area: Rect, own: PathPaint) -> PathPaint {
        let Some(mark) = self.mark_path() else {
            return own;
        };
        let (width, height) = (area.width() / MARK_BOX, area.height() / MARK_BOX);
        let path = mark.path.mapped(|point| Point {
            x: area.x0 + point.x * width,
            y: area.y0 + point.y * height,
        });
        let filled = mark.filled.unwrap_or(own.fill.is_some());
        let mut shown = PathPaint { path, ..own };
        if filled {
            if let Some(stroke) = shown.stroke.take() {
                shown.fill.get_or_insert(stroke.brush);
            }
        } else if let Some(brush) = shown.fill.take()
            && shown.stroke.is_none()
        {
            shown.stroke = Some(
                self.styled_stroke(
                    Stroke::new(1.5, brush)
                        .with_cap(LineCap::Round)
                        .with_join(LineJoin::Round),
                ),
            );
        }
        shown
    }
}

/// How wide and how high the box of a `mark-path` is, in its own units.
const MARK_BOX: f32 = 12.0;

/// The shape a stylesheet sets with `mark-path`, which every node with the
/// same declaration shares. [`PaintProps::styled_mark`] draws it.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq)]
pub struct MarkPath {
    /// The path in a box of 12 by 12.
    pub(crate) path: Path,
    /// Whether the shape is filled or stroked, or `None` to follow the shape
    /// it replaces.
    pub(crate) filled: Option<bool>,
}

/// The properties that hardly any node has.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Rare {
    pub(crate) mark: Option<Rc<MarkPath>>,
    pub(crate) content: Option<Rc<str>>,
    pub(crate) animation_duration: Option<Duration>,
    pub(crate) fade: Option<Spring>,
    /// Where a fade in comes from and a fade out goes to.
    pub(crate) fade_transform: Option<Transform>,
    pub(crate) cursor: Option<crate::window::Cursor>,
    pub(crate) inner_shadows: Option<Rc<[Shadow]>>,
    pub(crate) letter_spacing: Option<Length>,
    /// The springs of the single properties, while they differ.
    pub(crate) springs: Option<Rc<Springs>>,
    /// The colors of single sides of the border.
    pub(crate) border_sides: Option<Edges<Option<ColorValue>>>,
    /// The gradients in the place of the colors, by their [`GradientSlot`].
    pub(crate) gradients: [Option<Rc<BoxGradient>>; 3],
    pub(crate) transform: Option<Transform>,
    /// The point that the transform leaves in place, as shares of the box.
    pub(crate) origin: Option<Point>,
    pub(crate) filter: Option<Filter>,
    pub(crate) backdrop_filter: Option<Filter>,
}

/// What moves under a transition.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Moved {
    Background,
    Border,
    Text,
    Radius,
    Opacity,
    Transform,
    Filter,
    Backdrop,
}

impl Moved {
    /// Every one with the property that sets it, in the order of [`Springs`].
    pub(crate) const ALL: [(&str, Moved); 8] = [
        ("background-color", Moved::Background),
        ("border-color", Moved::Border),
        ("color", Moved::Text),
        ("border-radius", Moved::Radius),
        ("opacity", Moved::Opacity),
        ("transform", Moved::Transform),
        ("filter", Moved::Filter),
        ("backdrop-filter", Moved::Backdrop),
    ];
}

/// The spring of each of [`Moved::ALL`], or `None` for what changes at once.
pub(crate) type Springs = [Option<Spring>; Moved::ALL.len()];

/// What a gradient of a style paints.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum GradientSlot {
    Background,
    Border,
    Text,
}

/// The opacity a node's subtree draws at for the prop `opacity`: clamped to
/// the range from 0.0 to 1.0, with a value that is not a number drawing as
/// usual.
pub(crate) fn shown_opacity(opacity: f32) -> f32 {
    if opacity.is_nan() {
        1.0
    } else {
        opacity.clamp(0.0, 1.0)
    }
}

impl Default for PaintProps {
    fn default() -> PaintProps {
        PaintProps {
            shadows: None,
            background: None,
            border_color: None,
            border_dash: None,
            stroke_cap: None,
            stroke_join: None,
            stroke_width: None,
            rare: None,
            corner_radius: CornerValues::default(),
            underline: false,
            strikethrough: false,
            opacity: 1.0,
            transition: None,
        }
    }
}

/// One named or generic family in a fallback list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontFamily {
    /// A specific family identified by its name.
    Named(Rc<str>),
    /// A serif face.
    Serif,
    /// A sans serif face.
    SansSerif,
    /// A fixed-width face.
    Monospace,
    /// The platform's user interface family.
    SystemUi,
}

impl FontFamily {
    /// Requests a family by name, even if its spelling is a generic name.
    pub fn named(name: &str) -> Self {
        Self::Named(name.into())
    }
}

/// The requested families in order of preference. An empty list restores
/// the text renderer's default family rather than inheriting a family.
pub type FontFamilies = Rc<[FontFamily]>;

impl From<FontFamily> for FontFamilies {
    fn from(family: FontFamily) -> Self {
        Rc::from([family])
    }
}

/// Inherited text properties. A missing value takes the parent's computed
/// value. A root with no parent starts from the core stylesheet.
///
/// Start from the default and set the fields that differ, as with
/// [`PaintProps`].
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct TextProps {
    /// Text color, resolved against this node's theme.
    pub color: Option<ColorValue>,
    /// The requested families in fallback order.
    pub family: Option<FontFamilies>,
    /// The font size in logical pixels, or a multiplier for [`Style::font_size_in_em`].
    pub size: Option<f32>,
    /// The requested weight, with 400 meaning regular.
    pub weight: Option<u16>,
    /// Whether to request an italic face.
    pub italic: Option<bool>,
    /// The line height as a multiple of the font size.
    pub line_height: Option<f32>,
    /// Where lines sit in a box wider than they are.
    pub align: Option<TextAlign>,
}

impl Style {
    pub(crate) fn set_size(&mut self, size: Length) {
        self.font_size_in_em = matches!(size, Length::Em(_));
        self.text.size = match size {
            Length::Px(value) | Length::Em(value) => Some(value),
            Length::Percent(_) | Length::Auto | Length::Lh(_) => None,
        };
    }

    /// Returns the space after each letter: logical pixels, or [`Length::Em`]
    /// for a share of this node's font size. Other lengths add none.
    pub(crate) fn letter_spacing(&self) -> Option<Length> {
        self.paint.rare.as_ref()?.letter_spacing
    }

    pub(crate) fn set_letter_spacing(&mut self, space: Option<Length>) {
        if space != self.letter_spacing() {
            Rc::make_mut(self.paint.rare.get_or_insert_default()).letter_spacing = space;
        }
    }

    pub(crate) fn computed_size(&self, parent: f32) -> f32 {
        let Some(size) = self.text.size else {
            return parent;
        };
        let size = if self.font_size_in_em {
            size * parent
        } else {
            size
        };
        bounded_or(size, parent).max(0.0)
    }

    pub(crate) fn compute_text(
        &self,
        parent: &ComputedText,
        font: FontSize,
        theme: &Theme,
    ) -> ComputedText {
        let size = font.scaled(self);
        ComputedText {
            color: self
                .text
                .color
                .map_or(parent.color, |color| color.provisional(theme)),
            family: self
                .text
                .family
                .as_ref()
                .or(parent.family.as_ref())
                .filter(|families| !families.is_empty())
                .cloned(),
            size,
            weight: self.text.weight.unwrap_or(parent.weight),
            italic: self.text.italic.unwrap_or(parent.italic),
            line_height: bounded_or(
                self.text.line_height.unwrap_or(parent.line_height),
                parent.line_height,
            )
            .max(0.0),
            letter_spacing: match self.letter_spacing() {
                None => parent.letter_spacing,
                Some(Length::Px(space)) => bounded_or(space, 0.0),
                Some(Length::Em(share)) => bounded_or(share * size, 0.0),
                Some(_) => 0.0,
            },
            align: self.text.align.unwrap_or(parent.align),
        }
    }
}

/// What a node's font size comes from: the size its parent's style names, and
/// how large the person wants text to be.
///
/// The authored size is what descendants inherit and multiply, because a scale
/// that is not one factor must apply once, to the size a text ends up with.
#[derive(Copy, Clone, Debug)]
pub(crate) struct FontSize {
    /// The size the parent's style names, before the scale.
    pub(crate) parent: f32,
    /// How large the person wants text to be.
    pub(crate) scale: TextScale,
}

impl FontSize {
    /// The size a node with no parent starts from.
    pub(crate) const INITIAL: f32 = 14.0;

    /// The size `style` names.
    pub(crate) fn authored(self, style: &Style) -> f32 {
        style.computed_size(self.parent)
    }

    /// The size a node of `style` shows its text at.
    pub(crate) fn scaled(self, style: &Style) -> f32 {
        self.scale.scaled(self.authored(style), TextRole::Body)
    }
}

/// The text a widget measures and paints, after inheritance, theme lookup
/// and any color transition. A family of `None` selects the text renderer's
/// build-dependent default.
#[derive(Clone, Debug, PartialEq)]
pub struct ComputedText {
    /// The color of the glyphs in this frame.
    pub color: Color,
    /// The list of requested families, if any.
    pub family: Option<FontFamilies>,
    /// The font size in logical pixels.
    pub size: f32,
    /// The numeric weight used for face matching.
    pub weight: u16,
    /// Whether to request an italic face.
    pub italic: bool,
    /// The line height as a multiple of the font size.
    pub line_height: f32,
    /// The space added after each letter, in logical pixels. A negative one
    /// draws the letters closer together.
    pub letter_spacing: f32,
    /// Where lines sit in a box wider than they are.
    pub align: TextAlign,
}

impl ComputedText {
    pub(crate) fn initial(theme: &Theme) -> Self {
        Self {
            color: theme.lookup_color(ColorToken::TEXT, false),
            family: None,
            size: FontSize::INITIAL,
            weight: 400,
            italic: false,
            line_height: 1.3,
            letter_spacing: 0.0,
            align: TextAlign::Start,
        }
    }

    /// Whether shaping and line breaking can reuse their metrics.
    pub fn same_metrics(&self, other: &Self) -> bool {
        self.size == other.size
            && self.weight == other.weight
            && self.italic == other.italic
            && self.line_height == other.line_height
            && self.letter_spacing == other.letter_spacing
            && self.family == other.family
    }
}

impl Default for ComputedText {
    fn default() -> Self {
        Self::initial(&Theme::light())
    }
}

/// The complete style of one node.
///
/// Start from the default and set the fields that differ:
///
/// ```
/// use smudge_core::style::{Length, Style};
///
/// let mut style = Style::default();
/// style.layout.width = Length::Px(120.0);
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Style {
    /// Properties that take part in layout.
    pub layout: LayoutProps,
    /// Properties that only affect painting.
    pub paint: PaintProps,
    /// Text properties this node can pass on to its descendants.
    pub text: TextProps,
    /// Whether the authored [`TextProps::size`] is relative to the inherited font size.
    pub font_size_in_em: bool,
}

/// The largest magnitude, in logical pixels or as a percentage or a factor,
/// that layout gives a length or a number of a node's layout.
///
/// It is far beyond any window, and small enough that the sums the layout
/// engine forms from such values stay finite. Products across nested
/// percentages can still grow past it, which is why layout also holds the
/// position and size it gives each node within it.
pub(crate) const LAYOUT_LIMIT: f32 = 1.0e9;

/// Returns `value` held within [`LAYOUT_LIMIT`] either way, or `None` when it
/// is not a number.
fn bounded(value: f32) -> Option<f32> {
    (!value.is_nan()).then(|| value.clamp(-LAYOUT_LIMIT, LAYOUT_LIMIT))
}

/// Returns `value` as [`bounded`] holds it, or `default` when it is not a
/// number.
pub(crate) fn bounded_or(value: f32, default: f32) -> f32 {
    bounded(value).unwrap_or(default)
}

/// Converts a length to a size, which accepts a percentage, a length or `auto`.
/// A value that is not a number becomes `auto`.
fn to_dimension(length: Length) -> taffy::Dimension {
    match length {
        Length::Px(value) => {
            bounded(value).map_or(taffy::Dimension::auto(), taffy::Dimension::length)
        }
        Length::Percent(percent) => bounded(percent).map_or(taffy::Dimension::auto(), |percent| {
            taffy::Dimension::percent(percent / 100.0)
        }),
        Length::Auto | Length::Em(_) | Length::Lh(_) => taffy::Dimension::auto(),
    }
}

/// Converts a length to a spacing value, which accepts a percentage or a
/// length but not `auto`. An automatic length, or a value that is not a
/// number, becomes zero.
fn to_length_percentage(length: Length) -> taffy::LengthPercentage {
    match length {
        Length::Px(value) => taffy::LengthPercentage::length(bounded_or(value, 0.0)),
        Length::Percent(percent) => {
            taffy::LengthPercentage::percent(bounded_or(percent, 0.0) / 100.0)
        }
        Length::Auto | Length::Em(_) | Length::Lh(_) => taffy::LengthPercentage::length(0.0),
    }
}

/// Converts a length to a spacing value that also accepts `auto`. A value
/// that is not a number becomes `auto`.
fn to_length_percentage_auto(length: Length) -> taffy::LengthPercentageAuto {
    match length {
        Length::Px(value) => bounded(value).map_or(
            taffy::LengthPercentageAuto::auto(),
            taffy::LengthPercentageAuto::length,
        ),
        Length::Percent(percent) => bounded(percent)
            .map_or(taffy::LengthPercentageAuto::auto(), |percent| {
                taffy::LengthPercentageAuto::percent(percent / 100.0)
            }),
        Length::Auto | Length::Em(_) | Length::Lh(_) => taffy::LengthPercentageAuto::auto(),
    }
}

/// Converts a length to a margin, which also accepts `auto`. A value that is
/// not a number becomes zero, the margin's default, since an automatic
/// margin takes up free space.
fn to_margin(length: Length) -> taffy::LengthPercentageAuto {
    match length {
        Length::Px(value) => taffy::LengthPercentageAuto::length(bounded_or(value, 0.0)),
        Length::Percent(percent) => {
            taffy::LengthPercentageAuto::percent(bounded_or(percent, 0.0) / 100.0)
        }
        Length::Auto | Length::Em(_) | Length::Lh(_) => taffy::LengthPercentageAuto::auto(),
    }
}

/// Converts four edge values of one length type to the layout engine's edge
/// struct.
fn to_taffy_edges<T: Copy, U>(edges: Edges<T>, convert: impl Fn(T) -> U) -> taffy::Rect<U> {
    taffy::Rect {
        left: convert(edges.left),
        right: convert(edges.right),
        top: convert(edges.top),
        bottom: convert(edges.bottom),
    }
}

/// Converts one track to the sizing function the engine's template holds,
/// which pairs the smallest size the track accepts with the largest it asks
/// for, holding every number within a billion either way.
#[cfg(feature = "grid")]
fn to_taffy_track(track: &Track) -> taffy::TrackSizingFunction {
    match track {
        Track::MinMax(min, max) => taffy::MinMax {
            min: to_taffy_min(min),
            max: to_taffy_max(max),
        },
        Track::Px(value) => taffy::MinMax {
            min: taffy::MinTrackSizingFunction::length(bounded_or(*value, 0.0)),
            max: taffy::MaxTrackSizingFunction::length(bounded_or(*value, 0.0)),
        },
        // A share of the leftover space is only a maximum, so an `fr` on its
        // own accepts the space the content needs at least.
        Track::Fr(value) => taffy::MinMax {
            min: taffy::MinTrackSizingFunction::auto(),
            max: taffy::MaxTrackSizingFunction::fr(bounded_or(*value, 0.0)),
        },
        Track::Auto => taffy::MinMax {
            min: taffy::MinTrackSizingFunction::auto(),
            max: taffy::MaxTrackSizingFunction::auto(),
        },
        Track::MinContent => taffy::MinMax {
            min: taffy::MinTrackSizingFunction::min_content(),
            max: taffy::MaxTrackSizingFunction::min_content(),
        },
        Track::MaxContent => taffy::MinMax {
            min: taffy::MinTrackSizingFunction::max_content(),
            max: taffy::MaxTrackSizingFunction::max_content(),
        },
    }
}

/// Converts one sizing function to the smallest size a track accepts. A
/// fraction is only ever a maximum, so one here accepts whatever the
/// content needs.
#[cfg(feature = "grid")]
fn to_taffy_min(track: &TrackSize) -> taffy::MinTrackSizingFunction {
    match track {
        TrackSize::Px(value) => taffy::MinTrackSizingFunction::length(bounded_or(*value, 0.0)),
        TrackSize::Fr(_) | TrackSize::Auto => taffy::MinTrackSizingFunction::auto(),
        TrackSize::MinContent => taffy::MinTrackSizingFunction::min_content(),
        TrackSize::MaxContent => taffy::MinTrackSizingFunction::max_content(),
    }
}

/// Converts one sizing function to the largest size a track asks for.
#[cfg(feature = "grid")]
fn to_taffy_max(track: &TrackSize) -> taffy::MaxTrackSizingFunction {
    match track {
        TrackSize::Px(value) => taffy::MaxTrackSizingFunction::length(bounded_or(*value, 0.0)),
        TrackSize::Fr(value) => taffy::MaxTrackSizingFunction::fr(bounded_or(*value, 0.0)),
        TrackSize::Auto => taffy::MaxTrackSizingFunction::auto(),
        TrackSize::MinContent => taffy::MaxTrackSizingFunction::min_content(),
        TrackSize::MaxContent => taffy::MaxTrackSizingFunction::max_content(),
    }
}

#[cfg(test)]
#[path = "style_tests.rs"]
mod tests;
