use crate::sort::sort_by_key;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::rc::{Rc, Weak};

use crate::diagnostics::warn;
use crate::style::Part;
use crate::stylesheet::media::{MediaEnvironment, MediaFeature, SizeFeature};
use crate::stylesheet::selector::{Compound, Selector};
use crate::stylesheet::{Declaration, EXPANSION_BUDGET, Parsed, Stylesheet};
use crate::tree::WidgetId;

use super::matcher::{self, Contained, Subject};

#[derive(Clone, Default)]
pub(super) struct Index {
    media_environment: MediaEnvironment,
    defaults: Vec<Stylesheet>,
    desktop: Vec<Stylesheet>,
    app: Vec<Option<Stylesheet>>,
    seen: Vec<Weak<Parsed>>,
    sources: Vec<Source>,
    /// The size of the window, which the rules with a size ask for.
    pub(super) window: Contained,
    /// The sizes that rules ask for.
    sizes: Vec<SizeFeature>,
    pub(super) ancestor_states: u8,
    /// The conditions that rules test.
    pub(super) conditions: u8,
}

#[derive(Clone)]
struct Source {
    sheet: Stylesheet,
    origin: u8,
    buckets: Rc<Buckets>,
}

#[derive(Debug, Default)]
struct Buckets {
    rows: Vec<Row>,
    parts: [Vec<usize>; Part::ALL.len()],
    possible_transitions: Vec<Dependency>,
    names: HashMap<Rc<str>, NonZeroUsize>,
    classes: HashMap<Rc<str>, NonZeroUsize>,
    universal: Vec<usize>,
    ancestor_classes: HashMap<Rc<str>, Vec<Dependency>>,
    ancestor_names: HashMap<Rc<str>, Vec<Dependency>>,
    ancestor_class_keys: HashMap<Rc<str>, Vec<Dependency>>,
    ancestor_other: Vec<Dependency>,
    ancestor_states: u8,
    /// The conditions that its rows test.
    conditions: u8,
    /// The sizes that its rows ask for.
    sizes: Vec<SizeFeature>,
}

/// A sheet owns its names independently of other defaults and of which
/// media rules are active. Keep that work with the parsed selectors, not
/// with an app. Neither selector offsets nor names retain the sheet.
#[derive(Debug)]
pub(in crate::stylesheet) struct DefaultRules {
    owned: HashSet<Rc<str>>,
    index: DefaultIndex,
    warnings: Vec<(usize, usize, &'static str)>,
}

/// Only an unconditional default can share all buckets across trees.
/// Conditional defaults retain the validated selectors instead. Each tree
/// indexes those selectors for its own media environment.
#[derive(Debug)]
enum DefaultIndex {
    Shared(Rc<Buckets>),
    Conditional(Vec<(usize, usize, bool)>),
}

impl Parsed {
    pub(in crate::stylesheet) fn defaults(&self) -> &DefaultRules {
        self.default_rules
            .get_or_init(|| Rc::new(DefaultRules::prepare(self)))
    }
}

impl DefaultRules {
    fn prepare(sheet: &Parsed) -> Self {
        let mut owned = HashSet::new();
        let mut selectors = Vec::new();
        let mut warnings = Vec::new();
        let mut count = 0_usize;
        for rule in &sheet.rules {
            count = count.saturating_add(rule.selectors.len());
            for selector in &*rule.selectors {
                if let [subject] = &*selector.compounds
                    && !subject.impossible
                    && (sheet.core_default || !subject.root)
                    && subject.additional_ancestors.is_empty()
                    && let Some(name) = &subject.name
                {
                    owned.insert(Rc::clone(name));
                }
            }
        }
        let mut shared = sheet
            .rules
            .iter()
            .all(|rule| rule.media.is_empty())
            .then(|| Buckets {
                rows: Vec::with_capacity(count.min(EXPANSION_BUDGET)),
                names: HashMap::with_capacity(owned.len()),
                ..Buckets::default()
            });
        for (rule_id, rule) in sheet.rules.iter().enumerate() {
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
                let root_only_core = !sheet.core_default && selector_has_root(selector);
                let not_scoped = !sheet.core_default && subject.name.is_none()
                    || subject.name.is_some()
                        && !owns_subject
                        && !ancestor_owned(ancestors, subject, &owned);
                if root_only_core || not_scoped {
                    if !rule.declarations.is_empty() {
                        warnings.push((
                            rule_id,
                            0,
                            "default selector must use an owned style name or its own ancestor",
                        ));
                    }
                } else if let Some(buckets) = &mut shared {
                    buckets.push(
                        sheet,
                        rule_id,
                        selector_id,
                        MediaEnvironment::default(),
                        true,
                        owns_subject,
                    );
                } else {
                    selectors.push((rule_id, selector_id, owns_subject));
                }
            }
            for (i, declaration) in rule.declarations.iter().enumerate() {
                if declaration.important {
                    warnings.push((rule_id, i, "default stylesheets may not set !important"));
                }
            }
        }
        let index = match shared {
            Some(buckets) => DefaultIndex::Shared(Rc::new(buckets)),
            None => DefaultIndex::Conditional(selectors),
        };
        Self {
            owned,
            index,
            warnings,
        }
    }
}

