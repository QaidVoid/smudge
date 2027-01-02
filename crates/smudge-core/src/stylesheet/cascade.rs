#[path = "cascade/desktop.rs"]
mod desktop;
#[path = "cascade/index.rs"]
mod index;
#[cfg(feature = "devtools")]
#[path = "cascade/inspection.rs"]
mod inspection;
#[path = "cascade/matcher.rs"]
mod matcher;
#[path = "cascade/sharing.rs"]
mod sharing;
#[path = "cascade/values.rs"]
mod values;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use crate::animation::TextPaint;
use crate::geometry::Color;
use crate::style::{
    ComputedPart, ComputedText, FontSize, GradientSlot, Length, Part, PropSet, Style, StyleField,
    TextProps, WritingDirection,
};
use crate::text::TextScale;
use crate::theme::{ColorValue, Theme};
use crate::tree::WidgetId;
use crate::tree::interaction::Interaction;
use crate::variants::{StylePatch, Variants};

use super::Ink;
use super::color::CssColor;
use super::media::MediaEnvironment;
use super::property::{CssLength, CssValue, Property, invalid_at_computed_value, parse_property};
use super::{Declaration, Stylesheet};
use super::{tokens, variables};

pub(crate) use desktop::DesktopLoad;
pub(super) use index::DefaultRules;
pub(crate) use matcher::condition_bits;
pub(crate) use matcher::place_bits;
pub(crate) use matcher::state_bits;
pub(crate) use matcher::{Contained, Subject};

#[derive(Default)]
pub(crate) struct Cascade {
    index: index::Index,
    universal_parts: [Matched; Part::ALL.len()],
    matches: sharing::Matches,
    /// Contextual paints that `inherit` must follow, even across nodes
    /// without a transition of their own.
    ink: RefCell<HashMap<WidgetId, Rc<TextPaint>>>,
    /// The problems reported already, once for all the trees of an app.
    warned: Rc<RefCell<HashSet<u64>>>,
    desktop: Option<DesktopLoad>,
}

#[derive(Default)]
pub(crate) struct StyleNodes {
    tags: HashMap<WidgetId, Tags>,
    slots: HashMap<WidgetId, &'static str>,
}

#[derive(Default)]
struct Tags {
    name: Option<&'static str>,
    classes: Vec<&'static str>,
    counts: Vec<u32>,
    dynamic: Vec<&'static str>,
}

#[derive(Default)]
struct Matched {
    rows: Vec<index::RowId>,
    ends: [usize; 7],
    inherits: bool,
    states: u8,
}

pub(crate) struct CascadeResult {
    pub(crate) text_paint: Option<Rc<TextPaint>>,
    pub(crate) ink_changed: bool,
    pub(crate) style: Option<Style>,
    pub(crate) theme: Theme,
}

#[derive(Clone, Copy)]
pub(crate) struct Parent<'a> {
    pub(crate) id: WidgetId,
    pub(crate) text: &'a ComputedText,
    /// What the parts and children of this node take their font size from.
    pub(crate) font: FontSize,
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
    value.provisional(theme)
}

#[derive(Default)]
struct Sources<'a> {
    color: Option<&'a Declaration>,
    background: Option<&'a Declaration>,
    border: Option<&'a Declaration>,
}

impl Sources<'_> {
    fn clear(&mut self, fields: PropSet) {
        if fields.contains(StyleField::TextColor) {
            self.color = None;
        }
        if fields.contains(StyleField::Background) {
            self.background = None;
        }
        if fields.contains(StyleField::BorderColor) {
            self.border = None;
        }
    }
}

