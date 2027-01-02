//! Replays the active match lists on demand without collecting warnings,
//! sampling animations or mutating the tree's paint and matching caches.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use crate::box_gradient::Line;
use crate::inspect::{CustomProperty, NodeStyles, StyleDeclaration, StyleRule, StyleSource};
use crate::path::{LineCap, LineJoin};
use crate::style::{
    GradientSlot, Length, Moved, PaintProps, PropSet, Style, StyleField, WritingDirection,
};
use crate::stylesheet::property::{BORDER_COLORS, PROPERTY_NAMES, invalid_at_computed_value};
use crate::stylesheet::selector::Compound;
use crate::stylesheet::{CssValue, Declaration, Property, Stylesheet, is_css_space, tokens};
use crate::theme::ColorValue;
use crate::tree::WidgetId;
use crate::tree::interaction::Interaction;

use super::{Cascade, Inline, Parent, index::RowId, state_bits};

const LAYERS: [&str; 7] = [
    "base",
    "hover",
    "drop-target",
    "invalid",
    "focus-visible",
    "active",
    "disabled",
];
const ORIGINS: [&str; 3] = ["default", "desktop", "app"];

impl Stylesheet {
    /// Lists the distinct type names in the parsed selectors in sorted order.
    ///
    /// Includes ancestor tests, nested rules and inactive media queries. Names
    /// retain their case after CSS escape decoding. Classes, pseudo-classes
    /// and painted parts are separate tests and contribute no names.
    pub fn style_names(&self) -> impl Iterator<Item = &str> {
        fn collect<'a>(compounds: &'a [Compound], names: &mut BTreeSet<&'a str>) {
            for compound in compounds {
                if let Some(name) = &compound.name {
                    names.insert(name);
                }
                collect(&compound.excluded, names);
                for chain in &*compound.additional_ancestors {
                    collect(&chain.compounds, names);
                }
            }
        }
        let mut names = BTreeSet::new();
        for rule in &self.0.rules {
            for selector in &*rule.selectors {
                collect(&selector.compounds, &mut names);
            }
        }
        names.into_iter()
    }
}

