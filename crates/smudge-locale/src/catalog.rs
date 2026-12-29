//! Reads the files with the messages, which are in a subset of Fluent.

use std::borrow::Cow;
use std::collections::BTreeMap;

/// How deep choices may lie in each other.
const DEEPEST: usize = 8;

/// What a message consists of.
pub(crate) type Pattern = Vec<Part>;

/// A part of a message.
#[derive(Debug, PartialEq)]
pub(crate) enum Part {
    Text(Cow<'static, str>),
    /// The value with this name.
    Value(&'static str),
    /// Another message.
    Message(&'static str),
    /// One of several texts, by the value with the name.
    Choice {
        value: &'static str,
        cases: Vec<(&'static str, Pattern)>,
        /// The place of the one for everything else.
        usual: usize,
    },
}

/// What is wrong with a line of a file.
#[derive(Debug, PartialEq)]
pub(crate) struct Problem {
    pub(crate) line: usize,
    pub(crate) message: String,
}

/// The messages of one file.
#[derive(Debug, Default)]
pub(crate) struct Catalog {
    messages: BTreeMap<&'static str, (usize, Pattern)>,
    pub(crate) problems: Vec<Problem>,
}

impl Catalog {
    /// Reads `source`. A message that cannot be read is left out and listed
    /// among the problems.
    pub(crate) fn parse(source: &'static str) -> Catalog {
        let source = source.strip_prefix('\u{feff}').unwrap_or(source);
        let mut catalog = Catalog::default();
        let mut starts = Vec::new();
        let mut at = 0;
        for (number, line) in source.split_inclusive('\n').enumerate() {
            if !line.starts_with([' ', '\t', '\r', '\n', '}', '[', '*']) {
                starts.push((number + 1, at));
            }
            at += line.len();
        }
        let ends = starts.iter().skip(1).map(|(_, at)| *at);
        let ends: Vec<usize> = ends.chain([source.len()]).collect();
        for (&(line, from), to) in starts.iter().zip(ends) {
            let entry = &source[from..to];
            if entry.starts_with('#') {
                continue;
            }
            let mut parser = Parser { text: entry, at: 0 };
            let problem = match parser.entry() {
                Ok((id, _)) if catalog.messages.contains_key(id) => {
                    format!("`{id}` is there twice")
                }
                Ok((id, pattern)) => {
                    catalog.messages.insert(id, (line, pattern));
                    continue;
                }
                Err(problem) => problem.to_owned(),
            };
            let read = &entry[..parser.at];
            let line = line + read.matches('\n').count();
            catalog.problems.push(Problem {
                line,
                message: problem,
            });
        }
        catalog
    }

    /// Returns the message `id`, in which `_` and `-` are the same.
    pub(crate) fn get(&self, id: &str) -> Option<&Pattern> {
        let found = self.messages.get(id).or_else(|| {
            let known = id.replace('_', "-");
            self.messages.get(&*known)
        });
        found.map(|(_, pattern)| pattern)
    }

    /// Returns every message with its name and line.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&'static str, usize, &Pattern)> {
        let messages = self.messages.iter();
        messages.map(|(id, (line, pattern))| (*id, *line, pattern))
    }
}

type Parsed<T> = Result<T, &'static str>;

struct Parser {
    text: &'static str,
    at: usize,
}

impl Parser {
    fn rest(&self) -> &'static str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    /// Goes past `expected` and returns whether it was there.
    fn take(&mut self, expected: &str) -> bool {
        let found = self.rest().starts_with(expected);
        self.at += if found { expected.len() } else { 0 };
        found
    }

    /// Goes past the characters that `fits` and returns them.
    fn while_(&mut self, fits: impl Fn(char) -> bool) -> &'static str {
        let rest = self.rest();
        let end = rest.find(|character| !fits(character));
        let found = &rest[..end.unwrap_or(rest.len())];
        self.at += found.len();
        found
    }

    fn blank(&mut self) {
        self.while_(|character| matches!(character, ' ' | '\t' | '\r' | '\n'));
    }

    fn name(&mut self) -> Parsed<&'static str> {
        if !self.peek().is_some_and(|first| first.is_ascii_alphabetic()) {
            return Err("a name starts with a letter from a to z");
        }
        Ok(self.while_(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_')
        }))
    }

    fn entry(&mut self) -> Parsed<(&'static str, Pattern)> {
        self.take("-");
        self.name()?;
        let id = &self.text[..self.at];
        self.while_(|character| character == ' ');
        if !self.take("=") {
            return Err("a message is a name, an equals sign and a text");
        }
        let pattern = self.pattern(0)?;
        if pattern.is_empty() {
            return Err("the message has no text");
        }
        Ok((id, pattern))
    }

