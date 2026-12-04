//! Per-line code spans and the syntax state that continues across lines.

use std::rc::Rc;

use smudge_core::theme::ColorToken;
use smudge_text::{Span, SpanStyle};

#[cfg(feature = "syntax-highlighting")]
use std::sync::OnceLock;
#[cfg(feature = "syntax-highlighting")]
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxSet};

/// A code block's syntax state, indexed by physical line.
#[derive(Default)]
pub(crate) struct Highlighter {
    #[cfg(feature = "syntax-highlighting")]
    checkpoints: Vec<Checkpoint>,
}

impl Highlighter {
    /// Starts a block with the named grammar, or plain monospace if none is available.
    pub(crate) fn new(language: Option<&str>) -> Self {
        #[cfg(feature = "syntax-highlighting")]
        if let Some(language) = language
            .map(str::trim)
            .filter(|language| !language.is_empty())
        {
            let set = syntax_set();
            let token = match language.to_ascii_lowercase().as_str() {
                "bash" | "sh" | "shell" => "Bourne Again Shell (bash)",
                "csharp" => "C#",
                "cpp" => "C++",
                "docker" => "Dockerfile",
                "golang" => "Go",
                "kt" => "Kotlin",
                _ => language,
            };
            if let Some(syntax) = set
                .find_syntax_by_token(token)
                .filter(|syntax| !syntax.hidden && syntax.name != "Plain Text")
            {
                return Self {
                    checkpoints: vec![Checkpoint {
                        parser: ParseState::new(syntax),
                        scopes: ScopeStack::new(),
                    }],
                };
            }
        }
        #[cfg(not(feature = "syntax-highlighting"))]
        let _ = language;
        Self::default()
    }

    /// Reports whether a grammar was selected for this block.
    pub(crate) fn is_active(&self) -> bool {
        #[cfg(feature = "syntax-highlighting")]
        {
            !self.checkpoints.is_empty()
        }
        #[cfg(not(feature = "syntax-highlighting"))]
        false
    }

    /// Styles the next physical line and keeps only the resulting state.
    pub(crate) fn advance(&mut self, text: &str) -> Rc<[Span]> {
        #[cfg(feature = "syntax-highlighting")]
        if let Some(checkpoint) = self.checkpoints.last_mut() {
            let mut next = checkpoint.clone();
            if let Some(spans) = next.line(text, syntax_set()) {
                *checkpoint = next;
                return spans;
            }
        }
        Rc::from([code_span(text, None)])
    }

    /// Styles one complete physical line, without its line ending in `text`.
    ///
    /// Start at zero and pass successive lines in order. To replace a suffix,
    /// start again at its first changed line. A gap with no checkpoint is plain.
    pub(crate) fn line(&mut self, index: usize, text: &str) -> Rc<[Span]> {
        #[cfg(feature = "syntax-highlighting")]
        if self.checkpoints.len() > index {
            self.checkpoints.truncate(index + 1);
            let mut next = self.checkpoints[index].clone();
            if let Some(spans) = next.line(text, syntax_set()) {
                self.checkpoints.push(next);
                return spans;
            }
            self.checkpoints.push(self.checkpoints[index].clone());
        }
        #[cfg(not(feature = "syntax-highlighting"))]
        let _ = index;
        Rc::from([code_span(text, None)])
    }
}

fn code_span(text: &str, token: Option<ColorToken>) -> Span {
    Span::new(
        text,
        SpanStyle {
            monospace: true,
            color: token.map(Into::into),
            ..SpanStyle::default()
        },
    )
}

#[cfg(feature = "syntax-highlighting")]
fn syntax_set() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(two_face::syntax::extra_newlines)
}

#[cfg(all(test, feature = "syntax-highlighting"))]
thread_local! {
    /// Counts physical lines submitted to the parser on this thread.
    pub(crate) static HIGHLIGHTED_LINES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(feature = "syntax-highlighting")]
#[derive(Clone)]
struct Checkpoint {
    parser: ParseState,
    scopes: ScopeStack,
}

#[cfg(feature = "syntax-highlighting")]
impl Checkpoint {
    fn line(&mut self, text: &str, set: &SyntaxSet) -> Option<Rc<[Span]>> {
        let mut physical = String::with_capacity(text.len() + 1);
        physical.push_str(text);
        physical.push('\n');
        #[cfg(test)]
        HIGHLIGHTED_LINES.with(|count| count.set(count.get() + 1));
        let changes = self.parser.parse_line(&physical, set).ok()?;
        let mut spans = Vec::<Span>::new();
        let mut start = 0;
        for (offset, op) in changes {
            if !physical.is_char_boundary(offset) {
                return None;
            }
            let end = offset.min(text.len());
            if end != start {
                self.add_span(&mut spans, text.get(start..end)?);
                start = end;
            }
            self.scopes.apply(&op).ok()?;
        }
        if start < text.len() || spans.is_empty() {
            self.add_span(&mut spans, text.get(start..)?);
        }
        Some(spans.into())
    }

    fn add_span(&self, spans: &mut Vec<Span>, text: &str) {
        let token = scope_token(self.scopes.as_slice());
        if let Some(last) = spans.last_mut()
            && last.style.color == token.map(Into::into)
        {
            last.text.push_str(text);
        } else {
            spans.push(code_span(text, token));
        }
    }
}

#[cfg(feature = "syntax-highlighting")]
fn scope_token(scopes: &[Scope]) -> Option<ColorToken> {
    use ColorToken as C;
    static RULES: OnceLock<Vec<(Scope, ColorToken)>> = OnceLock::new();
    let rules = RULES.get_or_init(|| {
        [
            ("comment", C::CODE_COMMENT),
            ("string", C::CODE_STRING),
            ("punctuation.definition.string", C::CODE_STRING),
            ("constant.character.escape", C::CODE_STRING),
            ("constant.numeric", C::CODE_NUMBER),
            ("storage.type.numeric", C::CODE_NUMBER),
            ("constant.language", C::CODE_KEYWORD),
            ("keyword", C::CODE_KEYWORD),
            ("storage.modifier", C::CODE_KEYWORD),
            ("storage.type.function", C::CODE_KEYWORD),
            ("storage.type.class", C::CODE_KEYWORD),
            ("storage.type.struct", C::CODE_KEYWORD),
            ("storage.type.enum", C::CODE_KEYWORD),
            ("storage.type.trait", C::CODE_KEYWORD),
            ("storage.type.impl", C::CODE_KEYWORD),
            ("storage.type.module", C::CODE_KEYWORD),
            ("storage.type.type", C::CODE_KEYWORD),
            ("storage.type", C::CODE_TYPE),
            ("entity.name.function", C::CODE_FUNCTION),
            ("support.function", C::CODE_FUNCTION),
            ("entity.name.type", C::CODE_TYPE),
            ("entity.name.class", C::CODE_TYPE),
            ("entity.name.tag", C::CODE_TYPE),
            ("support.type", C::CODE_TYPE),
            ("support.class", C::CODE_TYPE),
            ("markup.heading", C::CODE_KEYWORD),
            ("markup.inserted", C::CODE_STRING),
            ("markup.deleted", C::CODE_COMMENT),
        ]
        .into_iter()
        .filter_map(|(prefix, color)| Scope::new(prefix).ok().map(|scope| (scope, color)))
        .collect()
    });
    scopes.iter().rev().find_map(|scope| {
        rules
            .iter()
            .find_map(|(prefix, color)| prefix.is_prefix_of(*scope).then_some(*color))
    })
}

#[cfg(test)]
#[path = "highlight_tests.rs"]
mod tests;
