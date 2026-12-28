//! Parses literal colors and retains colors that need node or system values.

use crate::sort::sort_by_key;
use std::rc::Rc;

use crate::geometry::Color;

const MAX_COLOR_DEPTH: u32 = 32;

type Channels = [f64; 3];

/// An 8-bit literal or an expression that needs the computed color context.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CssColor {
    /// A fully resolved color in sRGB.
    Literal(Color),
    /// The computed text color of the node.
    CurrentColor,
    /// The configured system accent color.
    AccentColor,
    /// The configured foreground for the accent color.
    AccentColorText,
    /// A color function with one or more contextual inputs.
    Deferred(Rc<ColorExpr>),
}

impl CssColor {
    /// Which of `currentColor`, `AccentColor` and `AccentColorText` are read.
    pub(super) fn inputs(&self) -> [bool; 3] {
        match self {
            Self::Literal(_) => [false; 3],
            Self::CurrentColor => [true, false, false],
            Self::AccentColor => [false, true, false],
            Self::AccentColorText => [false, false, true],
            Self::Deferred(expression) => expression.inputs(true),
        }
    }

    /// Resolves the contextual inputs, rounding the resulting channels once.
    pub(crate) fn resolve(&self, current: Color, accent: Color, accent_text: Color) -> Color {
        match self {
            Self::Literal(color) => *color,
            Self::CurrentColor => current,
            Self::AccentColor => accent,
            Self::AccentColorText => accent_text,
            Self::Deferred(expression) => {
                expression.sample([current, accent, accent_text]).to_color()
            }
        }
    }
}

/// Holds full-precision components until the complete expression is evaluated.
#[derive(Clone, Debug)]
pub(crate) struct ColorExpr(Expr);