impl Computed<'_> {
    fn ink(
        &self,
        source: Option<&Declaration>,
        value: Option<ColorValue>,
        theme: &Theme,
        owner: WidgetId,
        inherited: impl FnOnce() -> Ink,
    ) -> Ink {
        if let Some(ColorValue::Token(token)) = value {
            return tokens::token_ink(theme, token, owner);
        }
        let Some(source) = source else {
            return Ink::Independent;
        };
        let system = [self.context.accent, self.context.accent_text];
        match &source.value {
            CssValue::Inherit => inherited(),
            CssValue::Color(color) => Ink::color(color, owner, system).0,
            CssValue::Deferred(text) => {
                if let Some(values) = self.resolved_variables.get(&std::ptr::from_ref(source)) {
                    for (_, value) in values {
                        match value {
                            CssValue::Inherit => return inherited(),
                            CssValue::Color(color) => {
                                let (ink, context) = Ink::color(color, owner, system);
                                return ink.substituted(
                                    text,
                                    theme.scope(),
                                    context,
                                    None,
                                    None,
                                    source.property == Property::Border,
                                );
                            }
                            _ => {}
                        }
                    }
                }
                Ink::Independent
            }
            _ => Ink::Independent,
        }
    }

    fn apply<'a>(&self, style: &mut Style, decl: &'a Declaration, sources: &mut Sources<'a>) {
        let mut apply = |style: &mut Style, concrete: &Declaration| {
            match concrete.property {
                Property::Color => sources.color = Some(decl),
                Property::BackgroundColor => sources.background = Some(decl),
                Property::BorderColor => sources.border = Some(decl),
                _ => {}
            }
            values::apply(
                style,
                concrete,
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
    pub(crate) sample: &'a dyn Fn(&Style, Color, &Ink) -> Color,
    pub(crate) previous: &'a Theme,
    pub(crate) style: &'a Style,
    pub(crate) fields: PropSet,
    pub(crate) variants: &'a Variants,
    pub(crate) state: Interaction,
    pub(crate) direction: WritingDirection,
    pub(crate) font: FontSize,
}

impl Inline<'_> {
    fn patches(&self) -> [Option<&StylePatch>; 7] {
        let variants = self.variants;
        [
            None,
            variants.hovered.as_ref(),
            variants.drop.as_ref(),
            variants.invalid.as_ref(),
            variants.focused.as_ref(),
            variants.pressed.as_ref(),
            variants.disabled.as_ref(),
        ]
    }
}

