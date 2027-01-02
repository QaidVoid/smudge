use std::rc::Rc;

use crate::style::Part;

const MAX_SELECTORS: usize = 4096;
const MAX_SELECTOR_COMPONENTS: usize = 65_536;
const MAX_RELATIVE_WORK: usize = 2 * MAX_SELECTOR_COMPONENTS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Combinator {
    Descendant,
    Child,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum InteractionState {
    Hover = 1,
    DropTarget = 2,
    Invalid = 4,
    FocusVisible = 8,
    Active = 16,
    Disabled = 32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Condition {
    Checked = 1,
    Indeterminate = 2,
    Selected = 4,
    Expanded = 8,
    FocusWithin = 16,
    FirstChild = 32,
    LastChild = 64,
}

/// The tests on one node in a selector. An empty list of tests matches any node.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Compound {
    pub(crate) name: Option<Rc<str>>,
    pub(crate) classes: Rc<[Rc<str>]>,
    pub(crate) root: bool,
    pub(crate) interactions: u8,
    pub(crate) conditions: u8,
    /// The states of `:not()` that the node may not have.
    pub(crate) absent: u8,
    /// The other tests of `:not()`, none of which the node may pass.
    pub(crate) excluded: Rc<[Compound]>,
    pub(crate) part: Option<Part>,
    /// Independently required ancestry chains for this same subject. Each
    /// may match a different ancestor of the subject.
    pub(crate) additional_ancestors: Rc<[AncestorChain]>,
    /// Nested selectors can require different types on the same node.
    pub(crate) impossible: bool,
}

/// An ancestry requirement with the subject omitted. The final combinator
/// connects the final listed compound to the subject.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AncestorChain {
    pub(crate) compounds: Rc<[Compound]>,
    pub(crate) combinators: Rc<[Combinator]>,
    size: usize,
}

impl AncestorChain {
    fn new(compounds: &[Compound], combinators: Rc<[Combinator]>) -> Self {
        Self {
            compounds: Rc::from(compounds),
            combinators,
            size: compounds.iter().map(Compound::size).sum(),
        }
    }
}

impl Compound {
    fn size(&self) -> usize {
        1 + self.classes.len()
            + self.excluded.iter().map(Compound::size).sum::<usize>()
            + self
                .additional_ancestors
                .iter()
                .map(|chain| chain.size)
                .sum::<usize>()
    }

    /// Returns the states that decide whether the compound matches.
    pub(crate) fn states(&self) -> u8 {
        self.interactions | self.absent
    }

    /// Returns the conditions that decide whether the compound matches.
    pub(crate) fn tested_conditions(&self) -> u8 {
        let excluded = self.excluded.iter().map(|test| test.conditions);
        excluded.fold(self.conditions, |all, tests| all | tests)
    }

    fn combine(&mut self, other: &Self) -> Result<(), String> {
        if self.part.is_some() && other.part.is_some() {
            return Err("a selector cannot name two painted parts".into());
        }
        self.impossible |= other.impossible;
        if let Some(name) = &other.name {
            if let Some(current) = &self.name {
                self.impossible |= current != name;
            } else {
                self.name = Some(Rc::clone(name));
            }
        }
        if self.classes.is_empty() {
            self.classes = Rc::clone(&other.classes);
        } else if !other.classes.is_empty() {
            if self.classes.len() + other.classes.len() > MAX_SELECTOR_COMPONENTS {
                return Err(expansion_limit());
            }
            self.classes = self
                .classes
                .iter()
                .chain(other.classes.iter())
                .cloned()
                .collect();
        }
        if self.additional_ancestors.is_empty() {
            self.additional_ancestors = Rc::clone(&other.additional_ancestors);
        } else if !other.additional_ancestors.is_empty() {
            self.additional_ancestors = self
                .additional_ancestors
                .iter()
                .chain(other.additional_ancestors.iter())
                .cloned()
                .collect();
        }
        if self.excluded.is_empty() {
            self.excluded = Rc::clone(&other.excluded);
        } else if !other.excluded.is_empty() {
            let both = self.excluded.iter().chain(other.excluded.iter());
            self.excluded = both.cloned().collect();
        }
        self.absent |= other.absent;
        self.root |= other.root;
        self.interactions |= other.interactions;
        self.conditions |= other.conditions;
        self.part = self.part.or(other.part);
        Ok(())
    }

