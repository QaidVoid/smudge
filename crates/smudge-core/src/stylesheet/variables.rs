use crate::sort::sort_by_key;
use std::collections::HashMap;
use std::rc::Rc;

use super::value::{Separator, custom_name, identifier, scan_values, skip_trivia, trim_trivia};

const VALUE_BYTES: usize = 1 << 20;
const SCOPE_BYTES: usize = 8 << 20;

type Raw = HashMap<Rc<str>, Option<Rc<str>>>;

struct Reference {
    start: usize,
    end: usize,
    name: Rc<str>,
    fallback: Option<usize>,
}

enum Chunk<'a> {
    Literal(&'a str),
    Substitution(Rc<str>),
}

impl Chunk<'_> {
    fn value(&self) -> &str {
        match self {
            Self::Literal(text) => text,
            Self::Substitution(text) => text,
        }
    }
}

struct Expansion<'a> {
    remaining: usize,
    chunks: Vec<Chunk<'a>>,
}

impl<'a> Expansion<'a> {
    fn push(&mut self, chunk: Chunk<'a>) -> Result<(), &'static str> {
        self.remaining = self
            .remaining
            .checked_sub(chunk.value().len())
            .ok_or("computed variable expansion exceeds its byte budget")?;
        if !chunk.value().is_empty() {
            self.chunks.push(chunk);
        }
        Ok(())
    }
}

struct Program<'a> {
    text: &'a str,
    refs: Vec<Reference>,
}

impl<'a> Program<'a> {
    fn parse(text: &'a str) -> Result<Self, &'static str> {
        let mut refs = Vec::new();
        let mut arguments: Result<(), &'static str> = Ok(());
        scan_values(text, Separator::None, |start, end, args| {
            arguments = arguments.and_then(|()| {
                let (name, rest) = custom_name(skip_trivia(args)?.0)?;
                let fallback = skip_trivia(rest)?
                    .0
                    .strip_prefix(',')
                    .map(|tail| end - 1 - tail.len());
                refs.push(Reference {
                    start,
                    end,
                    name,
                    fallback,
                });
                Ok(())
            });
        })?;
        arguments?;
        sort_by_key(&mut refs, |r| r.start);
        Ok(Self { text, refs })
    }

    fn expand(
        &self,
        lookup: impl Fn(&str) -> Option<Rc<str>>,
        limit: usize,
    ) -> Result<Rc<str>, &'static str> {
        if self.refs.is_empty() {
            if self.text.len() > limit {
                return Err("computed variable expansion exceeds its byte budget");
            }
            return Ok(self.text.into());
        }
        let mut expansion = Expansion {
            remaining: limit,
            chunks: Vec::new(),
        };
        self.write(0, self.text.len(), &mut expansion, &lookup)?;
        let mut out = String::with_capacity(limit - expansion.remaining);
        for chunk in &expansion.chunks {
            out.push_str(chunk.value());
        }
        Ok(trim_trivia(&out)?.into())
    }

    fn write(
        &self,
        start: usize,
        end: usize,
        expansion: &mut Expansion<'a>,
        lookup: &impl Fn(&str) -> Option<Rc<str>>,
    ) -> Result<(), &'static str> {
        let mut cursor = start;
        let mut i = self.refs.partition_point(|r| r.start < start);
        while let Some(reference) = self.refs.get(i).filter(|r| r.start < end) {
            expansion.push(Chunk::Literal(&self.text[cursor..reference.start]))?;
            expansion.push(Chunk::Literal("/**/"))?;
            if let Some(value) = lookup(&reference.name) {
                expansion.push(Chunk::Substitution(value))?;
            } else if let Some(fallback) = reference.fallback {
                self.write(fallback, reference.end - 1, expansion, lookup)?;
            } else {
                return Err("a missing or invalid custom property has no fallback");
            }
            expansion.push(Chunk::Literal("/**/"))?;
            cursor = reference.end;
            i += self.refs[i..].partition_point(|r| r.start < cursor);
        }
        expansion.push(Chunk::Literal(&self.text[cursor..end]))
    }
}

/// Replay the same bounded expansion, retaining the positions of
/// nonempty substitutions after CSS comments become token boundaries.
pub(super) fn substitution_spans(
    text: &str,
    raw: &Raw,
) -> Result<(String, Vec<std::ops::Range<usize>>), &'static str> {
    let program = Program::parse(text)?;
    let mut expansion = Expansion {
        remaining: VALUE_BYTES,
        chunks: Vec::new(),
    };
    program.write(0, text.len(), &mut expansion, &|name| {
        raw.get(name).cloned().flatten()
    })?;
    let mut out = String::with_capacity(VALUE_BYTES - expansion.remaining);
    let mut spans = Vec::new();
    for chunk in expansion.chunks {
        let start = out.len();
        let value = chunk.value();
        if value == "/**/" {
            out.push(' ');
        } else {
            out.push_str(&super::value::comment_boundaries(value)?);
        }
        if matches!(chunk, Chunk::Substitution(_)) {
            spans.push(start..out.len());
        }
    }
    Ok((out, spans))
}

/// Visits the selected references and reports whether the entire value
/// (or chosen fallback) is just one substitution, apart from CSS trivia.
pub(super) fn visit_references(text: &str, mut present: impl FnMut(&str) -> bool) -> bool {
    let Ok(program) = Program::parse(text) else {
        return false;
    };
    let trivia = |value: &str| skip_trivia(value).is_ok_and(|(rest, _)| rest.is_empty());
    let mut whole = Some((0, text.len()));
    let mut skip_until = 0;
    for reference in program.refs {
        if reference.start < skip_until {
            continue;
        }
        let found = present(&reference.name);
        if found {
            skip_until = reference.end;
        }
        if let Some((start, end)) = whole.take()
            && trivia(&text[start..reference.start])
            && trivia(&text[reference.end..end])
        {
            if found {
                return true;
            }
            whole = reference.fallback.map(|start| (start, reference.end - 1));
        }
    }
    false
}