/// The tree can retain selector metadata without a registered stylesheet.
/// An installed sheet supplies the engine that consumes it.
pub(crate) trait StyleEngine {
    #[cfg(feature = "devtools")]
    fn inspect<'a>(
        &self,
        id: WidgetId,
        inline: Inline<'_>,
        details: &mut crate::inspect::NodeStyles,
        parent: &dyn Fn(WidgetId) -> Option<(Parent<'a>, Interaction)>,
    );
    /// Returns a cascade with the same sheets and no matched node.
    #[cfg(not(target_arch = "wasm32"))]
    fn beside(&self) -> Box<dyn StyleEngine>;
    fn set_media_environment(&mut self, env: MediaEnvironment) -> bool;
    /// Takes the size of the window.
    fn set_window(&mut self, window: Contained);
    /// Returns whether other rules count below the containers of the `name`, or
    /// without one in the window, when their size changes.
    fn crosses(&self, name: Option<&str>, before: Contained, after: Contained) -> bool;
    fn observes_motion(&self) -> bool;
    fn register_default(&mut self, sheet: Stylesheet) -> bool;
    fn reserve_app(&mut self) -> usize;
    fn replace_app(&mut self, slot: usize, sheet: Stylesheet) -> bool;
    fn first_announcement(&mut self, sheet: &Stylesheet) -> bool;
    fn replace_desktop(&mut self, sheets: Vec<Stylesheet>, load: DesktopLoad) -> bool;
    fn forget(&mut self, id: WidgetId);
    fn active(&self) -> bool;
    fn ancestor_class_changed(&self, node: &Subject<'_>, class: &str) -> bool;
    fn ancestor_changed(&self, node: &Subject<'_>, states: u8, conditions: u8) -> bool;
    /// Returns the conditions that rules test.
    fn conditions(&self) -> u8;
    fn can_animate(&self, node: &Subject<'_>, dynamic: &[&'static str]) -> bool;
    fn wants_state(&self, id: WidgetId, node: &Subject<'_>, states: u8) -> bool;
    fn wants_state_with_lookup<'a>(
        &self,
        id: WidgetId,
        states: u8,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> bool;
    fn inherits(&self, id: WidgetId) -> bool;
    fn text_ink(&self, id: WidgetId) -> Ink;
    /// Matches a node, and returns whether other rules match it than before
    /// where a size decides about some.
    fn match_node<'a>(
        &mut self,
        id: WidgetId,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> bool;
    fn resolve_part(
        &self,
        part: Part,
        node: Parent<'_>,
        state: Interaction,
        system: &Theme,
    ) -> ComputedPart;
    fn part_with_lookup<'a>(
        &self,
        part: Part,
        node: Parent<'_>,
        state: Interaction,
        system: &Theme,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> ComputedPart;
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
    #[cfg(feature = "devtools")]
    fn inspect<'a>(
        &self,
        id: WidgetId,
        inline: Inline<'_>,
        details: &mut crate::inspect::NodeStyles,
        parent: &dyn Fn(WidgetId) -> Option<(Parent<'a>, Interaction)>,
    ) {
        self.inspect_styles(id, inline, details, parent);
    }

    fn set_media_environment(&mut self, env: MediaEnvironment) -> bool {
        let changed = self.index.set_media_environment(env);
        if changed {
            self.reset_matches();
        }
        changed
    }

    fn set_window(&mut self, window: Contained) {
        self.index.window = window;
    }

    fn crosses(&self, name: Option<&str>, before: Contained, after: Contained) -> bool {
        self.index.crosses(name, before, after)
    }

    fn observes_motion(&self) -> bool {
        self.index.observes_motion()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn beside(&self) -> Box<dyn StyleEngine> {
        let mut cascade = Cascade {
            index: self.index.clone(),
            desktop: self.desktop.clone(),
            warned: Rc::clone(&self.warned),
            ..Cascade::default()
        };
        cascade.reset_matches();
        Box::new(cascade)
    }

    fn register_default(&mut self, sheet: Stylesheet) -> bool {
        let changed = self.index.register_default(sheet);
        if changed {
            self.reset_matches();
        }
        changed
    }

    fn reserve_app(&mut self) -> usize {
        self.index.reserve_app()
    }

    fn replace_app(&mut self, slot: usize, sheet: Stylesheet) -> bool {
        let changed = self.index.replace_app(slot, sheet);
        if changed {
            self.reset_matches();
        }
        changed
    }

    fn first_announcement(&mut self, sheet: &Stylesheet) -> bool {
        self.index.first_announcement(sheet)
    }

    fn replace_desktop(&mut self, sheets: Vec<Stylesheet>, load: DesktopLoad) -> bool {
        self.desktop = (!sheets.is_empty()).then_some(load);
        let changed = self.index.replace_desktop(sheets);
        if changed {
            self.reset_matches();
        }
        changed
    }

    fn forget(&mut self, id: WidgetId) {
        self.matches.forget(id);
        self.ink.get_mut().remove(&id);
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

    fn conditions(&self) -> u8 {
        self.index.conditions
    }

    fn can_animate(&self, node: &Subject<'_>, dynamic: &[&'static str]) -> bool {
        self.index.can_animate(node, dynamic)
    }

    fn wants_state(&self, id: WidgetId, node: &Subject<'_>, states: u8) -> bool {
        self.matches
            .node(id)
            .is_some_and(|matched| matched.states & states != 0)
            || self.universal_parts.iter().any(|m| m.states & states != 0)
            || self
                .matches
                .parts(id)
                .iter()
                .any(|(_, m)| m.states & states != 0)
            || self.index.ancestor_changed(node, states, 0)
    }

    fn wants_state_with_lookup<'a>(
        &self,
        id: WidgetId,
        states: u8,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> bool {
        self.universal_parts.iter().any(|m| m.states & states != 0)
            || lookup(id).is_some_and(|node| self.index.ancestor_changed(&node, states, 0))
            || self.index.matches_state(id, states, lookup)
    }

    fn inherits(&self, id: WidgetId) -> bool {
        self.matches
            .node(id)
            .is_some_and(|matched| matched.inherits)
    }

    fn text_ink(&self, id: WidgetId) -> Ink {
        self.ink
            .borrow()
            .get(&id)
            .map(|paint| paint.text.clone())
            .unwrap_or_default()
    }

    fn match_node<'a>(
        &mut self,
        id: WidgetId,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> bool {
        self.rematch(id, lookup)
    }

    fn resolve_part(
        &self,
        part: Part,
        node: Parent<'_>,
        state: Interaction,
        system: &Theme,
    ) -> ComputedPart {
        let matched = self
            .matches
            .parts(node.id)
            .iter()
            .find(|(p, _)| *p == part)
            .map_or(&self.universal_parts[part as usize], |(_, matched)| matched);
        self.part_style(matched, node, state, system, true)
    }

    fn part_with_lookup<'a>(
        &self,
        part: Part,
        node: Parent<'_>,
        state: Interaction,
        system: &Theme,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> ComputedPart {
        let rows = self.index.compute_matches(node.id, lookup);
        let matching = rows
            .into_iter()
            .filter(|&row| self.index.get(row).part() == Some(part));
        let scoped = self.prepare_part(part, matching);
        self.part_style(
            scoped
                .as_ref()
                .unwrap_or(&self.universal_parts[part as usize]),
            node,
            state,
            system,
            false,
        )
    }

    fn resolve(
        &self,
        id: WidgetId,
        inline: Inline<'_>,
        parent: Option<Parent<'_>>,
        system: &Theme,
    ) -> CascadeResult {
        self.resolve_matched(
            self.matches.node(id),
            inline,
            parent,
            system,
            Some(id),
            true,
        )
    }

    fn resolve_with_lookup<'a>(
        &self,
        id: WidgetId,
        inline: Inline<'_>,
        parent: Option<Parent<'_>>,
        system: &Theme,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> CascadeResult {
        let mut rows = self.index.compute_matches(id, lookup);
        rows.retain(|&r| self.index.get(r).part().is_none());
        let matched = self.prepare(rows);
        self.resolve_matched(matched.as_ref(), inline, parent, system, None, false)
    }
}

impl Cascade {
    fn reset_matches(&mut self) {
        self.matches.clear();
        self.universal_parts = std::array::from_fn(|i| {
            let mut rows = self.index.part_rows(i);
            self.index.sort(&mut rows);
            self.prepare(rows).unwrap_or_default()
        });
    }

    fn prepare_part(
        &self,
        part: Part,
        rows: impl Iterator<Item = index::RowId>,
    ) -> Option<Matched> {
        let mut rows: Vec<_> = rows.collect();
        if rows.is_empty() {
            return None;
        }
        rows.extend_from_slice(&self.universal_parts[part as usize].rows);
        self.index.sort(&mut rows);
        self.prepare(rows)
    }

    fn part_style(
        &self,
        matched: &Matched,
        node: Parent<'_>,
        state: Interaction,
        system: &Theme,
        diagnostics: bool,
    ) -> ComputedPart {
        let result = self.resolve_matched(
            Some(matched),
            Inline {
                sample: &|_, color, _| color,
                previous: node.theme,
                style: &Style::default(),
                fields: PropSet::default(),
                variants: &Variants::default(),
                state,
                direction: node.direction,
                font: node.font,
            },
            Some(node),
            system,
            None,
            diagnostics,
        );
        let mut style = result.style.unwrap_or_default();
        #[cfg(debug_assertions)]
        let inherits_color = style.text.color.is_none();
        let text = style.compute_text(node.text, node.font, &result.theme);
        style.paint.background = style
            .paint
            .background
            .map(|color| color.provisional(&result.theme).into());
        let gradient = style.paint.gradient(GradientSlot::Background);
        let gradient = gradient.map(|gradient| gradient.in_theme(&result.theme));
        style.paint.set_gradient(GradientSlot::Background, gradient);
        style.layout.compute_lengths(&text);
        if text.letter_spacing != 0.0 || style.letter_spacing().is_some() {
            style.set_letter_spacing(Some(Length::Px(text.letter_spacing)));
        }
        style.text = TextProps {
            color: Some(text.color.into()),
            family: text.family,
            size: Some(text.size),
            weight: Some(text.weight),
            italic: Some(text.italic),
            line_height: Some(text.line_height),
            align: Some(text.align),
        };
        style.font_size_in_em = false;
        ComputedPart {
            style,
            #[cfg(debug_assertions)]
            inherits_color,
        }
    }

    fn prepare(&self, rows: Vec<index::RowId>) -> Option<Matched> {
        if rows.is_empty() {
            return None;
        }
        let ends = std::array::from_fn(|layer| {
            rows.partition_point(|&r| self.index.get(r).layer() <= layer)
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
            .fold(0, |bits, &row| bits | self.index.get(row).watched());
        Some(Matched {
            rows,
            ends,
            inherits,
            states,
        })
    }

    fn warn_once(&self, decl: &Declaration, reason: &'static str) {
        if self
            .desktop
            .as_ref()
            .is_some_and(|load| load.warn(decl, reason))
        {
            return;
        }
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

    /// Retains one shared snapshot only while the winning declarations
    /// use live ink. Hypothetical hover geometry never updates the cache.
    fn resolved(
        &self,
        id: Option<WidgetId>,
        style: Option<Style>,
        theme: Theme,
        paint: TextPaint,
    ) -> CascadeResult {
        let mut result = CascadeResult {
            style,
            theme,
            text_paint: None,
            ink_changed: false,
        };
        if let Some(id) = id {
            let mut ink = self.ink.borrow_mut();
            if paint == TextPaint::default() {
                result.ink_changed = ink.remove(&id).is_some();
            } else if let Some(old) = ink.get(&id)
                && **old == paint
            {
                result.text_paint = Some(old.clone());
            } else {
                let next = Rc::new(paint);
                ink.insert(id, next.clone());
                result.text_paint = Some(next);
                result.ink_changed = true;
            }
        }
        result
    }

    fn resolve_matched<'a>(
        &'a self,
        matched: Option<&Matched>,
        inline: Inline<'_>,
        parent: Option<Parent<'_>>,
        system: &Theme,
        id: Option<WidgetId>,
        diagnostics: bool,
    ) -> CascadeResult {
        let inherited = parent.as_ref().map_or(system, |parent| parent.theme);
        let parent_id = parent.as_ref().map(|parent| parent.id);
        let inherited_ink = |field: fn(&TextPaint) -> &Ink| {
            parent_id
                .and_then(|id| self.ink.borrow().get(&id).map(|paint| field(paint).clone()))
                .unwrap_or_default()
        };
        if matched.is_none()
            && !inherited.scope().contextual_raw
            && inherited.scope().text_tokens.is_empty()
        {
            return self.resolved(id, None, inherited.clone(), TextPaint::default());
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
        let initial_text = ComputedText::initial(system);
        let (parent, parent_direction, parent_text) = parent
            .map_or((&initial, inline.direction, &initial_text), |parent| {
                (parent.style, parent.direction, parent.text)
            });
        let inherited_color = parent_text.color;
        let mut winners = tokens::Winners::default();
        let mut deferred = Vec::new();
        let mut captures = matches!(inline.style.text.color, Some(ColorValue::Token(_)));
        let mut app = None;
        let mut accept = |decl: &'a Declaration, origin: u8| match &decl.property {
            Property::Custom(name) if !palette_only => {
                if origin == 1 {
                    app.get_or_insert_with(|| Box::new(winners.clone()));
                } else if let Some(app) = &mut app {
                    app.record(name, decl);
                }
                winners.record(name, decl);
            }
            Property::Color if matches!(decl.value, CssValue::ColorToken(_)) => captures = true,
            _ if matches!(decl.value, CssValue::Deferred(_)) => {
                captures |= decl.property == Property::Color;
                deferred.push(decl);
            }
            _ => {}
        };
        for &r in &matched.rows {
            let row = self.index.get(r);
            if row.applies(active) {
                row.declarations()
                    .iter()
                    .filter(|decl| !decl.important)
                    .for_each(|decl| accept(decl, row.origin()));
            }
        }
        for origin in [2, 1] {
            for &r in &matched.rows {
                let row = self.index.get(r);
                if row.origin() == origin && row.applies(active) {
                    row.declarations()
                        .iter()
                        .filter(|decl| decl.important)
                        .for_each(|decl| accept(decl, row.origin()));
                }
            }
        }
        let owner = id.unwrap_or_default();
        let incoming = parent_id.unwrap_or_default();
        if !captures && active != 0 && !winners.rows.is_empty() {
            captures = inline
                .patches()
                .into_iter()
                .skip(1)
                .enumerate()
                .any(|(bit, patch)| {
                    active & (1 << bit) != 0
                        && patch.is_some_and(|p| p.fields().contains(StyleField::TextColor))
                });
        }
        let provisional = if captures { incoming } else { owner };
        let fallback = self.desktop.as_ref().and_then(|_| {
            winners.app_fallback(
                app.as_deref_mut(),
                inherited,
                (inherited_color, provisional, inline.previous),
            )
        });
        let build_scope = |rows: &mut [_], local: Option<(Color, &[bool], &Theme)>| {
            let sample = |i: usize| match local {
                None => (inherited_color, provisional, inline.previous),
                Some((_, dependencies, first)) if dependencies[i] => {
                    (inherited_color, incoming, first)
                }
                Some((color, ..)) => (color, owner, inline.previous),
            };
            tokens::apply(
                inherited,
                &sample,
                rows,
                fallback.as_ref(),
                &mut |decl, reason| {
                    if diagnostics {
                        self.warn_once(decl, reason);
                    }
                },
            )
        };
        let (mut theme, contextual) = build_scope(&mut winners.rows, None);
        theme.set_current(inherited_color);
        let resolved_variables = self.resolve_variables(&deferred, &theme, diagnostics);
        let (accent, accent_text) = system.scope().system_colors;
        let mut computed = Computed {
            initial: &initial,
            resolved_variables: &resolved_variables,
            parent,
            parent_direction,
            parent_theme: inherited,
            context: values::Context {
                direction: inline.direction,
                current: inherited_color,
                initial_color: initial_text.color,
                em: inline.font.parent,
                accent,
                accent_text,
            },
        };
        let mut colors = inline.style.clone();
        let source = self
            .walk(matched, &inline, active, &mut colors, &computed, true)
            .color;
        let color = colors.text.color;
        computed.context.em = inline.font.scaled(&colors);
        let target = color.map_or(inherited_color, |value| cascade_color(value, &theme));
        let text = if color.is_some() {
            computed.ink(source, color, &theme, incoming, || Ink::Independent)
        } else {
            Ink::Independent
        };
        computed.context.current = (inline.sample)(&colors, target, &text);
        let contextual_variables;
        if contextual && (color.is_some() || captures) {
            let dependencies = winners.color_dependencies(color, color.and(source), &theme);
            if !dependencies.iter().all(|&used| used) {
                theme = build_scope(
                    &mut winners.rows,
                    Some((computed.context.current, &dependencies, &theme)),
                )
                .0;
                if computed.context.current != inherited_color {
                    contextual_variables = self.resolve_variables(&deferred, &theme, diagnostics);
                    computed.resolved_variables = &contextual_variables;
                }
            }
        }
        theme.set_current(computed.context.current);
        let mut style = inline.style.clone();
        let sources = self.walk(matched, &inline, active, &mut style, &computed, false);
        style.text.size = colors.text.size;
        style.font_size_in_em = colors.font_size_in_em;
        style.paint.copy_transition(&colors.paint);
        style.text.color = match color {
            Some(ColorValue::Token(token))
                if theme.scope().contextual_raw && theme.lookup_color(token, false) != target =>
            {
                Some(ColorValue::Literal(target))
            }
            _ => color,
        };
        let gradient = colors.paint.gradient(GradientSlot::Text).cloned();
        style.paint.set_gradient(GradientSlot::Text, gradient);
        let text_paint = TextPaint {
            text,
            background: computed.ink(
                sources.background,
                style.paint.background,
                &theme,
                owner,
                || inherited_ink(|paint| &paint.background),
            ),
            border: computed.ink(
                sources.border,
                style.paint.border_color,
                &theme,
                owner,
                || inherited_ink(|paint| &paint.border),
            ),
        };
        self.resolved(id, Some(style), theme, text_paint)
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
        text_context: bool,
    ) -> Sources<'_> {
        let in_pass = |decl: &Declaration| {
            matches!(
                decl.property,
                Property::Color | Property::FontSize | Property::Transition
            ) == text_context
        };
        let mut sources = Sources::default();
        let patches = inline.patches();
        let mut lo = 0;
        for (layer, (hi, patch)) in matched.ends.iter().copied().zip(patches).enumerate() {
            for &r in &matched.rows[lo..hi] {
                let row = self.index.get(r);
                if row.applies(active) {
                    for decl in row
                        .declarations()
                        .iter()
                        .filter(|decl| !decl.important && in_pass(decl))
                    {
                        computed.apply(style, decl, &mut sources);
                    }
                }
            }
            lo = hi;
            if layer == 0 {
                inline.fields.apply(style, inline.style);
                sources.clear(inline.fields);
            } else if active & (1 << (layer - 1)) != 0
                && let Some(patch) = patch
            {
                patch.apply(style);
                sources.clear(patch.fields());
            }
        }
        for origin in [2, 1] {
            for &r in &matched.rows {
                let row = self.index.get(r);
                if row.origin() == origin && row.applies(active) {
                    for decl in row
                        .declarations()
                        .iter()
                        .filter(|decl| decl.important && in_pass(decl))
                    {
                        computed.apply(style, decl, &mut sources);
                    }
                }
            }
        }
        sources
    }
}

pub(crate) fn synthetic_part(
    part: Part,
    style: &Style,
    text: &ComputedText,
    theme: &Theme,
    direction: WritingDirection,
) -> ComputedPart {
    thread_local! {
        static CORE: Cascade = {
            let mut cascade = Cascade::default();
            cascade.register_default(super::default_sheet());
            cascade
        };
    }
    let node = Parent {
        id: WidgetId::default(),
        text,
        font: FontSize {
            parent: text.size,
            scale: TextScale::default(),
        },
        style,
        direction,
        theme,
    };
    CORE.with(|core| core.resolve_part(part, node, Interaction::default(), theme))
}

pub(crate) trait StyleMetadata {
    fn set_tags(
        &mut self,
        id: WidgetId,
        name: Option<&'static str>,
        classes: Vec<&'static str>,
        dynamic: Vec<&'static str>,
    );
    fn set_slot(&mut self, id: WidgetId, name: &'static str);
    fn class_change(&mut self, id: WidgetId, class: &'static str, on: bool) -> bool;
    fn tags(&self, id: WidgetId) -> (Option<&'static str>, Option<&'static str>, &[&'static str]);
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
        self.tags.insert(id, tags);
    }

    fn set_slot(&mut self, id: WidgetId, name: &'static str) {
        self.slots.insert(id, name);
    }

    fn class_change(&mut self, id: WidgetId, class: &'static str, on: bool) -> bool {
        self.tags.entry(id).or_default().update(class, on)
    }

    fn tags(&self, id: WidgetId) -> (Option<&'static str>, Option<&'static str>, &[&'static str]) {
        let (name, classes) = self
            .tags
            .get(&id)
            .map_or((None, &[][..]), |tags| (tags.name, tags.classes.as_slice()));
        let slot = self
            .slots
            .get(&id)
            .copied()
            .filter(|slot| Some(*slot) != name);
        (name, slot, classes)
    }

    fn forget(&mut self, id: WidgetId) {
        self.tags.remove(&id);
        self.slots.remove(&id);
    }

    fn dynamic(&self, id: WidgetId) -> &[&'static str] {
        self.tags
            .get(&id)
            .map_or(&[], |tags| tags.dynamic.as_slice())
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
