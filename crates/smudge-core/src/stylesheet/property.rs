use std::rc::Rc;

use crate::animation::Spring;
use crate::path::{LineCap, LineJoin};
use crate::style::{
    Align, Direction, Display as LayoutDisplay, FontFamily as CssFamily, Justify, Moved,
    Overflow as LayoutOverflow, Position as LayoutPosition, Springs, Track, TrackSize,
    WritingDirection,
};

use super::path_data;

use super::color::{CssColor, color_hint, parse_color};
use super::gradient::{CssGradient, gradient};
use super::selector::unknown_name;

use super::value;

pub(crate) use value::{CssLength, parse_css_string};
use value::{
    Separator, comma_values, comment_boundaries, function, identifier, length, number,
    numeric_prefix, scan, skip_trivia, space_values, trim, trim_trivia,
};

macro_rules! properties {
    ($($variant:ident => ($name:literal, $appearance:literal, $inherited:literal)),+ $(,)?) => {
        #[derive(Clone, Debug, PartialEq, Eq, Hash)]
        pub(crate) enum Property {
            $($variant,)+
            Custom(Rc<str>),
        }

        #[derive(Clone, Copy)]
        enum KnownProperty { $($variant,)+ }

        pub(crate) const PROPERTY_NAMES: &[&str] = &[$($name,)+];
        const KNOWN_PROPERTIES: &[KnownProperty] = &[$(KnownProperty::$variant,)+];

        impl Property {
            pub(crate) fn name(&self) -> &str {
                match self {
                    $(Self::$variant => $name,)+
                    Self::Custom(name) => name,
                }
            }

            pub(crate) fn is_appearance(&self) -> bool {
                match self {
                    $(Self::$variant => $appearance,)+
                    Self::Custom(_) => true,
                }
            }

            #[allow(dead_code, reason = "The cascade uses this metadata when it computes values.")]
            pub(crate) fn inherits(&self) -> bool {
                match self {
                    $(Self::$variant => $inherited,)+
                    Self::Custom(_) => true,
                }
            }

            fn by_name(name: &str) -> Option<Self> {
                let index = name_index(name, PROPERTY_NAMES)?;
                Some(match KNOWN_PROPERTIES[index] {
                    $(KnownProperty::$variant => Self::$variant,)+
                })
            }
        }
    };
}

#[inline(never)]
fn name_index(name: &str, names: &[&str]) -> Option<usize> {
    names
        .iter()
        .position(|known| name.eq_ignore_ascii_case(known))
}

