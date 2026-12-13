#[path = "cascade/index.rs"]
mod index;
#[path = "cascade/matcher.rs"]
mod matcher;
#[path = "cascade/values.rs"]
mod values;

use std::collections::HashMap;

use crate::geometry::Color;
use crate::style::{PropSet, Style, StyleField, WritingDirection};
use crate::theme::{ColorToken, ColorValue, Theme};
use crate::tree::WidgetId;
use crate::tree::interaction::Interaction;
use crate::variants::Variants;

use super::color::CssColor;
use super::property::{CssLength, CssValue, Property};
use super::{Declaration, Stylesheet};

pub(crate) use matcher::Subject;
pub(crate) use matcher::condition_bits;
pub(crate) use matcher::state_bits;

#[derive(Default)]
pub(crate) struct Cascade {
    index: index::Index,
    matches: HashMap<WidgetId, Matched>,
}

#[derive(Default)]
pub(crate) struct StyleNodes(HashMap<WidgetId, Tags>);

#[derive(Default)]
struct Tags {
    name: Option<&'static str>,
    classes: Vec<&'static str>,
    counts: Vec<u32>,
    dynamic: Vec<&'static str>,
}

struct Matched {
    rows: Vec<usize>,
    ends: [usize; 7],
    inherits: bool,
    states: u8,
}

struct Computed<'a> {
    initial: &'a Style,
    parent: &'a Style,
    parent_direction: WritingDirection,
    context: values::Context,
}

impl Computed<'_> {
    fn apply(&self, style: &mut Style, decl: &Declaration) {
        values::apply(
            style,
            decl,
            self.initial,
            self.parent,
            self.parent_direction,
            self.context,
        );
    }
}

pub(crate) struct Inline<'a> {
    pub(crate) style: &'a Style,
    pub(crate) fields: PropSet,
    pub(crate) variants: &'a Variants,
    pub(crate) state: Interaction,
    pub(crate) direction: WritingDirection,
}