impl Cascade {
    /// Cached rows already have the layer, origin, specificity and source
    /// ordering used in resolution. Interaction masks are tested at use time.
    fn active_steps(
        &self,
        id: WidgetId,
        state: Interaction,
    ) -> impl DoubleEndedIterator<Item = (RowId, bool)> + '_ {
        let active = state_bits(state);
        let rows = self.matches.node(id).map_or(&[][..], |m| &m.rows);
        [None, Some(2), Some(1)]
            .into_iter()
            .flat_map(move |origin| {
                rows.iter().filter_map(move |&key| {
                    let row = self.index.get(key);
                    (row.applies(active) && origin.is_none_or(|o| row.origin() == o))
                        .then_some((key, origin.is_some()))
                })
            })
    }

    pub(super) fn inspect_styles<'a>(
        &self,
        id: WidgetId,
        inline: Inline<'_>,
        details: &mut NodeStyles,
        parent: &dyn Fn(WidgetId) -> Option<(Parent<'a>, Interaction)>,
    ) {
        self.inspect_custom(id, &inline, details, parent);
        let mut deferred = Vec::new();
        for (key, important) in self.active_steps(id, inline.state) {
            deferred.extend(self.index.get(key).declarations().iter().filter(|decl| {
                decl.important == important && matches!(decl.value, CssValue::Deferred(_))
            }));
        }
        let expanded = self.resolve_variables(&deferred, inline.previous, false);
        let mut priority = Priority::default();
        let mut seen = HashSet::new();
        let mut next = LAYERS.len();
        for (key, important) in self.active_steps(id, inline.state).rev() {
            let row = self.index.get(key);
            if !important {
                while next > row.layer() {
                    next -= 1;
                    priority.inline(&inline, next, &mut details.rules);
                }
            }
            let (sheet, rule, text) = self.index.authored(key);
            if !seen.insert((sheet, std::ptr::from_ref(rule), row.layer(), important)) {
                continue;
            }
            let mut declarations = Vec::new();
            let groups = rule
                .declarations
                .chunk_by(|a, b| a.line == b.line && a.column == b.column);
            for group in groups.rev() {
                let first = &group[0];
                if first.important != important {
                    continue;
                }
                let (name, value) = spelling(first, text);
                let step = if let Some(parts) = expanded.get(&std::ptr::from_ref(first)) {
                    priority.record(
                        name,
                        value.to_owned(),
                        parts
                            .iter()
                            .flat_map(|(property, _)| names(property, inline.direction)),
                    )
                } else {
                    priority.record(
                        name,
                        value.to_owned(),
                        group
                            .iter()
                            .flat_map(|decl| names(&decl.property, inline.direction)),
                    )
                };
                declarations.push(step);
            }
            if declarations.is_empty() {
                continue;
            }
            declarations.reverse();
            let source = rule.site.as_ref().map(|site| StyleSource {
                source: rule.declarations[0].source.clone(),
                line: site.line,
                column: site.column,
            });
            details.rules.push(StyleRule {
                layer: LAYERS[row.layer()],
                origin: ORIGINS[usize::from(row.origin())],
                important,
                selector: rule
                    .site
                    .as_ref()
                    .map_or_else(|| Rc::from(":root"), |s| s.selector.clone()),
                source,
                declarations,
            });
        }
        for layer in (0..next).rev() {
            priority.inline(&inline, layer, &mut details.rules);
        }
        details.rules.reverse();
    }

    fn inspect_custom<'a>(
        &self,
        mut id: WidgetId,
        inline: &Inline<'_>,
        details: &mut NodeStyles,
        parent: &dyn Fn(WidgetId) -> Option<(Parent<'a>, Interaction)>,
    ) {
        let mut pending: HashMap<_, _> = inline
            .previous
            .scope()
            .raw
            .iter()
            .filter_map(|(name, value)| Some((name.as_ref(), value.as_deref()?)))
            .collect();
        let mut here = inline.previous;
        let mut color = details.text.color;
        let mut state = inline.state;
        while !pending.is_empty() {
            let Some((above, ancestor_state)) = parent(id) else {
                break;
            };
            let mut winners = tokens::Winners::default();
            for (key, important) in self.active_steps(id, state) {
                for decl in self.index.get(key).declarations() {
                    if decl.important == important
                        && let Property::Custom(name) = &decl.property
                    {
                        winners.record(name, decl);
                    }
                }
            }
            for name in winners.local_names(above.theme, here, color, id) {
                if let Some(value) = pending.remove(name) {
                    details.custom.push(CustomProperty {
                        name: name.to_owned(),
                        value: value.to_owned(),
                        node: id,
                    });
                }
            }
            id = above.id;
            here = above.theme;
            color = above.text.color;
            state = ancestor_state;
        }
        details
            .custom
            .extend(pending.into_iter().map(|(name, value)| CustomProperty {
                name: name.to_owned(),
                value: value.to_owned(),
                node: id,
            }));
        details.custom.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    }
}

fn spelling<'a>(decl: &'a Declaration, source: &'a str) -> (&'a str, &'a str) {
    if decl.token_kind.is_some()
        && let CssValue::Raw(value) = &decl.value
    {
        return (decl.property.name(), value);
    }
    let slice = |range: &Range<u32>| &source[range.start as usize..range.end as usize];
    (
        slice(&decl.site.name).trim_end_matches(is_css_space),
        slice(&decl.site.value),
    )
}

/// Work backwards through the actual writes, not the computed values.
/// Setting the same value twice still overrides the first declaration.
#[derive(Default)]
struct Priority {
    written: HashSet<String>,
}