properties! {
    BackgroundColor => ("background-color", true, false),
    Background => ("background", true, false),
    BorderColor => ("border-color", true, false),
    BorderTopColor => ("border-top-color", true, false),
    BorderRightColor => ("border-right-color", true, false),
    BorderBottomColor => ("border-bottom-color", true, false),
    BorderLeftColor => ("border-left-color", true, false),
    BorderInlineStartColor => ("border-inline-start-color", true, false),
    BorderInlineEndColor => ("border-inline-end-color", true, false),
    BorderWidth => ("border-width", true, false),
    BorderTopWidth => ("border-top-width", true, false),
    BorderRightWidth => ("border-right-width", true, false),
    BorderBottomWidth => ("border-bottom-width", true, false),
    BorderLeftWidth => ("border-left-width", true, false),
    BorderInlineStartWidth => ("border-inline-start-width", true, false),
    BorderInlineEndWidth => ("border-inline-end-width", true, false),
    BorderStyle => ("border-style", true, false),
    BorderDash => ("border-dash", true, false),
    Border => ("border", true, false),
    BorderTop => ("border-top", true, false),
    BorderRight => ("border-right", true, false),
    BorderBottom => ("border-bottom", true, false),
    BorderLeft => ("border-left", true, false),
    StrokeLinecap => ("stroke-linecap", true, false),
    StrokeLinejoin => ("stroke-linejoin", true, false),
    StrokeWidth => ("stroke-width", true, false),
    MarkPath => ("mark-path", true, false),
    Content => ("content", true, false),
    BorderRadius => ("border-radius", true, false),
    BorderTopLeftRadius => ("border-top-left-radius", true, false),
    BorderTopRightRadius => ("border-top-right-radius", true, false),
    BorderBottomRightRadius => ("border-bottom-right-radius", true, false),
    BorderBottomLeftRadius => ("border-bottom-left-radius", true, false),
    BorderStartStartRadius => ("border-start-start-radius", true, false),
    BorderStartEndRadius => ("border-start-end-radius", true, false),
    BorderEndEndRadius => ("border-end-end-radius", true, false),
    BorderEndStartRadius => ("border-end-start-radius", true, false),
    BoxShadow => ("box-shadow", true, false),
    Opacity => ("opacity", true, false),
    Color => ("color", true, true),
    TextDecoration => ("text-decoration", true, false),
    TextDecorationLine => ("text-decoration-line", true, false),
    Padding => ("padding", true, false),
    PaddingTop => ("padding-top", true, false),
    PaddingRight => ("padding-right", true, false),
    PaddingBottom => ("padding-bottom", true, false),
    PaddingLeft => ("padding-left", true, false),
    PaddingInlineStart => ("padding-inline-start", true, false),
    PaddingInlineEnd => ("padding-inline-end", true, false),
    Margin => ("margin", true, false),
    MarginTop => ("margin-top", true, false),
    MarginRight => ("margin-right", true, false),
    MarginBottom => ("margin-bottom", true, false),
    MarginLeft => ("margin-left", true, false),
    MarginInlineStart => ("margin-inline-start", true, false),
    MarginInlineEnd => ("margin-inline-end", true, false),
    Gap => ("gap", true, false),
    RowGap => ("row-gap", true, false),
    ColumnGap => ("column-gap", true, false),
    MinWidth => ("min-width", true, false),
    MinHeight => ("min-height", true, false),
    FontFamily => ("font-family", true, true),
    FontSize => ("font-size", true, true),
    FontWeight => ("font-weight", true, true),
    FontStyle => ("font-style", true, true),
    LineHeight => ("line-height", true, true),
    LetterSpacing => ("letter-spacing", true, true),
    TextAlign => ("text-align", true, true),
    Transition => ("transition", true, false),
    AnimationDuration => ("animation-duration", true, false),
    Fade => ("fade", true, false),
    FadeTransform => ("fade-transform", true, false),
    Transform => ("transform", true, false),
    TransformOrigin => ("transform-origin", true, false),
    Filter => ("filter", true, false),
    BackdropFilter => ("backdrop-filter", true, false),
    Cursor => ("cursor", true, false),
    Display => ("display", false, false),
    FlexDirection => ("flex-direction", false, false),
    FlexWrap => ("flex-wrap", false, false),
    FlexGrow => ("flex-grow", false, false),
    FlexShrink => ("flex-shrink", false, false),
    FlexBasis => ("flex-basis", false, false),
    AlignItems => ("align-items", false, false),
    AlignSelf => ("align-self", false, false),
    JustifyContent => ("justify-content", false, false),
    Position => ("position", false, false),
    Inset => ("inset", false, false),
    Top => ("top", false, false),
    Right => ("right", false, false),
    Bottom => ("bottom", false, false),
    Left => ("left", false, false),
    InsetInlineStart => ("inset-inline-start", false, false),
    InsetInlineEnd => ("inset-inline-end", false, false),
    Width => ("width", false, false),
    Height => ("height", false, false),
    MaxWidth => ("max-width", false, false),
    MaxHeight => ("max-height", false, false),
    Overflow => ("overflow", false, false),
    GridTemplateColumns => ("grid-template-columns", false, false),
    GridTemplateRows => ("grid-template-rows", false, false),
    GridColumn => ("grid-column", false, false),
    GridRow => ("grid-row", false, false),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CssShadow {
    pub(crate) inset: bool,
    pub(crate) x: CssLength,
    pub(crate) y: CssLength,
    pub(crate) blur: CssLength,
    pub(crate) spread: CssLength,
    pub(crate) color: CssColor,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CssValue {
    Initial,
    Inherit,
    Raw(Rc<str>),
    Deferred(Rc<str>),
    Color(CssColor),
    Gradient(Rc<CssGradient>),
    ColorToken(crate::theme::ColorToken),
    Length(CssLength),
    Number(f32),
    Bool(bool),
    /// Whether lines run under and through text.
    TextLines(bool, bool),
    FontWeight(u16),
    TextAlign(crate::style::TextAlign),
    FontFamilies(Rc<[CssFamily]>),
    Dash(Rc<[CssLength]>),
    LineCap(LineCap),
    LineJoin(LineJoin),
    Mark(Rc<crate::style::MarkPath>),
    Text(Rc<str>),
    Shadows(Rc<[CssShadow]>),
    Spring(Option<Spring>),
    /// A spring for each property that moves.
    Springs(Rc<Springs>),
    Duration(std::time::Duration),
    Transform(Option<Rc<crate::transform::Transform>>),
    Origin(crate::geometry::Point),
    Filter(Option<Rc<crate::filter::Filter>>),
    Cursor(Option<crate::window::Cursor>),
    Display(LayoutDisplay),
    Direction(Direction),
    Align(Option<Align>),
    Justify(Option<Justify>),
    Position(LayoutPosition),
    Overflow(LayoutOverflow),
    Tracks(Rc<[Track]>),
    Span(u16),
}

impl Property {
    /// Returns the property of the side or the corner this one names in a box
    /// written in `direction`, which is the property itself unless it names one in
    /// reading order.
    pub(crate) fn physical(&self, direction: WritingDirection) -> &Property {
        let (at_start, left, right) = match self {
            Self::BorderInlineStartWidth => (true, &Self::BorderLeftWidth, &Self::BorderRightWidth),
            Self::BorderInlineEndWidth => (false, &Self::BorderLeftWidth, &Self::BorderRightWidth),
            Self::BorderInlineStartColor => (true, &Self::BorderLeftColor, &Self::BorderRightColor),
            Self::BorderInlineEndColor => (false, &Self::BorderLeftColor, &Self::BorderRightColor),
            Self::PaddingInlineStart => (true, &Self::PaddingLeft, &Self::PaddingRight),
            Self::PaddingInlineEnd => (false, &Self::PaddingLeft, &Self::PaddingRight),
            Self::MarginInlineStart => (true, &Self::MarginLeft, &Self::MarginRight),
            Self::MarginInlineEnd => (false, &Self::MarginLeft, &Self::MarginRight),
            Self::InsetInlineStart => (true, &Self::Left, &Self::Right),
            Self::InsetInlineEnd => (false, &Self::Left, &Self::Right),
            Self::BorderStartStartRadius => (
                true,
                &Self::BorderTopLeftRadius,
                &Self::BorderTopRightRadius,
            ),
            Self::BorderStartEndRadius => (
                false,
                &Self::BorderTopLeftRadius,
                &Self::BorderTopRightRadius,
            ),
            Self::BorderEndStartRadius => (
                true,
                &Self::BorderBottomLeftRadius,
                &Self::BorderBottomRightRadius,
            ),
            Self::BorderEndEndRadius => (
                false,
                &Self::BorderBottomLeftRadius,
                &Self::BorderBottomRightRadius,
            ),
            _ => return self,
        };
        if at_start == (direction == WritingDirection::LeftToRight) {
            left
        } else {
            right
        }
    }
}

type Values = Vec<(Property, CssValue)>;

use Property::*;

const BORDER_EDGES: &[Property; 4] = &[
    BorderTopWidth,
    BorderRightWidth,
    BorderBottomWidth,
    BorderLeftWidth,
];
pub(super) const BORDER_COLORS: &[Property; 4] = &[
    BorderTopColor,
    BorderRightColor,
    BorderBottomColor,
    BorderLeftColor,
];
const CORNERS: &[Property; 4] = &[
    BorderTopLeftRadius,
    BorderTopRightRadius,
    BorderBottomRightRadius,
    BorderBottomLeftRadius,
];
const PADDING_EDGES: &[Property; 4] = &[PaddingTop, PaddingRight, PaddingBottom, PaddingLeft];
const MARGIN_EDGES: &[Property; 4] = &[MarginTop, MarginRight, MarginBottom, MarginLeft];
const INSET_EDGES: &[Property; 4] = &[Top, Right, Bottom, Left];
const ALL_BORDER: &[Property] = &[
    BorderTopWidth,
    BorderRightWidth,
    BorderBottomWidth,
    BorderLeftWidth,
    BorderDash,
    BorderColor,
];
const BORDER_STYLE: &[Property] = &[
    BorderTopWidth,
    BorderRightWidth,
    BorderBottomWidth,
    BorderLeftWidth,
    BorderDash,
];

pub(crate) fn parse_property(name: &str, input: &str) -> Result<Values, String> {
    let name = trim(name);
    let raw = trim(input);
    let (decoded, remainder) =
        identifier(name).map_err(|_| format!("invalid property name '{name}'"))?;
    if !remainder.is_empty() {
        return Err(format!("invalid property name '{name}'"));
    }

    if decoded.starts_with("--") {
        if decoded.len() == 2 {
            return Err("a custom property needs a name after '--'".into());
        }
        scan(raw, Separator::Raw).map_err(|e| format!("invalid custom property '{name}': {e}"))?;
        return Ok(vec![(Custom(decoded.into()), CssValue::Raw(raw.into()))]);
    }

    if decoded.eq_ignore_ascii_case("direction") {
        return Err(
            "the 'direction' property is unsupported; use Element::writing_direction".into(),
        );
    }
    let prop = Property::by_name(&decoded)
        .ok_or_else(|| unknown_name("property", &decoded, PROPERTY_NAMES))?;
    let invalid = |reason: &str| format!("invalid value for '{}': {reason}", prop.name());
    let input = trim_trivia(raw).map_err(invalid)?;
    if input.is_empty() {
        return Err(invalid("expected a value"));
    }
    let (_, variable) = scan(input, Separator::None).map_err(invalid)?;
    if variable {
        return Ok(vec![(prop, CssValue::Deferred(raw.into()))]);
    }

    match_global(&prop, input)
        .map(Ok)
        .unwrap_or_else(|| parse_non_global(&prop, input))
        .map_err(|reason| invalid(&reason))
}

/// Parses what a background, a border or text is painted with.
fn paint(input: &str) -> Result<CssValue, String> {
    match gradient(input) {
        Some(gradient) => Ok(CssValue::Gradient(Rc::new(gradient?))),
        None => Ok(CssValue::Color(component_color(input)?)),
    }
}

pub(super) fn component_color(input: &str) -> Result<CssColor, String> {
    let input = comment_boundaries(input)?;
    parse_color(&input).map_err(|message| {
        color_hint(&input).map_or_else(
            || message.to_owned(),
            |name| format!("{message}; did you mean '{name}'?"),
        )
    })
}

pub(super) fn invalid_at_computed_value(prop: &Property) -> Values {
    match_global(prop, "unset").expect("unset is a global value")
}

fn match_global(prop: &Property, input: &str) -> Option<Values> {
    let value = if input.eq_ignore_ascii_case("initial") {
        CssValue::Initial
    } else if input.eq_ignore_ascii_case("inherit") {
        CssValue::Inherit
    } else if input.eq_ignore_ascii_case("unset") {
        if prop.inherits() {
            CssValue::Inherit
        } else {
            CssValue::Initial
        }
    } else {
        return None;
    };
    let props = match prop {
        Background => &[BackgroundColor][..],
        TextDecoration => &[TextDecorationLine][..],
        BorderWidth => BORDER_EDGES,
        BorderRadius => CORNERS,
        Border => ALL_BORDER,
        BorderTop => &[BorderTopWidth, BorderTopColor][..],
        BorderRight => &[BorderRightWidth, BorderRightColor][..],
        BorderBottom => &[BorderBottomWidth, BorderBottomColor][..],
        BorderLeft => &[BorderLeftWidth, BorderLeftColor][..],
        BorderStyle => BORDER_STYLE,
        Padding => PADDING_EDGES,
        Margin => MARGIN_EDGES,
        Inset => INSET_EDGES,
        Gap => &[RowGap, ColumnGap][..],
        _ => std::slice::from_ref(prop),
    };
    Some(
        props
            .iter()
            .map(|prop| (prop.clone(), value.clone()))
            .collect(),
    )
}

fn expand_edges(
    props: &[Property; 4],
    input: &str,
    percent: bool,
    auto: bool,
    negative: bool,
) -> Result<Values, &'static str> {
    let values = space_values(input)?
        .into_iter()
        .map(|value| length(value, percent, auto, negative))
        .collect::<Result<Vec<_>, _>>()?;
    let sides = match *values.as_slice() {
        [all] => [all, all, all, all],
        [top, right] => [top, right, top, right],
        [top, right, bottom] => [top, right, bottom, right],
        [top, right, bottom, left] => [top, right, bottom, left],
        _ => return Err("expected one to four lengths"),
    };
    Ok(props
        .iter()
        .cloned()
        .zip(sides.map(CssValue::Length))
        .collect())
}

fn border_style(input: &str) -> Result<Values, &'static str> {
    if input.eq_ignore_ascii_case("solid") {
        return Ok(vec![(BorderDash, CssValue::Dash(Rc::from([])))]);
    }
    if input.eq_ignore_ascii_case("none") {
        return expand_edges(BORDER_EDGES, "0", false, false, false);
    }
    if input.eq_ignore_ascii_case("dashed") {
        return Err("dashed borders need explicit lengths; use 'border-dash'");
    }
    Err("expected solid or none")
}