/// The tree can retain selector metadata without a registered stylesheet.
/// An installed sheet supplies the engine that consumes it.
pub(crate) trait StyleEngine {
    fn register_default(&mut self, sheet: Stylesheet) -> bool;
    fn reserve_app(&mut self) -> usize;
    fn replace_app(&mut self, slot: usize, sheet: Stylesheet) -> bool;
    fn replace_desktop(&mut self, sheets: Vec<Stylesheet>) -> bool;
    fn forget(&mut self, id: WidgetId);
    fn active(&self) -> bool;
    fn ancestor_class_changed(&self, node: &Subject<'_>, class: &str) -> bool;
    fn ancestor_changed(&self, node: &Subject<'_>, states: u8, conditions: u8) -> bool;
    fn can_animate(&self, node: &Subject<'_>, dynamic: &[&'static str]) -> bool;
    fn wants_state(&self, id: WidgetId, node: &Subject<'_>, states: u8) -> bool;
    fn inherits(&self, id: WidgetId) -> bool;
    fn compute_matches<'a>(
        &self,
        id: WidgetId,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> Vec<usize>;
    fn set_matches(&mut self, id: WidgetId, rows: Vec<usize>);
    fn resolve(
        &self,
        id: WidgetId,
        inline: Inline<'_>,
        parent: Option<(&Style, WritingDirection)>,
        theme: &Theme,
    ) -> Option<Style>;
    fn resolve_with_lookup<'a>(
        &self,
        id: WidgetId,
        inline: Inline<'_>,
        parent: Option<(&Style, WritingDirection)>,
        theme: &Theme,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> Option<Style>;
}

impl StyleEngine for Cascade {
    fn register_default(&mut self, sheet: Stylesheet) -> bool {
        let changed = self.index.register_default(sheet);
        if changed {
            self.matches.clear();
        }
        changed
    }

    fn reserve_app(&mut self) -> usize {
        self.index.reserve_app()
    }

    fn replace_app(&mut self, slot: usize, sheet: Stylesheet) -> bool {
        let changed = self.index.replace_app(slot, sheet);
        if changed {
            self.matches.clear();
        }
        changed
    }

    fn replace_desktop(&mut self, sheets: Vec<Stylesheet>) -> bool {
        let changed = self.index.replace_desktop(sheets);
        if changed {
            self.matches.clear();
        }
        changed
    }

    fn forget(&mut self, id: WidgetId) {
        self.matches.remove(&id);
    }

    fn active(&self) -> bool {
        !self.index.is_empty()
    }

    fn ancestor_class_changed(&self, node: &Subject<'_>, class: &str) -> bool {
        self.index.ancestor_class_changed(node, class)
    }

    fn ancestor_changed(&self, node: &Subject<'_>, states: u8, conditions: u8) -> bool {
        self.index.ancestor_changed(node, states, conditions)
    }

    fn can_animate(&self, node: &Subject<'_>, dynamic: &[&'static str]) -> bool {
        self.index.can_animate(node, dynamic)
    }

    fn wants_state(&self, id: WidgetId, node: &Subject<'_>, states: u8) -> bool {
        self.matches
            .get(&id)
            .is_some_and(|matched| matched.states & states != 0)
            || self.index.ancestor_changed(node, states, 0)
    }

    fn inherits(&self, id: WidgetId) -> bool {
        self.matches
            .get(&id)
            .is_some_and(|matched| matched.inherits)
    }

    fn compute_matches<'a>(
        &self,
        id: WidgetId,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> Vec<usize> {
        self.index.compute_matches(id, lookup)
    }

    fn set_matches(&mut self, id: WidgetId, rows: Vec<usize>) {
        if let Some(matched) = self.prepare(rows) {
            self.matches.insert(id, matched);
        } else {
            self.matches.remove(&id);
        }
    }

    fn resolve(
        &self,
        id: WidgetId,
        inline: Inline<'_>,
        parent: Option<(&Style, WritingDirection)>,
        theme: &Theme,
    ) -> Option<Style> {
        Some(self.resolve_matched(self.matches.get(&id)?, inline, parent, theme))
    }

    fn resolve_with_lookup<'a>(
        &self,
        id: WidgetId,
        inline: Inline<'_>,
        parent: Option<(&Style, WritingDirection)>,
        theme: &Theme,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> Option<Style> {
        let matched = self.prepare(self.compute_matches(id, lookup))?;
        Some(self.resolve_matched(&matched, inline, parent, theme))
    }
}

impl Cascade {
    fn prepare(&self, rows: Vec<usize>) -> Option<Matched> {
        if rows.is_empty() {
            return None;
        }
        let ends = std::array::from_fn(|layer| {
            rows.partition_point(|&r| self.index.get(r).layer <= layer)
        });
        let inherits = rows.iter().any(|&row| {
            self.index.get(row).declarations().iter().any(|decl| {
                decl.value == CssValue::Inherit
                    || (decl.property == Property::Color
                        && matches!(
                            decl.value,
                            CssValue::Color(CssColor::CurrentColor | CssColor::Deferred(_))
                        ))
            })
        });
        let states = rows
            .iter()
            .fold(0, |bits, &row| bits | self.index.get(row).states);
        Some(Matched {
            rows,
            ends,
            inherits,
            states,
        })
    }

    fn resolve_matched(
        &self,
        matched: &Matched,
        inline: Inline<'_>,
        parent: Option<(&Style, WritingDirection)>,
        theme: &Theme,
    ) -> Style {
        let active = state_bits(inline.state);
        let initial = Style::default();
        let (parent, parent_direction) = parent.unwrap_or((&initial, inline.direction));
        let color_or_black = |color| match color {
            Some(ColorValue::Literal(color)) => color,
            Some(ColorValue::Token(token)) => theme.lookup_color(token, false),
            None => Color::BLACK,
        };
        let inherited_color = color_or_black(parent.paint.text_color);
        let mut computed = Computed {
            initial: &initial,
            parent,
            parent_direction,
            context: values::Context {
                direction: inline.direction,
                current: inherited_color,
                accent: theme.lookup_color(ColorToken::ACCENT, false),
                accent_text: theme.lookup_color(ColorToken::ACCENT_TEXT, false),
            },
        };
        let mut colors = Style::default();
        colors.paint.text_color = inline.style.paint.text_color;
        self.walk(matched, &inline, active, &mut colors, &computed, true);
        let color = colors.paint.text_color;
        computed.context.current = color_or_black(color);
        let mut style = inline.style.clone();
        self.walk(matched, &inline, active, &mut style, &computed, false);
        style.paint.text_color = color;
        style
    }

