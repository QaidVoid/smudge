use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use crate::diagnostics::warn;
use crate::style::Part;
use crate::stylesheet::media::MediaEnvironment;
use crate::stylesheet::selector::{Compound, Selector};
use crate::stylesheet::{Declaration, Parsed, Stylesheet};
use crate::tree::WidgetId;

use super::matcher::{self, Subject};

#[derive(Default)]
pub(super) struct Index {
    media_environment: MediaEnvironment,
    defaults: Vec<Stylesheet>,
    default_order: Vec<usize>,
    desktop: Vec<Stylesheet>,
    app: Vec<Option<Stylesheet>>,
    seen: Vec<Weak<Parsed>>,
    warned_defaults: HashSet<(usize, usize, usize)>,
    warned_owners: HashSet<(Rc<str>, usize, usize)>,
    rows: Vec<IndexedRule>,
    ranked_rows: Vec<usize>,
    row_ranks: Vec<usize>,
    pub(super) parts: [Vec<usize>; Part::ALL.len()],
    possible_transitions: Vec<Dependency>,
    names: HashMap<Rc<str>, Vec<usize>>,
    classes: HashMap<Rc<str>, Vec<usize>>,
    universal: Vec<usize>,
    ancestor_classes: HashMap<Rc<str>, Vec<Dependency>>,
    ancestor_names: HashMap<Rc<str>, Vec<Dependency>>,
    ancestor_class_keys: HashMap<Rc<str>, Vec<Dependency>>,
    ancestor_other: Vec<Dependency>,
}

#[derive(Clone)]
struct Dependency {
    name: Option<Rc<str>>,
    classes: Rc<[Rc<str>]>,
    root: bool,
    states: u8,
    conditions: u8,
}

impl Dependency {
    fn contains(&self, node: &Subject<'_>, except: Option<&str>) -> bool {
        (!self.root || node.root)
            && self
                .name
                .as_deref()
                .is_none_or(|name| node.name == Some(name))
            && self.classes.iter().all(|class| {
                except == Some(class.as_ref()) || node.classes.contains(&class.as_ref())
            })
    }
}

pub(super) struct IndexedRule {
    sheet: Stylesheet,
    rule: usize,
    selector: usize,
    origin: u8,
    order: usize,
    own_default: bool,
    pub(super) states: u8,
    pub(super) layer: usize,
}

impl IndexedRule {
    fn selector(&self) -> &Selector {
        &self.sheet.0.rules[self.rule].selectors[self.selector]
    }

    pub(super) fn part(&self) -> Option<Part> {
        self.selector().compounds.last()?.part
    }

    pub(super) fn declarations(&self) -> &[Declaration] {
        &self.sheet.0.rules[self.rule].declarations
    }

    pub(super) fn core_default(&self) -> bool {
        self.sheet.0.core_default
    }

    pub(super) fn origin(&self) -> u8 {
        self.origin
    }

    fn order_key(&self) -> (usize, u8, (u32, u32), bool, usize, usize) {
        (
            self.layer,
            self.origin,
            self.selector().specificity,
            self.origin == 0 && !self.own_default,
            self.order,
            self.rule,
        )
    }
}

impl Index {
    fn announce(&mut self, sheet: &Stylesheet) {
        self.seen.retain(|entry| entry.strong_count() != 0);
        let weak = Rc::downgrade(&sheet.0);
        if !self.seen.iter().any(|entry| entry.ptr_eq(&weak)) {
            for diagnostic in sheet.diagnostics() {
                warn(&diagnostic.to_string());
            }
            self.seen.push(weak);
        }
    }

    pub(super) fn register_default(&mut self, sheet: Stylesheet) -> bool {
        if self
            .defaults
            .iter()
            .any(|entry| Rc::ptr_eq(&entry.0, &sheet.0))
        {
            return false;
        }
        self.announce(&sheet);
        let insertion = self.default_order.partition_point(|&key| {
            let other = &self.defaults[key];
            other
                .0
                .source
                .cmp(&sheet.0.source)
                .then_with(|| other.0.source_order.cmp(&sheet.0.source_order))
                .then_with(|| other.0.core_default.cmp(&sheet.0.core_default))
                .is_le()
        });
        self.default_order.insert(insertion, self.defaults.len());
        self.defaults.push(sheet);
        self.rebuild();
        true
    }

