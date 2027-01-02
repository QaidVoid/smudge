use crate::animation::{ClipSource, Spring, Transition};
use crate::stylesheet::Stylesheet;
use crate::stylesheet::cascade::{
    Cascade, CascadeResult, Contained, DesktopLoad, Inline, Parent, StyleEngine, StyleMetadata,
    StyleNodes, Subject, condition_bits, place_bits, state_bits,
};

use super::interaction::Interaction;
use super::{Dirty, WidgetId, WidgetTree};
use crate::geometry::Size;
use crate::widget::Widget;

use crate::style::{FontSize, Part};
use crate::variants::Variants;

pub(super) enum StyleChange {
    Mounted(WidgetId, bool),
    Class(WidgetId, &'static str),
    Conditions(WidgetId, u8),
    Interaction(WidgetId, u16),
    Ancestry(WidgetId),
    Direction(WidgetId),
}

pub(super) struct StyleHooks {
    change: fn(&mut WidgetTree, StyleChange) -> bool,
    wants: fn(&WidgetTree, WidgetId, u16) -> bool,
    conditions: fn(&WidgetTree, WidgetId) -> u8,
    hover_geometry: fn(&WidgetTree, WidgetId) -> bool,
    pub(super) resolve: fn(&WidgetTree, WidgetId, &Variants) -> Option<CascadeResult>,
}

static STYLES: StyleHooks = StyleHooks {
    change: apply_change,
    wants: WidgetTree::sheet_wants_state,
    conditions: WidgetTree::conditions_for,
    hover_geometry: WidgetTree::sheet_hover_geometry,
    resolve,
};

fn resolve(tree: &WidgetTree, id: WidgetId, variants: &Variants) -> Option<CascadeResult> {
    let node = tree.nodes.get(id)?;
    let parent = node.parent.and_then(|id| {
        tree.nodes.get(id).map(|parent| Parent {
            id,
            style: &parent.resolved,
            text: &parent.text,
            font: tree.font_below(Some(id)),
            direction: parent.resolved_direction,
            theme: &parent.theme,
        })
    });
    Some(tree.cascade.as_deref()?.resolve(
        id,
        Inline {
            sample: &|style, target, ink| tree.sample_text(id, style, target, ink),
            previous: &node.theme,
            style: &node.base,
            fields: node.inline_fields,
            variants,
            state: node.interaction,
            direction: node.resolved_direction,
            font: tree.font_below(node.parent),
        },
        parent,
        &tree.theme,
    ))
}

fn apply_change(tree: &mut WidgetTree, change: StyleChange) -> bool {
    match change {
        StyleChange::Mounted(id, defaults_changed) => tree.match_mounted(id, defaults_changed),
        StyleChange::Class(id, class) => tree.class_style_changed(id, class),
        StyleChange::Conditions(id, before) => tree.conditions_style_changed(id, before),
        StyleChange::Interaction(id, bits) => {
            return tree.interaction_style_changed_by_sheet(id, bits);
        }
        StyleChange::Ancestry(id) => {
            if tree.cascade_active() {
                tree.restyle_branch(id);
            }
        }
        StyleChange::Direction(id) => {
            if tree.cascade_active() {
                let (_, scope) = tree.re_resolve_one(id);
                tree.restyle_inherits(id, scope);
            }
        }
    }
    false
}

impl WidgetTree {
    #[inline(never)]
    pub(super) fn styles_changed(&mut self, change: StyleChange) -> bool {
        self.style_hooks
            .is_some_and(|hooks| (hooks.change)(self, change))
    }

    #[inline(never)]
    pub(super) fn style_conditions(&self, id: WidgetId) -> u8 {
        self.style_hooks
            .map_or(0, |hooks| (hooks.conditions)(self, id))
    }

    #[inline(never)]
    pub(super) fn styles_want_state(&self, id: WidgetId, bits: u16) -> bool {
        self.style_hooks
            .is_some_and(|hooks| (hooks.wants)(self, id, bits))
    }