fn border(input: &str) -> Result<Values, String> {
    if input.eq_ignore_ascii_case("none") {
        let mut values = border_style(input)?;
        values.extend([
            (BorderDash, CssValue::Initial),
            (BorderColor, CssValue::Initial),
        ]);
        return Ok(values);
    }

    let (width, color) = border_parts(input, paint)?;
    let mut values: Values = BORDER_EDGES
        .iter()
        .cloned()
        .map(|prop| (prop, CssValue::Length(width)))
        .collect();
    values.extend([
        (BorderDash, CssValue::Dash(Rc::from([]))),
        (BorderColor, color),
    ]);
    Ok(values)
}

fn text_lines(input: &str) -> Result<CssValue, String> {
    if input.eq_ignore_ascii_case("none") {
        return Ok(CssValue::TextLines(false, false));
    }
    let (mut under, mut through) = (false, false);
    for item in space_values(input)? {
        let is_under = keyword(
            item,
            &[("underline", true), ("line-through", false)],
            "expected underline, line-through or none",
        )?;
        under |= is_under;
        through |= !is_under;
    }
    Ok(CssValue::TextLines(under, through))
}

/// Parses the border of one side, whose style can only be solid.
fn border_side(width: Property, color: Property, input: &str) -> Result<Values, String> {
    if input.eq_ignore_ascii_case("none") {
        return Ok(vec![(width, CssValue::Length(CssLength::Px(0.0)))]);
    }
    let (own, paint) = border_parts(input, component_color)?;
    Ok(vec![
        (width, CssValue::Length(own)),
        (color, CssValue::Color(paint)),
    ])
}