    /// Reads a text up to its end, or up to the next case of a choice when it
    /// lies `deep` in one.
    fn pattern(&mut self, deep: usize) -> Parsed<Pattern> {
        let mut parts: Vec<(Part, Option<&'static str>)> = Vec::new();
        self.while_(|character| character == ' ');
        loop {
            let text = self.while_(|character| !matches!(character, '{' | '}' | '\n' | '\r'));
            if !text.is_empty() {
                parts.push((Part::Text(text.into()), None));
            }
            let start = self.at;
            match self.peek() {
                Some('{') => {
                    self.at += 1;
                    let part = self.placeable(deep)?;
                    parts.push((part, None));
                }
                Some('}') if deep > 0 && parts.is_empty() => break,
                Some('}') => {
                    return Err("a `}` closes nothing here. In a text it is `{\"}\"}`, \
                                and each case of a choice has a line of its own");
                }
                Some(_) => {
                    let gap = self.while_(|character| matches!(character, ' ' | '\r' | '\n'));
                    let ends = match self.peek() {
                        None => true,
                        Some('[' | '*' | '}') => {
                            if deep == 0 {
                                return Err("a line of a text cannot start with `[`, `*` or `}`");
                            }
                            true
                        }
                        Some('.') => return Err("attributes are not supported"),
                        Some(_) => false,
                    };
                    if ends {
                        self.at = start;
                        break;
                    }
                    for _ in 0..gap.matches('\n').count() {
                        parts.push((Part::Text("\n".into()), None));
                    }
                    let indent = gap.rsplit('\n').next().unwrap_or_default();
                    parts.push((Part::Text(indent.into()), Some(indent)));
                }
                None => break,
            }
        }
        let common = parts.iter().filter_map(|(_, indent)| indent.map(str::len));
        let common = common.min().unwrap_or(0);
        let parts = parts.into_iter().map(|(part, indent)| match indent {
            Some(indent) => Part::Text(indent[common..].into()),
            None => part,
        });
        let mut parts: Pattern = parts
            .filter(|part| !matches!(part, Part::Text(text) if text.is_empty()))
            .collect();
        while matches!(parts.first(), Some(Part::Text(text)) if *text == "\n") {
            parts.remove(0);
        }
        if let Some(Part::Text(Cow::Borrowed(last))) = parts.last_mut() {
            *last = last.trim_end_matches(' ');
        }
        Ok(parts)
    }

    /// Reads what stands between braces, after the first one.
    fn placeable(&mut self, deep: usize) -> Parsed<Part> {
        self.blank();
        let part = match self.peek() {
            Some('"') => self.quoted()?,
            Some('$') => {
                self.at += 1;
                let value = self.name()?;
                self.blank();
                if self.take("->") {
                    self.choice(value, deep + 1)?
                } else {
                    Part::Value(value)
                }
            }
            Some('0'..='9') => return Err("a number needs no braces"),
            _ => {
                let start = self.at;
                self.take("-");
                self.name()?;
                let id = &self.text[start..self.at];
                if matches!(self.peek(), Some('(' | '.')) {
                    return Err("functions, attributes and values for terms are not supported");
                }
                Part::Message(id)
            }
        };
        self.blank();
        if !self.take("}") {
            return Err("a `}` is missing");
        }
        Ok(part)
    }

    /// Reads a text in quotes, which can hold what has a meaning elsewhere.
    fn quoted(&mut self) -> Parsed<Part> {
        self.at += 1;
        let mut text = String::new();
        loop {
            text.push_str(self.while_(|character| !matches!(character, '"' | '\\' | '\n')));
            if self.take("\"") {
                return Ok(Part::Text(text.into()));
            }
            if !self.take("\\") {
                return Err("a quote does not end on its line");
            }
            let digits = match self.peek() {
                Some(character @ ('"' | '\\')) => {
                    text.push(character);
                    self.at += 1;
                    continue;
                }
                Some('u') => 4,
                Some('U') => 6,
                _ => return Err("after `\\` stands `\"`, `\\`, `u` or `U`"),
            };
            let code = self.rest().get(1..=digits);
            let code = code.and_then(|code| u32::from_str_radix(code, 16).ok());
            let Some(character) = code.and_then(char::from_u32) else {
                return Err("`\\u` has four hexadecimal digits of a character and `\\U` six");
            };
            text.push(character);
            self.at += 1 + digits;
        }
    }

    fn choice(&mut self, value: &'static str, deep: usize) -> Parsed<Part> {
        if deep > DEEPEST {
            return Err("the choices lie too deep in each other");
        }
        let mut cases: Vec<(&'static str, Pattern)> = Vec::new();
        let mut usual = None;
        loop {
            self.blank();
            if self.take("*") && usual.replace(cases.len()).is_some() {
                return Err("only one case has a `*`");
            }
            if !self.take("[") {
                break;
            }
            self.blank();
            let key = self
                .while_(|character| !matches!(character, ']' | '\n'))
                .trim();
            if !self.take("]") {
                return Err("a `]` is missing");
            }
            if key.is_empty() || cases.iter().any(|(known, _)| *known == key) {
                return Err("each case has a name of its own");
            }
            let pattern = self.pattern(deep)?;
            cases.push((key, pattern));
        }
        match usual.filter(|usual| *usual < cases.len()) {
            Some(usual) => Ok(Part::Choice {
                value,
                cases,
                usual,
            }),
            None => Err("one case has a `*` for everything else"),
        }
    }
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;