    pub(super) fn interaction_style_changed(&mut self, id: WidgetId, bit: u16, recheck_clip: bool) {
        let previous = self.recheck_eligibility_clip;
        let previous_hover = self.resolving_hover_clip;
        self.recheck_eligibility_clip |= recheck_clip;
        if bit == Interaction::HOVERED && !self.recheck_eligibility_clip {
            self.resolving_hover_clip = if self.nodes[id].interaction.has(Interaction::HOVERED) {
                ClipSource::HoverFeedback
            } else {
                ClipSource::HoverResting
            };
        }
        if !self.styles_changed(StyleChange::Interaction(id, bit)) {
            self.re_resolve(id);
        }
        self.resolving_hover_clip = previous_hover;
        self.recheck_eligibility_clip = previous;
    }

    pub(crate) fn match_mounted_node(&mut self, id: WidgetId, defaults_changed: bool) {
        self.styles_changed(StyleChange::Mounted(id, defaults_changed));
    }

    fn match_mounted(&mut self, id: WidgetId, defaults_changed: bool) {
        if defaults_changed {
            self.sheet_registrations_changed();
        } else if self.cascade_active() {
            self.rematch_one(id);
            self.re_resolve(id);
        }
    }

    pub(crate) fn mount_style_tags(
        &mut self,
        id: WidgetId,
        name: Option<&'static str>,
        classes: Vec<&'static str>,
        dynamic: Vec<&'static str>,
    ) {
        self.tags_mut().set_tags(id, name, classes, dynamic);
    }

    pub(crate) fn mount_style_slot(&mut self, id: WidgetId, name: &'static str) {
        self.tags_mut().set_slot(id, name);
    }

    fn tags_mut(&mut self) -> &mut dyn StyleMetadata {
        self.style_nodes
            .get_or_insert_with(|| Box::new(StyleNodes::default()))
            .as_mut()
    }

    fn enable_styles(&mut self) -> &mut dyn StyleEngine {
        self.style_hooks = Some(&STYLES);
        let window = self.style_window;
        self.cascade
            .get_or_insert_with(|| {
                let mut cascade = Cascade::default();
                cascade.set_window(window);
                Box::new(cascade)
            })
            .as_mut()
    }

    pub(crate) fn register_default_stylesheet(&mut self, sheet: Stylesheet) -> bool {
        self.enable_styles().register_default(sheet)
    }

    pub(crate) fn reserve_app_stylesheet(&mut self) -> usize {
        self.enable_styles().reserve_app()
    }

    pub(crate) fn replace_app_stylesheet(&mut self, slot: usize, sheet: Stylesheet) {
        if self.enable_styles().replace_app(slot, sheet) {
            self.sheet_registrations_changed();
        }
    }

    pub(crate) fn first_sheet_announcement(&mut self, sheet: &Stylesheet) -> bool {
        self.enable_styles().first_announcement(sheet)
    }

    pub(crate) fn set_desktop_stylesheets(&mut self, sheets: Vec<Stylesheet>, load: DesktopLoad) {
        if sheets.is_empty() && self.cascade.is_none() {
            return;
        }
        if self.enable_styles().replace_desktop(sheets, load) {
            self.sheet_registrations_changed();
        }
    }

    fn sheet_registrations_changed(&mut self) {
        self.sheet_hover_dirty = true;
        self.rematch_all();
    }

    pub(crate) fn change_class(&mut self, id: WidgetId, class: &'static str, on: bool) {
        if !self.nodes.contains_key(id) {
            return;
        }
        if self.tags_mut().class_change(id, class, on) {
            self.styles_changed(StyleChange::Class(id, class));
        }
    }

    fn class_style_changed(&mut self, id: WidgetId, class: &'static str) {
        if self.cascade_active() {
            self.sheet_hover_dirty = true;
            if self.cascade.as_deref().is_some_and(|cascade| {
                self.subject(id)
                    .is_some_and(|node| cascade.ancestor_class_changed(&node, class))
            }) {
                self.restyle_branch(id);
            } else {
                self.rematch_one(id);
                self.re_resolve(id);
            }
        }
    }