fn visit_order(edges: &[Vec<usize>]) -> Vec<usize> {
    let mut order = Vec::with_capacity(edges.len());
    let mut seen = vec![false; edges.len()];
    let mut stack = Vec::new();
    for node in 0..edges.len() {
        if std::mem::replace(&mut seen[node], true) {
            continue;
        }
        stack.push((node, edges[node].iter()));
        while let Some((from, rest)) = stack.last_mut() {
            if let Some(&to) = rest.next() {
                if !std::mem::replace(&mut seen[to], true) {
                    stack.push((to, edges[to].iter()));
                }
            } else {
                order.push(*from);
                stack.pop();
            }
        }
    }
    order
}

fn cyclic_nodes(edges: &[Vec<usize>], order: &[usize]) -> Vec<bool> {
    let mut incoming: Vec<Vec<usize>> = vec![Vec::new(); edges.len()];
    for (node, links) in edges.iter().enumerate() {
        for &link in links {
            incoming[link].push(node);
        }
    }
    let mut seen = vec![false; edges.len()];
    let mut cyclic = vec![false; edges.len()];
    let mut members = Vec::new();
    let mut stack = Vec::new();
    for &node in order.iter().rev() {
        if std::mem::replace(&mut seen[node], true) {
            continue;
        }
        members.clear();
        stack.push(node);
        while let Some(member) = stack.pop() {
            members.push(member);
            for &next in &incoming[member] {
                if !std::mem::replace(&mut seen[next], true) {
                    stack.push(next);
                }
            }
        }
        if members.len() > 1 || edges[node].contains(&node) {
            for &member in &members {
                cyclic[member] = true;
            }
        }
    }
    cyclic
}

enum CssWide {
    Initial,
    Inherit,
}

fn css_wide(text: &str) -> Option<CssWide> {
    let (word, rest) = identifier(trim_trivia(text).ok()?).ok()?;
    if !rest.is_empty() {
        return None;
    }
    if word.eq_ignore_ascii_case("initial") {
        Some(CssWide::Initial)
    } else if word.eq_ignore_ascii_case("inherit") || word.eq_ignore_ascii_case("unset") {
        Some(CssWide::Inherit)
    } else {
        None
    }
}

#[cfg(feature = "devtools")]
impl super::Stylesheet {
    /// Whether writing this computed custom value as a declaration would
    /// turn it into an initial or inherited value instead of preserving it.
    pub fn exported_custom_value_is_css_wide(text: &str) -> bool {
        css_wide(text).is_some()
    }
}

pub(super) fn resolve(
    source: &[(Rc<str>, Rc<str>)],
    inherited: impl Fn(&str) -> Option<Rc<str>>,
    mut validate: impl FnMut(usize, &str) -> Result<Option<Rc<str>>, &'static str>,
    recover: impl Fn(usize) -> Option<Rc<str>>,
    mut invalid: impl FnMut(usize, &'static str),
) -> Raw {
    let programs: Vec<_> = source.iter().map(|(_, raw)| Program::parse(raw)).collect();
    let by_name: HashMap<_, _> = source
        .iter()
        .enumerate()
        .map(|(i, (name, _))| (name.as_ref(), i))
        .collect();
    let edges: Vec<Vec<_>> = programs
        .iter()
        .map(|p| match p {
            Ok(p) => p
                .refs
                .iter()
                .filter_map(|r| by_name.get(r.name.as_ref()).copied())
                .collect(),
            Err(_) => Vec::new(),
        })
        .collect();
    let order = visit_order(&edges);
    let cycles = cyclic_nodes(&edges, &order);
    let mut output = HashMap::with_capacity(source.len());
    let mut remaining = SCOPE_BYTES;
    for id in order {
        let (name, raw) = &source[id];
        if let Some(keyword) = css_wide(raw) {
            let value = match keyword {
                CssWide::Initial => recover(id),
                CssWide::Inherit => inherited(name),
            };
            output.insert(name.clone(), value);
            continue;
        }
        let attempt = remaining.min(VALUE_BYTES);
        let value = match &programs[id] {
            _ if cycles[id] => Err("a custom property cycle makes this value invalid"),
            Ok(program) => program.expand(
                |name| {
                    if by_name.contains_key(name) {
                        output.get(name).cloned().flatten()
                    } else {
                        inherited(name)
                    }
                },
                attempt,
            ),
            Err(error) => Err(*error),
        };
        let value = value
            .and_then(|value| validate(id, &value).map(|canonical| canonical.unwrap_or(value)))
            .inspect_err(|error| invalid(id, error))
            .ok()
            .or_else(|| recover(id));
        if let Some(value) = &value {
            remaining = remaining.saturating_sub(value.len());
        }
        output.insert(source[id].0.clone(), value);
    }
    output
}

pub(super) const DEFERRED_SCOPE_BYTES: usize = SCOPE_BYTES;

pub(super) fn substitute_limited(
    text: &str,
    limit: usize,
    lookup: impl Fn(&str) -> Option<Rc<str>>,
) -> Result<Rc<str>, &'static str> {
    Program::parse(text)?.expand(lookup, limit.min(VALUE_BYTES))
}

#[cfg(test)]
pub(super) fn substitute(
    text: &str,
    lookup: impl Fn(&str) -> Option<Rc<str>>,
) -> Result<Rc<str>, &'static str> {
    substitute_limited(text, VALUE_BYTES, lookup)
}

#[cfg(test)]
#[path = "variables_tests.rs"]
mod tests;