/// Parses one color or gradient for the whole border, or up to four colors for
/// its sides.
fn border_color(input: &str) -> Result<Values, String> {
    let items = space_values(input)?;
    let [top, right, rest @ ..] = items.as_slice() else {
        return Ok(vec![(BorderColor, paint(input)?)]);
    };
    let (bottom, left) = match rest {
        [] => (top, right),
        [bottom] => (bottom, right),
        [bottom, left] => (bottom, left),
        _ => return Err("expected one to four colors".into()),
    };
    let mut values = vec![(BorderColor, CssValue::Color(component_color(top)?))];
    for (side, color) in BORDER_COLORS.iter().zip([top, right, bottom, left]) {
        values.push((side.clone(), CssValue::Color(component_color(color)?)));
    }
    Ok(values)
}

/// The color part of an already validated shorthand, in any legal order.
pub(super) fn border_color_part(input: &str) -> Option<&str> {
    border_parts(input, Ok).ok().map(|(_, color)| color)
}

fn border_parts<'a, T>(
    input: &'a str,
    parse: impl Fn(&'a str) -> Result<T, String>,
) -> Result<(CssLength, T), String> {
    let items = space_values(input)?;
    if items.len() != 3 {
        return Err("expected a width, a style (solid or none) and a color".into());
    }
    let mut style = None;
    let mut width = None;
    let mut color = None;
    for item in items {
        if item.eq_ignore_ascii_case("solid") || item.eq_ignore_ascii_case("none") {
            if style.replace(item).is_some() {
                return Err("duplicate border style".into());
            }
        } else if item.eq_ignore_ascii_case("dashed") {
            return Err("dashed borders need explicit lengths; use 'border-dash'".into());
        } else if let Ok(value) = length(item, false, false, false) {
            if width.replace(value).is_some() {
                return Err("duplicate border width".into());
            }
        } else if color.replace(parse(item)?).is_some() {
            return Err("duplicate border color".into());
        }
    }
    let style = style.ok_or("missing border style")?;
    let width = width.ok_or("missing border width")?;
    let color = color.ok_or("missing border color")?;
    let width = if style.eq_ignore_ascii_case("none") {
        CssLength::Px(0.0)
    } else {
        width
    };
    Ok((width, color))
}

fn dash(input: &str) -> Result<CssValue, &'static str> {
    if input.eq_ignore_ascii_case("none") {
        return Ok(CssValue::Dash(Rc::from([])));
    }
    let mut values = Vec::new();
    for group in comma_values(input)? {
        let items = space_values(group)?;
        if items.is_empty() {
            return Err("expected a dash length after the comma");
        }
        for item in items {
            values.push(length(item, false, false, false)?);
        }
    }
    if !values
        .iter()
        .any(|length| matches!(length, CssLength::Px(n) | CssLength::Em(n) if *n > 0.0))
    {
        return Err("a dash needs at least one positive length");
    }
    Ok(CssValue::Dash(values.into()))
}