    fn walk(
        &self,
        matched: &Matched,
        inline: &Inline<'_>,
        active: u8,
        style: &mut Style,
        computed: &Computed<'_>,
        colors_only: bool,
    ) {
        let variants = inline.variants;
        let patches = [
            None,
            variants.hovered.as_ref(),
            variants.drop.as_ref(),
            variants.invalid.as_ref(),
            variants.focused.as_ref(),
            variants.pressed.as_ref(),
            variants.disabled.as_ref(),
        ];
        let mut lo = 0;
        for (layer, (hi, patch)) in matched.ends.iter().copied().zip(patches).enumerate() {
            for &r in &matched.rows[lo..hi] {
                let row = self.index.get(r);
                if row.states & active == row.states {
                    for decl in row.declarations().iter().filter(|decl| {
                        !decl.important && (decl.property == Property::Color) == colors_only
                    }) {
                        computed.apply(style, decl);
                    }
                }
            }
            lo = hi;
            if layer == 0 {
                if colors_only {
                    if inline.fields.contains(StyleField::TextColor) {
                        style.paint.text_color = inline.style.paint.text_color;
                    }
                } else {
                    inline.fields.apply(style, inline.style);
                }
            } else if active & (1 << (layer - 1)) != 0
                && let Some(patch) = patch
                && (!colors_only || patch.fields().contains(StyleField::TextColor))
            {
                patch.apply(style);
            }
        }
        for origin in [2, 1] {
            for &r in &matched.rows {
                let row = self.index.get(r);
                if row.origin() == origin && row.states & active == row.states {
                    for decl in row.declarations().iter().filter(|decl| {
                        decl.important && (decl.property == Property::Color) == colors_only
                    }) {
                        computed.apply(style, decl);
                    }
                }
            }
        }
    }
}

pub(crate) trait StyleMetadata {
    fn set_tags(
        &mut self,
        id: WidgetId,
        name: Option<&'static str>,
        classes: Vec<&'static str>,
        dynamic: Vec<&'static str>,
    );
    fn class_change(&mut self, id: WidgetId, class: &'static str, on: bool) -> bool;
    fn tags(&self, id: WidgetId) -> (Option<&'static str>, &[&'static str]);
    fn forget(&mut self, id: WidgetId);
    fn dynamic(&self, id: WidgetId) -> &[&'static str];
}

impl StyleMetadata for StyleNodes {
    fn set_tags(
        &mut self,
        id: WidgetId,
        name: Option<&'static str>,
        classes: Vec<&'static str>,
        dynamic: Vec<&'static str>,
    ) {
        if name.is_none() && classes.is_empty() && dynamic.is_empty() {
            return;
        }
        let mut tags = Tags {
            name,
            dynamic,
            ..Tags::default()
        };
        for class in classes {
            tags.update(class, true);
        }
        self.0.insert(id, tags);
    }

    fn class_change(&mut self, id: WidgetId, class: &'static str, on: bool) -> bool {
        self.0.entry(id).or_default().update(class, on)
    }

    fn tags(&self, id: WidgetId) -> (Option<&'static str>, &[&'static str]) {
        self.0
            .get(&id)
            .map_or((None, &[]), |tags| (tags.name, tags.classes.as_slice()))
    }

    fn forget(&mut self, id: WidgetId) {
        self.0.remove(&id);
    }

    fn dynamic(&self, id: WidgetId) -> &[&'static str] {
        self.0.get(&id).map_or(&[], |tags| tags.dynamic.as_slice())
    }
}

impl Tags {
    fn update(&mut self, class: &'static str, on: bool) -> bool {
        if let Some(i) = self.classes.iter().position(|name| *name == class) {
            if on {
                self.counts[i] += 1;
            } else {
                self.counts[i] -= 1;
                if self.counts[i] == 0 {
                    self.counts.swap_remove(i);
                    self.classes.swap_remove(i);
                    return true;
                }
            }
            false
        } else if on {
            self.classes.push(class);
            self.counts.push(1);
            true
        } else {
            false
        }
    }
}