/// A computed mix keeps its independent weight and opacity. Inputs
/// discarded by normalization cannot distinguish its live samples.
impl PartialEq for ColorExpr {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (
                Expr::Mix {
                    space,
                    first,
                    second,
                    second_weight,
                    opacity,
                },
                Expr::Mix {
                    space: other_space,
                    first: left,
                    second: right,
                    second_weight: weight,
                    opacity: alpha,
                },
            ) => {
                space == other_space
                    && second_weight == weight
                    && opacity == alpha
                    && (*weight == 1.0 || first == left)
                    && (*weight == 0.0 || second == right)
            }
            _ => self.0 == other.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Expr {
    Sample(Sample),
    Current,
    Accent,
    AccentText,
    Contrast(Box<ColorExpr>),
    Mix {
        space: Space,
        first: Box<ColorExpr>,
        second: Box<ColorExpr>,
        second_weight: f64,
        opacity: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample {
    rgb: Channels,
    alpha: f64,
}

pub(super) fn contrast_color(color: Color) -> Color {
    Sample::from_color(color).contrast().to_color()
}

impl Sample {
    fn from_color(color: Color) -> Self {
        Self {
            rgb: [color.r, color.g, color.b].map(|v| f64::from(v) / 255.0),
            alpha: f64::from(color.a) / 255.0,
        }
    }

    fn to_color(self) -> Color {
        let channel = |n: f64| (n.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let [r, g, b] = self.rgb.map(channel);
        Color::rgba(r, g, b, channel(self.alpha))
    }

    fn contrast(self) -> Self {
        let [r, g, b] = self.rgb.map(|n| srgb_to_linear(n.clamp(0.0, 1.0)));
        let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let black_ratio = (luminance + 0.05) / 0.05;
        let white_ratio = 1.05 / (luminance + 0.05);
        Self::from_color(if white_ratio >= black_ratio {
            Color::WHITE
        } else {
            Color::BLACK
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Space {
    Srgb,
    Linear,
    Oklab,
}

impl Space {
    fn components(self, rgb: Channels) -> Channels {
        match self {
            Self::Srgb => rgb,
            Self::Linear => rgb.map(srgb_to_linear),
            Self::Oklab => linear_to_oklab(rgb.map(srgb_to_linear)),
        }
    }

    fn to_srgb(self, components: Channels) -> Channels {
        match self {
            Self::Srgb => components,
            Self::Linear => components.map(linear_to_srgb),
            Self::Oklab => oklab_to_linear(components).map(linear_to_srgb),
        }
    }

    fn mix(self, first: Sample, second: Sample, second_weight: f64, opacity: f64) -> Sample {
        let first = (
            self.components(first.rgb),
            first.alpha * (1.0 - second_weight),
        );
        let second = (self.components(second.rgb), second.alpha * second_weight);
        let alpha = first.1 + second.1;
        if alpha == 0.0 {
            return Sample::from_color(Color::TRANSPARENT);
        }
        let left = first.1 / alpha;
        let right = second.1 / alpha;
        let [a, b, c] = first.0;
        let [x, y, z] = second.0;
        Sample {
            rgb: self.to_srgb([
                (a * left) + (x * right),
                (b * left) + (y * right),
                (c * left) + (z * right),
            ]),
            alpha: alpha * opacity,
        }
    }
}

impl ColorExpr {
    fn inputs(&self, contributing_only: bool) -> [bool; 3] {
        match &self.0 {
            Expr::Sample(_) => [false; 3],
            Expr::Current => [true, false, false],
            Expr::Accent => [false, true, false],
            Expr::AccentText => [false, false, true],
            Expr::Contrast(color) => color.inputs(contributing_only),
            Expr::Mix {
                first,
                second_weight: 0.0,
                ..
            } if contributing_only => first.inputs(true),
            Expr::Mix {
                second,
                second_weight: 1.0,
                ..
            } if contributing_only => second.inputs(true),
            Expr::Mix { first, second, .. } => {
                let left = first.inputs(contributing_only);
                let right = second.inputs(contributing_only);
                std::array::from_fn(|i| left[i] || right[i])
            }
        }
    }

    fn sample(&self, context: [Color; 3]) -> Sample {
        match &self.0 {
            Expr::Sample(color) => *color,
            Expr::Current => Sample::from_color(context[0]),
            Expr::Accent => Sample::from_color(context[1]),
            Expr::AccentText => Sample::from_color(context[2]),
            Expr::Contrast(color) => color.sample(context).contrast(),
            Expr::Mix {
                space,
                first,
                second,
                second_weight,
                opacity,
            } => space.mix(
                first.sample(context),
                second.sample(context),
                *second_weight,
                *opacity,
            ),
        }
    }
}

/// Parses one complete color value, rejecting unsupported or trailing syntax.
///
/// # Errors
///
/// Returns a message for malformed colors and color functions nested more
/// than 32 levels deep.
pub(crate) fn parse_color(input: &str) -> Result<CssColor, &'static str> {
    let expression = parse_expr(input, 0, &mut |_| {})?;
    Ok(match expression.0 {
        Expr::Sample(color) => CssColor::Literal(color.to_color()),
        Expr::Current => CssColor::CurrentColor,
        Expr::Accent => CssColor::AccentColor,
        Expr::AccentText => CssColor::AccentColorText,
        _ => {
            let contextual = expression.inputs(false) != [false; 3];
            let color = CssColor::Deferred(Rc::new(expression));
            if contextual {
                color
            } else {
                CssColor::Literal(color.resolve(Color::BLACK, Color::BLACK, Color::WHITE))
            }
        }
    })
}

/// Suggests the nearest supported color keyword or function name, if close.
pub(super) fn color_hint(input: &str) -> Option<&'static str> {
    let input = trim(input);
    let (word, function) = input
        .split_once('(')
        .map_or((input, false), |(name, _)| (name, true));
    if word.is_empty()
        || word.len() > 22
        || !word.bytes().all(|c| c.is_ascii_alphabetic() || c == b'-')
    {
        return None;
    }
    let word = word.to_ascii_lowercase();
    let mut best = None;
    let mut compare = |spelling: &'static str, display: &'static str| {
        if let Some(distance) =
            super::selector::nearby_distance(word.as_bytes(), spelling.as_bytes())
        {
            let candidate = (distance, display);
            if best.is_none_or(|previous| candidate < previous) {
                best = Some(candidate);
            }
        }
    };
    if function {
        for name in [
            "rgb",
            "rgba",
            "hsl",
            "hsla",
            "oklab",
            "oklch",
            "contrast-color",
            "color-mix",
        ] {
            compare(name, name);
        }
    } else {
        for &(name, _) in NAMED_COLORS {
            compare(name, name);
        }
        for (spelling, display) in [
            ("transparent", "transparent"),
            ("currentcolor", "currentColor"),
            ("accentcolor", "AccentColor"),
            ("accentcolortext", "AccentColorText"),
        ] {
            compare(spelling, display);
        }
    }
    best.and_then(|(distance, name)| (distance != 0).then_some(name))
}

fn trim(input: &str) -> &str {
    input.trim_matches(|c: char| c.is_ascii_whitespace())
}

/// A raw substitution can supply multiple components of a border or
/// mix. Keep the positions of its inputs until the use site can select
/// just the winning color and its contributing stops.
pub(super) fn needs_positions(value: &str) -> bool {
    if value.ends_with('%') && !value.contains(',') {
        return false;
    }
    let normalized;
    let value = if value
        .split("/*")
        .skip(1)
        .any(|tail| !tail.starts_with("*/"))
    {
        let Ok(text) = super::value::comment_boundaries(value) else {
            return false;
        };
        normalized = text;
        trim(&normalized)
    } else {
        value
    };
    matches!(split_component(value, true), Ok(Some(_)))
}

/// Common interior percentages cannot discard either stop. Leave
/// endpoints, weights small enough to round away and uncertain token
/// boundaries for the actual color parser after substitution.
pub(super) fn may_discard_stop(mut text: &str) -> bool {
    while let Some((before, after)) = text.split_once('%') {
        let word = before
            .rsplit_once(|c: char| c.is_ascii_whitespace())
            .map_or(before, |(_, weight)| weight);
        if !number(word).is_ok_and(|percent| percent > 100.0 * f64::EPSILON && percent < 100.0) {
            return true;
        }
        text = after;
    }
    false
}

/// Spans of complete stops with zero normalized weight, including
/// those whose weight was implicit on one side of the mix.
pub(super) fn inactive_stops(input: &str) -> Vec<std::ops::Range<usize>> {
    let mut stops = Vec::new();
    let start = input.as_ptr().addr();
    let mut record = |stop: &str| {
        let offset = stop.as_ptr().addr() - start;
        stops.push(offset..offset + stop.len());
    };
    if parse_expr(input, 0, &mut record).is_err() {
        return Vec::new();
    }
    sort_by_key(&mut stops, |span| span.start);
    stops
}

fn parse_expr(
    input: &str,
    depth: u32,
    inactive: &mut dyn FnMut(&str),
) -> Result<ColorExpr, &'static str> {
    let input = trim(input);
    if let Some(hex) = input.strip_prefix('#') {
        return hex_color(hex).map(|c| ColorExpr(Expr::Sample(Sample::from_color(c))));
    }
    let kind = if let Some((name, arguments)) = input.split_once('(') {
        if depth >= MAX_COLOR_DEPTH {
            return Err("color functions nest at most 32 levels deep");
        }
        let body = arguments
            .strip_suffix(')')
            .ok_or("color function is missing a closing parenthesis")?;
        match name.to_ascii_lowercase().as_str() {
            "rgb" | "rgba" => Expr::Sample(rgb(body)?),
            "hsl" | "hsla" => Expr::Sample(hsl(body)?),
            "oklab" => Expr::Sample(ok_color(body, false)?),
            "oklch" => Expr::Sample(ok_color(body, true)?),
            "contrast-color" => Expr::Contrast(Box::new(parse_expr(body, depth + 1, inactive)?)),
            "color-mix" => parse_mix(body, depth + 1, inactive)?,
            _ => return Err("unknown color function"),
        }
    } else {
        match input.to_ascii_lowercase().as_str() {
            "transparent" => Expr::Sample(Sample::from_color(Color::TRANSPARENT)),
            "currentcolor" => Expr::Current,
            "accentcolor" => Expr::Accent,
            "accentcolortext" => Expr::AccentText,
            keyword => {
                let rgb = named_color(keyword).ok_or("unknown color name")?;
                let [_, r, g, b] = rgb.to_be_bytes();
                Expr::Sample(Sample::from_color(Color::rgb(r, g, b)))
            }
        }
    };
    Ok(ColorExpr(kind))
}

fn hex_color(hex: &str) -> Result<Color, &'static str> {
    let mut values = [0u8; 4];
    values[3] = 255;
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err("hex colors contain only hexadecimal digits"),
    };
    match hex.len() {
        3 | 4 => {
            for (value, byte) in values.iter_mut().zip(hex.bytes()) {
                *value = digit(byte)? * 17;
            }
        }
        6 | 8 => {
            for (value, pair) in values.iter_mut().zip(hex.as_bytes().as_chunks::<2>().0) {
                *value = digit(pair[0])? * 16 + digit(pair[1])?;
            }
        }
        _ => return Err("hex colors have 3, 4, 6, or 8 digits"),
    }
    let [r, g, b, a] = values;
    Ok(Color::rgba(r, g, b, a))
}

fn take_digits(bytes: &mut &[u8]) -> bool {
    let count = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    *bytes = &bytes[count..];
    count != 0
}

fn skip_sign(bytes: &mut &[u8]) {
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        *bytes = &bytes[1..];
    }
}

fn number(text: &str) -> Result<f64, &'static str> {
    let mut bytes = text.as_bytes();
    skip_sign(&mut bytes);
    let integer = take_digits(&mut bytes);
    if bytes.first() == Some(&b'.') {
        bytes = &bytes[1..];
        if !take_digits(&mut bytes) {
            return Err("expected digits after the decimal point");
        }
    } else if !integer {
        return Err("expected a number");
    }
    if matches!(bytes.first(), Some(b'e' | b'E')) {
        bytes = &bytes[1..];
        skip_sign(&mut bytes);
        if !take_digits(&mut bytes) {
            return Err("expected digits in the exponent");
        }
    }
    if !bytes.is_empty() {
        return Err("expected a number");
    }
    text.parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or("expected a finite number")
}

fn fraction(text: &str, unit: f64) -> Result<f64, &'static str> {
    if let Some(percent) = text.strip_suffix('%') {
        Ok(number(percent)? / 100.0)
    } else {
        Ok(number(text)? / unit)
    }
}