    pub(super) fn reserve_app(&mut self) -> usize {
        let slot = self.app.len();
        self.app.push(None);
        slot
    }

    pub(super) fn replace_app(&mut self, slot: usize, sheet: Stylesheet) -> bool {
        if self.app[slot]
            .as_ref()
            .is_some_and(|old| Rc::ptr_eq(&old.0, &sheet.0))
        {
            return false;
        }
        self.announce(&sheet);
        self.app[slot] = Some(sheet);
        self.rebuild();
        true
    }

    pub(super) fn replace_desktop(&mut self, sheets: Vec<Stylesheet>) -> bool {
        if self.desktop.len() == sheets.len()
            && self
                .desktop
                .iter()
                .zip(&sheets)
                .all(|(a, b)| Rc::ptr_eq(&a.0, &b.0))
        {
            return false;
        }
        for sheet in &sheets {
            self.announce(sheet);
        }
        self.desktop = sheets;
        self.rebuild();
        true
    }

    fn rebuild(&mut self) {
        self.names.clear();
        self.classes.clear();
        self.universal.clear();
        self.rows.clear();
        self.parts.iter_mut().for_each(Vec::clear);
        self.possible_transitions.clear();
        self.ancestor_classes.clear();
        self.ancestor_names.clear();
        self.ancestor_class_keys.clear();
        self.ancestor_other.clear();
        let mut owners = HashMap::<Rc<str>, Vec<usize>>::new();
        let mut validated = Vec::new();
        for &key in &self.default_order {
            let sheet = self.defaults[key].clone();
            let mut owned = HashSet::new();
            for rule in &sheet.0.rules {
                for selector in &*rule.selectors {
                    if let [subject] = &*selector.compounds
                        && !subject.impossible
                        && (sheet.0.core_default || !subject.root)
                        && subject.additional_ancestors.is_empty()
                        && let Some(name) = &subject.name
                    {
                        owned.insert(Rc::clone(name));
                    }
                }
            }
            for name in &owned {
                let scopes = owners.entry(Rc::clone(name)).or_default();
                for &other in scopes.iter() {
                    if self
                        .warned_owners
                        .insert((Rc::clone(name), key.min(other), key.max(other)))
                    {
                        warn(&format!(
                            "{} and {} both own the style name {name}",
                            self.defaults[other].0.source, sheet.0.source,
                        ));
                    }
                }
                scopes.push(key);
            }
            validated.push((key, sheet, owned));
        }
        for (order, (key, sheet, owned)) in validated.into_iter().enumerate() {
            for (rule_id, rule) in sheet.0.rules.iter().enumerate() {
                for (selector_id, selector) in rule.selectors.iter().enumerate() {
                    let Some((subject, ancestors)) = selector.compounds.split_last() else {
                        continue;
                    };
                    if subject.impossible {
                        continue;
                    }
                    let owns_subject = subject
                        .name
                        .as_ref()
                        .is_some_and(|name| owned.contains(name));
                    let root_only_core = !sheet.0.core_default && selector_has_root(selector);
                    let not_scoped = !sheet.0.core_default && subject.name.is_none()
                        || subject.name.is_some()
                            && !owns_subject
                            && !ancestor_owned(ancestors, subject, &owned);
                    if root_only_core || not_scoped {
                        if self.warned_defaults.insert((key, rule_id, selector_id))
                            && let Some(first) = rule.declarations.first()
                        {
                            declaration_warning(
                                first,
                                "default selector must use an owned style name or its own ancestor",
                            );
                        }
                        continue;
                    }
                    self.push(&sheet, rule_id, selector_id, 0, order, owns_subject);
                }
                for (i, declaration) in rule.declarations.iter().enumerate() {
                    if declaration.important
                        && self.warned_defaults.insert((key, rule_id, usize::MAX - i))
                    {
                        declaration_warning(
                            declaration,
                            "default stylesheets may not set !important",
                        );
                    }
                }
            }
        }
        let desktop = self.desktop.clone();
        let app = self.app.clone();
        for (origin, sheets) in [
            (1, desktop.into_iter().map(Some).collect::<Vec<_>>()),
            (2, app),
        ] {
            for (order, sheet) in sheets.into_iter().enumerate() {
                let Some(sheet) = sheet else { continue };
                for (rule, row) in sheet.0.rules.iter().enumerate() {
                    for selector in 0..row.selectors.len() {
                        self.push(&sheet, rule, selector, origin, order, false);
                    }
                }
            }
        }
        self.ranked_rows.clear();
        self.ranked_rows.extend(0..self.rows.len());
        self.ranked_rows
            .sort_unstable_by(|&a, &b| self.rows[a].order_key().cmp(&self.rows[b].order_key()));
        self.row_ranks.resize(self.rows.len(), 0);
        for (rank, &row) in self.ranked_rows.iter().enumerate() {
            self.row_ranks[row] = rank;
        }
    }

