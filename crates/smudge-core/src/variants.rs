//! Style variants: patches the base style takes on while a node is hovered,
//! held over by a drop, keyboard focused, pressed, invalid or disabled.
//!
//! Every node carries one complete base [`Style`]. An
//! element can declare a patch per interaction state, and the tree keeps the
//! base style and the resolved style apart: builders and bindings write the
//! base style, and layout and paint read the resolved style, which the tree
//! recomputes whenever the base style or the interaction bits change.
//!
//! The patches apply in one fixed order: base, then hovered, then drop,
//! then invalid, then focused, then pressed, then disabled, so an invalid
//! field keeps its error look while it is hovered, a focus ring still shows
//! on it for a keyboard user, and a disabled one looks disabled whatever it
//! holds. A
//! patch overrides exactly the fields its setters wrote, so a hovered
//! background leaves the base width alone. The focused state applies only
//! while the focus last moved by keyboard navigation, so a focus ring
//! follows Tab and not a mouse click.
//!
//! A patch holds static values only. There are no reactive values inside a
//! patch, and the setters of [`PatchBuilder`] take plain values, so a closure
//! over signals cannot be written into one. A value that changes with state
//! belongs in a binding on the base style, which the patches then override
//! while their state is active.
//!
//! ```
//! use smudge_core::geometry::Color;
//! use smudge_core::style::px;
//! use smudge_core::widget::panel;
//!
//! let button = panel()
//!     .width(px(80.0))
//!     .height(px(24.0))
//!     .background(Color::rgb(60, 60, 60))
//!     .hover(|p| p.background(Color::rgb(90, 90, 90)))
//!     .pressed(|p| p.background(Color::rgb(40, 40, 40)))
//!     .disabled_style(|p| p.background(Color::rgb(30, 30, 30)));
//! ```

use std::rc::Rc;

use crate::animation::Spring;
use crate::brush::BoxGradient;
use crate::geometry::{Point, Size};
use crate::path::{Dash, LineCap, LineJoin};
use crate::style::{
    Align, Direction, Display, EdgeValues, Edges, FontFamilies, GradientSlot, Justify, Length,
    Overflow, Position, PropSet, Shadow, Style, StyleField, TextAlign, Track,
};
use crate::theme::{ColorValue, CornerValues, LengthValue, RadiusValue, Spacing};

use crate::filter::Filter;
use crate::transform::Transform;
use crate::tree::interaction::Interaction;

/// One recorded setter of a style patch.
type Setter = Rc<dyn Fn(&mut Style)>;

/// A patch of static style values, applied over the base style while one
/// interaction state is active.
///
/// Build one with [`PatchBuilder`], which the variant methods of
/// [`Element`](crate::element::Element) run for you. The patch overrides the
/// fields its setters wrote and leaves every other field of the base style
/// alone.
pub struct StylePatch {
    /// The setters, run in the order they were recorded.
    setters: Vec<Setter>,
    fields: PropSet,
    has_spring: bool,
}

impl StylePatch {
    /// Returns the style fields this patch sets.
    pub(crate) fn fields(&self) -> PropSet {
        self.fields
    }

    /// Applies every setter of the patch to `style`, in the order they were
    /// recorded.
    pub(crate) fn apply(&self, style: &mut Style) {
        for setter in &self.setters {
            setter(style);
        }
    }
}

/// Builds a [`StylePatch`] with the same setters the element builders have,
/// for static values only.
///
/// A variant method such as [`hover`](crate::element::Element::hover) hands a
/// fresh builder to the closure the caller passes and takes the builder back
/// when the closure returns it, so a patch reads as a chain:
/// `|p| p.background(color).border(1.0)`.
#[derive(Default)]
pub struct PatchBuilder {
    /// The setters, in the order they were recorded.
    setters: Vec<Setter>,
    fields: PropSet,
    has_spring: bool,
}

impl PatchBuilder {
    /// Records a setter and marks its style field.
    fn push(mut self, field: StyleField, set: impl Fn(&mut Style) + 'static) -> Self {
        self.fields.insert(field);
        self.setters.push(Rc::new(set));
        self
    }

    /// Sets the width. This takes part in layout.
    pub fn width(self, width: Length) -> Self {
        self.push(StyleField::Width, move |style| style.layout.width = width)
    }