fn angle(text: &str) -> Result<f64, &'static str> {
    let text = text.to_ascii_lowercase();
    for (suffix, cycle) in [
        ("grad", 400.0),
        ("rad", std::f64::consts::TAU),
        ("turn", 1.0),
        ("deg", 360.0),
    ] {
        if let Some(n) = text.strip_suffix(suffix) {
            return Ok(number(n)?.rem_euclid(cycle) / cycle);
        }
    }
    Ok(number(&text)?.rem_euclid(360.0) / 360.0)
}

fn three<'a>(parts: &mut impl Iterator<Item = &'a str>) -> Result<[&'a str; 3], &'static str> {
    let error = "expected exactly three color components";
    Ok([
        parts.next().ok_or(error)?,
        parts.next().ok_or(error)?,
        parts.next().ok_or(error)?,
    ])
}

struct Components<'a> {
    channels: [&'a str; 3],
    alpha: f64,
    commas: bool,
}

fn components(body: &str, allow_commas: bool) -> Result<Components<'_>, &'static str> {
    let commas = body.contains(',');
    let (channels, alpha) = if commas {
        if !allow_commas || body.contains('/') {
            return Err("unexpected comma in a color function");
        }
        let mut parts = body.split(',').map(trim);
        let channels = three(&mut parts)?;
        let alpha = parts.next();
        if parts.next().is_some() {
            return Err("unexpected extra color component");
        }
        (channels, alpha)
    } else {
        let (channels, alpha) = body
            .split_once('/')
            .map_or((body, None), |(values, alpha)| (values, Some(trim(alpha))));
        let mut parts = channels.split_ascii_whitespace();
        let channels = three(&mut parts)?;
        if parts.next().is_some() {
            return Err("unexpected extra color component");
        }
        (channels, alpha)
    };
    Ok(Components {
        channels,
        alpha: alpha
            .map(|part| fraction(part, 1.0))
            .transpose()?
            .unwrap_or(1.0)
            .clamp(0.0, 1.0),
        commas,
    })
}

fn rgb(body: &str) -> Result<Sample, &'static str> {
    let Components {
        channels: [r, g, b],
        alpha,
        commas,
    } = components(body, true)?;
    if commas && (r.ends_with('%') != g.ends_with('%') || g.ends_with('%') != b.ends_with('%')) {
        return Err("comma-separated RGB channels must use the same units");
    }
    Ok(Sample {
        rgb: [
            fraction(r, 255.0)?,
            fraction(g, 255.0)?,
            fraction(b, 255.0)?,
        ]
        .map(|n| n.clamp(0.0, 1.0)),
        alpha,
    })
}