#[derive(Clone, Debug)]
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
            && self.name.as_deref().is_none_or(|name| node.has_name(name))
            && self.classes.iter().all(|class| {
                except == Some(class.as_ref()) || node.classes.contains(&class.as_ref())
            })
    }
}

#[derive(Debug)]
struct Row {
    rule: usize,
    selector: usize,
    own_default: bool,
    /// One-based links keep the end of each bucket in the same word.
    next: Option<NonZeroUsize>,
    states: u8,
    /// The states without which it counts.
    absent: u8,
    layer: u8,
    /// Whether a size decides if it counts.
    sized: bool,
}

/// Source positions are local to an index. Match lists are discarded
/// before a changed source order is used.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct RowId {
    source: usize,
    row: usize,
}

pub(super) struct IndexedRule<'a> {
    source: &'a Source,
    row: &'a Row,
}

impl<'a> IndexedRule<'a> {
    fn selector(&self) -> &Selector {
        &self.source.sheet.0.rules[self.row.rule].selectors[self.row.selector]
    }

    pub(super) fn part(&self) -> Option<Part> {
        self.selector().compounds.last()?.part
    }

    pub(super) fn declarations(&self) -> &'a [Declaration] {
        &self.source.sheet.0.rules[self.row.rule].declarations
    }

    pub(super) fn core_default(&self) -> bool {
        self.source.sheet.0.core_default
    }

    pub(super) fn origin(&self) -> u8 {
        self.source.origin
    }

    /// Returns whether it counts while the node has the states `active`.
    pub(super) fn applies(&self, active: u8) -> bool {
        active & self.row.states == self.row.states && active & self.row.absent == 0
    }

    /// Returns the states that decide whether it counts.
    pub(super) fn watched(&self) -> u8 {
        self.row.states | self.row.absent
    }

    pub(super) fn layer(&self) -> usize {
        usize::from(self.row.layer)
    }

    fn order_key(&self, source: usize) -> (usize, u8, (u32, u32), bool, usize, usize) {
        (
            self.layer(),
            self.source.origin,
            self.selector().specificity,
            self.source.origin == 0 && !self.row.own_default,
            source,
            self.row.rule,
        )
    }
}

impl Source {
    fn new(sheet: &Stylesheet, origin: u8, env: MediaEnvironment) -> Self {
        let buckets = if origin == 0 {
            match &sheet.0.defaults().index {
                DefaultIndex::Shared(buckets) => buckets.clone(),
                DefaultIndex::Conditional(selectors) => Buckets::defaults(&sheet.0, selectors, env),
            }
        } else {
            let mut buckets = Buckets::default();
            for (rule, row) in sheet.0.rules.iter().enumerate() {
                for selector in 0..row.selectors.len() {
                    buckets.push(&sheet.0, rule, selector, env, false, false);
                }
            }
            Rc::new(buckets)
        };
        Self {
            sheet: sheet.clone(),
            origin,
            buckets,
        }
    }
}

impl Index {
    pub(super) fn first_announcement(&mut self, sheet: &Stylesheet) -> bool {
        self.seen.retain(|entry| entry.strong_count() != 0);
        let weak = Rc::downgrade(&sheet.0);
        if self.seen.iter().any(|entry| entry.ptr_eq(&weak)) {
            return false;
        }
        self.seen.push(weak);
        true
    }

