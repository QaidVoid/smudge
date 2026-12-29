//! The messages of an app in its languages, and the one to show.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::OnceLock;

use smudge_core::diagnostics::warn;
use smudge_core::widget_text::WidgetText;
use smudge_core::window;

use crate::arg::Arg;
use crate::catalog::{Catalog, Part, Pattern};
use crate::formats::Formats;
use crate::language::{Language, same};
use crate::number::Digits;

/// A language of an app and the file with its messages.
pub struct Entry {
    language: &'static Language,
    source: &'static str,
    catalog: OnceLock<Catalog>,
}

impl Entry {
    /// Returns the entry of `language` with the messages in `source`.
    pub const fn new(language: &'static Language, source: &'static str) -> Entry {
        Entry {
            language,
            source,
            catalog: OnceLock::new(),
        }
    }

    fn catalog(&self) -> &Catalog {
        self.catalog.get_or_init(|| Catalog::parse(self.source))
    }
}

/// Returns the text of a file, which a language without one leaves empty.
pub const fn source(files: &[&'static str]) -> &'static str {
    match files {
        [file, ..] => file,
        [] => "",
    }
}

/// Returns the place of the language that the app shows.
fn shown(entries: &[Entry]) -> usize {
    let language = window::language();
    language.map_or(0, |language| {
        let mut entries = entries.iter();
        entries
            .position(|entry| same(entry.language.tag(), &language))
            .unwrap_or(0)
    })
}

/// Returns the formats for the entry at `at`: those of the region that the
/// person chose, if the app has them for the same language.
fn formats_at(entries: &'static [Entry], at: usize) -> Formats {
    let locale = window::locale();
    let language = entries[at].language;
    let regional = locale.formats.as_ref().and_then(|formats| {
        let mut languages = entries.iter().map(|entry| entry.language);
        languages.find(|known| known.is_kin(language) && same(known.tag(), formats))
    });
    Formats::new(regional.unwrap_or(language), &locale)
}

/// Returns the formats to show.
pub fn formats(entries: &'static [Entry]) -> Formats {
    formats_at(entries, shown(entries))
}

/// Returns the entries that may have a text for the language at `at`: its own,
/// those that its tag starts with, those of the same language, and the first.
fn chain(entries: &[Entry], at: usize) -> impl Iterator<Item = usize> {
    let language = entries[at].language;
    let starts = move |other: &Language| {
        let rest = language.tag().strip_prefix(other.tag());
        rest.is_some_and(|rest| rest.starts_with('-'))
    };
    let near = |at: &usize| entries[*at].language.is_kin(language);
    let all = 0..entries.len();
    let shorter = all.clone().filter(move |at| starts(entries[*at].language));
    [at].into_iter()
        .chain(shorter.filter(near))
        .chain(all.filter(near))
        .chain([0])
}

/// Returns the message `id` for the language at `at`, with the place of the
/// entry that has it.
fn find<'a>(entries: &'a [Entry], at: usize, id: &str) -> Option<(usize, &'a Pattern)> {
    chain(entries, at).find_map(|at| Some((at, entries[at].catalog().get(id)?)))
}

/// Returns the message `id` in the language that the app shows, with `values`
/// in it.
pub fn message(entries: &'static [Entry], id: &'static str, values: &[(&str, Arg)]) -> String {
    let at = shown(entries);
    let found = find(entries, at, id);
    let kin = |found: usize| entries[found].language.is_kin(entries[at].language);
    if !found.is_some_and(|(found, _)| kin(found)) {
        report(entries[at].language, id);
    }
    match found {
        Some((found, pattern)) => write(entries, at, found, pattern, values),
        None => id.to_owned(),
    }
}

/// Returns the translation of a text of a widget, if the language that the app
/// shows has one.
pub fn widget_text(
    entries: &'static [Entry],
    text: WidgetText,
    values: &[(&'static str, &str)],
) -> Option<String> {
    let at = shown(entries);
    let (found, pattern) = find(entries, at, text.id())?;
    if !entries[found].language.is_kin(entries[at].language) {
        return None;
    }
    let values: Vec<(&str, Arg)> = values
        .iter()
        .map(|(name, value)| (*name, Arg::from(*value)))
        .collect();
    Some(write(entries, at, found, pattern, &values))
}

/// Says once that a language has no text for `id`. Returns whether it did now.
fn report(language: &Language, id: &'static str) -> bool {
    thread_local! {
        static REPORTED: RefCell<BTreeSet<(&'static str, &'static str)>> =
            const { RefCell::new(BTreeSet::new()) };
    }
    let tag = language.tag();
    let first = REPORTED.with(|reported| reported.borrow_mut().insert((tag, id)));
    if first {
        warn(&format!("the message `{id}` has no text in `{tag}`"));
    }
    first
}

/// Writes `pattern`, which is of the entry `found`, for the language at `at`.
fn write(
    entries: &'static [Entry],
    at: usize,
    found: usize,
    pattern: &Pattern,
    values: &[(&str, Arg)],
) -> String {
    let kin = entries[found].language.is_kin(entries[at].language);
    let mut writer = Writer {
        entries,
        at: if kin { at } else { found },
        formats: formats_at(entries, if kin { at } else { found }),
        values,
        within: Vec::new(),
        text: String::new(),
    };
    writer.pattern(pattern);
    writer.text
}

struct Writer<'a> {
    entries: &'static [Entry],
    at: usize,
    formats: Formats,
    values: &'a [(&'a str, Arg)],
    /// The messages that contain the one that is written.
    within: Vec<&'static str>,
    text: String,
}