fn hsl(body: &str) -> Result<Sample, &'static str> {
    let Components {
        channels: [h, s, l],
        alpha,
        commas,
    } = components(body, true)?;
    if commas && (!s.ends_with('%') || !l.ends_with('%')) {
        return Err("comma-separated HSL saturation and lightness require percentages");
    }
    let hue = angle(h)?;
    let saturation = fraction(s, 100.0)?.clamp(0.0, 1.0);
    let lightness = fraction(l, 100.0)?.clamp(0.0, 1.0);
    let amplitude = saturation * lightness.min(1.0 - lightness);
    let channel = |offset: f64| {
        let wave = (offset + hue * 12.0) % 12.0;
        lightness - amplitude * (wave - 3.0).min(9.0 - wave).clamp(-1.0, 1.0)
    };
    Ok(Sample {
        rgb: [channel(0.0), channel(8.0), channel(4.0)],
        alpha,
    })
}

fn ok_color(body: &str, polar: bool) -> Result<Sample, &'static str> {
    let Components {
        channels: [l, a, b],
        alpha,
        ..
    } = components(body, false)?;
    let lightness = fraction(l, 1.0)?.clamp(0.0, 1.0);
    let axis = |value: &str| {
        if let Some(percent) = value.strip_suffix('%') {
            Ok((number(percent)? / 100.0) * 0.4)
        } else {
            number(value)
        }
    };
    let (a, b) = if polar {
        let chroma = axis(a)?.max(0.0);
        let radians = angle(b)? * std::f64::consts::TAU;
        (chroma * radians.cos(), chroma * radians.sin())
    } else {
        (axis(a)?, axis(b)?)
    };
    let rgb = Space::Oklab.to_srgb([lightness, a, b]);
    if !rgb.into_iter().all(f64::is_finite) {
        return Err("color coordinates are outside the numeric range");
    }
    Ok(Sample { rgb, alpha })
}