    fn require_ancestors(&mut self, chain: AncestorChain) {
        self.additional_ancestors = self
            .additional_ancestors
            .iter()
            .cloned()
            .chain(std::iter::once(chain))
            .collect();
    }
}

/// Compounds are ordered outermost first. Each combinator links its compound
/// to the next compound. Specificity counts occurrences, not distinct tests.
/// A nesting site contributes its parent list's greatest specificity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Selector {
    pub(crate) compounds: Rc<[Compound]>,
    pub(crate) combinators: Rc<[Combinator]>,
    pub(crate) specificity: (u32, u32),
}

impl Selector {
    /// Counts compounds, class tests and additional ancestry components.
    pub(crate) fn component_count(&self) -> usize {
        self.compounds.iter().map(Compound::size).sum()
    }
}

#[derive(Clone, Default)]
struct Sequence {
    compounds: Vec<Compound>,
    combinators: Vec<Combinator>,
    specificity: (u32, u32),
    size: usize,
}

impl Sequence {
    fn from_selector(selector: &Selector) -> Self {
        Self {
            compounds: selector.compounds.to_vec(),
            combinators: selector.combinators.to_vec(),
            specificity: selector.specificity,
            size: selector.component_count(),
        }
    }

    fn single(compound: Compound, specificity: (u32, u32)) -> Self {
        let size = compound.size();
        Self {
            compounds: vec![compound],
            combinators: Vec::new(),
            specificity,
            size,
        }
    }

    fn extend(&mut self, combinator: Combinator, other: &Self) -> Result<(), String> {
        if !self.compounds.is_empty() {
            self.combinators.push(combinator);
        }
        self.compounds.extend(other.compounds.iter().cloned());
        self.combinators.extend_from_slice(&other.combinators);
        self.specificity = sum_specificity(self.specificity, other.specificity)?;
        self.size += other.size;
        Ok(())
    }

    fn finish(self) -> Result<Selector, String> {
        let Some((_, rest)) = self.compounds.split_last() else {
            return Err("expected a selector".into());
        };
        if rest.iter().any(|compound| compound.part.is_some()) {
            return Err("a pseudo-element is allowed only on the rightmost compound".into());
        }
        Ok(Selector {
            compounds: self.compounds.into(),
            combinators: self.combinators.into(),
            specificity: self.specificity,
        })
    }
}

#[derive(Default)]
struct ParsedCompound {
    compound: Compound,
    nesting: usize,
    specificity: (u32, u32),
}

struct RelativeSelector {
    compounds: Vec<ParsedCompound>,
    combinators: Vec<Combinator>,
    leading_child: bool,
}

impl RelativeSelector {
    fn expand(
        self,
        parents: Option<&[Selector]>,
        parent_specificity: Option<(u32, u32)>,
        output: &mut Vec<Selector>,
        output_size: &mut usize,
        work: &mut Work<'_>,
    ) -> Result<(), String> {
        let explicit = self.compounds.iter().any(|compound| compound.nesting != 0);
        if parents.is_some() && parent_specificity.is_none() {
            return Err("a nested selector needs an enclosing selector".into());
        }
        let mut available = Budget::new(output.len(), *output_size);
        let mut prefixes = if explicit && !self.leading_child {
            if parents.is_none() {
                return Err("'&' is allowed only in a nested selector".into());
            }
            vec![Sequence::default()]
        } else if let Some(parents) = parents {
            let mut prefixes = Vec::new();
            for parent in parents {
                let size = parent.component_count();
                available.charge(size)?;
                work.charge(size)?;
                let mut sequence = Sequence::from_selector(parent);
                sequence.specificity = parent_specificity.unwrap_or_default();
                prefixes.push(sequence);
            }
            prefixes
        } else if self.leading_child {
            return Err("a leading '>' needs an enclosing selector".into());
        } else {
            vec![Sequence::default()]
        };

        for (index, compound) in self.compounds.into_iter().enumerate() {
            let combinator = if index == 0 {
                if self.leading_child {
                    Combinator::Child
                } else {
                    Combinator::Descendant
                }
            } else {
                self.combinators[index - 1]
            };
            let options = compound.expand(
                parents.unwrap_or_default(),
                parent_specificity.unwrap_or_default(),
                work,
            )?;
            let mut budget = Budget::new(output.len(), *output_size);
            if let [one] = options.as_slice() {
                for prefix in &mut prefixes {
                    budget.charge(prefix.size + one.size)?;
                    work.charge(one.size)?;
                    prefix.extend(combinator, one)?;
                }
            } else {
                let mut next = Vec::new();
                for prefix in prefixes {
                    for option in &options {
                        let size = prefix.size + option.size;
                        budget.charge(size)?;
                        work.charge(size)?;
                        let mut expanded = prefix.clone();
                        expanded.extend(combinator, option)?;
                        next.push(expanded);
                    }
                }
                prefixes = next;
            }
        }
        for prefix in prefixes {
            work.charge(prefix.compounds.len())?;
            *output_size += prefix.size;
            output.push(prefix.finish()?);
        }
        Ok(())
    }
}