    /// Sets the height. This takes part in layout.
    pub fn height(self, height: Length) -> Self {
        self.push(StyleField::Height, move |style| {
            style.layout.height = height
        })
    }

    /// Sets the width and the height, in logical pixels. This takes part in
    /// layout.
    pub fn size(mut self, size: Size) -> Self {
        self.fields.insert(StyleField::Height);
        self.push(StyleField::Width, move |style| {
            style.layout.width = Length::px(size.width);
            style.layout.height = Length::px(size.height);
        })
    }

    /// Sets the lower bound of the width. This takes part in layout.
    pub fn min_width(self, width: Length) -> Self {
        self.push(StyleField::MinWidth, move |style| {
            style.layout.min_width = width
        })
    }

    /// Sets the lower bound of the height. This takes part in layout.
    pub fn min_height(self, height: Length) -> Self {
        self.push(StyleField::MinHeight, move |style| {
            style.layout.min_height = height
        })
    }

    /// Sets the upper bound of the width. This takes part in layout.
    pub fn max_width(self, width: Length) -> Self {
        self.push(StyleField::MaxWidth, move |style| {
            style.layout.max_width = width
        })
    }

    /// Sets the upper bound of the height. This takes part in layout.
    pub fn max_height(self, height: Length) -> Self {
        self.push(StyleField::MaxHeight, move |style| {
            style.layout.max_height = height
        })
    }

    /// Sets the same padding on all four sides from a length or a theme token.
    pub fn padding(self, padding: impl Into<LengthValue>) -> Self {
        let padding = padding.into();
        self.push(StyleField::Padding, move |style| {
            style.layout.padding = Edges::all(padding).into()
        })
    }

    /// Sets the horizontal padding from `width` and the vertical padding from
    /// `height`. Each axis can have a length or a theme token.
    pub fn padding_xy(self, padding: impl Into<Spacing>) -> Self {
        let padding = padding.into();
        self.push(StyleField::Padding, move |style| {
            style.layout.padding = Edges::xy(padding.width, padding.height).into();
        })
    }

    /// Sets the same margin on all four sides from a length or a theme token.
    pub fn margin(self, margin: impl Into<LengthValue>) -> Self {
        let margin = margin.into();
        self.push(StyleField::Margin, move |style| {
            style.layout.margin = Edges::all(margin).into()
        })
    }

    /// Sets physical or logical per-side padding in logical pixels.
    pub fn padding_edges(self, padding: impl Into<EdgeValues<f32>>) -> Self {
        let padding = padding.into().map(|value| Length::px(value).into());
        self.push(StyleField::Padding, move |style| {
            style.layout.padding = padding
        })
    }

    /// Sets physical or logical per-side margins in logical pixels.
    pub fn margin_edges(self, margin: impl Into<EdgeValues<f32>>) -> Self {
        let margin = margin.into().map(|value| Length::px(value).into());
        self.push(StyleField::Margin, move |style| {
            style.layout.margin = margin
        })
    }

    /// Sets the space between adjacent children using lengths or theme tokens.
    pub fn gap(self, gap: impl Into<Spacing>) -> Self {
        let gap = gap.into();
        self.push(StyleField::Gap, move |style| style.layout.gap = gap)
    }

    /// Sets the main axis of the children's layout. This takes part in layout.
    pub fn direction(self, direction: Direction) -> Self {
        self.push(StyleField::Direction, move |style| {
            style.layout.direction = direction
        })
    }

    /// Lays the children out in writing order. This takes part in layout.
    pub fn row(self) -> Self {
        self.push(StyleField::Direction, |style| {
            style.layout.direction = Direction::Row
        })
    }

    /// Lays the children out top to bottom. This takes part in layout.
    pub fn column(self) -> Self {
        self.push(StyleField::Direction, |style| {
            style.layout.direction = Direction::Column
        })
    }

    /// Lets children that do not fit move to a new line instead of shrinking.
    /// This takes part in layout.
    pub fn wrap(self, wrap: bool) -> Self {
        self.push(StyleField::Wrap, move |style| style.layout.wrap = wrap)
    }

    /// Sets the share of the leftover space on the main axis this node takes.
    /// This takes part in layout.
    pub fn grow(self, grow: f32) -> Self {
        self.push(StyleField::Grow, move |style| style.layout.grow = grow)
    }