    pub(super) fn cascade_active(&self) -> bool {
        self.cascade.as_deref().is_some_and(StyleEngine::active)
    }

    fn sheet_wants_state(&self, id: WidgetId, bits: u16) -> bool {
        let Some(cascade) = &self.cascade else {
            return false;
        };
        let mut mask = Interaction::default();
        mask.set(bits, true);
        self.subject(id)
            .is_some_and(|node| cascade.wants_state(id, &node, state_bits(mask)))
    }

    pub(super) fn sheet_wants_projected_hover(
        &self,
        id: WidgetId,
        hovered: impl Fn(WidgetId) -> bool,
    ) -> bool {
        let Some(cascade) = self.cascade.as_deref() else {
            return false;
        };
        let mut mask = Interaction::default();
        mask.set(Interaction::HOVERED, true);
        let hover = state_bits(mask);
        mask.set(Interaction::PRESSED, true);
        cascade.wants_state_with_lookup(id, state_bits(mask), &|id| {
            let mut subject = self.subject(id)?;
            subject.states = (subject.states & !hover) | if hovered(id) { hover } else { 0 };
            Some(subject)
        })
    }

    fn interaction_style_changed_by_sheet(&mut self, id: WidgetId, bit: u16) -> bool {
        let hovered = self
            .nodes
            .get(id)
            .is_some_and(|node| node.interaction.has(Interaction::HOVERED));
        if bit == Interaction::HOVERED && !hovered {
            self.sheet_hover_pins.retain(|&pin| pin != id);
        }
        if !self.cascade_active() {
            return false;
        }
        let mut mask = Interaction::default();
        mask.set(bit, true);
        let follows_ancestor = self.cascade.as_deref().is_some_and(|cascade| {
            self.subject(id)
                .is_some_and(|node| cascade.ancestor_changed(&node, state_bits(mask), 0))
        });
        if bit != Interaction::HOVERED {
            if bit != Interaction::DISABLED
                && (follows_ancestor
                    || (self.styles_want_state(id, bit)
                        && self.styles_want_state(id, Interaction::HOVERED)))
            {
                self.sheet_hover_dirty = true;
            }
            if !follows_ancestor {
                return false;
            }
        }
        let layout = if follows_ancestor {
            let eligibility = bit == Interaction::DISABLED
                || (bit == Interaction::HOVERED && self.recheck_eligibility_clip);
            self.restyle_branch_for_interaction(id, eligibility)
        } else {
            let (dirty, scope) = self.re_resolve_one(id);
            (dirty != Dirty::Clean || scope)
                && (self.restyle_inherits(id, scope) || dirty == Dirty::Layout)
        };
        if bit == Interaction::HOVERED && hovered && layout {
            self.sheet_hover_pins.push(id);
        }
        true
    }

    /// Returns the conditions that rules test.
    pub(super) fn style_conditions_tested(&self) -> u8 {
        self.cascade
            .as_deref()
            .map_or(0, |cascade| cascade.conditions())
    }

    pub(super) fn conditions_for(&self, id: WidgetId) -> u8 {
        self.nodes.get(id).map_or(0, |node| {
            condition_bits(
                node.a11y_checked,
                node.a11y_extra.as_deref().and_then(|extra| extra.selected) == Some(true),
                node.a11y_extra.as_deref().and_then(|extra| extra.expanded) == Some(true),
            ) | place_bits(node.interaction)
        })
    }

    pub(super) fn conditions_style_changed(&mut self, id: WidgetId, before: u8) {
        if !self.cascade_active() {
            return;
        }
        let tested = self.style_conditions_tested();
        let changed = (before ^ self.conditions_for(id)) & tested;
        if changed == 0 {
            return;
        }
        self.sheet_hover_dirty = true;
        if self.cascade.as_deref().is_some_and(|cascade| {
            self.subject(id)
                .is_some_and(|node| cascade.ancestor_changed(&node, 0, changed))
        }) {
            self.restyle_branch(id);
        } else {
            self.rematch_one(id);
            self.re_resolve(id);
        }
    }