impl ParsedCompound {
    fn expand(
        self,
        parents: &[Selector],
        parent_specificity: (u32, u32),
        work: &mut Work<'_>,
    ) -> Result<Vec<Sequence>, String> {
        if self.nesting == 0 {
            let sequence = Sequence::single(self.compound, self.specificity);
            if sequence.size > MAX_SELECTOR_COMPONENTS {
                return Err(expansion_limit());
            }
            return Ok(vec![sequence]);
        }
        if parents.is_empty() {
            return Err("'&' needs an enclosing selector".into());
        }
        let mut options = vec![Sequence::single(self.compound, self.specificity)];
        for _ in 0..self.nesting {
            let mut budget = Budget::new(0, 0);
            let mut next = Vec::new();
            for option in &options {
                for parent in parents {
                    let size = option.size + parent.component_count();
                    if size > MAX_SELECTOR_COMPONENTS {
                        return Err(expansion_limit());
                    }
                    work.charge(size)?;
                    let merged = merge_parent(option, parent, parent_specificity)?;
                    budget.charge(merged.size)?;
                    next.push(merged);
                }
            }
            options = next;
        }
        Ok(options)
    }
}

fn merge_parent(
    option: &Sequence,
    parent: &Selector,
    parent_specificity: (u32, u32),
) -> Result<Sequence, String> {
    let Some((left, option_ancestors)) = option.compounds.split_last() else {
        return Err("expected a compound for '&'".into());
    };
    let Some((right, parent_ancestors)) = parent.compounds.split_last() else {
        return Err("'&' needs an enclosing selector".into());
    };
    let branch = !option_ancestors.is_empty()
        && !parent_ancestors.is_empty()
        && (option_ancestors != parent_ancestors
            || option.combinators.as_slice() != parent.combinators.as_ref());
    let mut merged = if option_ancestors.is_empty() {
        Sequence::from_selector(parent)
    } else {
        option.clone()
    };
    let mut subject = left.clone();
    subject.combine(right)?;
    if branch {
        subject.require_ancestors(AncestorChain::new(
            parent_ancestors,
            Rc::clone(&parent.combinators),
        ));
    }
    if let Some(final_compound) = merged.compounds.last_mut() {
        merged.size = merged.size - final_compound.size() + subject.size();
        *final_compound = subject;
    }
    merged.specificity = sum_specificity(option.specificity, parent_specificity)?;
    Ok(merged)
}

fn sum_specificity(first: (u32, u32), second: (u32, u32)) -> Result<(u32, u32), String> {
    first
        .0
        .checked_add(second.0)
        .zip(first.1.checked_add(second.1))
        .ok_or_else(|| "nested selector specificity exceeds the limit".into())
}

pub(super) const EXPANSION_LIMIT: &str = "selector expansion exceeds the work limit";

fn expansion_limit() -> String {
    EXPANSION_LIMIT.into()
}

struct Work<'a> {
    rule: usize,
    sheet: &'a mut usize,
}

impl Work<'_> {
    fn charge(&mut self, size: usize) -> Result<(), String> {
        let remaining = self.sheet.checked_sub(size).ok_or_else(expansion_limit)?;
        self.rule += size;
        if self.rule > MAX_RELATIVE_WORK {
            return Err(expansion_limit());
        }
        *self.sheet = remaining;
        Ok(())
    }
}

struct Budget {
    selectors: usize,
    components: usize,
}

impl Budget {
    fn new(selectors: usize, components: usize) -> Self {
        Self {
            selectors,
            components,
        }
    }