    /// Sets how readily this node gives up space when its siblings overflow.
    /// This takes part in layout.
    pub fn shrink(self, shrink: f32) -> Self {
        self.push(StyleField::Shrink, move |style| {
            style.layout.shrink = shrink
        })
    }

    /// Sets the main axis size the node starts from before growing or
    /// shrinking. This takes part in layout.
    pub fn basis(self, basis: Length) -> Self {
        self.push(StyleField::Basis, move |style| style.layout.basis = basis)
    }

    /// Sets how the children line up across the main axis. This takes part in
    /// layout.
    pub fn align_items(self, align: Align) -> Self {
        self.push(StyleField::AlignItems, move |style| {
            style.layout.align_items = Some(align)
        })
    }

    /// Sets how this node lines up across the cross axis of its parent,
    /// overriding the parent's alignment for this node alone. This takes part
    /// in layout.
    pub fn align_self(self, align: Align) -> Self {
        self.push(StyleField::AlignSelf, move |style| {
            style.layout.align_self = Some(align)
        })
    }

    /// Sets how the children are spread along the main axis. This takes part
    /// in layout.
    pub fn justify_content(self, justify: Justify) -> Self {
        self.push(StyleField::JustifyContent, move |style| {
            style.layout.justify_content = Some(justify)
        })
    }

    /// Chooses which layout algorithm arranges the children.
    pub fn display(self, display: Display) -> Self {
        self.push(StyleField::Display, move |style| {
            style.layout.display = display
        })
    }

    /// Names the column tracks of a grid.
    pub fn grid_columns(self, tracks: Vec<Track>) -> Self {
        self.push(StyleField::GridColumns, move |style| {
            style.layout.grid_columns.clone_from(&tracks);
        })
    }

    /// Names the row tracks of a grid.
    pub fn grid_rows(self, tracks: Vec<Track>) -> Self {
        self.push(StyleField::GridRows, move |style| {
            style.layout.grid_rows.clone_from(&tracks);
        })
    }

    /// Lets this grid child span multiple columns. Zero is treated as one.
    pub fn column_span(self, span: u16) -> Self {
        self.push(StyleField::ColumnSpan, move |style| {
            style.layout.column_span = span
        })
    }

    /// Lets this grid child span multiple rows. Zero is treated as one.
    pub fn row_span(self, span: u16) -> Self {
        self.push(StyleField::RowSpan, move |style| {
            style.layout.row_span = span
        })
    }

    /// Takes the node out of normal flow, so its insets place it against its
    /// containing block. This takes part in layout.
    pub fn absolute(self) -> Self {
        self.push(StyleField::Position, |style| {
            style.layout.position = Position::Absolute
        })
    }

    /// Sets the offsets from the containing block's edges. This takes part in
    /// layout.
    pub fn inset(self, inset: impl Into<EdgeValues<Length>>) -> Self {
        let inset = inset.into();
        self.push(StyleField::Inset, move |style| style.layout.inset = inset)
    }

    /// Sets the border width, the same on all four sides. This takes part in
    /// layout, because the border takes space away from the content.
    pub fn border(self, width: f32) -> Self {
        self.push(StyleField::BorderWidth, move |style| {
            style.layout.border_width = Edges::all(width).into()
        })
    }

    /// Sets a physical or logical border thickness for each side.
    pub fn border_edges(self, widths: impl Into<EdgeValues<f32>>) -> Self {
        let widths = widths.into();
        self.push(StyleField::BorderWidth, move |style| {
            style.layout.border_width = widths
        })
    }

    /// Clips the children to the node's bounds. This takes part in layout.
    pub fn clip(self, clip: bool) -> Self {
        self.overflow(if clip {
            Overflow::Clip
        } else {
            Overflow::Visible
        })
    }

    /// Sets what happens to children that do not fit inside the node.
    pub fn overflow(self, overflow: Overflow) -> Self {
        self.push(StyleField::Overflow, move |style| {
            style.layout.overflow = overflow;
        })
    }

    /// Hides the node and its subtree, or shows them again. This takes part
    /// in layout.
    pub fn hidden(self, hidden: bool) -> Self {
        self.push(StyleField::Hidden, move |style| {
            style.layout.hidden = hidden
        })
    }

    /// Sets the outer shadow layers in paint order. An empty slice removes
    /// the shadows.
    pub fn shadows(self, layers: Rc<[Shadow]>) -> Self {
        let layers = (!layers.is_empty()).then_some(layers);
        self.push(StyleField::Shadows, move |style| {
            style.paint.shadows.clone_from(&layers);
        })
    }