    pub(super) fn set_media_environment(&mut self, env: MediaEnvironment) -> bool {
        if self.media_environment == env {
            return false;
        }
        self.media_environment = env;
        self.rebuild();
        true
    }

    pub(super) fn observes_motion(&self) -> bool {
        self.defaults
            .iter()
            .chain(&self.desktop)
            .chain(self.app.iter().flatten())
            .any(|sheet| {
                sheet
                    .0
                    .rules
                    .iter()
                    .any(|rule| MediaEnvironment::observes_motion(&rule.media))
            })
    }

    fn push(
        &mut self,
        sheet: &Stylesheet,
        rule: usize,
        selector: usize,
        origin: u8,
        order: usize,
        own_default: bool,
    ) {
        let entry = &sheet.0.rules[rule];
        let selection = &entry.selectors[selector];
        let Some((subject, ancestors)) = selection.compounds.split_last() else {
            return;
        };
        if subject.impossible {
            return;
        }
        if subject.part.is_none()
            && entry.declarations.iter().any(|decl| {
                (origin != 0 || !decl.important)
                    && decl.property == super::Property::Transition
                    && matches!(
                        decl.value,
                        super::CssValue::Spring(Some(_))
                            | super::CssValue::Inherit
                            | super::CssValue::Deferred(_)
                    )
            })
        {
            self.possible_transitions.push(Dependency {
                name: subject.name.clone(),
                classes: subject.classes.clone(),
                root: subject.root,
                states: 0,
                conditions: 0,
            });
        }
        if !entry
            .media
            .iter()
            .all(|query| self.media_environment.matches(query))
        {
            return;
        }
        let states = subject.interactions;
        let layer = (u8::BITS - states.leading_zeros()) as usize;
        let row = IndexedRule {
            sheet: sheet.clone(),
            rule,
            selector,
            origin,
            order,
            own_default,
            states,
            layer,
        };
        for ancestor in ancestors {
            self.record_ancestor(ancestor);
        }
        for chain in &*subject.additional_ancestors {
            for ancestor in &*chain.compounds {
                self.record_ancestor(ancestor);
            }
        }
        let index = self.rows.len();
        if let Some(part) = subject.part
            && subject.name.is_none()
            && subject.classes.is_empty()
            && !subject.root
            && subject.conditions == 0
            && subject.additional_ancestors.is_empty()
            && ancestors.is_empty()
        {
            self.parts[part as usize].push(index);
        } else if let Some(name) = &subject.name {
            self.names.entry(Rc::clone(name)).or_default().push(index);
        } else if let Some(class) = subject.classes.first() {
            self.classes
                .entry(Rc::clone(class))
                .or_default()
                .push(index);
        } else {
            self.universal.push(index);
        }
        self.rows.push(row);
    }

    pub(super) fn can_animate(&self, node: &Subject<'_>, dynamic: &[&str]) -> bool {
        self.possible_transitions.iter().any(|rule| {
            (!rule.root || node.root)
                && rule
                    .name
                    .as_deref()
                    .is_none_or(|name| node.name == Some(name))
                && rule.classes.iter().all(|class| {
                    node.classes.contains(&class.as_ref()) || dynamic.contains(&class.as_ref())
                })
        })
    }