    fn charge(&mut self, size: usize) -> Result<(), String> {
        self.selectors += 1;
        self.components += size;
        if self.selectors > MAX_SELECTORS || self.components > MAX_SELECTOR_COMPONENTS {
            return Err(expansion_limit());
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn parse_selectors(
    input: &str,
    parents: Option<&[Selector]>,
) -> Result<Vec<Selector>, String> {
    let mut remaining = usize::MAX;
    parse_selectors_with_work(input, parents, &mut remaining)
}

/// Parses a comma list, charging attempted work even on a rejected selector.
pub(super) fn parse_selectors_with_work(
    input: &str,
    parents: Option<&[Selector]>,
    remaining: &mut usize,
) -> Result<Vec<Selector>, String> {
    let parent_specificity = if let Some(parents) = parents {
        Work {
            rule: 0,
            sheet: remaining,
        }
        .charge(parents.len())?;
        parents.iter().map(|parent| parent.specificity).max()
    } else {
        None
    };
    let mut cursor = Cursor::new(input);
    let mut selectors = Vec::new();
    let mut size = 0;
    loop {
        cursor.spaces()?;
        let mut work = Work {
            rule: 0,
            sheet: remaining,
        };
        parse_relative(&mut cursor)?.expand(
            parents,
            parent_specificity,
            &mut selectors,
            &mut size,
            &mut work,
        )?;
        if !cursor.take(',') {
            return Ok(selectors);
        }
    }
}

fn parse_relative(cursor: &mut Cursor<'_>) -> Result<RelativeSelector, String> {
    let leading_child = cursor.take('>');
    if leading_child {
        cursor.spaces()?;
    }
    let mut compounds = Vec::new();
    let mut combinators = Vec::new();
    loop {
        let compound = parse_compound(cursor, false)?;
        let has_part = compound.compound.part.is_some();
        compounds.push(compound);
        let separated = cursor.spaces()?;
        if matches!(cursor.peek(), None | Some(',')) {
            return Ok(RelativeSelector {
                compounds,
                combinators,
                leading_child,
            });
        }
        let combinator = if cursor.take('>') {
            cursor.spaces()?;
            Combinator::Child
        } else if separated {
            Combinator::Descendant
        } else {
            return Err(cursor.unsupported("selector token"));
        };
        if has_part {
            return Err("a pseudo-element is allowed only on the rightmost compound".into());
        }
        combinators.push(combinator);
    }
}

fn parse_compound(cursor: &mut Cursor<'_>, in_not: bool) -> Result<ParsedCompound, String> {
    let mut parsed = ParsedCompound::default();
    let mut classes = Vec::new();
    let mut excluded = Vec::new();
    let mut found = cursor.take('*');
    if !found && let Some(name) = cursor.ident()? {
        parsed.compound.name = Some(name.into());
        parsed.specificity.1 += 1;
        found = true;
    }
    loop {
        cursor.comments()?;
        if cursor.take('.') {
            cursor.comments()?;
            let name = cursor.ident()?.ok_or("expected a class name after '.'")?;
            classes.push(Rc::from(name));
            parsed.specificity.0 += 1;
        } else if cursor.take('&') {
            parsed.nesting += 1;
        } else if cursor.take(':') {
            cursor.comments()?;
            if cursor.take(':') {
                cursor.comments()?;
                let name = cursor.ident()?.ok_or("expected a pseudo-element name")?;
                parsed.compound.part = Some(part(&name)?);
                parsed.specificity.1 += 1;
                cursor.comments()?;
                if matches!(cursor.peek(), Some('.' | ':' | '&')) {
                    return Err("a pseudo-element must end its compound".into());
                }
                found = true;
                break;
            }
            let name = cursor.ident()?.ok_or("expected a pseudo-class name")?;
            if name.eq_ignore_ascii_case("not") {
                if in_not {
                    return Err("':not()' cannot hold another ':not()'".into());
                }
                let specificity = parse_not(cursor, &mut parsed.compound, &mut excluded)?;
                parsed.specificity = sum_specificity(parsed.specificity, specificity)?;
            } else {
                pseudo_class(&mut parsed.compound, &name)?;
                parsed.specificity.0 += 1;
            }
        } else {
            break;
        }
        found = true;
    }
    if !found {
        return Err(cursor.unsupported("selector"));
    }
    parsed.compound.classes = classes.into();
    parsed.compound.excluded = excluded.into();
    Ok(parsed)
}

/// Parses the list of `:not()` and returns the greatest specificity in it.
/// States go to `compound`, since they are tested when a style resolves, and
/// the other tests to `excluded`.
fn parse_not(
    cursor: &mut Cursor<'_>,
    compound: &mut Compound,
    excluded: &mut Vec<Compound>,
) -> Result<(u32, u32), String> {
    if !cursor.take('(') {
        return Err("expected '(' after ':not'".into());
    }
    let mut specificity = (0, 0);
    loop {
        cursor.spaces()?;
        let test = parse_compound(cursor, true)?;
        specificity = specificity.max(test.specificity);
        if test.nesting != 0 {
            return Err("':not()' cannot hold '&'".into());
        }
        let test = test.compound;
        if test.part.is_some() {
            return Err("':not()' cannot hold a pseudo-element".into());
        }
        if test.interactions == 0 {
            excluded.push(test);
        } else {
            let state = Compound {
                interactions: test.interactions,
                ..Compound::default()
            };
            if test != state || !test.interactions.is_power_of_two() {
                return Err("a state in ':not()' has to stand alone".into());
            }
            compound.absent |= test.interactions;
        }
        cursor.spaces()?;
        if cursor.take(')') {
            return Ok(specificity);
        }
        if !cursor.take(',') {
            return Err("':not()' takes a list of tests on one element".into());
        }
    }
}

fn part(name: &str) -> Result<Part, String> {
    match name.to_ascii_lowercase().as_str() {
        "selection" => Ok(Part::Selection),
        "placeholder" => Ok(Part::Placeholder),
        "link" => Ok(Part::Link),
        "code" => Ok(Part::Code),
        _ => Err(unknown_name(
            "pseudo-element",
            name,
            &["selection", "placeholder", "link", "code"],
        )),
    }
}

fn pseudo_class(compound: &mut Compound, name: &str) -> Result<(), String> {
    match name.to_ascii_lowercase().as_str() {
        "root" => compound.root = true,
        "hover" => compound.interactions |= InteractionState::Hover as u8,
        "drop-target" => compound.interactions |= InteractionState::DropTarget as u8,
        "invalid" => compound.interactions |= InteractionState::Invalid as u8,
        "focus-visible" => compound.interactions |= InteractionState::FocusVisible as u8,
        "active" => compound.interactions |= InteractionState::Active as u8,
        "disabled" => compound.interactions |= InteractionState::Disabled as u8,
        "checked" => compound.conditions |= Condition::Checked as u8,
        "indeterminate" => compound.conditions |= Condition::Indeterminate as u8,
        "selected" => compound.conditions |= Condition::Selected as u8,
        "expanded" => compound.conditions |= Condition::Expanded as u8,
        "focus-within" => compound.conditions |= Condition::FocusWithin as u8,
        "first-child" => compound.conditions |= Condition::FirstChild as u8,
        "last-child" => compound.conditions |= Condition::LastChild as u8,
        _ => {
            return Err(unknown_name(
                "pseudo-class",
                name,
                &[
                    "root",
                    "hover",
                    "drop-target",
                    "invalid",
                    "focus-visible",
                    "active",
                    "disabled",
                    "checked",
                    "indeterminate",
                    "selected",
                    "expanded",
                    "focus-within",
                    "first-child",
                    "last-child",
                    "not",
                ],
            ));
        }
    }
    Ok(())
}

/// Gives a hint only for a close spelling of a supported name.
pub(super) fn unknown_name(kind: &str, name: &str, choices: &[&str]) -> String {
    let lower = name.to_ascii_lowercase();
    let nearby = choices
        .iter()
        .filter_map(|choice| {
            nearby_distance(lower.as_bytes(), choice.as_bytes()).map(|n| (n, choice))
        })
        .min_by_key(|(distance, choice)| (*distance, **choice));
    let mut message = format!("unknown {kind} '{name}'");
    if let Some((_, choice)) = nearby {
        message.push_str(&format!("; did you mean '{choice}'?"));
    }
    message
}

/// Returns the distance only for a close CSS spelling.
pub(super) fn nearby_distance(actual: &[u8], expected: &[u8]) -> Option<usize> {
    if actual.len().abs_diff(expected.len()) > 2 || expected.len() >= 32 {
        return None;
    }
    let mut previous = std::array::from_fn::<_, 32, _>(|n| n);
    let mut previous_previous = previous;
    for (i, &left) in actual.iter().enumerate() {
        let mut current = [0; 32];
        current[0] = i + 1;
        for (j, &right) in expected.iter().enumerate() {
            current[j + 1] = (previous[j] + usize::from(left != right))
                .min(previous[j + 1] + 1)
                .min(current[j] + 1);
            if i > 0 && j > 0 && left == expected[j - 1] && actual[i - 1] == right {
                current[j + 1] = current[j + 1].min(previous_previous[j - 1] + 1);
            }
        }
        previous_previous = previous;
        previous = current;
    }
    let distance = previous[expected.len()];
    (distance <= if expected.len() <= 4 { 1 } else { 2 }).then_some(distance)
}

pub(super) fn is_css_space(ch: char) -> bool {
    matches!(ch, ' ' | '\n' | '\r' | '\t' | '\u{000c}')
}

fn is_name_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_' || !ch.is_ascii()
}

fn is_name(ch: char) -> bool {
    is_name_start(ch) || ch.is_ascii_digit() || ch == '-'
}

pub(super) struct Cursor<'a> {
    pub(super) rest: &'a str,
}

impl<'a> Cursor<'a> {
    pub(super) fn new(rest: &'a str) -> Self {
        Self { rest }
    }