    fn announce(&mut self, sheet: &Stylesheet) {
        if self.first_announcement(sheet) {
            for diagnostic in sheet.diagnostics() {
                warn(&diagnostic.to_string());
            }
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
        let insertion = self.defaults.partition_point(|other| {
            other
                .0
                .source
                .cmp(&sheet.0.source)
                .then_with(|| other.0.sources().cmp(sheet.0.sources()))
                .then_with(|| other.0.core_default.cmp(&sheet.0.core_default))
                .is_le()
        });
        let defaults = sheet.0.defaults();
        for (index, other) in self.defaults.iter().enumerate() {
            for name in defaults.owned.intersection(&other.0.defaults().owned) {
                let (first, second) = if index < insertion {
                    (other, &sheet)
                } else {
                    (&sheet, other)
                };
                warn(&format!(
                    "{} and {} both own the style name {name}",
                    first.0.source, second.0.source,
                ));
            }
        }
        for &(rule, declaration, message) in &defaults.warnings {
            declaration_warning(&sheet.0.rules[rule].declarations[declaration], message);
        }
        self.defaults.insert(insertion, sheet);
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
        self.desktop = sheets;
        self.rebuild();
        true
    }

    fn rebuild(&mut self) {
        let sheets = self
            .defaults
            .iter()
            .map(|sheet| (0, sheet))
            .chain(self.desktop.iter().map(|sheet| (1, sheet)))
            .chain(self.app.iter().flatten().map(|sheet| (2, sheet)));
        self.ancestor_states = 0;
        self.conditions = 0;
        self.sizes.clear();
        let mut count = 0;
        for (origin, sheet) in sheets {
            if let Some(old) = self.sources.get_mut(count) {
                if old.origin != origin || !Rc::ptr_eq(&old.sheet.0, &sheet.0) {
                    *old = Source::new(sheet, origin, self.media_environment);
                }
            } else {
                self.sources
                    .push(Source::new(sheet, origin, self.media_environment));
            }
            let buckets = &self.sources[count].buckets;
            self.ancestor_states |= buckets.ancestor_states;
            self.conditions |= buckets.conditions;
            self.sizes.extend_from_slice(&buckets.sizes);
            count += 1;
        }
        self.sources.truncate(count);
    }

    pub(super) fn set_media_environment(&mut self, env: MediaEnvironment) -> bool {
        if self.media_environment == env {
            return false;
        }
        self.media_environment = env;
        self.sources.clear();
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

    pub(super) fn can_animate(&self, node: &Subject<'_>, dynamic: &[&str]) -> bool {
        self.sources
            .iter()
            .any(|s| s.buckets.can_animate(node, dynamic))
    }

    pub(super) fn ancestor_class_changed(&self, node: &Subject<'_>, class: &str) -> bool {
        self.sources
            .iter()
            .any(|s| s.buckets.ancestor_class_changed(node, class))
    }

    pub(super) fn ancestor_changed(&self, node: &Subject<'_>, states: u8, conditions: u8) -> bool {
        self.sources
            .iter()
            .any(|s| s.buckets.ancestor_changed(node, states, conditions))
    }

    pub(super) fn get(&self, id: RowId) -> IndexedRule<'_> {
        let source = &self.sources[id.source];
        IndexedRule {
            source,
            row: &source.buckets.rows[id.row],
        }
    }

    #[cfg(feature = "devtools")]
    pub(super) fn authored(&self, id: RowId) -> (usize, &crate::stylesheet::Rule, &str) {
        use crate::stylesheet::SourceOrder;

        let source = &self.sources[id.source];
        let parsed = &source.sheet.0;
        let rule = &parsed.rules[source.buckets.rows[id.row].rule];
        let text = match (&parsed.source_order, &rule.site) {
            (SourceOrder::Loaded(order), Some(site)) => &*order[site.file].1,
            (SourceOrder::Embedded(text), _) => *text,
            (_, None) => "",
        };
        (id.source, rule, text)
    }

    pub(super) fn sort(&self, rows: &mut [RowId]) {
        sort_by_key(rows, |&id| self.get(id).order_key(id.source));
    }

    pub(super) fn is_empty(&self) -> bool {
        self.sources.iter().all(|s| s.buckets.rows.is_empty())
    }

    pub(super) fn part_rows(&self, part: usize) -> Vec<RowId> {
        self.sources
            .iter()
            .enumerate()
            .flat_map(|(source, s)| {
                s.buckets.parts[part]
                    .iter()
                    .map(move |&row| RowId { source, row })
            })
            .collect()
    }

    /// Returns whether the change of a size from `before` to `after` changes
    /// which of the sizes hold that rules ask for: of the containers of the
    /// `name`, or without one of the window.
    pub(super) fn crosses(&self, name: Option<&str>, before: Contained, after: Contained) -> bool {
        self.sizes.iter().any(|bound| {
            bound.container.as_deref() == name && bound.holds(before) != bound.holds(after)
        })
    }

    /// Returns which of the sizes that rules ask for hold for the node `id`.
    pub(super) fn answers<'a>(
        &self,
        id: WidgetId,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> Box<[bool]> {
        let sizes = self.sizes.iter();
        sizes.map(|bound| self.holds(bound, id, lookup)).collect()
    }

    fn holds<'a>(
        &self,
        bound: &SizeFeature,
        id: WidgetId,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> bool {
        let size = match &bound.container {
            Some(name) => container(name, id, lookup),
            None => Some(self.window),
        };
        size.is_some_and(|size| bound.holds(size))
    }

    /// Returns whether the rule of `key` matches the node `id`.
    #[inline(never)]
    fn row_matches<'a>(
        &self,
        key: RowId,
        id: WidgetId,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> bool {
        let rule = self.get(key);
        let media = &rule.source.sheet.0.rules[rule.row.rule].media;
        let holds = |bound: &SizeFeature| self.holds(bound, id, lookup);
        matcher::matches(rule.selector(), id, lookup)
            && (!rule.row.sized
                || media
                    .iter()
                    .all(|query| self.media_environment.matches_with(query, &holds)))
    }

    /// Returns the rules for the node `id` that ask for a side its container
    /// does not contain.
    #[cfg(debug_assertions)]
    pub(super) fn uncontained<'a>(
        &self,
        id: WidgetId,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> Vec<RowId> {
        let Some(subject) = lookup(id) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for (source, sheet) in self.sources.iter().enumerate() {
            for row in sheet.buckets.candidates(&subject) {
                let key = RowId { source, row };
                let rule = self.get(key);
                let media = &rule.source.sheet.0.rules[rule.row.rule].media;
                let mut features = media.iter().flat_map(|query| query.iter().flatten());
                let asks = rule.row.sized
                    && features.any(|feature| {
                        let MediaFeature::Size(bound) = feature else {
                            return false;
                        };
                        let name = bound.container.as_deref();
                        name.and_then(|name| container(name, id, lookup))
                            .is_some_and(|size| !size.contains(bound.height))
                    });
                if asks && matcher::matches(rule.selector(), id, lookup) {
                    found.push(key);
                }
            }
        }
        found
    }

    pub(super) fn matches_state<'a>(
        &self,
        id: WidgetId,
        states: u8,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> bool {
        let Some(subject) = lookup(id) else {
            return false;
        };
        self.sources.iter().enumerate().any(|(source, sheet)| {
            sheet.buckets.candidates(&subject).any(|row| {
                let rule = self.get(RowId { source, row });
                rule.watched() & states != 0 && matcher::matches(rule.selector(), id, lookup)
            })
        })
    }

    pub(super) fn compute_matches<'a>(
        &self,
        id: WidgetId,
        lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
    ) -> Vec<RowId> {
        let Some(subject) = lookup(id) else {
            return Vec::new();
        };
        let mut matches = Vec::new();
        for (source, sheet) in self.sources.iter().enumerate() {
            for row in sheet.buckets.candidates(&subject) {
                let key = RowId { source, row };
                if self.row_matches(key, id, lookup) {
                    matches.push(key);
                }
            }
        }
        self.sort(&mut matches);
        matches
    }
}

