use std::rc::Rc;

use crate::geometry::{Color as Rgba, Point};
use crate::path::Dash;
use crate::style::{
    EdgeValues, Edges, GradientSlot, Length, Rare, Shadow, Style, WritingDirection,
};
use crate::theme::{ColorValue, CornerRadii, LengthValue, RadiusValue, Theme};

use super::super::gradient::CssGradient;
use super::{CssLength, CssValue, Declaration, Property};
use Property::*;

#[derive(Clone, Copy)]
pub(super) struct Context {
    pub(super) direction: WritingDirection,
    pub(super) current: Rgba,
    pub(super) initial_color: Rgba,
    pub(super) em: f32,
    pub(super) accent: Rgba,
    pub(super) accent_text: Rgba,
}

impl Context {
    pub(super) fn color(self, value: &super::CssColor) -> Rgba {
        value.resolve(self.current, self.accent, self.accent_text)
    }
}

fn length(value: CssLength) -> Option<Length> {
    match value {
        CssLength::Px(value) => Some(Length::px(value)),
        CssLength::Percent(value) => Some(Length::pct(value)),
        CssLength::Auto => Some(Length::auto()),
        CssLength::Em(factor) => Some(Length::Em(factor)),
    }
}

#[derive(Clone, Copy)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    /// Returns the side `property` names in a box written in `direction`.
    fn of(property: &Property, direction: WritingDirection) -> Self {
        match property.physical(direction) {
            BorderTopWidth | BorderTopColor | PaddingTop | MarginTop | Top => Self::Top,
            BorderRightWidth | BorderRightColor | PaddingRight | MarginRight | Right => Self::Right,
            BorderBottomWidth | BorderBottomColor | PaddingBottom | MarginBottom | Bottom => {
                Self::Bottom
            }
            _ => Self::Left,
        }
    }

    fn slot<T>(self, sides: &mut Edges<T>) -> &mut T {
        match self {
            Self::Top => &mut sides.top,
            Self::Right => &mut sides.right,
            Self::Bottom => &mut sides.bottom,
            Self::Left => &mut sides.left,
        }
    }
}

fn set_edge<T: Copy>(
    edges: &mut EdgeValues<T>,
    inherited: Option<(EdgeValues<T>, WritingDirection)>,
    direction: WritingDirection,
    property: &Property,
    authored: Option<T>,
) {
    let value = if let Some((inherited, direction)) = inherited {
        Some(*Side::of(property, direction).slot(&mut inherited.resolve(direction)))
    } else {
        authored
    };
    if let Some(value) = value {
        *Side::of(property, direction).slot(edges.make_physical(direction)) = value;
    }
}

fn corner_slot<'a>(corners: &'a mut CornerRadii, property: &Property) -> &'a mut RadiusValue {
    match property {
        BorderTopLeftRadius => &mut corners.top_left,
        BorderTopRightRadius => &mut corners.top_right,
        BorderBottomRightRadius => &mut corners.bottom_right,
        _ => &mut corners.bottom_left,
    }
}

/// Writes one rare property of `style`, which allocates only for a value.
fn set_rare<T>(style: &mut Style, value: Option<T>, slot: fn(&mut Rare) -> &mut Option<T>) {
    if value.is_some() || style.paint.rare.is_some() {
        *slot(Rc::make_mut(style.paint.rare.get_or_insert_default())) = value;
    }
}