    pub(super) fn peek(&self) -> Option<char> {
        self.rest.chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.rest = &self.rest[ch.len_utf8()..];
        Some(ch)
    }

    pub(super) fn take(&mut self, expected: char) -> bool {
        if self.peek() != Some(expected) {
            return false;
        }
        self.bump();
        true
    }

    pub(super) fn spaces(&mut self) -> Result<bool, String> {
        let mut spaced = false;
        loop {
            let rest = self.rest.trim_start_matches(is_css_space);
            spaced |= rest.len() != self.rest.len();
            self.rest = rest;
            if !self.comments()? {
                return Ok(spaced);
            }
        }
    }

    fn comments(&mut self) -> Result<bool, String> {
        let mut found = false;
        while let Some(text) = self.rest.strip_prefix("/*") {
            let (_, rest) = text.split_once("*/").ok_or("unterminated comment")?;
            self.rest = rest;
            found = true;
        }
        Ok(found)
    }

    /// Reads an identifier and decodes CSS escapes before matching names.
    pub(super) fn ident(&mut self) -> Result<Option<String>, String> {
        let mut chars = self.rest.chars();
        let starts = match chars.next() {
            Some('-') => chars
                .next()
                .is_some_and(|next| next == '-' || next == '\\' || is_name_start(next)),
            Some(ch) => is_name_start(ch) || ch == '\\',
            None => false,
        };
        if !starts {
            return Ok(None);
        }
        let mut name = String::new();
        while let Some(ch) = self.peek() {
            if is_name(ch) {
                self.bump();
                name.push(ch);
            } else if self.take('\\') {
                name.push(self.escape()?);
            } else {
                break;
            }
        }
        Ok(Some(name))
    }

    fn escape(&mut self) -> Result<char, String> {
        let first = self.bump().ok_or("a selector escape needs a character")?;
        if matches!(first, '\n' | '\r' | '\u{000c}') {
            return Err("a selector escape cannot contain an unescaped line break".into());
        }
        let Some(mut code) = first.to_digit(16) else {
            return Ok(if first == '\0' { '\u{fffd}' } else { first });
        };
        for _ in 1..6 {
            let Some(digit) = self.peek().and_then(|ch| ch.to_digit(16)) else {
                break;
            };
            self.bump();
            code = code * 16 + digit;
        }
        if self.peek().is_some_and(is_css_space) && self.bump() == Some('\r') {
            self.take('\n');
        }
        Ok(char::from_u32(code)
            .filter(|&ch| ch != '\0')
            .unwrap_or('\u{fffd}'))
    }

    fn unsupported(&self, kind: &str) -> String {
        match self.peek() {
            Some(ch) => format!("unsupported {kind} starting with '{ch}'"),
            None => format!("expected a {kind}"),
        }
    }
}

#[cfg(test)]
#[path = "selector_tests.rs"]
mod tests;