impl Priority {
    fn record<'a>(
        &mut self,
        name: &str,
        value: String,
        fields: impl Iterator<Item = &'a str>,
    ) -> StyleDeclaration {
        let mut overridden = true;
        let mut overridden_longhands = Vec::new();
        for field in fields {
            if self.written.insert(field.to_owned()) {
                overridden = false;
            } else if let Some(&known) = PROPERTY_NAMES.iter().find(|&&p| p == field) {
                overridden_longhands.push(known);
            }
        }
        if overridden {
            overridden_longhands.clear();
        }
        StyleDeclaration {
            property: name.to_owned(),
            value,
            overridden,
            overridden_longhands,
        }
    }

    fn inline(&mut self, inline: &Inline<'_>, layer: usize, rules: &mut Vec<StyleRule>) {
        let declarations = if layer == 0 {
            self.fields(inline.fields, inline.style)
        } else if state_bits(inline.state) & (1 << (layer - 1)) != 0
            && let Some(patch) = inline.patches()[layer]
        {
            let mut values = Style::default();
            patch.apply(&mut values);
            self.fields(patch.fields(), &values)
        } else {
            return;
        };
        if !declarations.is_empty() {
            rules.push(StyleRule {
                layer: LAYERS[layer],
                origin: "inline",
                important: false,
                selector: Rc::from(""),
                source: None,
                declarations,
            });
        }
    }

    fn fields(&mut self, fields: PropSet, style: &Style) -> Vec<StyleDeclaration> {
        let mut out = Vec::new();
        let (layout, paint, text) = (&style.layout, &style.paint, &style.text);
        macro_rules! field {
            ($bit:ident, $prop:ident, $value:expr) => {
                if fields.contains(StyleField::$bit) {
                    let property = Property::$prop;
                    out.push(
                        self.record(
                            property.name(),
                            $value,
                            invalid_at_computed_value(&property)
                                .iter()
                                .map(|(p, _)| p.name()),
                        ),
                    );
                }
            };
        }
        if fields.contains(StyleField::Hidden) {
            out.push(self.record(
                "hidden",
                layout.hidden.to_string(),
                std::iter::once("hidden"),
            ));
        }
        field!(Display, Display, format!("{:?}", layout.display));
        field!(Direction, FlexDirection, format!("{:?}", layout.direction));
        field!(Wrap, FlexWrap, layout.wrap.to_string());
        field!(Grow, FlexGrow, layout.grow.to_string());
        field!(Shrink, FlexShrink, layout.shrink.to_string());
        field!(Basis, FlexBasis, length(layout.basis));
        field!(Width, Width, length(layout.width));
        field!(Height, Height, length(layout.height));
        field!(MinWidth, MinWidth, length(layout.min_width));
        field!(MinHeight, MinHeight, length(layout.min_height));
        field!(MaxWidth, MaxWidth, length(layout.max_width));
        field!(MaxHeight, MaxHeight, length(layout.max_height));
        field!(Padding, Padding, format!("{:?}", layout.padding));
        field!(Margin, Margin, format!("{:?}", layout.margin));
        field!(Gap, Gap, format!("{:?}", layout.gap));
        field!(AlignItems, AlignItems, format!("{:?}", layout.align_items));
        field!(AlignSelf, AlignSelf, format!("{:?}", layout.align_self));
        field!(
            JustifyContent,
            JustifyContent,
            format!("{:?}", layout.justify_content)
        );
        field!(Position, Position, format!("{:?}", layout.position));
        field!(Inset, Inset, format!("{:?}", layout.inset));
        field!(
            BorderWidth,
            BorderWidth,
            format!("{:?}", layout.border_width)
        );
        field!(Overflow, Overflow, format!("{:?}", layout.overflow));
        field!(
            GridColumns,
            GridTemplateColumns,
            format!("{:?}", layout.grid_columns)
        );
        field!(
            GridRows,
            GridTemplateRows,
            format!("{:?}", layout.grid_rows)
        );
        field!(ColumnSpan, GridColumn, layout.column_span.to_string());
        field!(RowSpan, GridRow, layout.row_span.to_string());
        field!(
            Shadows,
            BoxShadow,
            match paint.inner_shadows() {
                None => format!("{:?}", paint.shadows),
                Some(inner) => format!("{:?}, inset {inner:?}", paint.shadows),
            }
        );
        field!(
            Background,
            BackgroundColor,
            shade(paint, paint.background, GradientSlot::Background)
        );
        field!(BorderColor, BorderColor, border_shade(paint));
        field!(BorderDash, BorderDash, format!("{:?}", paint.border_dash));
        field!(
            StrokeCap,
            StrokeLinecap,
            match paint.stroke_cap {
                None => "initial",
                Some(LineCap::Butt) => "butt",
                Some(LineCap::Round) => "round",
                Some(LineCap::Square) => "square",
            }
            .to_owned()
        );
        field!(
            StrokeJoin,
            StrokeLinejoin,
            match paint.stroke_join {
                None => "initial",
                Some(LineJoin::Miter) => "miter",
                Some(LineJoin::Round) => "round",
                Some(LineJoin::Bevel) => "bevel",
            }
            .to_owned()
        );
        field!(
            StrokeWidth,
            StrokeWidth,
            paint
                .stroke_width
                .map_or_else(|| "initial".to_owned(), |width| format!("{width}px"))
        );
        field!(
            TextColor,
            Color,
            shade(paint, text.color, GradientSlot::Text)
        );
        field!(FontFamily, FontFamily, format!("{:?}", text.family));
        field!(
            FontSize,
            FontSize,
            text.size.map_or_else(
                || "inherit".to_owned(),
                |size| format!("{size}{}", if style.font_size_in_em { "em" } else { "px" }),
            )
        );
        field!(
            FontWeight,
            FontWeight,
            text.weight.unwrap_or_default().to_string()
        );
        field!(
            Italic,
            FontStyle,
            if text.italic == Some(true) {
                "italic"
            } else {
                "normal"
            }
            .to_owned()
        );
        field!(
            LineHeight,
            LineHeight,
            text.line_height.unwrap_or_default().to_string()
        );
        field!(
            LetterSpacing,
            LetterSpacing,
            match style.letter_spacing() {
                None => "inherit".to_owned(),
                Some(Length::Em(share)) => format!("{share}em"),
                Some(Length::Px(space)) => format!("{space}px"),
                Some(_) => "normal".to_owned(),
            }
        );
        field!(
            TextAlign,
            TextAlign,
            match text.align.unwrap_or_default() {
                crate::style::TextAlign::Start => "start",
                crate::style::TextAlign::Center => "center",
                crate::style::TextAlign::End => "end",
            }
            .to_owned()
        );
        field!(
            CornerRadius,
            BorderRadius,
            format!("{:?}", paint.corner_radius)
        );
        field!(
            TextLines,
            TextDecorationLine,
            match (paint.underline, paint.strikethrough) {
                (false, false) => "none",
                (true, false) => "underline",
                (false, true) => "line-through",
                (true, true) => "underline line-through",
            }
            .to_owned()
        );
        field!(Opacity, Opacity, paint.opacity.to_string());
        field!(
            Transition,
            Transition,
            match paint.springs() {
                None => format!("{:?}", paint.transition),
                Some(springs) => Moved::ALL
                    .iter()
                    .zip(springs)
                    .map(|((name, _), spring)| format!("{name} {spring:?}"))
                    .collect::<Vec<_>>()
                    .join(", "),
            }
        );
        field!(Transform, Transform, format!("{:?}", paint.transform()));
        field!(Filter, Filter, format!("{:?}", paint.filter()));
        field!(
            BackdropFilter,
            BackdropFilter,
            format!("{:?}", paint.backdrop_filter())
        );
        field!(
            TransformOrigin,
            TransformOrigin,
            format!("{:?}", paint.transform_origin())
        );
        out
    }
}