impl<'a> Writer<'a> {
    fn pattern(&mut self, pattern: &Pattern) {
        for part in pattern {
            match part {
                Part::Text(text) => self.text.push_str(text),
                Part::Value(name) => match self.value(name) {
                    Some(Arg::Number(number)) => {
                        let number = self.formats.decimal(number);
                        self.text.push_str(&number);
                    }
                    Some(Arg::Text(text)) => {
                        let rtl = self.formats.language().right_to_left();
                        isolate(&mut self.text, text, rtl);
                    }
                    None => {
                        self.text.push_str("{$");
                        self.text.push_str(name);
                        self.text.push('}');
                    }
                },
                Part::Message(id) => match find(self.entries, self.at, id) {
                    Some((_, pattern)) if !self.within.contains(id) => {
                        self.within.push(id);
                        self.pattern(pattern);
                        self.within.pop();
                    }
                    _ => self.text.push_str(id),
                },
                Part::Choice {
                    value,
                    cases,
                    usual,
                } => {
                    let chosen = self.value(value).and_then(|value| self.case(value, cases));
                    if let Some((_, pattern)) = cases.get(chosen.unwrap_or(*usual)) {
                        self.pattern(pattern);
                    }
                }
            }
        }
    }

    fn value(&self, name: &str) -> Option<&'a Arg> {
        let mut values = self.values.iter();
        values.find_map(|(known, value)| (*known == name).then_some(value))
    }

    /// Returns the place of the case for `value`: the one with the number or
    /// the text itself, or the one with the form for the number.
    fn case(&self, value: &Arg, cases: &[(&str, Pattern)]) -> Option<usize> {
        let place = |name: &str| cases.iter().position(|(key, _)| *key == name);
        match value {
            Arg::Text(text) => place(text),
            Arg::Number(number) if !matches!(number.digits, Digits::Finite(_)) => None,
            Arg::Number(number) => {
                let (negative, digits) = number.rounded(0, 3)?;
                let exact = if negative {
                    place(&format!("-{digits}"))
                } else {
                    place(&digits)
                };
                exact.or_else(|| place(self.formats.language().plural(&digits)))
            }
        }
    }
}