    /// Sets the shadows that the edge casts into the node, in paint order. An
    /// empty slice removes them.
    pub fn inner_shadows(self, layers: Rc<[Shadow]>) -> Self {
        self.push(StyleField::Shadows, move |style| {
            style.paint.set_inner_shadows(Some(layers.clone()));
        })
    }

    /// Sets the fill painted behind the node.
    ///
    /// The color can be a [`Color`](crate::geometry::Color) or a
    /// [`ColorToken`](crate::theme::ColorToken). A token resolves against the
    /// theme that is current when the node paints.
    pub fn background(self, color: impl Into<ColorValue>) -> Self {
        let color = color.into();
        self.push(StyleField::Background, move |style| {
            style.paint.background = Some(color);
            style.paint.set_gradient(GradientSlot::Background, None);
        })
    }

    /// Fills the node with a gradient in the place of a color.
    pub fn background_gradient(self, gradient: BoxGradient) -> Self {
        let gradient = Rc::new(gradient);
        self.push(StyleField::Background, move |style| {
            style.paint.background = Some(gradient.stand_in());
            style
                .paint
                .set_gradient(GradientSlot::Background, Some(gradient.clone()));
        })
    }

    /// Sets the color of the border whose width [`PatchBuilder::border`]
    /// sets.
    ///
    /// The color can be a [`Color`](crate::geometry::Color) or a
    /// [`ColorToken`](crate::theme::ColorToken). A token resolves against the
    /// theme that is current when the node paints.
    pub fn border_color(self, color: impl Into<ColorValue>) -> Self {
        let color = color.into();
        self.push(StyleField::BorderColor, move |style| {
            style.paint.border_color = Some(color);
            style.paint.set_gradient(GradientSlot::Border, None);
            style.paint.set_border_side_colors(None);
        })
    }

    /// Paints the border with a gradient in the place of a color.
    pub fn border_gradient(self, gradient: BoxGradient) -> Self {
        let gradient = Rc::new(gradient);
        self.push(StyleField::BorderColor, move |style| {
            style.paint.border_color = Some(gradient.stand_in());
            style
                .paint
                .set_gradient(GradientSlot::Border, Some(gradient.clone()));
            style.paint.set_border_side_colors(None);
        })
    }

    /// Sets the border's dash pattern. Pass `None` for a solid border.
    pub fn border_dash(self, dash: impl Into<Option<Dash>>) -> Self {
        let dash = dash.into().map(Rc::new);
        self.push(StyleField::BorderDash, move |style| {
            style.paint.border_dash.clone_from(&dash);
        })
    }

    /// Sets how the lines the widget draws end, for a widget that follows the
    /// stroke of its style.
    pub fn stroke_cap(self, cap: LineCap) -> Self {
        self.push(StyleField::StrokeCap, move |style| {
            style.paint.stroke_cap = Some(cap)
        })
    }

    /// Sets how the lines the widget draws turn a corner, for a widget that
    /// follows the stroke of its style.
    pub fn stroke_join(self, join: LineJoin) -> Self {
        self.push(StyleField::StrokeJoin, move |style| {
            style.paint.stroke_join = Some(join)
        })
    }

    /// Sets how wide the lines the widget draws are, in logical pixels, for a
    /// widget that follows the stroke of its style.
    pub fn stroke_width(self, width: f32) -> Self {
        self.push(StyleField::StrokeWidth, move |style| {
            style.paint.stroke_width = Some(width)
        })
    }

    /// Sets the text color for this node and its inheriting descendants.
    pub fn text_color(self, color: impl Into<ColorValue>) -> Self {
        let color = color.into();
        self.push(StyleField::TextColor, move |style| {
            style.text.color = Some(color);
            style.paint.set_gradient(GradientSlot::Text, None);
        })
    }

    /// Paints the text of this node, and not that of its descendants, with a
    /// gradient in the place of a color.
    pub fn text_gradient(self, gradient: BoxGradient) -> Self {
        let gradient = Rc::new(gradient);
        self.push(StyleField::TextColor, move |style| {
            style.text.color = Some(gradient.stand_in());
            style
                .paint
                .set_gradient(GradientSlot::Text, Some(gradient.clone()));
        })
    }