fn length(length: Length) -> String {
    match length {
        Length::Px(value) => format!("{value}px"),
        Length::Em(value) => format!("{value}em"),
        Length::Lh(value) => format!("{value}lh"),
        Length::Percent(value) => format!("{value}%"),
        Length::Auto => "auto".to_owned(),
    }
}

/// Returns a color, or the gradient that shows in its place.
/// Returns the names of what a declaration of `property` decides, where the
/// color of a border decides the colors of its sides too.
fn names(property: &Property, direction: WritingDirection) -> impl Iterator<Item = &str> {
    let sides: &[Property] = if *property == Property::BorderColor {
        BORDER_COLORS
    } else {
        &[]
    };
    std::iter::once(property.physical(direction).name()).chain(sides.iter().map(Property::name))
}

/// Writes the color of a border, or those of its four sides in the order of a
/// stylesheet.
fn border_shade(paint: &PaintProps) -> String {
    let whole = shade(paint, paint.border_color, GradientSlot::Border);
    let Some(sides) = paint.border_side_colors() else {
        return whole;
    };
    [sides.top, sides.right, sides.bottom, sides.left]
        .map(|own| own.map_or_else(|| whole.clone(), |own| color(Some(own))))
        .join(" ")
}

fn shade(paint: &PaintProps, value: Option<ColorValue>, slot: GradientSlot) -> String {
    let Some(gradient) = paint.gradient(slot) else {
        return color(value);
    };
    let colors = gradient.stops.iter().map(|&(own, _)| color(Some(own)));
    let kind = match gradient.line {
        Line::Angle(_) | Line::Corner(..) => "linear",
        Line::Circle(_) => "radial",
        Line::Turn(_) => "conic",
    };
    format!("{kind}-gradient({})", colors.collect::<Vec<_>>().join(", "))
}

fn color(value: Option<ColorValue>) -> String {
    match value {
        Some(ColorValue::Literal(c)) => format!("#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a),
        Some(ColorValue::Token(token)) => format!("var(--{})", token.0),
        None => "none".to_owned(),
    }
}