fn split_at_comma(input: &str) -> Result<Option<(&str, &str)>, &'static str> {
    split_component(input, false)
}

fn split_component(input: &str, space: bool) -> Result<Option<(&str, &str)>, &'static str> {
    let mut depth = 0u32;
    for (at, byte) in input.bytes().enumerate() {
        match byte {
            b'(' => {
                depth += 1;
                if depth > MAX_COLOR_DEPTH {
                    return Err("color functions nest at most 32 levels deep");
                }
            }
            b')' => {
                depth = depth
                    .checked_sub(1)
                    .ok_or("unmatched closing parenthesis in color function")?;
            }
            _ if depth == 0
                && (byte == b','
                    || (space
                        && (byte.is_ascii_whitespace()
                            || (byte == b'/' && input[at..].starts_with("/**/"))))) =>
            {
                return Ok(Some((&input[..at], &input[at + 1..])));
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err("unclosed parenthesis in color function");
    }
    Ok(None)
}

fn mix_stop(
    input: &str,
    depth: u32,
    inactive: &mut dyn FnMut(&str),
) -> Result<(Box<ColorExpr>, Option<f64>), &'static str> {
    let input = trim(input);
    if let Some((color, percent)) = input.rsplit_once(|c: char| c.is_ascii_whitespace())
        && let Some(percent) = percent.strip_suffix('%')
    {
        let weight = number(percent)? / 100.0;
        if !(0.0..=1.0).contains(&weight) {
            return Err("color-mix weights must be between 0% and 100%");
        }
        return Ok((Box::new(parse_expr(color, depth, inactive)?), Some(weight)));
    }
    Ok((Box::new(parse_expr(input, depth, inactive)?), None))
}