    fn record_ancestor(&mut self, ancestor: &Compound) {
        if !ancestor.impossible {
            let dependency = Dependency {
                name: ancestor.name.clone(),
                classes: ancestor.classes.clone(),
                root: ancestor.root,
                states: ancestor.interactions,
                conditions: ancestor.conditions,
            };
            for class in &*ancestor.classes {
                self.ancestor_classes
                    .entry(class.clone())
                    .or_default()
                    .push(dependency.clone());
            }
            if dependency.states != 0 || dependency.conditions != 0 {
                if let Some(name) = &dependency.name {
                    self.ancestor_names
                        .entry(name.clone())
                        .or_default()
                        .push(dependency);
                } else if let Some(class) = dependency.classes.first() {
                    self.ancestor_class_keys
                        .entry(class.clone())
                        .or_default()
                        .push(dependency);
                } else {
                    self.ancestor_other.push(dependency);
                }
            }
        }
        for chain in &*ancestor.additional_ancestors {
            for ancestor in &*chain.compounds {
                self.record_ancestor(ancestor);
            }
        }
    }

    pub(super) fn ancestor_class_changed(&self, node: &Subject<'_>, class: &str) -> bool {
        self.ancestor_classes
            .get(class)
            .is_some_and(|keys| keys.iter().any(|key| key.contains(node, Some(class))))
    }

    pub(super) fn ancestor_changed(&self, node: &Subject<'_>, states: u8, conditions: u8) -> bool {
        let names = node
            .name
            .and_then(|name| self.ancestor_names.get(name))
            .into_iter();
        let classes = node
            .classes
            .iter()
            .filter_map(|class| self.ancestor_class_keys.get(*class));
        std::iter::once(&self.ancestor_other)
            .chain(names)
            .chain(classes)
            .flatten()
            .any(|key| {
                (key.states & states != 0 || key.conditions & conditions != 0)
                    && key.contains(node, None)
            })
    }

    pub(super) fn get(&self, index: usize) -> &IndexedRule {
        &self.rows[index]
    }

    pub(super) fn sort(&self, rows: &mut [usize]) {
        rows.sort_unstable_by_key(|&r| self.row_ranks[r]);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub(super) fn compute_matches<'a>(
        &self,
        id: WidgetId,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> Vec<usize> {
        let Some(subject) = lookup(id) else {
            return Vec::new();
        };
        let name = subject
            .name
            .and_then(|name| self.names.get(name))
            .into_iter();
        let classes = subject
            .classes
            .iter()
            .filter_map(|class| self.classes.get(*class));
        let mut matches: Vec<_> = std::iter::once(&self.universal)
            .chain(name)
            .chain(classes)
            .flatten()
            .copied()
            .filter(|&index| matcher::matches(self.get(index).selector(), id, lookup))
            .map(|index| self.row_ranks[index])
            .collect();
        matches.sort_unstable();
        for rank in &mut matches {
            *rank = self.ranked_rows[*rank];
        }
        matches
    }
}

#[cold]
fn declaration_warning(decl: &Declaration, message: &str) {
    warn(&format!(
        "{}:{}:{}: {message}",
        decl.source, decl.line, decl.column
    ));
}

fn ancestor_owned(ancestors: &[Compound], subject: &Compound, owned: &HashSet<Rc<str>>) -> bool {
    ancestors.iter().any(|ancestor| {
        ancestor
            .name
            .as_ref()
            .is_some_and(|name| owned.contains(name))
            || ancestor_owned(&[], ancestor, owned)
    }) || subject
        .additional_ancestors
        .iter()
        .any(|chain| ancestor_owned(&chain.compounds, &Compound::default(), owned))
}

fn selector_has_root(selector: &Selector) -> bool {
    fn has_root(compounds: &[Compound]) -> bool {
        compounds.iter().any(|part| {
            part.root
                || part
                    .additional_ancestors
                    .iter()
                    .any(|chain| has_root(&chain.compounds))
        })
    }
    has_root(&selector.compounds)
}