    fn subject(&self, id: WidgetId) -> Option<Subject<'_>> {
        let node = self.nodes.get(id)?;
        let (name, slot, classes) = self
            .style_nodes
            .as_deref()
            .map_or((None, None, &[][..]), |tags| tags.tags(id));
        Some(Subject {
            parent: node.parent,
            name,
            slot,
            classes,
            root: self.root == Some(id),
            states: state_bits(node.interaction),
            conditions: self.conditions_for(id),
            container: self
                .containers
                .as_ref()
                .and_then(|containers| containers.of(id)),
        })
    }

    fn rematch_one(&mut self, id: WidgetId) {
        let Some(node) = self.subject(id) else {
            return;
        };
        let needs_track = self.nodes[id].transition.is_none()
            && self.cascade.as_deref().is_some_and(|cascade| {
                cascade.can_animate(
                    &node,
                    self.style_nodes
                        .as_deref()
                        .map_or(&[], |tags| tags.dynamic(id)),
                )
            });
        if let Some(mut cascade) = self.cascade.take() {
            cascade.match_node(id, &|id| self.subject(id));
            self.cascade = Some(cascade);
        }
        if needs_track {
            self.nodes[id].transition = Some(Box::new(Transition::new(Spring::SMOOTH)));
            self.transitions_mounted = true;
        }
    }

    pub(super) fn refresh_parts(&mut self, id: WidgetId) -> Dirty {
        let Some(cascade) = self.cascade.as_deref() else {
            return Dirty::Clean;
        };
        let node = &mut self.nodes[id];
        let measured = node.with_widget(Widget::measured_parts);
        let cache = if measured.is_empty() {
            let Some(cache) = self.part_styles.get_mut(&id) else {
                return Dirty::Clean;
            };
            cache
        } else {
            self.part_styles.entry(id).or_default()
        };
        let mut dirty = Dirty::Clean;
        for part in Part::ALL {
            let painted = cache.read.get() & (1 << part as u8) != 0;
            let measures = measured.contains(&part);
            if !painted && !measures {
                continue;
            }
            let parent = Parent {
                id,
                style: &node.resolved,
                text: &node.text,
                font: FontSize {
                    parent: node.font_size,
                    scale: self.text_scale,
                },
                direction: node.resolved_direction,
                theme: &node.theme,
            };
            let computed = cascade.resolve_part(part, parent, node.interaction, &self.theme);
            let slot = &mut cache.styles[part as usize];
            if slot.get().is_some_and(|old| **old == computed) {
                continue;
            }
            if painted {
                dirty = dirty.max(Dirty::Paint);
            }
            if measures {
                dirty = dirty.max(
                    node.owner
                        .with(|| node.widget.part_changed(part, &computed.style)),
                );
            }
            if let Some(previous) = slot.get_mut() {
                **previous = computed;
            } else {
                *slot = Box::new(computed).into();
            }
        }
        dirty
    }

    pub(super) fn stylesheet_retains_hover(&self, anchor: WidgetId, inline_hover: bool) -> bool {
        (inline_hover
            || self.sheet_hover_pins.contains(&anchor)
            || self.styles_want_state(anchor, Interaction::HOVERED))
            && self
                .style_hooks
                .is_some_and(|hooks| (hooks.hover_geometry)(self, anchor))
    }