fn parse_mix(body: &str, depth: u32, inactive: &mut dyn FnMut(&str)) -> Result<Expr, &'static str> {
    let error = "color-mix expects a color space and two comma-separated colors";
    let (space, stops) = split_at_comma(body)?.ok_or(error)?;
    let (first, second) = split_at_comma(stops)?.ok_or(error)?;
    if split_at_comma(second)?.is_some() {
        return Err(error);
    }
    let mut space = space.split_ascii_whitespace();
    if !space
        .next()
        .is_some_and(|word| word.eq_ignore_ascii_case("in"))
    {
        return Err("color-mix requires an interpolation color space after in");
    }
    let space_name = space.next().ok_or(error)?;
    if space.next().is_some() {
        return Err("unsupported color-mix interpolation mode");
    }
    let space = match space_name.to_ascii_lowercase().as_str() {
        "srgb" => Space::Srgb,
        "srgb-linear" => Space::Linear,
        "oklab" => Space::Oklab,
        _ => return Err("color-mix supports srgb, srgb-linear and oklab"),
    };
    let (left, one) = mix_stop(first, depth, inactive)?;
    let (right, two) = mix_stop(second, depth, inactive)?;
    let (one, two) = match (one, two) {
        (Some(one), Some(two)) => (one, two),
        (Some(one), None) => (one, 1.0 - one),
        (None, Some(two)) => (1.0 - two, two),
        (None, None) => (0.5, 0.5),
    };
    let total = one + two;
    if total == 0.0 {
        return Err("color-mix weights cannot both be zero");
    }
    let second_weight = two / total;
    if second_weight == 0.0 {
        inactive(second);
    } else if second_weight == 1.0 {
        inactive(first);
    }
    Ok(Expr::Mix {
        space,
        first: left,
        second: right,
        second_weight,
        opacity: total.min(1.0),
    })
}

fn srgb_to_linear(value: f64) -> f64 {
    let absolute = value.abs();
    if absolute <= 0.04045 {
        value / 12.92
    } else {
        ((absolute + 0.055) / 1.055).powf(2.4).copysign(value)
    }
}

fn linear_to_srgb(value: f64) -> f64 {
    let absolute = value.abs();
    if absolute <= 0.0031308 {
        value * 12.92
    } else {
        (1.055 * absolute.powf(1.0 / 2.4) - 0.055).copysign(value)
    }
}

fn linear_to_oklab([r, g, b]: Channels) -> Channels {
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

fn oklab_to_linear([l, a, b]: Channels) -> Channels {
    let long = (l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let medium = (l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let short = (l - 0.0894841775 * a - 1.2914855480 * b).powi(3);
    [
        4.0767416621 * long - 3.3077115913 * medium + 0.2309699292 * short,
        -1.2684380046 * long + 2.6097574011 * medium - 0.3413193965 * short,
        -0.0041960863 * long - 0.7034186147 * medium + 1.7076147010 * short,
    ]
}

const NAMED_COLORS: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("black", 0x000000),
    ("blanchedalmond", 0xffebcd),
    ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("navy", 0x000080),
    ("oldlace", 0xfdf5e6),
    ("olive", 0x808000),
    ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];

fn named_color(keyword: &str) -> Option<u32> {
    let position = NAMED_COLORS
        .binary_search_by_key(&keyword, |(name, _)| *name)
        .ok()?;
    Some(NAMED_COLORS[position].1)
}

#[cfg(test)]
#[path = "color_tests.rs"]
mod tests;
