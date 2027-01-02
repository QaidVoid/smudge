//! The inspector's account of the cascade and its short style summary.

use std::collections::HashMap;
use std::fmt::{self, Write};

use smudge_core::animation::Spring;
use smudge_core::inspect::{CustomProperty, DesktopThemeStatus, NodeStyles, StyleRule, TreeEntry};
use smudge_core::style::{ComputedText, EdgeValues, Edges, FontFamily, Length, Style, TextAlign};
use smudge_core::theme::{ColorValue, CornerValues, LengthValue, RadiusValue, Spacing};

/// The UI shapes a single paragraph per report. A shared selector or source
/// may occur thousands of times, so limit the rendered text while writing,
/// without shortening the underlying inspection records.
const REPORT_BYTES: usize = 64 * 1024;
const NOTICE_BYTES: usize = 128;

struct Report(String);

impl Write for Report {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let mut room = REPORT_BYTES - NOTICE_BYTES - self.0.len();
        if text.len() <= room {
            self.0.push_str(text);
            return Ok(());
        }
        while !text.is_char_boundary(room) {
            room -= 1;
        }
        self.0.push_str(&text[..room]);
        Err(fmt::Error)
    }
}

fn report(total: fmt::Arguments<'_>, render: impl FnOnce(&mut Report) -> fmt::Result) -> String {
    let mut out = Report(String::new());
    if render(&mut out).is_err() {
        let _ = write!(
            out.0,
            "\n[Display limited to {} KiB. {total} in full report.]",
            REPORT_BYTES / 1024
        );
    }
    out.0
}

/// Shows both names a type selector can match and the active classes.
pub(crate) fn identity(styles: &NodeStyles) -> String {
    report(format_args!("{} classes", styles.classes.len()), |out| {
        write!(out, "Name: {}", styles.name.unwrap_or("(unnamed)"))?;
        if let Some(slot) = styles.slot {
            write!(out, "\nSlot: {slot}")?;
        }
        out.write_str("\nClasses:")?;
        if styles.classes.is_empty() {
            out.write_str(" (none)")?;
        }
        for class in &styles.classes {
            write!(out, " .{class}")?;
        }
        Ok(())
    })
}

/// Shows consecutive groups in the order in which core applied them.
/// A selector can appear in both the normal and the important group.
pub(crate) fn cascade(rules: &[StyleRule]) -> String {
    if rules.is_empty() {
        return String::from("No matching rules or inline values.");
    }
    report(format_args!("{} cascade steps", rules.len()), |out| {
        let mut previous = None;
        for rule in rules {
            let group = (rule.layer, rule.origin, rule.important);
            if previous != Some(group) {
                if previous.is_some() {
                    out.write_str("\n\n")?;
                }
                write!(out, "{} / {}", rule.layer, rule.origin)?;
                if rule.important {
                    out.write_str(" !important")?;
                }
                previous = Some(group);
            }
            if let Some(source) = &rule.source {
                let name = if source.source.is_empty() {
                    "(unnamed sheet)"
                } else {
                    source.source.as_ref()
                };
                write!(
                    out,
                    "\n{}  {name}:{}:{}",
                    rule.selector, source.line, source.column
                )?;
            } else if rule.origin != "inline" {
                write!(out, "\n{}  (token builder)", rule.selector)?;
            }
            for value in &rule.declarations {
                write!(out, "\n  {}: {}", value.property, value.value)?;
                if value.overridden {
                    out.write_str(" (overridden)")?;
                } else if !value.overridden_longhands.is_empty() {
                    out.write_str(" (partly overridden: ")?;
                    for (index, name) in value.overridden_longhands.iter().enumerate() {
                        if index != 0 {
                            out.write_str(", ")?;
                        }
                        out.write_str(name)?;
                    }
                    out.write_char(')')?;
                }
            }
        }
        Ok(())
    })
}