    fn sheet_hover_geometry(&self, anchor: WidgetId) -> bool {
        let Some(cascade) = self.cascade.as_deref() else {
            return false;
        };
        if !cascade.active() {
            return false;
        }
        let mut hovered = Interaction::default();
        hovered.set(Interaction::HOVERED, true);
        let hover_state = state_bits(hovered);
        let lookup = |id| {
            let mut subject = self.subject(id)?;
            if id == anchor {
                subject.states &= !hover_state;
            }
            Some(subject)
        };
        let no_variants = Variants::default();
        let mut pending = vec![anchor];
        let mut hypothetical = std::collections::HashMap::new();
        while let Some(id) = pending.pop() {
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            let mut state = node.interaction;
            if id == anchor {
                state.set(Interaction::HOVERED, false);
            }
            let parent = node.parent.and_then(|id| {
                let node = self.nodes.get(id)?;
                let (style, theme, text, font) = hypothetical.get(&id).map_or(
                    (
                        &node.resolved,
                        &node.theme,
                        &node.text,
                        self.font_below(Some(id)),
                    ),
                    |(style, theme, text, font)| (style, theme, text, *font),
                );
                Some(Parent {
                    id,
                    style,
                    text,
                    font,
                    direction: node.resolved_direction,
                    theme,
                })
            });
            let parent_text = parent.as_ref().map(|parent| parent.text);
            let font = parent
                .as_ref()
                .map_or_else(|| self.font_below(None), |parent| parent.font);
            let variants = node.variants.as_deref().unwrap_or(&no_variants);
            let result = cascade.resolve_with_lookup(
                id,
                Inline {
                    sample: &|_, target, _| target,
                    previous: &node.theme,
                    style: &node.base,
                    fields: node.inline_fields,
                    variants,
                    state,
                    direction: node.resolved_direction,
                    font,
                },
                parent,
                &self.theme,
                &lookup,
            );
            let mut alternate = result
                .style
                .unwrap_or_else(|| crate::variants::resolve(&node.base, variants, state));
            let initial = crate::style::ComputedText::initial(&self.theme);
            let text = alternate.compute_text(parent_text.unwrap_or(&initial), font, &result.theme);
            let below = FontSize {
                parent: font.authored(&alternate),
                ..font
            };
            alternate.layout.compute_lengths(&text);
            self.take_window_size(id, &mut alternate);
            if !node.text.same_metrics(&text)
                || ((alternate.layout != node.resolved.layout
                    || alternate.layout.spacing_changed(&node.theme, &result.theme))
                    && alternate
                        .layout
                        .to_taffy(node.resolved_direction, &result.theme)
                        != node
                            .resolved
                            .layout
                            .to_taffy(node.resolved_direction, &node.theme))
            {
                return true;
            }
            for &part in node.with_widget(Widget::measured_parts) {
                if let Some(current) = self
                    .part_styles
                    .get(&id)
                    .and_then(|cache| cache.styles[part as usize].get())
                {
                    let parent = Parent {
                        id,
                        style: &alternate,
                        text: &text,
                        font: below,
                        direction: node.resolved_direction,
                        theme: &result.theme,
                    };
                    let other = cascade.part_with_lookup(part, parent, state, &self.theme, &lookup);
                    let before = &current.style.text;
                    let after = &other.style.text;
                    if current.style.layout != other.style.layout
                        || before.family != after.family
                        || before.size != after.size
                        || before.weight != after.weight
                        || before.italic != after.italic
                        || before.line_height != after.line_height
                        || current.style.letter_spacing() != other.style.letter_spacing()
                    {
                        return true;
                    }
                }
            }
            hypothetical.insert(id, (alternate, result.theme, text, below));
            pending.extend(self.style_children_of(id));
        }
        false
    }

    pub(super) fn rematch_all(&mut self) {
        self.watch_ends();
        let mut pending: Vec<_> = self
            .nodes
            .iter()
            .filter(|(_, node)| node.parent.is_none())
            .map(|(id, _)| id)
            .collect();
        let mut order = Vec::new();
        while let Some(id) = pending.pop() {
            self.rematch_one(id);
            order.push(id);
            pending.extend(self.style_children_of(id));
        }
        for id in order {
            self.re_resolve_one(id);
        }
    }