/// Adds a value to a text, so that neither changes the direction of the other.
/// In a language that is read from left to right only a value with other
/// characters needs that.
fn isolate(out: &mut String, value: &str, right_to_left: bool) {
    let turns = |character: char| {
        matches!(character, '\u{590}'..='\u{8ff}' | '\u{200e}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{fb1d}'..='\u{fdff}'
            | '\u{fe70}'..='\u{feff}' | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
    };
    if value.is_empty() || !(right_to_left || value.contains(turns)) {
        out.push_str(value);
        return;
    }
    out.push('\u{2068}');
    let mut open = 0;
    for character in value.chars() {
        match character {
            '\u{2066}'..='\u{2068}' => open += 1,
            '\u{2069}' if open == 0 => continue,
            '\u{2069}' => open -= 1,
            _ => {}
        }
        out.push(character);
    }
    out.extend(std::iter::repeat_n('\u{2069}', open + 1));
}

/// Returns what is wrong with the files of an app, whose code uses the messages
/// in `declared` with the names of their values.
pub fn problems(entries: &[Entry], declared: &[(&str, &[&str])]) -> Vec<String> {
    let mut found = Vec::new();
    for (at, entry) in entries.iter().enumerate() {
        let tag = entry.language.tag();
        let catalog = entry.catalog();
        for problem in &catalog.problems {
            found.push(format!("{tag}, line {}: {}", problem.line, problem.message));
        }
        for (id, _) in declared {
            let has = |at: usize| entries[at].catalog().get(id).is_some();
            let mut near =
                chain(entries, at).filter(|at| entries[*at].language.is_kin(entry.language));
            if !near.any(has) {
                found.push(format!("{tag}: `{id}` is missing"));
            }
        }
        let mut used = BTreeSet::new();
        catalog
            .iter()
            .for_each(|(_, _, pattern)| uses(pattern, &mut used));
        for (id, line, pattern) in catalog.iter() {
            let mut say = |problem: String| {
                found.push(format!("{tag}, line {line}: `{id}` {problem}"));
            };
            let known = declared.iter().find(|(known, _)| same(known, id));
            let widget = WidgetText::ALL.iter().find(|text| text.id() == id);
            let names: Vec<&str> = match (known, widget) {
                (Some((_, names)), _) => names.to_vec(),
                (None, Some(text)) => {
                    let parts = text.english().split('{').skip(1);
                    parts.filter_map(|part| part.split('}').next()).collect()
                }
                (None, None) => {
                    if !used.contains(id) {
                        say("is used nowhere".into());
                    }
                    continue;
                }
            };
            check(entries, at, pattern, &names, &mut vec![id], &mut say);
        }
    }
    found
}

/// Adds the names of the messages that `pattern` contains.
fn uses(pattern: &Pattern, names: &mut BTreeSet<&'static str>) {
    for part in pattern {
        match part {
            Part::Message(id) => {
                names.insert(id);
            }
            Part::Choice { cases, .. } => {
                cases.iter().for_each(|(_, pattern)| uses(pattern, names));
            }
            Part::Text(_) | Part::Value(_) => {}
        }
    }
}

/// Says what is wrong with `pattern`, which has values with `names`.
fn check(
    entries: &[Entry],
    at: usize,
    pattern: &Pattern,
    names: &[&str],
    within: &mut Vec<&'static str>,
    say: &mut impl FnMut(String),
) {
    let value = |name: &str, say: &mut dyn FnMut(String)| {
        if !names.contains(&name) {
            say(format!("gets no value with the name `{name}`"));
        }
    };
    for part in pattern {
        match part {
            Part::Text(_) => {}
            Part::Value(name) => value(name, say),
            Part::Message(id) => match find(entries, at, id) {
                Some(_) if within.contains(id) => say(format!("contains `{id}` without end")),
                Some((_, pattern)) => {
                    within.push(id);
                    check(entries, at, pattern, names, within, say);
                    within.pop();
                }
                None => say(format!("contains `{id}`, which there is not")),
            },
            Part::Choice {
                value: name, cases, ..
            } => {
                value(name, say);
                if let Some(problem) = forms(entries[at].language, cases) {
                    say(problem);
                }
                for (_, pattern) in cases {
                    check(entries, at, pattern, names, within, say);
                }
            }
        }
    }
}

/// Returns what is wrong with the forms among the names of `cases`. A choice
/// without any of them is not about a number.
fn forms(language: &Language, cases: &[(&str, Pattern)]) -> Option<String> {
    const ALL: [&str; 5] = ["zero", "one", "two", "few", "many"];
    let has = |name: &str| cases.iter().any(|(key, _)| *key == name);
    if !ALL.iter().any(|name| has(name)) {
        return None;
    }
    let tag = language.tag();
    let needed: Vec<(&str, &str)> = language.plurals().collect();
    let odd = ALL
        .iter()
        .find(|name| has(name) && !needed.iter().any(|(form, _)| form == *name));
    if let Some(name) = odd {
        return Some(format!("has the form `{name}`, which `{tag}` does not use"));
    }
    let lacks = needed
        .iter()
        .find(|(form, rule)| !rule.contains("1000000") && !has(form));
    lacks.map(|(form, _)| format!("lacks the form `{form}` of `{tag}`"))
}

#[cfg(test)]
#[path = "texts_tests.rs"]
mod tests;