fn shadows(input: &str) -> Result<CssValue, String> {
    if input.eq_ignore_ascii_case("none") {
        return Ok(CssValue::Shadows(Rc::from([])));
    }
    let shadows = comma_values(input)?
        .into_iter()
        .map(|part| {
            let mut lengths = Vec::new();
            let mut color = None;
            let mut trailing_color = false;
            let mut inset = false;
            for item in space_values(part)? {
                if item.eq_ignore_ascii_case("inset") {
                    if std::mem::replace(&mut inset, true) {
                        return Err("duplicate inset".into());
                    }
                    trailing_color = !lengths.is_empty();
                    continue;
                }
                if numeric_prefix(item).is_some()
                    || function(item).is_some_and(|(name, _)| name.eq_ignore_ascii_case("calc"))
                {
                    if trailing_color {
                        return Err(
                            "place the shadow color and inset before or after all the lengths"
                                .into(),
                        );
                    }
                    lengths.push(length(item, false, false, lengths.len() != 2)?);
                } else {
                    if color.replace(component_color(item)?).is_some() {
                        return Err("duplicate shadow color".into());
                    }
                    trailing_color = !lengths.is_empty();
                }
            }
            let zero = CssLength::Px(0.0);
            let (x, y, blur, spread) = match *lengths.as_slice() {
                [x, y] => (x, y, zero, zero),
                [x, y, blur] => (x, y, blur, zero),
                [x, y, blur, spread] => (x, y, blur, spread),
                _ => return Err("a shadow needs two offsets and optional blur and spread".into()),
            };
            Ok(CssShadow {
                inset,
                x,
                y,
                blur,
                spread,
                color: match color {
                    Some(color) => color,
                    None => CssColor::CurrentColor,
                },
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(CssValue::Shadows(shadows.into()))
}

fn families(input: &str) -> Result<CssValue, &'static str> {
    let families = comma_values(input)?
        .into_iter()
        .map(|mut part| {
            if part.starts_with(['\'', '"']) {
                let name = parse_css_string(part)?;
                if name.is_empty() {
                    return Err("font family names cannot be empty");
                }
                return Ok(CssFamily::Named(name.into()));
            }
            let mut name = String::new();
            let mut count = 0;
            while !part.is_empty() {
                let (word, remaining) = identifier(part)?;
                let next = skip_trivia(remaining)?.0;
                if !remaining.is_empty() && next.len() == remaining.len() {
                    return Err("expected a family name or comma");
                }
                if [
                    "initial",
                    "inherit",
                    "unset",
                    "revert",
                    "revert-layer",
                    "default",
                ]
                .iter()
                .any(|keyword| word.eq_ignore_ascii_case(keyword))
                {
                    return Err("quote reserved words in a family name");
                }
                if count != 0 {
                    name.push(' ');
                }
                name.push_str(&word);
                part = next;
                count += 1;
            }
            if name.is_empty() {
                return Err("expected a family name");
            }
            if count == 1 {
                if name.eq_ignore_ascii_case("serif") {
                    return Ok(CssFamily::Serif);
                }
                if name.eq_ignore_ascii_case("sans-serif") {
                    return Ok(CssFamily::SansSerif);
                }
                if name.eq_ignore_ascii_case("monospace") {
                    return Ok(CssFamily::Monospace);
                }
                if name.eq_ignore_ascii_case("system-ui") {
                    return Ok(CssFamily::SystemUi);
                }
            }
            Ok(CssFamily::Named(name.into()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(CssValue::FontFamilies(families.into()))
}

fn mark_path(input: &str) -> Result<CssValue, &'static str> {
    const EXPECTED: &str = "expected path(\"...\") and optionally fill or stroke";
    let parts = space_values(input)?;
    let (shape, filled) = match *parts.as_slice() {
        [shape] => (shape, None),
        [shape, paint] if paint.eq_ignore_ascii_case("fill") => (shape, Some(true)),
        [shape, paint] if paint.eq_ignore_ascii_case("stroke") => (shape, Some(false)),
        _ => return Err(EXPECTED),
    };
    let Some((_, data)) = function(shape).filter(|(name, _)| name.eq_ignore_ascii_case("path"))
    else {
        return Err(EXPECTED);
    };
    let path = path_data::parse(&parse_css_string(skip_trivia(data)?.0)?)?;
    Ok(CssValue::Mark(Rc::new(crate::style::MarkPath {
        path,
        filled,
    })))
}

/// Reads the functions of a transform, which go in the order that they are
/// applied in from the last one on.
fn transform(input: &str) -> Result<Option<Rc<crate::transform::Transform>>, String> {
    if input.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let mut transform = crate::transform::Transform::new();
    let mut ranks = 0;
    for part in space_values(input)? {
        let (name, inner) =
            function(part).ok_or("expected none or functions such as rotate(5deg)")?;
        let name = name.to_ascii_lowercase();
        let (rank, first, most) = match name.as_str() {
            "translate" => (1, 0, 2),
            "translatex" => (1, 0, 1),
            "translatey" => (1, 1, 1),
            "rotate" => (2, 2, 1),
            "skew" => (3, 3, 2),
            "skewx" => (3, 3, 1),
            "skewy" => (3, 4, 1),
            "scale" => (4, 5, 2),
            "scalex" => (4, 5, 1),
            "scaley" => (4, 6, 1),
            _ => return Err(format!("'{name}()' is not supported in a transform")),
        };
        if rank <= ranks {
            return Err(
                "a transform takes each of translate, rotate, skew and scale once, in this order"
                    .into(),
            );
        }
        ranks = rank;
        let values = comma_values(inner)?;
        if values.len() > most {
            return Err(format!("'{name}()' has too many values"));
        }
        for (at, value) in values.iter().enumerate() {
            transform.parts[first + at] = match rank {
                1 => match length(value, false, false, true)? {
                    CssLength::Px(value) => value,
                    _ => return Err("a transform moves by lengths in px".into()),
                },
                4 => number(value)?,
                _ => super::gradient::angle(value).ok_or("expected an angle such as 45deg")?,
            };
        }
        if name == "scale" && values.len() == 1 {
            transform.parts[6] = transform.parts[5];
        }
    }
    Ok(Some(Rc::new(transform)))
}

/// Reads the functions of a filter, in the order that they are applied in.
fn filter(input: &str) -> Result<Option<Rc<crate::filter::Filter>>, String> {
    if input.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let mut filter = crate::filter::Filter::new();
    for part in space_values(input)? {
        let (name, inner) = function(part).ok_or("expected none or functions such as blur(4px)")?;
        let name = name.to_ascii_lowercase();
        if name == "blur" {
            filter = match length(inner, false, false, false)? {
                CssLength::Px(radius) => filter.blur(radius),
                _ => return Err("the radius of a blur is in px".into()),
            };
            continue;
        }
        let share = match inner.strip_suffix('%') {
            Some(percent) => number(percent)? / 100.0,
            None => number(inner)?,
        };
        if share < 0.0 {
            return Err(format!("'{name}()' takes no negative number"));
        }
        filter = match name.as_str() {
            "brightness" => filter.brightness(share),
            "contrast" => filter.contrast(share),
            "grayscale" => filter.grayscale(share),
            "saturate" => filter.saturate(share),
            _ => return Err(format!("'{name}()' is not supported in a filter")),
        };
    }
    Ok(Some(Rc::new(filter)))
}

/// Reads the point that a transform leaves in place, as shares of the box.
fn origin(input: &str) -> Result<crate::geometry::Point, String> {
    match super::gradient::place(&space_values(input)?)? {
        [CssLength::Percent(x), CssLength::Percent(y)] => Ok(crate::geometry::Point {
            x: x / 100.0,
            y: y / 100.0,
        }),
        _ => Err("the origin of a transform is in percent of the box".into()),
    }
}

/// The cursors by their names.
const CURSORS: &[(&str, Option<crate::window::Cursor>)] = {
    use crate::window::{Cursor, ResizeEdge};
    &[
        ("auto", None),
        ("default", Some(Cursor::Default)),
        ("pointer", Some(Cursor::Pointer)),
        ("text", Some(Cursor::Text)),
        ("none", Some(Cursor::Hidden)),
        ("col-resize", Some(Cursor::ColumnResize)),
        ("row-resize", Some(Cursor::RowResize)),
        ("n-resize", Some(Cursor::Resize(ResizeEdge::North))),
        ("e-resize", Some(Cursor::Resize(ResizeEdge::East))),
        ("s-resize", Some(Cursor::Resize(ResizeEdge::South))),
        ("w-resize", Some(Cursor::Resize(ResizeEdge::West))),
        ("ne-resize", Some(Cursor::Resize(ResizeEdge::NorthEast))),
        ("nw-resize", Some(Cursor::Resize(ResizeEdge::NorthWest))),
        ("se-resize", Some(Cursor::Resize(ResizeEdge::SouthEast))),
        ("sw-resize", Some(Cursor::Resize(ResizeEdge::SouthWest))),
    ]
};

/// The most characters `content` holds, which is plenty for a sign.
const CONTENT_LIMIT: usize = 64;

fn content(input: &str) -> Result<CssValue, &'static str> {
    let text = parse_css_string(input)?;
    if text.chars().nth(CONTENT_LIMIT).is_some() {
        return Err("the content of a sign exceeds 64 characters");
    }
    Ok(CssValue::Text(text.into()))
}

/// Parses springs separated by commas, each for the property it names or for
/// all of them. A later one wins.
fn transition(input: &str) -> Result<CssValue, String> {
    let mut springs = Springs::default();
    for part in comma_values(input)? {
        let (mut value, mut name) = (None, None);
        for item in space_values(part)? {
            let doubled = if function(item).is_some() || item.eq_ignore_ascii_case("none") {
                value.replace(spring(item)?).is_some()
            } else {
                name.replace(item).is_some()
            };
            if doubled {
                return Err("expected one property and one spring between two commas".into());
            }
        }
        let value = value.ok_or("expected none or spring(...)")?;
        match name.filter(|name| !name.eq_ignore_ascii_case("all")) {
            None => springs = [value; Moved::ALL.len()],
            Some(name) if name.eq_ignore_ascii_case("background") => {
                springs[Moved::Background as usize] = value;
            }
            Some(name) => {
                let moved = keyword(name, &Moved::ALL, "expected a property that moves")?;
                springs[moved as usize] = value;
            }
        }
    }
    Ok(if springs.iter().all(|spring| *spring == springs[0]) {
        CssValue::Spring(springs[0])
    } else {
        CssValue::Springs(Rc::new(springs))
    })
}

fn spring(input: &str) -> Result<Option<Spring>, &'static str> {
    if input.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let Some((_, contents)) =
        function(input).filter(|(name, _)| name.eq_ignore_ascii_case("spring"))
    else {
        return Err("expected none or spring(...)");
    };
    let contents = trim(contents);
    let value = if contents.eq_ignore_ascii_case("snappy") {
        Spring::SNAPPY
    } else if contents.eq_ignore_ascii_case("smooth") {
        Spring::SMOOTH
    } else if contents.eq_ignore_ascii_case("bouncy") {
        Spring::BOUNCY
    } else {
        let values = space_values(contents)?;
        let &[stiffness, damping, mass] = values.as_slice() else {
            return Err("spring() needs a preset or stiffness, damping and mass");
        };
        let stiffness = number(stiffness)?;
        let damping = number(damping)?;
        let mass = number(mass)?;
        if stiffness <= 0.0 || damping <= 0.0 || mass <= 0.0 {
            return Err("spring stiffness, damping and mass must be positive");
        }
        Spring {
            stiffness,
            damping,
            mass,
        }
    };
    Ok(Some(value))
}

fn duration(input: &str) -> Result<CssValue, &'static str> {
    const EXPECTED: &str = "expected a time in s or ms, such as 0.8s or 800ms";
    let (value, unit) = numeric_prefix(input).ok_or(EXPECTED)?;
    let seconds = if unit.eq_ignore_ascii_case("s") {
        value
    } else if unit.eq_ignore_ascii_case("ms") {
        value / 1000.0
    } else {
        return Err(EXPECTED);
    };
    if seconds < 0.0 {
        return Err("a time cannot be negative");
    }
    std::time::Duration::try_from_secs_f64(seconds)
        .map(CssValue::Duration)
        .map_err(|_| "the time is too long")
}

fn track_size(input: &str) -> Result<TrackSize, &'static str> {
    if input.eq_ignore_ascii_case("auto") {
        return Ok(TrackSize::Auto);
    }
    if input.eq_ignore_ascii_case("min-content") {
        return Ok(TrackSize::MinContent);
    }
    if input.eq_ignore_ascii_case("max-content") {
        return Ok(TrackSize::MaxContent);
    }
    if let Some((value, unit)) = numeric_prefix(input)
        && unit.eq_ignore_ascii_case("fr")
        && value >= 0.0
        && (value as f32).is_finite()
    {
        return Ok(TrackSize::Fr(value as f32));
    }
    match length(input, false, false, false) {
        Ok(CssLength::Px(value)) => Ok(TrackSize::Px(value)),
        _ => Err("expected a grid track in px or fr, auto, min-content or max-content"),
    }
}

fn tracks(input: &str) -> Result<CssValue, &'static str> {
    let tracks = space_values(input)?
        .into_iter()
        .map(|part| {
            if let Some((_, inner)) =
                function(part).filter(|(name, _)| name.eq_ignore_ascii_case("minmax"))
            {
                let sides = comma_values(inner)?;
                let &[min, max] = sides.as_slice() else {
                    return Err("minmax() needs a minimum and maximum separated by a comma");
                };
                let min = track_size(min)?;
                if matches!(min, TrackSize::Fr(_)) {
                    return Err("the minimum of minmax() cannot be a fraction");
                }
                return Ok(Track::MinMax(min, track_size(max)?));
            }
            Ok(match track_size(part)? {
                TrackSize::Auto => Track::Auto,
                TrackSize::Px(n) => Track::Px(n),
                TrackSize::Fr(n) => Track::Fr(n),
                TrackSize::MinContent => Track::MinContent,
                TrackSize::MaxContent => Track::MaxContent,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(CssValue::Tracks(tracks.into()))
}

fn keyword<T: Copy>(input: &str, choices: &[(&str, T)], error: &str) -> Result<T, String> {
    choices
        .iter()
        .find_map(|(word, value)| input.eq_ignore_ascii_case(word).then_some(*value))
        .ok_or_else(|| {
            let names: Vec<_> = choices.iter().map(|&(name, _)| name).collect();
            keyword_error(input, &names, error)
        })
}

fn has_keyword_hint(message: &str, input: &str) -> bool {
    message.len() > input.len() + "unknown value ''".len()
}

fn keyword_error(input: &str, choices: &[&str], fallback: &str) -> String {
    let hint = unknown_name("value", input, choices);
    if has_keyword_hint(&hint, input) || fallback.is_empty() {
        hint
    } else {
        fallback.to_owned()
    }
}

fn parse_non_global(prop: &Property, input: &str) -> Result<Values, String> {
    use CssValue as V;
    let canonical = match prop {
        Background => &BackgroundColor,
        TextDecoration => &TextDecorationLine,
        other => other,
    };
    let value = match canonical {
        BackgroundColor | Color => paint(input)?,
        BorderStyle => {
            return border_style(input)
                .map_err(|error| keyword_error(input, &["solid", "none"], error));
        }
        Border => return border(input),
        BorderTop => return border_side(BorderTopWidth, BorderTopColor, input),
        BorderRight => return border_side(BorderRightWidth, BorderRightColor, input),
        BorderBottom => return border_side(BorderBottomWidth, BorderBottomColor, input),
        BorderLeft => return border_side(BorderLeftWidth, BorderLeftColor, input),
        BorderColor => return border_color(input),
        BorderTopColor
        | BorderRightColor
        | BorderBottomColor
        | BorderLeftColor
        | BorderInlineStartColor
        | BorderInlineEndColor => V::Color(component_color(input)?),
        BorderDash => dash(input)?,
        BorderWidth => {
            return expand_edges(BORDER_EDGES, input, false, false, false).map_err(str::to_owned);
        }
        BorderRadius => {
            return expand_edges(CORNERS, input, false, false, false).map_err(str::to_owned);
        }
        BorderTopWidth
        | BorderRightWidth
        | BorderBottomWidth
        | BorderLeftWidth
        | BorderInlineStartWidth
        | BorderInlineEndWidth
        | BorderTopLeftRadius
        | BorderTopRightRadius
        | BorderBottomLeftRadius
        | BorderBottomRightRadius
        | BorderStartStartRadius
        | BorderStartEndRadius
        | BorderEndEndRadius
        | BorderEndStartRadius
        | StrokeWidth => V::Length(length(input, false, false, false)?),
        StrokeLinecap => V::LineCap(keyword(
            input,
            &[
                ("butt", LineCap::Butt),
                ("round", LineCap::Round),
                ("square", LineCap::Square),
            ],
            "expected butt, round or square",
        )?),
        StrokeLinejoin => V::LineJoin(keyword(
            input,
            &[
                ("miter", LineJoin::Miter),
                ("round", LineJoin::Round),
                ("bevel", LineJoin::Bevel),
            ],
            "expected miter, round or bevel",
        )?),
        MarkPath => mark_path(input)?,
        Content => content(input)?,
        BoxShadow => shadows(input)?,
        Opacity => V::Number(number(input)?.clamp(0.0, 1.0)),
        TextDecorationLine => text_lines(input)?,
        FontStyle => V::Bool(keyword(
            input,
            &[("normal", false), ("italic", true)],
            "expected normal or italic",
        )?),
        Padding => {
            return expand_edges(PADDING_EDGES, input, true, false, false).map_err(str::to_owned);
        }
        Margin => {
            return expand_edges(MARGIN_EDGES, input, true, true, true).map_err(str::to_owned);
        }
        Inset => return expand_edges(INSET_EDGES, input, true, true, true).map_err(str::to_owned),
        MarginTop | MarginRight | MarginBottom | MarginLeft | MarginInlineStart
        | MarginInlineEnd | Top | Right | Bottom | Left | InsetInlineStart | InsetInlineEnd => {
            V::Length(length(input, true, true, true)?)
        }
        PaddingTop | PaddingRight | PaddingBottom | PaddingLeft | PaddingInlineStart
        | PaddingInlineEnd | RowGap | ColumnGap => V::Length(length(input, true, false, false)?),
        Gap => {
            let parts = space_values(input)?;
            let (row, column) = match *parts.as_slice() {
                [both] => (both, both),
                [row, column] => (row, column),
                _ => return Err("gap needs one length or a row and column length".into()),
            };
            return Ok(vec![
                (RowGap, V::Length(length(row, true, false, false)?)),
                (ColumnGap, V::Length(length(column, true, false, false)?)),
            ]);
        }
        FontSize => V::Length(length(input, false, false, false)?),
        LetterSpacing if input.eq_ignore_ascii_case("normal") => V::Length(CssLength::Px(0.0)),
        LetterSpacing => V::Length(length(input, false, false, true)?),
        MaxWidth | MaxHeight if input.eq_ignore_ascii_case("none") => V::Length(CssLength::Auto),
        Width | Height | MinWidth | MinHeight | MaxWidth | MaxHeight | FlexBasis => {
            V::Length(length(input, true, true, false)?)
        }
        FontFamily => families(input)?,
        FontWeight => {
            let value = match keyword(input, &[("normal", 400.0), ("bold", 700.0)], "") {
                Ok(value) => value,
                Err(hint) => number(input).map_err(|error| {
                    if has_keyword_hint(&hint, input) {
                        hint
                    } else {
                        error.into()
                    }
                })?,
            };
            if !(100.0..=900.0).contains(&value) || value.fract() != 0.0 {
                return Err("expected a whole font weight from 100 to 900, normal or bold".into());
            }
            V::FontWeight(value as u16)
        }
        TextAlign => V::TextAlign(keyword(
            input,
            &[
                ("start", crate::style::TextAlign::Start),
                ("center", crate::style::TextAlign::Center),
                ("end", crate::style::TextAlign::End),
            ],
            "expected start, center or end",
        )?),
        LineHeight | FlexGrow | FlexShrink => {
            let value = number(input)?;
            if value < 0.0 {
                return Err("expected a nonnegative number".into());
            }
            V::Number(value)
        }
        Transition => transition(input)?,
        Fade => V::Spring(spring(input)?),
        AnimationDuration => duration(input)?,
        Transform | FadeTransform => V::Transform(transform(input)?),
        TransformOrigin => V::Origin(origin(input)?),
        Filter | BackdropFilter => V::Filter(filter(input)?),
        Cursor => V::Cursor(keyword(
            input,
            CURSORS,
            "expected a cursor such as pointer",
        )?),
        Display => {
            if input.eq_ignore_ascii_case("none") {
                return Err("display: none is unsupported; use Element::hidden".into());
            }
            #[cfg(not(feature = "grid"))]
            if input.eq_ignore_ascii_case("grid") {
                return Err("display: grid needs the `grid` cargo feature".into());
            }
            V::Display(keyword(
                input,
                &[
                    ("flex", LayoutDisplay::Flex),
                    #[cfg(feature = "grid")]
                    ("grid", LayoutDisplay::Grid),
                    ("block", LayoutDisplay::Block),
                ],
                "expected flex, grid or block",
            )?)
        }
        FlexDirection => V::Direction(keyword(
            input,
            &[("row", Direction::Row), ("column", Direction::Column)],
            "expected row or column",
        )?),
        FlexWrap => V::Bool(keyword(
            input,
            &[("nowrap", false), ("wrap", true)],
            "expected nowrap or wrap",
        )?),
        AlignSelf if input.eq_ignore_ascii_case("auto") => V::Align(None),
        AlignItems | AlignSelf => V::Align(keyword(
            input,
            &[
                ("start", Some(Align::Start)),
                ("flex-start", Some(Align::Start)),
                ("end", Some(Align::End)),
                ("flex-end", Some(Align::End)),
                ("center", Some(Align::Center)),
                ("stretch", Some(Align::Stretch)),
                ("normal", None),
            ],
            "expected start, end, center or stretch",
        )?),
        JustifyContent => V::Justify(keyword(
            input,
            &[
                ("start", Some(Justify::Start)),
                ("flex-start", Some(Justify::Start)),
                ("end", Some(Justify::End)),
                ("flex-end", Some(Justify::End)),
                ("center", Some(Justify::Center)),
                ("space-between", Some(Justify::SpaceBetween)),
                ("normal", None),
            ],
            "expected start, end, center or space-between",
        )?),
        Position => V::Position(keyword(
            input,
            &[
                ("relative", LayoutPosition::Relative),
                ("absolute", LayoutPosition::Absolute),
            ],
            "expected relative or absolute",
        )?),
        Overflow => V::Overflow(keyword(
            input,
            &[
                ("visible", LayoutOverflow::Visible),
                ("clip", LayoutOverflow::Clip),
                ("scroll", LayoutOverflow::Scroll),
            ],
            "expected visible, clip or scroll",
        )?),
        GridTemplateColumns | GridTemplateRows => tracks(input)?,
        GridColumn | GridRow => {
            let parts = space_values(input)?;
            let &[span, value] = parts.as_slice() else {
                return Err("expected span and a positive whole count".into());
            };
            if !span.eq_ignore_ascii_case("span") {
                return Err("expected span".into());
            }
            let value = value
                .parse::<u16>()
                .map_err(|_| "expected a grid span from 1 to 65535")?;
            if value == 0 {
                return Err("expected a grid span from 1 to 65535".into());
            }
            V::Span(value)
        }
        Background | TextDecoration | Custom(_) => return Err("unsupported property form".into()),
    };
    Ok(vec![(canonical.clone(), value)])
}

#[cfg(test)]
#[path = "property_tests.rs"]
mod tests;