    /// Takes the size of the window, by which rules can ask for a size, and
    /// styles the nodes again that such a rule matches or no longer matches.
    pub(crate) fn set_style_window(&mut self, window: Size) {
        let window = Contained {
            inline: true,
            block: true,
            size: Some(window),
        };
        let before = std::mem::replace(&mut self.style_window, window);
        let Some(cascade) = self.cascade.as_mut().filter(|_| before != window) else {
            return;
        };
        cascade.set_window(window);
        if cascade.crosses(None, before, window) {
            let tops = self.nodes.iter().filter(|(_, node)| node.parent.is_none());
            let tops = tops.map(|(id, _)| id).collect();
            self.restyle_sized(tops);
        }
    }

    /// Styles the nodes in the subtrees of `pending` again for which other
    /// sizes hold now, and those that inherit from them.
    pub(super) fn restyle_sized(&mut self, mut pending: Vec<WidgetId>) {
        while let Some(id) = pending.pop() {
            let mut cascade = self.cascade.take();
            let changed = cascade
                .as_mut()
                .is_some_and(|cascade| cascade.match_node(id, &|id| self.subject(id)));
            self.cascade = cascade;
            if changed {
                self.sheet_hover_dirty = true;
                self.re_resolve(id);
            }
            pending.extend(self.style_children_of(id));
        }
    }

    fn style_children_of(&self, id: WidgetId) -> impl Iterator<Item = WidgetId> + '_ {
        self.nodes
            .get(id)
            .into_iter()
            .flat_map(|node| node.children.iter().rev().copied())
            .chain(self.overlays.iter().filter_map(move |overlay| {
                (self.nodes.get(overlay.root)?.parent == Some(id)).then_some(overlay.root)
            }))
    }

    pub(super) fn restyle_branch(&mut self, root: WidgetId) -> bool {
        self.restyle_branch_for_interaction(root, false)
    }

    fn restyle_branch_for_interaction(&mut self, root: WidgetId, track_hover: bool) -> bool {
        let track_hover = track_hover && self.pointer_inside();
        let old_hovered = self.hovered;
        let recheck_pin =
            track_hover && (self.hover_layout_pinned || self.hover_hit_outside_layout());
        let mut rematched_pin = false;
        let mut stack = vec![root];
        let mut layout = false;
        while let Some(id) = stack.pop() {
            rematched_pin |= recheck_pin && old_hovered == Some(id);
            let could_respond = track_hover
                && !self.can_respond(id)
                && self.nodes.get(id).is_some_and(|node| {
                    !node.withdrawn()
                        && !node.interaction.has(Interaction::DISABLED)
                        && (old_hovered == Some(id) || self.clip_holds(id, self.pointer))
                });
            let bits = Interaction::HOVERED | Interaction::PRESSED;
            let was_responder = could_respond.then(|| self.sheet_wants_state(id, bits));
            self.rematch_one(id);
            if was_responder.is_some_and(|before| before != self.sheet_wants_state(id, bits)) {
                self.hover_response_changes.responders.insert(id);
            }
            layout |= self.re_resolve_one(id).0 == Dirty::Layout;
            stack.extend(self.style_children_of(id));
        }
        self.sheet_hover_dirty |= rematched_pin;
        layout
    }

    fn inheriting_children(
        &self,
        parent: WidgetId,
        inherited_changed: bool,
    ) -> impl Iterator<Item = WidgetId> + '_ {
        self.style_children_of(parent).filter(move |&id| {
            inherited_changed
                || self
                    .cascade
                    .as_deref()
                    .is_some_and(|cascade| cascade.inherits(id))
        })
    }

    pub(super) fn restyle_inherits(&mut self, parent: WidgetId, inherited_changed: bool) -> bool {
        let mut stack = std::mem::take(&mut self.inherited_walk);
        stack.extend(self.inheriting_children(parent, inherited_changed));
        let mut layout = false;
        while let Some(id) = stack.pop() {
            let (dirty, inherited) = self.re_resolve_one(id);
            layout |= dirty == Dirty::Layout;
            if dirty != Dirty::Clean || inherited {
                stack.extend(self.inheriting_children(id, inherited));
            }
        }
        self.inherited_walk = stack;
        layout
    }
}
