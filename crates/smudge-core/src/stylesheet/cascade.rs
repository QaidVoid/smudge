#[path = "cascade/index.rs"]
mod index;
#[path = "cascade/matcher.rs"]
mod matcher;
#[path = "cascade/values.rs"]
mod values;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::geometry::Color;
use crate::style::{PropSet, Style, StyleField, WritingDirection};
use crate::theme::{ColorToken, ColorValue, Theme};
use crate::tree::WidgetId;
use crate::tree::interaction::Interaction;
use crate::variants::Variants;

use super::color::CssColor;
use super::media::MediaEnvironment;
use super::property::{CssLength, CssValue, Property, invalid_at_computed_value, parse_property};
use super::{Declaration, Stylesheet};
use super::{tokens, variables};

pub(crate) use matcher::Subject;
pub(crate) use matcher::condition_bits;
pub(crate) use matcher::state_bits;

#[derive(Default)]
pub(crate) struct Cascade {
    index: index::Index,
    matches: HashMap<WidgetId, Matched>,
    warned: RefCell<HashSet<u64>>,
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

#[derive(Default)]
struct Matched {
    rows: Vec<usize>,
    ends: [usize; 7],
    inherits: bool,
    states: u8,
}

pub(crate) struct CascadeResult {
    pub(crate) style: Option<Style>,
    pub(crate) theme: Theme,
}

pub(crate) struct Parent<'a> {
    pub(crate) style: &'a Style,
    pub(crate) direction: WritingDirection,
    pub(crate) theme: &'a Theme,
}

struct Computed<'a> {
    initial: &'a Style,
    parent: &'a Style,
    parent_direction: WritingDirection,
    parent_theme: &'a Theme,
    context: values::Context,
    resolved_variables: &'a HashMap<*const Declaration, Vec<(Property, CssValue)>>,
}

fn cascade_color(value: ColorValue, theme: &Theme) -> Color {
    match value {
        ColorValue::Literal(color) => color,
        ColorValue::Token(token) => theme.lookup_color(token, false),
    }
}

impl Computed<'_> {
    fn apply(&self, style: &mut Style, decl: &Declaration) {
        let apply = |style: &mut Style, decl: &Declaration| {
            values::apply(
                style,
                decl,
                self.initial,
                self.parent,
                self.parent_direction,
                self.parent_theme,
                self.context,
            );
        };
        if let Some(expanded) = self.resolved_variables.get(&std::ptr::from_ref(decl)) {
            for (property, value) in expanded {
                let mut concrete = decl.clone();
                concrete.property = property.clone();
                concrete.value = value.clone();
                apply(style, &concrete);
            }
        } else if !matches!(decl.property, Property::Custom(_)) {
            apply(style, decl);
        }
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
    fn set_media_environment(&mut self, env: MediaEnvironment) -> bool;
    fn observes_motion(&self) -> bool;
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
        parent: Option<Parent<'_>>,
        system: &Theme,
    ) -> CascadeResult;
    fn resolve_with_lookup<'a>(
        &self,
        id: WidgetId,
        inline: Inline<'_>,
        parent: Option<Parent<'_>>,
        system: &Theme,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> CascadeResult;
}

impl StyleEngine for Cascade {
    fn set_media_environment(&mut self, env: MediaEnvironment) -> bool {
        let changed = self.index.set_media_environment(env);
        if changed {
            self.matches.clear();
        }
        changed
    }