pub(super) fn apply(
    style: &mut Style,
    decl: &Declaration,
    initial: &Style,
    parent: &Style,
    parent_direction: WritingDirection,
    parent_theme: &Theme,
    cx: Context,
) {
    let pixels = |length| match length {
        CssLength::Px(value) => Some(value),
        CssLength::Em(factor) => Some(factor * cx.em),
        _ => None,
    };
    let property = &decl.property;
    let inherited_length = |value: LengthValue| LengthValue::Literal(value.resolve(parent_theme));
    let value = &decl.value;
    let from = match value {
        CssValue::Initial => Some((initial, cx.direction)),
        CssValue::Inherit => Some((parent, parent_direction)),
        _ => None,
    };
    macro_rules! scalar {
        ($field:ident.$member:ident, $variant:ident, $map:expr) => {
            if let Some((source, _)) = from {
                style.$field.$member = source.$field.$member;
            } else if let CssValue::$variant(value) = value
                && let Some(value) = ($map)(*value)
            {
                style.$field.$member = value;
            }
        };
    }
    let css_len = match value {
        CssValue::Length(value) => Some(*value),
        _ => None,
    };
    macro_rules! spacing {
        ($side:ident) => {
            if let Some((source, _)) = from {
                style.layout.gap.$side = inherited_length(source.layout.gap.$side);
            } else if let CssValue::Length(value) = value
                && let Some(value) = length(*value)
            {
                style.layout.gap.$side = value.into();
            }
        };
    }
    let gradient = |value: &CssGradient| {
        value.resolve(&|color| cx.color(color), &|own| match own {
            CssLength::Em(factor) => Length::px(factor * cx.em),
            own => length(own).unwrap_or(Length::pct(0.0)),
        })
    };
    macro_rules! color {
        ($field:ident, $slot:expr) => {{
            let gradient = match (from, value) {
                (Some((source, _)), _) => {
                    let own = source.paint.gradient($slot);
                    own.map(|gradient| gradient.in_theme(parent_theme))
                }
                (_, CssValue::Gradient(value)) => Some(Rc::new(gradient(value))),
                _ => None,
            };
            if let Some(gradient) = &gradient {
                style.paint.$field = Some(gradient.stand_in());
            }
            style.paint.set_gradient($slot, gradient);
            if let Some((source, _)) = from {
                style.paint.$field = source
                    .paint
                    .$field
                    .map(|value| ColorValue::Literal(super::cascade_color(value, parent_theme)));
            } else if let CssValue::Color(value) = value {
                style.paint.$field = Some(ColorValue::Literal(cx.color(value)));
            } else if let CssValue::ColorToken(token) = value {
                style.paint.$field = Some((*token).into());
            }
        }};
    }
    match property {
        BackgroundColor => color!(background, GradientSlot::Background),
        BorderColor => {
            color!(border_color, GradientSlot::Border);
            let sides = from.and_then(|(source, _)| source.paint.border_side_colors());
            let sides = sides.map(|sides| {
                let own = |color: Option<ColorValue>| {
                    color.map(|color| super::cascade_color(color, parent_theme).into())
                };
                Edges {
                    top: own(sides.top),
                    right: own(sides.right),
                    bottom: own(sides.bottom),
                    left: own(sides.left),
                }
            });
            style.paint.set_border_side_colors(sides);
        }
        BorderTopColor
        | BorderRightColor
        | BorderBottomColor
        | BorderLeftColor
        | BorderInlineStartColor
        | BorderInlineEndColor => {
            let color = match (from, value) {
                (Some((source, direction)), _) => {
                    let mut sides = source.paint.border_side_colors();
                    let own = sides
                        .as_mut()
                        .and_then(|sides| *Side::of(property, direction).slot(sides));
                    own.or(source.paint.border_color)
                        .map(|color| super::cascade_color(color, parent_theme).into())
                }
                (None, CssValue::Color(color)) => Some(cx.color(color).into()),
                _ => return,
            };
            let mut sides = style.paint.border_side_colors().unwrap_or(Edges {
                top: None,
                right: None,
                bottom: None,
                left: None,
            });
            *Side::of(property, cx.direction).slot(&mut sides) = color;
            style.paint.set_border_side_colors(Some(sides));
        }
        Color => {
            let own = match value {
                CssValue::Gradient(value) => Some(Rc::new(gradient(value))),
                _ => None,
            };
            if let Some(gradient) = &own {
                style.text.color = Some(gradient.stand_in());
            }
            style.paint.set_gradient(GradientSlot::Text, own);
            match value {
                CssValue::Inherit | CssValue::Color(super::CssColor::CurrentColor) => {
                    style.text.color = None;
                }
                CssValue::Color(value) => style.text.color = Some(cx.color(value).into()),
                CssValue::ColorToken(token) => style.text.color = Some((*token).into()),
                CssValue::Initial => style.text.color = Some(cx.initial_color.into()),
                _ => {}
            }
        }
        FontSize => match value {
            CssValue::Length(value) => {
                if let Some(size) = length(*value) {
                    style.set_size(size);
                }
            }
            CssValue::Initial => style.set_size(Length::px(14.0)),
            CssValue::Inherit => style.set_size(Length::Auto),
            _ => {}
        },
        FontFamily => match value {
            CssValue::FontFamilies(families) => style.text.family = Some(families.clone()),
            CssValue::Initial => style.text.family = Some(Rc::from([])),
            CssValue::Inherit => style.text.family = None,
            _ => {}
        },
        FontWeight => match value {
            CssValue::FontWeight(weight) => style.text.weight = Some(*weight),
            CssValue::Initial => style.text.weight = Some(400),
            CssValue::Inherit => style.text.weight = None,
            _ => {}
        },
        FontStyle => match value {
            CssValue::Bool(italic) => style.text.italic = Some(*italic),
            CssValue::Initial => style.text.italic = Some(false),
            CssValue::Inherit => style.text.italic = None,
            _ => {}
        },
        LineHeight => match value {
            CssValue::Number(height) => style.text.line_height = Some(*height),
            CssValue::Initial => style.text.line_height = Some(1.3),
            CssValue::Inherit => style.text.line_height = None,
            _ => {}
        },
        LetterSpacing => match value {
            CssValue::Length(value) => style.set_letter_spacing(length(*value)),
            CssValue::Initial => style.set_letter_spacing(Some(Length::Px(0.0))),
            CssValue::Inherit => style.set_letter_spacing(None),
            _ => {}
        },
        TextAlign => match value {
            CssValue::TextAlign(align) => style.text.align = Some(*align),
            CssValue::Initial => style.text.align = Some(crate::style::TextAlign::Start),
            CssValue::Inherit => style.text.align = None,
            _ => {}
        },
        Opacity => scalar!(paint.opacity, Number, Some),
        TextDecorationLine => {
            let (under, through) = match (from, value) {
                (Some((source, _)), _) => (source.paint.underline, source.paint.strikethrough),
                (None, CssValue::TextLines(under, through)) => (*under, *through),
                _ => return,
            };
            style.paint.underline = under;
            style.paint.strikethrough = through;
        }
        Transition => match (from, value) {
            (Some((source, _)), _) => style.paint.copy_transition(&source.paint),
            (None, CssValue::Spring(spring)) => {
                style.paint.set_springs(None);
                style.paint.transition = *spring;
            }
            (None, CssValue::Springs(springs)) => style.paint.set_springs(Some(springs.clone())),
            _ => {}
        },
        BorderTopWidth
        | BorderRightWidth
        | BorderBottomWidth
        | BorderLeftWidth
        | BorderInlineStartWidth
        | BorderInlineEndWidth => set_edge(
            &mut style.layout.border_width,
            from.map(|(style, d)| (style.layout.border_width, d)),
            cx.direction,
            property,
            css_len.and_then(pixels),
        ),
        BorderTopLeftRadius
        | BorderTopRightRadius
        | BorderBottomRightRadius
        | BorderBottomLeftRadius
        | BorderStartStartRadius
        | BorderStartEndRadius
        | BorderEndEndRadius
        | BorderEndStartRadius => {
            let next = if let Some((source, direction)) = from {
                let radius = *corner_slot(
                    &mut source.paint.corner_radius.physical(direction),
                    property.physical(direction),
                );
                Some(match radius {
                    RadiusValue::Token(token) => {
                        RadiusValue::Literal(parent_theme.lookup_radius(token, false))
                    }
                    RadiusValue::Literal(_) => radius,
                })
            } else {
                css_len.and_then(pixels).map(RadiusValue::Literal)
            };
            if let Some(next) = next {
                let mut corners = style.paint.corner_radius.physical(cx.direction);
                *corner_slot(&mut corners, property.physical(cx.direction)) = next;
                style.paint.corner_radius = corners.into();
            }
        }
        BorderDash => {
            if let Some((source, _)) = from {
                style
                    .paint
                    .border_dash
                    .clone_from(&source.paint.border_dash);
            } else if let CssValue::Dash(values) = value
                && let Some(values) = values
                    .iter()
                    .copied()
                    .map(pixels)
                    .collect::<Option<Vec<_>>>()
            {
                style.paint.border_dash = (!values.is_empty()).then(|| Rc::new(Dash::new(values)));
            }
        }
        StrokeLinecap => scalar!(paint.stroke_cap, LineCap, |cap| Some(Some(cap))),
        StrokeLinejoin => scalar!(paint.stroke_join, LineJoin, |join| Some(Some(join))),
        StrokeWidth => scalar!(paint.stroke_width, Length, |width| pixels(width).map(Some)),
        MarkPath => {
            let mark = match (from, value) {
                (Some((source, _)), _) => source.paint.mark_path().cloned(),
                (None, CssValue::Mark(mark)) => Some(mark.clone()),
                _ => return,
            };
            set_rare(style, mark, |rare| &mut rare.mark);
        }
        Content => {
            let content = match (from, value) {
                (Some((source, _)), _) => source.paint.shared_content().cloned(),
                (None, CssValue::Text(content)) => Some(content.clone()),
                _ => return,
            };
            set_rare(style, content, |rare| &mut rare.content);
        }
        AnimationDuration => {
            let duration = match (from, value) {
                (Some((source, _)), _) => source.paint.animation_duration(),
                (None, CssValue::Duration(duration)) => Some(*duration),
                _ => return,
            };
            set_rare(style, duration, |rare| &mut rare.animation_duration);
        }
        Fade => {
            let fade = match (from, value) {
                (Some((source, _)), _) => source.paint.fade(),
                (None, CssValue::Spring(spring)) => *spring,
                _ => return,
            };
            set_rare(style, fade, |rare| &mut rare.fade);
        }
        FadeTransform => {
            let transform = match (from, value) {
                (Some((source, _)), _) => source.paint.fade_transform(),
                (None, CssValue::Transform(transform)) => transform.as_deref().copied(),
                _ => return,
            };
            set_rare(style, transform, |rare| &mut rare.fade_transform);
        }
        Transform => {
            let transform = match (from, value) {
                (Some((source, _)), _) => source.paint.transform(),
                (None, CssValue::Transform(transform)) => transform.as_deref().copied(),
                _ => return,
            };
            style.paint.set_transform(transform);
        }
        Filter => {
            let filter = match (from, value) {
                (Some((source, _)), _) => source.paint.filter(),
                (None, CssValue::Filter(filter)) => filter.as_deref().copied(),
                _ => return,
            };
            style.paint.set_filter(filter);
        }
        BackdropFilter => {
            let filter = match (from, value) {
                (Some((source, _)), _) => source.paint.backdrop_filter(),
                (None, CssValue::Filter(filter)) => filter.as_deref().copied(),
                _ => return,
            };
            style.paint.set_backdrop_filter(filter);
        }
        Cursor => {
            let cursor = match (from, value) {
                (Some((source, _)), _) => source.paint.cursor(),
                (None, CssValue::Cursor(cursor)) => *cursor,
                _ => return,
            };
            set_rare(style, cursor, |rare| &mut rare.cursor);
        }
        TransformOrigin => {
            let origin = match (from, value) {
                (Some((source, _)), _) => source.paint.transform_origin(),
                (None, CssValue::Origin(origin)) => Some(*origin),
                _ => return,
            };
            style.paint.set_transform_origin(origin);
        }
        BoxShadow => {
            if let Some((source, _)) = from {
                let inherited = |layers: &Rc<[Shadow]>| {
                    if layers
                        .iter()
                        .all(|layer| matches!(layer.color, ColorValue::Literal(_)))
                    {
                        return layers.clone();
                    }
                    layers
                        .iter()
                        .map(|layer| Shadow {
                            color: ColorValue::Literal(super::cascade_color(
                                layer.color,
                                parent_theme,
                            )),
                            ..*layer
                        })
                        .collect()
                };
                style.paint.shadows = source.paint.shadows.as_ref().map(inherited);
                let inner = source.paint.inner_shadows().map(inherited);
                style.paint.set_inner_shadows(inner);
            } else if let CssValue::Shadows(shadows) = value {
                let layers = |inset: bool| {
                    let layers = shadows.iter().filter(|shadow| shadow.inset == inset);
                    layers
                        .map(|shadow| {
                            Some(Shadow {
                                offset: Point {
                                    x: pixels(shadow.x)?,
                                    y: pixels(shadow.y)?,
                                },
                                blur: pixels(shadow.blur)?,
                                spread: pixels(shadow.spread)?,
                                color: ColorValue::Literal(cx.color(&shadow.color)),
                            })
                        })
                        .collect::<Option<Rc<[_]>>>()
                };
                if let Some((outer, inner)) = layers(false).zip(layers(true)) {
                    style.paint.shadows = (!outer.is_empty()).then_some(outer);
                    style.paint.set_inner_shadows(Some(inner));
                }
            }
        }
        PaddingTop | PaddingRight | PaddingBottom | PaddingLeft | PaddingInlineStart
        | PaddingInlineEnd => set_edge(
            &mut style.layout.padding,
            from.map(|(style, d)| {
                let edges = style.layout.padding.resolve(d);
                (
                    Edges {
                        top: inherited_length(edges.top),
                        right: inherited_length(edges.right),
                        bottom: inherited_length(edges.bottom),
                        left: inherited_length(edges.left),
                    }
                    .into(),
                    d,
                )
            }),
            cx.direction,
            property,
            css_len.and_then(length).map(Into::into),
        ),
        MarginTop | MarginRight | MarginBottom | MarginLeft | MarginInlineStart
        | MarginInlineEnd => set_edge(
            &mut style.layout.margin,
            from.map(|(style, d)| {
                let edges = style.layout.margin.resolve(d);
                (
                    Edges {
                        top: inherited_length(edges.top),
                        right: inherited_length(edges.right),
                        bottom: inherited_length(edges.bottom),
                        left: inherited_length(edges.left),
                    }
                    .into(),
                    d,
                )
            }),
            cx.direction,
            property,
            css_len.and_then(length).map(Into::into),
        ),
        RowGap => spacing!(height),
        ColumnGap => spacing!(width),
        FlexBasis => scalar!(layout.basis, Length, length),
        Width => scalar!(layout.width, Length, length),
        Height => scalar!(layout.height, Length, length),
        MinWidth => scalar!(layout.min_width, Length, length),
        MinHeight => scalar!(layout.min_height, Length, length),
        MaxWidth => scalar!(layout.max_width, Length, length),
        MaxHeight => scalar!(layout.max_height, Length, length),
        FlexGrow => scalar!(layout.grow, Number, Some),
        FlexShrink => scalar!(layout.shrink, Number, Some),
        Display => scalar!(layout.display, Display, Some),
        FlexDirection => scalar!(layout.direction, Direction, Some),
        FlexWrap => scalar!(layout.wrap, Bool, Some),
        AlignItems => scalar!(layout.align_items, Align, Some),
        AlignSelf => scalar!(layout.align_self, Align, Some),
        JustifyContent => scalar!(layout.justify_content, Justify, Some),
        Position => scalar!(layout.position, Position, Some),
        Top | Right | Bottom | Left | InsetInlineStart | InsetInlineEnd => set_edge(
            &mut style.layout.inset,
            from.map(|(style, d)| (style.layout.inset, d)),
            cx.direction,
            property,
            css_len.and_then(length),
        ),
        Overflow => scalar!(layout.overflow, Overflow, Some),
        GridColumn => scalar!(layout.column_span, Span, Some),
        GridRow => scalar!(layout.row_span, Span, Some),
        GridTemplateColumns | GridTemplateRows => {
            let columns = *property == GridTemplateColumns;
            let tracks = if columns {
                &mut style.layout.grid_columns
            } else {
                &mut style.layout.grid_rows
            };
            if let Some((source, _)) = from {
                tracks.clone_from(if columns {
                    &source.layout.grid_columns
                } else {
                    &source.layout.grid_rows
                });
            } else if let CssValue::Tracks(values) = value {
                tracks.clear();
                tracks.extend_from_slice(values);
            }
        }
        _ => {}
    }
}