    /// Sets a family or an ordered list of fallback families to inherit.
    pub fn font_family(self, family: impl Into<FontFamilies>) -> Self {
        let family = family.into();
        self.push(StyleField::FontFamily, move |style| {
            style.text.family = Some(family.clone())
        })
    }

    /// Sets the font size in logical pixels or a multiple of the inherited
    /// size in `em`. Other units besides `px` and `em` inherit unchanged.
    pub fn font_size(self, size: impl Into<Length>) -> Self {
        let size = size.into();
        self.push(StyleField::FontSize, move |style| style.set_size(size))
    }

    /// Sets the inherited font weight. Regular is 400 and bold is 700.
    pub fn font_weight(self, weight: u16) -> Self {
        self.push(StyleField::FontWeight, move |style| {
            style.text.weight = Some(weight)
        })
    }

    /// Sets whether this node and its inheriting descendants use italic text.
    pub fn italic(self, italic: bool) -> Self {
        self.push(StyleField::Italic, move |style| {
            style.text.italic = Some(italic)
        })
    }

    /// Sets the inherited line height as a multiple of the font size.
    pub fn line_height(self, height: f32) -> Self {
        self.push(StyleField::LineHeight, move |style| {
            style.text.line_height = Some(height)
        })
    }

    /// Sets the inherited space added after each letter.
    pub fn letter_spacing(self, space: Length) -> Self {
        self.push(StyleField::LetterSpacing, move |style| {
            style.set_letter_spacing(Some(space))
        })
    }

    /// Sets where the lines of the text sit in a box wider than they are.
    pub fn text_align(self, align: TextAlign) -> Self {
        self.push(StyleField::TextAlign, move |style| {
            style.text.align = Some(align)
        })
    }

    /// Sets the corner radius of the background and the border, the same on
    /// all four corners.
    ///
    /// The radius can be an [`f32`] or a
    /// [`RadiusToken`](crate::theme::RadiusToken). A token resolves against
    /// the theme that is current when the node paints.
    pub fn corner_radius(self, radius: impl Into<RadiusValue>) -> Self {
        let radius = radius.into();
        self.push(StyleField::CornerRadius, move |style| {
            style.paint.corner_radius = CornerValues::all(radius)
        })
    }

    /// Sets each radius with physical or logical corner names.
    pub fn corner_radii(self, radii: impl Into<CornerValues>) -> Self {
        let radii = radii.into();
        self.push(StyleField::CornerRadius, move |style| {
            style.paint.corner_radius = radii
        })
    }

    /// Sets how opaque the node and everything under it draw, from 0.0 to
    /// 1.0.
    pub fn opacity(self, opacity: f32) -> Self {
        self.push(StyleField::Opacity, move |style| {
            style.paint.opacity = opacity
        })
    }

    /// Rotates, scales, skews or moves the node, as
    /// [`Element::transform`](crate::element::Element::transform) does.
    pub fn transform(self, transform: Transform) -> Self {
        self.push(StyleField::Transform, move |style| {
            style.paint.set_transform(Some(transform))
        })
    }

    /// Sets the point that the transform leaves in place, in percent of the
    /// node's width and height, as
    /// [`Element::transform_origin`](crate::element::Element::transform_origin)
    /// does.
    pub fn transform_origin(self, (x, y): (f32, f32)) -> Self {
        self.push(StyleField::TransformOrigin, move |style| {
            style.paint.set_transform_origin(Some(Point {
                x: x / 100.0,
                y: y / 100.0,
            }))
        })
    }

    /// Blurs the node or changes its colors, as
    /// [`Element::filter`](crate::element::Element::filter) does.
    pub fn filter(self, filter: Filter) -> Self {
        self.push(StyleField::Filter, move |style| {
            style.paint.set_filter(Some(filter))
        })
    }

    /// Blurs what lies behind the node or changes its colors, as
    /// [`Element::backdrop_filter`](crate::element::Element::backdrop_filter)
    /// does.
    pub fn backdrop_filter(self, filter: Filter) -> Self {
        self.push(StyleField::BackdropFilter, move |style| {
            style.paint.set_backdrop_filter(Some(filter))
        })
    }

    /// Sets whether the node's text draws an underline.
    pub fn underline(self, underline: bool) -> Self {
        self.push(StyleField::TextLines, move |style| {
            style.paint.underline = underline
        })
    }

