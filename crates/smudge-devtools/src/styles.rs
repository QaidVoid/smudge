//! A node's style written as the inspector lists it: one line for each
//! property that differs from the default, in a short form.

use smudge_core::style::{EdgeValues, Edges, Length, Style};
use smudge_core::theme::{ColorValue, CornerValues, LengthValue, RadiusValue, Spacing};

/// Returns a line for each property of `style` that differs from the
/// default style's: its name and its value.
pub(crate) fn style_lines(style: &Style) -> Vec<(&'static str, String)> {
    let base = Style::default();
    let (layout, was) = (&style.layout, &base.layout);
    let mut lines = Vec::new();
    let mut add = |name: &'static str, changed: bool, value: String| {
        if changed {
            lines.push((name, value));
        }
    };
    add(
        "display",
        layout.display != was.display,
        format!("{:?}", layout.display),
    );
    add(
        "hidden",
        layout.hidden != was.hidden,
        layout.hidden.to_string(),
    );
    add(
        "direction",
        layout.direction != was.direction,
        format!("{:?}", layout.direction),
    );
    add("wrap", layout.wrap != was.wrap, layout.wrap.to_string());
    add("grow", layout.grow != was.grow, layout.grow.to_string());
    add(
        "shrink",
        layout.shrink != was.shrink,
        layout.shrink.to_string(),
    );
    for (name, value, default) in [
        ("basis", layout.basis, was.basis),
        ("width", layout.width, was.width),
        ("height", layout.height, was.height),
        ("min width", layout.min_width, was.min_width),
        ("min height", layout.min_height, was.min_height),
        ("max width", layout.max_width, was.max_width),
        ("max height", layout.max_height, was.max_height),
    ] {
        add(name, value != default, length(value));
    }
    add(
        "padding",
        layout.padding != was.padding,
        edges(layout.padding, length_value),
    );
    add(
        "margin",
        layout.margin != was.margin,
        edges(layout.margin, length_value),
    );
    add("gap", layout.gap != was.gap, gap(layout.gap));
    add(
        "align items",
        layout.align_items != was.align_items,
        layout
            .align_items
            .map_or_else(|| String::from("default"), |align| format!("{align:?}")),
    );
    add(
        "align self",
        layout.align_self != was.align_self,
        layout
            .align_self
            .map_or_else(|| String::from("default"), |align| format!("{align:?}")),
    );
    add(
        "justify",
        layout.justify_content != was.justify_content,
        layout
            .justify_content
            .map_or_else(|| String::from("default"), |justify| format!("{justify:?}")),
    );
    add(
        "position",
        layout.position != was.position,
        format!("{:?}", layout.position),
    );
    add(
        "inset",
        layout.inset != was.inset,
        edges(layout.inset, length),
    );
    add(
        "border",
        layout.border_width != was.border_width,
        edges(layout.border_width, pixels),
    );
    add(
        "overflow",
        layout.overflow != was.overflow,
        format!("{:?}", layout.overflow),
    );
    let (paint, was) = (&style.paint, &base.paint);
    for (name, value, default) in [
        ("background", paint.background, was.background),
        ("border color", paint.border_color, was.border_color),
        ("text color", style.text.color, base.text.color),
    ] {
        add(
            name,
            value != default,
            value.map_or_else(|| String::from("none"), color),
        );
    }
    add(
        "underline",
        paint.underline != was.underline,
        if paint.underline {
            String::from("on")
        } else {
            String::from("off")
        },
    );
    add(
        "radius",
        paint.corner_radius != was.corner_radius,
        radii(paint.corner_radius),
    );
    add(
        "opacity",
        paint.opacity != was.opacity,
        paint.opacity.to_string(),
    );
    lines
}

/// Writes a length as `12px`, `1.5em`, `2lh`, `50%` or `auto`.
fn length(length: Length) -> String {
    match length {
        Length::Px(value) => pixels(value),
        Length::Em(value) => format!("{value}em"),
        Length::Lh(value) => format!("{value}lh"),
        Length::Percent(value) => format!("{value}%"),
        Length::Auto => String::from("auto"),
    }
}

/// Writes a literal length or the name of its theme token.
fn length_value(value: LengthValue) -> String {
    match value {
        LengthValue::Literal(value) => length(value),
        LengthValue::Token(token) => format!("theme {}", token.0),
    }
}

/// Writes logical pixels as `12px`.
fn pixels(value: f32) -> String {
    format!("{value}px")
}

/// Writes four edges as one value when they agree, as the vertical and the
/// horizontal value when the opposite edges agree, and as all four, from
/// the top clockwise, otherwise.
fn edges<T: PartialEq + Copy>(edges: EdgeValues<T>, write: fn(T) -> String) -> String {
    let edges = match edges {
        EdgeValues::Physical(edges) => edges,
        EdgeValues::Logical {
            top,
            bottom,
            start,
            end,
        } => {
            return format!(
                "top {} end {} bottom {} start {}",
                write(top),
                write(end),
                write(bottom),
                write(start)
            );
        }
    };
    let Edges {
        top,
        right,
        bottom,
        left,
    } = edges;
    if top == bottom && left == right {
        if top == left {
            write(top)
        } else {
            format!("{} {}", write(top), write(left))
        }
    } else {
        format!(
            "{} {} {} {}",
            write(top),
            write(right),
            write(bottom),
            write(left)
        )
    }
}

/// Writes a gap as one value when both ways agree, and as the gap between
/// rows and then between columns otherwise.
fn gap(gap: Spacing) -> String {
    if gap.width == gap.height {
        length_value(gap.width)
    } else {
        format!("{} {}", length_value(gap.height), length_value(gap.width))
    }
}

/// Writes a color as `#rrggbb`, with its alpha when it is not opaque, or as
/// the name of the theme token it reads.
fn color(color: ColorValue) -> String {
    match color {
        ColorValue::Literal(color) if color.a == 255 => {
            format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
        }
        ColorValue::Literal(color) => format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            color.r, color.g, color.b, color.a
        ),
        ColorValue::Token(token) => format!("theme {}", token.0),
    }
}

/// Writes corner radii as one value when every corner agrees, and as all
/// four from the top left clockwise otherwise.
fn radii(radii: CornerValues) -> String {
    let radius = |radius: RadiusValue| match radius {
        RadiusValue::Literal(value) => pixels(value),
        RadiusValue::Token(token) => format!("theme {}", token.0),
    };
    let radii = match radii {
        CornerValues::Physical(radii) => radii,
        CornerValues::Logical {
            start_start,
            start_end,
            end_start,
            end_end,
        } => {
            return format!(
                "start-start {} start-end {} end-end {} end-start {}",
                radius(start_start),
                radius(start_end),
                radius(end_end),
                radius(end_start)
            );
        }
    };
    let corners = [
        radii.top_left,
        radii.top_right,
        radii.bottom_right,
        radii.bottom_left,
    ];
    if corners.iter().all(|corner| *corner == radii.top_left) {
        radius(radii.top_left)
    } else {
        corners.map(radius).join(" ")
    }
}

#[cfg(test)]
#[path = "styles_tests.rs"]
mod tests;