impl Buckets {
    fn defaults(
        sheet: &Parsed,
        selectors: &[(usize, usize, bool)],
        env: MediaEnvironment,
    ) -> Rc<Self> {
        let mut buckets = Self::default();
        for &(rule, selector, owns_subject) in selectors {
            buckets.push(sheet, rule, selector, env, true, owns_subject);
        }
        Rc::new(buckets)
    }

    fn push(
        &mut self,
        sheet: &Parsed,
        rule: usize,
        selector: usize,
        env: MediaEnvironment,
        default: bool,
        own_default: bool,
    ) {
        let entry = &sheet.rules[rule];
        let selection = &entry.selectors[selector];
        let Some((subject, ancestors)) = selection.compounds.split_last() else {
            return;
        };
        if subject.impossible {
            return;
        }
        if subject.part.is_none()
            && entry.declarations.iter().any(|decl| {
                (!default || !decl.important)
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
        let holds = |sizes: bool| {
            let mut queries = entry.media.iter();
            queries.all(|query| env.matches_with(query, &|_| sizes))
        };
        if !holds(true) {
            return;
        }
        let sized = !holds(false);
        if sized {
            for feature in entry.media.iter().flat_map(|query| query.iter().flatten()) {
                if let MediaFeature::Size(bound) = feature {
                    self.sizes.push(bound.clone());
                }
            }
        }
        let states = subject.interactions;
        let layer = (u8::BITS - states.leading_zeros()) as u8;
        let mut row = Row {
            rule,
            selector,
            own_default,
            next: None,
            states,
            absent: subject.absent,
            layer,
            sized,
        };
        self.conditions |= subject.tested_conditions();
        for ancestor in ancestors {
            self.record_ancestor(ancestor);
        }
        for chain in &*subject.additional_ancestors {
            for ancestor in &*chain.compounds {
                self.record_ancestor(ancestor);
            }
        }
        let index = self.rows.len();
        let link = NonZeroUsize::new(index + 1).expect("one-based row numbers are positive");
        if let Some(part) = subject.part
            && !sized
            && subject.name.is_none()
            && subject.classes.is_empty()
            && !subject.root
            && subject.conditions == 0
            && subject.excluded.is_empty()
            && subject.additional_ancestors.is_empty()
            && ancestors.is_empty()
        {
            self.parts[part as usize].push(index);
        } else if let Some(name) = &subject.name {
            row.next = self.names.insert(Rc::clone(name), link);
        } else if let Some(class) = subject.classes.first() {
            row.next = self.classes.insert(Rc::clone(class), link);
        } else {
            self.universal.push(index);
        }
        self.rows.push(row);
    }

    fn can_animate(&self, node: &Subject<'_>, dynamic: &[&str]) -> bool {
        self.possible_transitions.iter().any(|rule| {
            (!rule.root || node.root)
                && rule.name.as_deref().is_none_or(|name| node.has_name(name))
                && rule.classes.iter().all(|class| {
                    node.classes.contains(&class.as_ref()) || dynamic.contains(&class.as_ref())
                })
        })
    }

    fn record_ancestor(&mut self, ancestor: &Compound) {
        if !ancestor.impossible {
            self.ancestor_states |= ancestor.states();
            self.conditions |= ancestor.tested_conditions();
            let dependency = Dependency {
                name: ancestor.name.clone(),
                classes: ancestor.classes.clone(),
                root: ancestor.root,
                states: ancestor.states(),
                conditions: ancestor.tested_conditions(),
            };
            let excluded = ancestor.excluded.iter().flat_map(|test| &*test.classes);
            for class in ancestor.classes.iter().chain(excluded) {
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

    fn ancestor_class_changed(&self, node: &Subject<'_>, class: &str) -> bool {
        self.ancestor_classes
            .get(class)
            .is_some_and(|keys| keys.iter().any(|key| key.contains(node, Some(class))))
    }

    fn ancestor_changed(&self, node: &Subject<'_>, states: u8, conditions: u8) -> bool {
        let names = node
            .name
            .into_iter()
            .chain(node.slot)
            .filter_map(|name| self.ancestor_names.get(name));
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

    fn candidates<'a>(&'a self, subject: &'a Subject<'_>) -> impl Iterator<Item = usize> + 'a {
        let names = subject
            .name
            .into_iter()
            .chain(subject.slot)
            .filter_map(|name| self.names.get(name));
        let classes = subject
            .classes
            .iter()
            .filter_map(|class| self.classes.get(*class));
        let keyed = names
            .chain(classes)
            .flat_map(|&head| {
                std::iter::successors(Some(head), |row| self.rows[row.get() - 1].next)
            })
            .map(|row| row.get() - 1);
        self.universal.iter().copied().chain(keyed)
    }
}

/// Returns the nearest container of the `name` around the node `id`.
fn container<'a>(
    name: &str,
    id: WidgetId,
    lookup: &dyn Fn(WidgetId) -> Option<Subject<'a>>,
) -> Option<Contained> {
    let mut next = lookup(id)?.parent;
    while let Some(node) = next.and_then(lookup) {
        if let Some((_, size)) = node.container.filter(|(own, _)| *own == name) {
            return Some(size);
        }
        next = node.parent;
    }
    None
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

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