    fn observes_motion(&self) -> bool {
        self.index.observes_motion()
    }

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
        parent: Option<Parent<'_>>,
        system: &Theme,
    ) -> CascadeResult {
        self.resolve_matched(self.matches.get(&id), inline, parent, system, true)
    }

    fn resolve_with_lookup<'a>(
        &self,
        id: WidgetId,
        inline: Inline<'_>,
        parent: Option<Parent<'_>>,
        system: &Theme,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> CascadeResult {
        let matched = self.prepare(self.compute_matches(id, lookup));
        self.resolve_matched(matched.as_ref(), inline, parent, system, false)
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
                matches!(
                    decl.value,
                    CssValue::Inherit | CssValue::Deferred(_) | CssValue::Raw(_)
                ) || (decl.property == Property::Color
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

    fn warn_once(&self, decl: &Declaration, reason: &'static str) {
        let mut key = DefaultHasher::new();
        (&decl.source, decl.line, decl.column, &decl.property).hash(&mut key);
        if let CssValue::Raw(raw) | CssValue::Deferred(raw) = &decl.value {
            raw.hash(&mut key);
        }
        let key = key.finish();
        let mut warned = self.warned.borrow_mut();
        if warned.len() < 65_536 && warned.insert(key) {
            crate::diagnostics::warn(&format!(
                "{}:{}:{}: {reason}",
                decl.source, decl.line, decl.column
            ));
        }
    }

    fn resolve_matched<'a>(
        &'a self,
        matched: Option<&Matched>,
        inline: Inline<'_>,
        parent: Option<Parent<'_>>,
        system: &Theme,
        diagnostics: bool,
    ) -> CascadeResult {
        let inherited = parent.as_ref().map_or(system, |parent| parent.theme);
        if matched.is_none() && !inherited.scope().contextual_raw {
            return CascadeResult {
                style: None,
                theme: inherited.clone(),
            };
        }
        let empty = Matched::default();
        let matched = matched.unwrap_or(&empty);
        let palette_only = parent.is_none()
            && matched
                .rows
                .iter()
                .all(|&r| self.index.get(r).core_default());
        let active = state_bits(inline.state);
        let initial = Style::default();
        let (parent, parent_direction) = parent.map_or((&initial, inline.direction), |parent| {
            (parent.style, parent.direction)
        });
        let inherited_color = parent
            .paint
            .text_color
            .map_or(Color::BLACK, |value| cascade_color(value, inherited));
        let mut winners = tokens::Winners::default();
        let mut deferred = Vec::new();
        let mut accept = |decl: &'a Declaration| match &decl.property {
            Property::Custom(name) if !palette_only => winners.record(name, decl),
            _ if matches!(decl.value, CssValue::Deferred(_)) => deferred.push(decl),
            _ => {}
        };
        for &r in &matched.rows {
            let row = self.index.get(r);
            if row.states & active == row.states {
                row.declarations()
                    .iter()
                    .filter(|decl| !decl.important)
                    .for_each(&mut accept);
            }
        }
        for origin in [2, 1] {
            for &r in &matched.rows {
                let row = self.index.get(r);
                if row.origin() == origin && row.states & active == row.states {
                    row.declarations()
                        .iter()
                        .filter(|decl| decl.important)
                        .for_each(&mut accept);
                }
            }
        }
        let build_scope = |color, dependencies: &[bool], rows: &mut [_]| {
            let sample = |i: usize| {
                if dependencies.get(i) == Some(&true) {
                    inherited_color
                } else {
                    color
                }
            };
            tokens::apply(inherited, system, sample, rows, |decl, reason| {
                if diagnostics {
                    self.warn_once(decl, reason);
                }
            })
        };
        let (mut theme, contextual) = build_scope(inherited_color, &[], &mut winners.rows);
        theme.set_current(inherited_color);
        let resolved_variables = self.resolve_variables(&deferred, &theme, diagnostics);
        let mut computed = Computed {
            initial: &initial,
            resolved_variables: &resolved_variables,
            parent,
            parent_direction,
            parent_theme: inherited,
            context: values::Context {
                direction: inline.direction,
                current: inherited_color,
                accent: system.lookup_color(ColorToken::ACCENT, false),
                accent_text: system.lookup_color(ColorToken::ACCENT_TEXT, false),
            },
        };
        let mut colors = Style::default();
        colors.paint.text_color = inline.style.paint.text_color;
        let source = self.walk(matched, &inline, active, &mut colors, &computed, true);
        let color = colors.paint.text_color;
        computed.context.current = color.map_or(Color::BLACK, |value| cascade_color(value, &theme));
        let contextual_variables;
        if contextual && computed.context.current != inherited_color {
            let dependencies = winners.color_dependencies(color, source, &theme);
            theme = build_scope(computed.context.current, &dependencies, &mut winners.rows).0;
            contextual_variables = self.resolve_variables(&deferred, &theme, diagnostics);
            computed.resolved_variables = &contextual_variables;
        }
        theme.set_current(computed.context.current);
        let mut style = inline.style.clone();
        self.walk(matched, &inline, active, &mut style, &computed, false);
        style.paint.text_color = match color {
            Some(ColorValue::Token(token))
                if theme.scope().contextual_raw
                    && theme.lookup_color(token, false) != computed.context.current =>
            {
                Some(ColorValue::Literal(computed.context.current))
            }
            _ => color,
        };
        CascadeResult {
            style: Some(style),
            theme,
        }
    }

    fn resolve_variables(
        &self,
        deferred: &[&Declaration],
        theme: &Theme,
        diagnostics: bool,
    ) -> HashMap<*const Declaration, Vec<(Property, CssValue)>> {
        let mut resolved_variables = HashMap::new();
        let mut remaining = variables::DEFERRED_SCOPE_BYTES;
        for &decl in deferred {
            let CssValue::Deferred(text) = &decl.value else {
                continue;
            };
            let expanded = variables::substitute_limited(text, remaining, |name| {
                theme.scope().raw.get(name).cloned().flatten()
            })
            .and_then(|value| {
                remaining -= value.len();
                parse_property(decl.property.name(), &value)
                    .map_err(|_| "invalid declaration after substituting custom properties")
            })
            .unwrap_or_else(|reason| {
                if diagnostics {
                    self.warn_once(decl, reason);
                }
                invalid_at_computed_value(&decl.property)
            });
            resolved_variables.insert(std::ptr::from_ref(decl), expanded);
        }
        resolved_variables
    }

    fn walk(
        &self,
        matched: &Matched,
        inline: &Inline<'_>,
        active: u8,
        style: &mut Style,
        computed: &Computed<'_>,
        colors_only: bool,
    ) -> Option<&Declaration> {
        let mut source = None;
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
                        source = Some(decl);
                    }
                }
            }
            lo = hi;
            if layer == 0 {
                if colors_only {
                    if inline.fields.contains(StyleField::TextColor) {
                        style.paint.text_color = inline.style.paint.text_color;
                        source = None;
                    }
                } else {
                    inline.fields.apply(style, inline.style);
                }
            } else if active & (1 << (layer - 1)) != 0
                && let Some(patch) = patch
                && (!colors_only || patch.fields().contains(StyleField::TextColor))
            {
                patch.apply(style);
                source = None;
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
                        source = Some(decl);
                    }
                }
            }
        }
        source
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