/// Writes the inherited text properties as read by the widget.
pub(crate) fn computed(text: &ComputedText) -> String {
    let families = text.family.as_deref().unwrap_or_default();
    report(format_args!("{} font families", families.len()), |out| {
        write!(out, "color: {}\nfont-family: ", color(text.color.into()))?;
        if families.is_empty() {
            out.write_str("(renderer default)")?;
        }
        for (index, family) in families.iter().enumerate() {
            if index != 0 {
                out.write_str(", ")?;
            }
            match family {
                FontFamily::Named(name) => write!(out, "{name:?}"),
                FontFamily::Serif => out.write_str("serif"),
                FontFamily::SansSerif => out.write_str("sans-serif"),
                FontFamily::Monospace => out.write_str("monospace"),
                FontFamily::SystemUi => out.write_str("system-ui"),
            }?;
        }
        write!(
            out,
            "\nfont-size: {}px\nfont-weight: {}\nfont-style: {}\nline-height: {}\nletter-spacing: {}px\ntext-align: {}",
            text.size,
            text.weight,
            if text.italic { "italic" } else { "normal" },
            text.line_height,
            text.letter_spacing,
            match text.align {
                TextAlign::Start => "start",
                TextAlign::Center => "center",
                TextAlign::End => "end",
            },
        )
    })
}

/// Uses the numbers shown in the tree. A host feeding details without a
/// tree still gets an unambiguous node id for each property.
pub(crate) fn custom(properties: &[CustomProperty], tree: &[TreeEntry]) -> String {
    if properties.is_empty() {
        return String::from("No custom properties in scope.");
    }
    report(
        format_args!("{} custom properties", properties.len()),
        |out| {
            let mut owners = HashMap::new();
            for (index, property) in properties.iter().enumerate() {
                let owner = owners.entry(property.node).or_insert_with(|| {
                    tree.iter()
                        .position(|entry| entry.id == property.node)
                        .map_or_else(
                            || format!("node {}", property.node.as_u64()),
                            |index| format!("row #{}", index + 1),
                        )
                });
                if index != 0 {
                    out.write_char('\n')?;
                }
                write!(out, "{}: {} ({owner})", property.name, property.value)?;
            }
            Ok(())
        },
    )
}

/// Keeps read and parse failures visible even if no file was loaded.
pub(crate) fn desktop(status: &DesktopThemeStatus) -> String {
    report(
        format_args!(
            "{} files, {} diagnostics",
            status.paths.len(),
            status.diagnostics.len()
        ),
        |out| {
            for path in &status.paths {
                writeln!(out, "{}", path.display())?;
            }
            if status.paths.is_empty() {
                out.write_str("No desktop files loaded.\n")?;
            }
            if status.diagnostics.is_empty() {
                out.write_str("No diagnostics.")?;
            } else {
                out.write_str("Diagnostics")?;
                for diagnostic in &status.diagnostics {
                    write!(out, "\n{diagnostic}")?;
                }
            }
            Ok(())
        },
    )
}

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
    if let Some(sides) = paint.border_side_colors() {
        for (name, own) in [
            ("border top color", sides.top),
            ("border right color", sides.right),
            ("border bottom color", sides.bottom),
            ("border left color", sides.left),
        ] {
            if let Some(own) = own {
                add(name, true, color(own));
            }
        }
    }
    for (name, value) in [
        ("stroke cap", paint.stroke_cap.map(|cap| format!("{cap:?}"))),
        (
            "stroke join",
            paint.stroke_join.map(|join| format!("{join:?}")),
        ),
        ("stroke width", paint.stroke_width.map(pixels)),
        (
            "mark path",
            paint.mark_path().map(|_| String::from("from a sheet")),
        ),
        ("content", paint.content().map(|text| format!("{text:?}"))),
        (
            "animation duration",
            paint
                .animation_duration()
                .map(|time| format!("{}s", time.as_secs_f64())),
        ),
        ("fade", paint.fade().map(spring)),
        (
            "fade transform",
            paint.fade_transform().map(|from| format!("{from:?}")),
        ),
    ] {
        if let Some(value) = value {
            add(name, true, value);
        }
    }
    for (name, on, default) in [
        ("underline", paint.underline, was.underline),
        ("strikethrough", paint.strikethrough, was.strikethrough),
    ] {
        add(
            name,
            on != default,
            String::from(if on { "on" } else { "off" }),
        );
    }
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

/// Writes a spring as a stylesheet does, as `spring(400 30 1)`.
fn spring(spring: Spring) -> String {
    let Spring {
        stiffness,
        damping,
        mass,
    } = spring;
    format!("spring({stiffness} {damping} {mass})")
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