    /// Sets whether a line runs through the node's text.
    pub fn strikethrough(self, strikethrough: bool) -> Self {
        self.push(StyleField::TextLines, move |style| {
            style.paint.strikethrough = strikethrough
        })
    }

    /// Sets the spring for appearance changes. Pass `None` to disable the
    /// transition while this patch applies.
    pub fn transition(mut self, spring: impl Into<Option<Spring>>) -> Self {
        let spring = spring.into();
        self.has_spring = spring.is_some();
        self.push(StyleField::Transition, move |style| {
            style.paint.set_springs(None);
            style.paint.transition = spring;
        })
    }

    /// Consumes the builder into the patch it recorded.
    pub(crate) fn patch(self) -> StylePatch {
        StylePatch {
            setters: self.setters,
            fields: self.fields,
            has_spring: self.has_spring,
        }
    }
}

/// The style patches of one node, one per interaction state.
///
/// An element builds this through its
/// [`hover`](crate::element::Element::hover),
/// [`focused`](crate::element::Element::focused),
/// [`pressed`](crate::element::Element::pressed),
/// [`drop_style`](crate::element::Element::drop_style),
/// [`invalid_style`](crate::element::Element::invalid_style) and
/// [`disabled_style`](crate::element::Element::disabled_style) methods. A node
/// without any patch never changes its style with its interaction state.
pub struct Variants {
    /// Applied while the node is in the hovered chain.
    pub hovered: Option<StylePatch>,
    /// Applied while a drag whose payload the node accepts is held over it.
    pub drop: Option<StylePatch>,
    /// Applied while the node holds the keyboard focus and the focus last
    /// moved by keyboard navigation.
    pub focused: Option<StylePatch>,
    /// Applied while a primary press is held on the node.
    pub pressed: Option<StylePatch>,
    /// Applied while the node holds a value the app rejects, as
    /// [`invalid`](crate::element::Element::invalid) sets.
    pub invalid: Option<StylePatch>,
    /// Applied while the node is disabled.
    pub disabled: Option<StylePatch>,
}

impl Default for Variants {
    /// A set with no patches, which leaves the base style in force in every
    /// state.
    fn default() -> Variants {
        Variants {
            hovered: None,
            drop: None,
            focused: None,
            pressed: None,
            invalid: None,
            disabled: None,
        }
    }
}

impl Variants {
    pub(crate) fn has_spring(&self) -> bool {
        [
            &self.hovered,
            &self.drop,
            &self.focused,
            &self.pressed,
            &self.invalid,
            &self.disabled,
        ]
        .into_iter()
        .flatten()
        .any(|patch| patch.has_spring)
    }

    /// Returns whether no state carries a patch.
    pub(crate) fn is_empty(&self) -> bool {
        self.hovered.is_none()
            && self.drop.is_none()
            && self.focused.is_none()
            && self.pressed.is_none()
            && self.invalid.is_none()
            && self.disabled.is_none()
    }
}

/// Resolves the style of a node from its base style, its patches and its
/// interaction state.
///
/// The base style comes first, then the hovered patch, then the drop one,
/// then the invalid one, then the focused one, then the pressed one, then
/// the disabled one. Each patch overrides the fields its setters wrote; a
/// later patch wins over an earlier one for the same field. The base style
/// is not modified.
pub(crate) fn resolve(base: &Style, variants: &Variants, interaction: Interaction) -> Style {
    let mut style = base.clone();
    if interaction.has(Interaction::HOVERED)
        && let Some(patch) = &variants.hovered
    {
        patch.apply(&mut style);
    }
    if interaction.has(Interaction::DROP)
        && let Some(patch) = &variants.drop
    {
        patch.apply(&mut style);
    }
    if interaction.has(Interaction::INVALID)
        && let Some(patch) = &variants.invalid
    {
        patch.apply(&mut style);
    }
    if interaction.has(Interaction::KEYBOARD_FOCUS)
        && let Some(patch) = &variants.focused
    {
        patch.apply(&mut style);
    }
    if interaction.has(Interaction::PRESSED)
        && let Some(patch) = &variants.pressed
    {
        patch.apply(&mut style);
    }
    if interaction.has(Interaction::DISABLED)
        && let Some(patch) = &variants.disabled
    {
        patch.apply(&mut style);
    }
    style
}

#[cfg(test)]
#[path = "variants_tests.rs"]
mod tests;
