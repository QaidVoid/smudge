//! Parses stylesheets that apps and widget libraries can register.
//!
//! Quoted text, declarations, selectors, conditional rules and nesting are
//! checked as they are read. Diagnostics describe what was dropped. The
//! parser has no access to the filesystem; imports require a loader.
//!
//! ```
//! use smudge_core::stylesheet::Stylesheet;
//!
//! let sheet = Stylesheet::parse("app.css", ".notice { color: #bd510f; }");
//! for diagnostic in sheet.diagnostics() {
//!     eprintln!("{diagnostic}");
//! }
//! assert!(sheet.diagnostics().is_empty());
//! ```

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;
use std::rc::Rc;

pub(crate) mod cascade;
mod color;
mod gradient;
mod ink;
pub(crate) mod media;
mod path_data;
mod property;
mod selector;
mod token_builder;
mod tokens;
mod value;
mod variables;

pub(crate) use ink::Ink;
pub use token_builder::Tokens;
pub(crate) use tokens::{default_palette, default_sheet, token_color, token_length};

use media::{Media, parse_container, parse_media};
use property::{CssValue, Property, parse_css_string, parse_property};
use selector::{Cursor, Selector, is_css_space, parse_selectors_with_work};

const TEXT_LIMIT: usize = 1024 * 1024;
const BLOCK_LIMIT: u8 = 32;
const VALUE_LIMIT: usize = 32;
const IMPORT_LIMIT: u8 = 8;
const EXPANSION_BUDGET: usize = 262_144;
const SELECTOR_WORK_LIMIT: usize = 1_048_576;

type Loader<'a> = dyn FnMut(&str, &str) -> Result<(String, String), String> + 'a;

#[derive(Clone, Debug, PartialEq, Eq)]
/// A failure to parse part of a stylesheet or its import tree.
pub struct Diagnostic {
    /// The source name supplied by the caller or import loader.
    pub source: Rc<str>,
    /// The one-based source line.
    pub line: u32,
    /// The one-based column, counted in Unicode scalar values.
    pub column: u32,
    /// What was invalid and, where possible, how to correct it.
    pub message: String,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}:{}: {}",
            self.source, self.line, self.column, self.message
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
#[allow(dead_code, reason = "The cascade consumes parsed rules separately.")]
pub(crate) struct Rule {
    pub(crate) selectors: Rc<[Selector]>,
    pub(crate) media: Rc<[Rc<Media>]>,
    pub(crate) declarations: Vec<Declaration>,
    #[cfg(feature = "devtools")]
    site: Option<RuleSite>,
}

/// A nested block can split a rule into several runs of declarations.
/// Its selector and position belong to the enclosing rule across those runs.
#[cfg(feature = "devtools")]
#[derive(Clone, Debug, PartialEq)]
struct RuleSite {
    file: usize,
    selector: Rc<str>,
    line: u32,
    column: u32,
}

/// Byte offsets into the retained source preserve shorthand spellings.
/// The parser's whole input limit fits in a u32.
#[cfg(feature = "devtools")]
#[derive(Clone, Debug, Default, PartialEq)]
struct DeclarationSite {
    name: Range<u32>,
    value: Range<u32>,
}

#[derive(Clone, Debug, PartialEq)]
#[allow(
    dead_code,
    reason = "The cascade consumes the typed declaration and its diagnostic location."
)]
pub(crate) struct Declaration {
    pub(crate) property: Property,
    pub(crate) value: CssValue,
    pub(crate) important: bool,
    pub(crate) token_kind: Option<tokens::TokenKind>,
    pub(crate) source: Rc<str>,
    pub(crate) line: u32,
    pub(crate) column: u32,
    #[cfg(feature = "devtools")]
    site: DeclarationSite,
}

#[derive(Clone, Debug)]
enum SourceOrder {
    Loaded(Vec<(Rc<str>, Rc<str>)>),
    Embedded(&'static str),
}

#[derive(Clone, Debug)]
struct Parsed {
    source_order: SourceOrder,
    source: Rc<str>,
    core_default: bool,
    default_rules: std::sync::OnceLock<Rc<cascade::DefaultRules>>,
    rules: Vec<Rule>,
    diagnostics: Vec<Diagnostic>,
}

impl Parsed {
    fn sources(&self) -> impl Iterator<Item = (&str, &str)> {
        let (first, loaded) = match &self.source_order {
            SourceOrder::Loaded(order) => (None, order.as_slice()),
            SourceOrder::Embedded(text) => (Some((self.source.as_ref(), *text)), &[][..]),
        };
        first.into_iter().chain(
            loaded
                .iter()
                .map(|(name, text)| (name.as_ref(), text.as_ref())),
        )
    }
}

/// Validated stylesheet rules with non-fatal parse diagnostics.
///
/// Cloning a sheet shares its parsed data. A malformed declaration or rule
/// does not invalidate other valid rules. Parsing stops with a diagnostic
/// if the text, nesting, import depth or overall selector expansion budget
/// is exhausted.
#[derive(Clone)]
pub struct Stylesheet(Rc<Parsed>);

impl fmt::Debug for Stylesheet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stylesheet")
            .field("rules", &self.0.rules)
            .field("diagnostics", &self.0.diagnostics)
            .finish()
    }
}

impl Stylesheet {
    /// Parses text with a name to use in diagnostics. Imports are rejected.
    ///
    /// ```
    /// use smudge_core::stylesheet::Stylesheet;
    ///
    /// let sheet = Stylesheet::parse("theme.css", "button { color: #263552; }");
    /// assert!(sheet.diagnostics().is_empty());
    /// ```
    pub fn parse(source: &str, text: &str) -> Self {
        Parser::new(None).finish(source, text)
    }

    /// Parses an embedded widget library default and prepares its selectors.
    ///
    /// The sheet borrows the static text used to order defaults. As with
    /// [`Self::parse`], imports are rejected. Parsing does not grant core
    /// privileges, register the sheet or emit warnings. Clone this handle
    /// to reuse the prepared rules across widgets and apps on one thread.
    ///
    /// ```
    /// use smudge_core::stylesheet::Stylesheet;
    ///
    /// let defaults = Stylesheet::parse_default("tile.css", "tile { opacity: 1; }");
    /// assert!(defaults.diagnostics().is_empty());
    /// ```
    pub fn parse_default(source: &str, text: &'static str) -> Self {
        let sheet = Self::embedded(source, text);
        sheet.0.defaults();
        sheet
    }

    fn embedded(source: &str, text: &'static str) -> Self {
        let mut parser = Parser::new(None);
        parser.source_order = SourceOrder::Embedded(text);
        parser.finish(source, text)
    }

    /// Parses a sheet and lets the caller resolve quoted import paths.
    ///
    /// The loader receives the importing source name and decoded path. It
    /// returns the imported source's canonical name and text, or a diagnostic
    /// message. Use consistent names so import cycles can be detected.
    pub fn parse_with_imports(source: &str, text: &str, load: &mut Loader<'_>) -> Self {
        Parser::new(Some(load)).finish(source, text)
    }

    /// Returns the diagnostics in the order they were reported.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.0.diagnostics
    }
}

struct Parser<'a> {
    load: Option<&'a mut Loader<'a>>,
    active: Vec<Rc<str>>,
    source_order: SourceOrder,
    rules: Vec<Rule>,
    diagnostics: Vec<Diagnostic>,
    remaining: usize,
    compounds: usize,
    selector_work: usize,
    stopped: bool,
}

struct Source<'a> {
    name: Rc<str>,
    text: Cow<'a, str>,
    original: &'a str,
    lines: Vec<usize>,
    continuations: Vec<usize>,
    pos: usize,
}

impl<'a> Source<'a> {
    fn new(name: Rc<str>, text: &'a str) -> (Self, Option<usize>) {
        let mut lines = vec![0];
        let mut continuations = Vec::new();
        for (index, &byte) in text.as_bytes().iter().enumerate() {
            if matches!(byte, b'\n' | 0x0c)
                || byte == b'\r' && text.as_bytes().get(index + 1) != Some(&b'\n')
            {
                lines.push(index + 1);
            }
            if byte & 0xc0 == 0x80 {
                continuations.push(index);
            }
        }
        let original = text;
        let (text, unfinished) = blank_comments(text);
        (
            Self {
                name,
                text,
                original,
                lines,
                continuations,
                pos: 0,
            },
            unfinished,
        )
    }

    fn location(&self, at: usize) -> (u32, u32) {
        let line = self
            .lines
            .partition_point(|&start| start <= at)
            .saturating_sub(1);
        let start = self.lines[line];
        let count_to = |end| self.continuations.partition_point(|&index| index < end);
        let column = at - start + 1 - (count_to(at) - count_to(start));
        ((line + 1) as u32, column as u32)
    }

    fn white(&mut self) {
        self.pos = self.text.len() - self.text[self.pos..].trim_start_matches(is_css_space).len();
    }

    fn scan(&mut self, declarations_allowed: bool) -> Statement {
        let start = self.pos;
        let mut quote = None;
        let mut stack = Vec::new();
        let mut fault = None;
        let mut raw = false;
        let mut word = None;
        let mut property_colon = None;
        let bytes = self.text.as_bytes();
        let mut kind = End::Eof;
        while let Some(&ch) = bytes.get(self.pos) {
            if let Some(open) = quote {
                if ch == open {
                    quote = None;
                } else if ch == b'\\' {
                    self.pos += escape_width(&self.text[self.pos..]);
                    continue;
                } else if css_newline(ch) {
                    quote = None;
                    fault.get_or_insert((self.pos, "unterminated quoted string"));
                }
                self.pos += 1;
                continue;
            }
            if ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_') || !ch.is_ascii() {
                word.get_or_insert(self.pos);
                self.pos += 1;
                continue;
            }
            if ch == b'\\' {
                word.get_or_insert(self.pos);
                self.pos += escape_width(&self.text[self.pos..]);
                continue;
            }
            let name_start = word.take();
            match ch {
                b'\'' | b'"' => quote = Some(ch),
                b':' if stack.is_empty() && property_colon.is_none() => {
                    property_colon = Some(self.pos);
                    let prefix = &self.text[start..self.pos];
                    raw = declarations_allowed
                        && prefix.starts_with(['-', '\\'])
                        && decoded_name(prefix).is_some_and(|name| name.starts_with("--"));
                }
                b'(' | b'[' => {
                    raw |= ch == b'('
                        && declarations_allowed
                        && property_colon.is_some()
                        && name_start.is_some_and(|name| {
                            !matches!(self.text[..name].as_bytes().last(), Some(b'#' | b'@'))
                                && decoded_name(&self.text[name..self.pos])
                                    .is_some_and(|name| name.eq_ignore_ascii_case("var"))
                        });
                    stack.push(ch);
                    if stack.len() > VALUE_LIMIT {
                        return Statement {
                            span: start..self.pos,
                            property_colon,
                            end: End::Limit,
                            fault: Some((self.pos, "value nesting limit of 32 exceeded")),
                        };
                    }
                }
                b'{' if raw => {
                    stack.push(ch);
                    if stack.len() > VALUE_LIMIT {
                        return Statement {
                            span: start..self.pos,
                            property_colon,
                            end: End::Limit,
                            fault: Some((self.pos, "value nesting limit of 32 exceeded")),
                        };
                    }
                }
                b')' | b']' | b'}' if stack.last().is_some_and(|&open| closes(open, ch)) => {
                    stack.pop();
                }
                b')' | b']' => {
                    fault.get_or_insert((self.pos, "unmatched closing delimiter"));
                }
                b'}' => {
                    kind = End::Close;
                    break;
                }
                b';' | b'{' if !raw || stack.is_empty() => {
                    kind = if ch == b';' {
                        End::Semicolon
                    } else {
                        End::Open
                    };
                    break;
                }
                _ => {}
            }
            self.pos += 1;
        }
        if quote.is_some() {
            fault.get_or_insert((start, "unterminated quoted string"));
        }
        if !stack.is_empty() {
            fault.get_or_insert((start, "unclosed value or selector delimiter"));
        }
        let end = self.pos;
        if kind != End::Eof {
            self.pos += 1;
        }
        Statement {
            span: start..end,
            property_colon,
            end: kind,
            fault,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Open,
    Close,
    Semicolon,
    Eof,
    Limit,
}

struct Statement {
    span: Range<usize>,
    property_colon: Option<usize>,
    end: End,
    fault: Option<(usize, &'static str)>,
}

#[derive(Clone, Default)]
struct Context {
    selectors: Option<Rc<[Selector]>>,
    media: Rc<[Rc<Media>]>,
    depth: u8,
    #[cfg(feature = "devtools")]
    file: usize,
    #[cfg(feature = "devtools")]
    site: Option<RuleSite>,
}

impl<'a> Parser<'a> {
    fn new(load: Option<&'a mut Loader<'a>>) -> Self {
        Self {
            load,
            active: Vec::new(),
            source_order: SourceOrder::Loaded(Vec::new()),
            rules: Vec::new(),
            diagnostics: Vec::new(),
            remaining: TEXT_LIMIT,
            compounds: EXPANSION_BUDGET,
            selector_work: SELECTOR_WORK_LIMIT,
            stopped: false,
        }
    }

    fn finish(mut self, name: &str, text: &str) -> Stylesheet {
        self.source(Rc::from(name), text);
        Stylesheet(Rc::new(Parsed {
            source_order: self.source_order,
            source: Rc::from(name),
            core_default: false,
            default_rules: Default::default(),
            rules: self.rules,
            diagnostics: self.diagnostics,
        }))
    }

    fn source(&mut self, name: Rc<str>, text: &str) {
        let mut cap = self.remaining.min(text.len());
        while !text.is_char_boundary(cap) {
            cap -= 1;
        }
        let truncated = cap < text.len();
        self.remaining -= cap;
        self.active.push(name.clone());
        match &mut self.source_order {
            SourceOrder::Loaded(order) => order.push((name.clone(), Rc::from(&text[..cap]))),
            SourceOrder::Embedded(original) => *original = &(*original)[..cap],
        }
        let (mut source, unfinished_comment) = Source::new(name, &text[..cap]);
        let context = Context {
            #[cfg(feature = "devtools")]
            file: match &self.source_order {
                SourceOrder::Loaded(order) => order.len() - 1,
                SourceOrder::Embedded(_) => 0,
            },
            ..Context::default()
        };
        self.block(&mut source, context);
        if !self.stopped {
            if truncated {
                self.stop(
                    &source,
                    cap,
                    "stylesheet and imports exceed the 1 MiB text limit",
                );
            } else if let Some(at) = unfinished_comment {
                self.report(&source, at, "unterminated comment");
            }
        }
        self.active.pop();
    }

    fn report(&mut self, source: &Source<'_>, at: usize, message: impl Into<String>) {
        let (line, column) = source.location(at);
        self.diagnostics.push(Diagnostic {
            source: source.name.clone(),
            line,
            column,
            message: message.into(),
        });
    }

    fn stop(&mut self, source: &Source<'_>, at: usize, message: &str) {
        self.report(source, at, message);
        self.stopped = true;
    }

    fn flush(&mut self, context: &Context, declarations: &mut Vec<Declaration>) {
        if !declarations.is_empty()
            && let Some(selectors) = &context.selectors
        {
            self.rules.push(Rule {
                selectors: selectors.clone(),
                media: context.media.clone(),
                declarations: std::mem::take(declarations),
                #[cfg(feature = "devtools")]
                site: context.site.clone(),
            });
        }
    }

    fn block(&mut self, source: &mut Source<'_>, context: Context) {
        let mut declarations = Vec::new();
        let mut import_allowed = context.depth == 0;
        let initial_rules = self.rules.len();
        while !self.stopped {
            source.white();
            let stmt = source.scan(context.selectors.is_some());
            let at = stmt.span.start;
            if stmt.end == End::Limit {
                let (index, message) = stmt
                    .fault
                    .unwrap_or((at, "value nesting limit of 32 exceeded"));
                self.stop(source, index, message);
                break;
            }
            if let Some((index, message)) = stmt.fault {
                self.report(source, index, message);
                if stmt.end == End::Open {
                    self.skip_block(source, context.depth);
                }
            } else if !stmt.span.is_empty() {
                let text = source.text[stmt.span.clone()]
                    .trim_end_matches(is_css_space)
                    .to_owned();
                if stmt.end == End::Open {
                    self.flush(&context, &mut declarations);
                    let original = source.original;
                    self.open_rule(source, &context, at, &text, &original[stmt.span]);
                    import_allowed = false;
                } else if let Some(prelude) = at_rule(&text, "@import") {
                    if stmt.end != End::Semicolon {
                        self.report(source, at, "an import must end with a semicolon");
                    } else if !import_allowed {
                        self.report(
                            source,
                            at,
                            "imports must precede other rules at the top level",
                        );
                    } else {
                        self.import(source, at, prelude);
                    }
                } else if text.starts_with('@') {
                    self.report(source, at, at_rule_error(&text));
                    import_allowed = false;
                } else if context.selectors.is_some() {
                    self.declaration(source, at, stmt.property_colon, &text, &mut declarations);
                } else {
                    self.report(source, at, "expected a selector followed by a rule block");
                    import_allowed = false;
                }
            } else if stmt.end == End::Open {
                self.report(source, at, "expected a selector before the rule block");
                self.skip_block(source, context.depth);
            }
            match stmt.end {
                End::Close if context.depth != 0 => break,
                End::Close => self.report(source, source.pos - 1, "unexpected closing brace"),
                End::Eof => {
                    if context.depth != 0 {
                        self.report(source, source.pos, "unclosed rule block");
                        self.rules.truncate(initial_rules);
                        declarations.clear();
                    }
                    break;
                }
                _ => {}
            }
        }
        self.flush(&context, &mut declarations);
    }

    fn open_rule(
        &mut self,
        source: &mut Source<'_>,
        parent: &Context,
        at: usize,
        text: &str,
        selector: &str,
    ) {
        if parent.depth == BLOCK_LIMIT {
            self.stop(source, at, "rule nesting limit of 32 exceeded");
            return;
        }
        let mut child = parent.clone();
        child.depth += 1;
        let query = match at_rule(selector, "@media") {
            Some(prelude) => Some(parse_media(prelude)),
            None => at_rule(selector, "@container").map(parse_container),
        };
        if let Some(query) = query {
            match query {
                Ok(media) => {
                    let mut joined = parent.media.to_vec();
                    joined.push(Rc::new(media));
                    child.media = joined.into();
                }
                Err(message) => {
                    self.report(source, at, message);
                    self.skip_block(source, parent.depth);
                    return;
                }
            }
        } else if text.starts_with('@') {
            self.report(source, at, at_rule_error(text));
            self.skip_block(source, parent.depth);
            return;
        } else {
            match parse_selectors_with_work(
                selector,
                parent.selectors.as_deref(),
                &mut self.selector_work,
            ) {
                Ok(selectors) => {
                    let compounds: usize = selectors.iter().map(Selector::component_count).sum();
                    let Some(remaining) = self.compounds.checked_sub(compounds) else {
                        self.stop(source, at, "expanded selector budget exceeded");
                        return;
                    };
                    self.compounds = remaining;
                    child.selectors = Some(selectors.into());
                    #[cfg(feature = "devtools")]
                    {
                        let (line, column) = source.location(at);
                        child.site = Some(RuleSite {
                            file: parent.file,
                            selector: selector.trim_end_matches(is_css_space).into(),
                            line,
                            column,
                        });
                    }
                }
                Err(message) if message == selector::EXPANSION_LIMIT => {
                    self.stop(source, at, &message);
                    return;
                }
                Err(message) => {
                    self.report(source, at, message);
                    self.skip_block(source, parent.depth);
                    return;
                }
            }
        }
        self.block(source, child);
    }

    fn skip_block(&mut self, source: &mut Source<'_>, enclosing: u8) {
        if enclosing >= BLOCK_LIMIT {
            self.stop(
                source,
                source.pos.saturating_sub(1),
                "rule nesting limit of 32 exceeded",
            );
            return;
        }
        let mut depth = enclosing + 1;
        let mut quote = None;
        while let Some(&ch) = source.text.as_bytes().get(source.pos) {
            if ch == b'\\' {
                source.pos += escape_width(&source.text[source.pos..]);
                continue;
            }
            if let Some(open) = quote {
                if ch == open || css_newline(ch) {
                    quote = None;
                }
            } else {
                match ch {
                    b'\'' | b'"' => quote = Some(ch),
                    b'{' if depth >= BLOCK_LIMIT => {
                        self.stop(source, source.pos, "rule nesting limit of 32 exceeded");
                        return;
                    }
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == enclosing {
                            source.pos += 1;
                            return;
                        }
                    }
                    _ => {}
                }
            }
            source.pos += 1;
        }
    }

    fn declaration(
        &mut self,
        source: &Source<'_>,
        at: usize,
        colon: Option<usize>,
        text: &str,
        output: &mut Vec<Declaration>,
    ) {
        let Some(colon) = colon else {
            self.report(
                source,
                at,
                "expected a property and a value separated by ':'",
            );
            return;
        };
        let left = source.text[at..colon].trim_end_matches(is_css_space);
        let rest = &source.text[colon + 1..at + text.len()];
        let value = rest.trim_start_matches(is_css_space);
        let value_at = colon + 1 + rest.len() - value.len();
        let (value, important) = match importance(value) {
            Ok(parts) => parts,
            Err(message) => {
                self.report(source, value_at, message);
                return;
            }
        };
        let raw_value = &source.original[value_at..value_at + value.len()];
        match parse_property(left, raw_value) {
            Ok(values) => {
                let (line, column) = source.location(at);
                output.extend(values.into_iter().map(|(property, value)| Declaration {
                    property,
                    value,
                    important,
                    token_kind: None,
                    source: source.name.clone(),
                    line,
                    column,
                    #[cfg(feature = "devtools")]
                    site: DeclarationSite {
                        name: at as u32..colon as u32,
                        value: value_at as u32..(value_at + raw_value.len()) as u32,
                    },
                }));
            }
            Err(message) => {
                let point = if decoded_name(left).is_some_and(|decoded| {
                    decoded.starts_with("--")
                        || property::PROPERTY_NAMES
                            .iter()
                            .any(|name| name.eq_ignore_ascii_case(&decoded))
                }) {
                    value_at
                } else {
                    at
                };
                self.report(source, point, message);
            }
        }
    }

    fn import(&mut self, source: &Source<'_>, at: usize, path: &str) {
        let Ok(path) = parse_css_string(path) else {
            self.report(source, at, "an import requires exactly one quoted path");
            return;
        };
        if self.load.is_none() {
            self.report(source, at, "an import requires a stylesheet loader");
            return;
        }
        if self.active.len() > usize::from(IMPORT_LIMIT) {
            self.stop(source, at, "import nesting limit of 8 exceeded");
            return;
        }
        let loaded = self
            .load
            .as_deref_mut()
            .map(|load| load(&source.name, &path));
        match loaded {
            Some(Ok((name, _))) if self.active.iter().any(|active| **active == name) => {
                self.report(source, at, format!("import cycle through {name}"));
            }
            Some(Ok((name, text))) => self.source(Rc::from(name), &text),
            Some(Err(message)) => {
                self.report(source, at, format!("could not import {path}: {message}"))
            }
            None => {}
        }
    }
}

fn css_newline(byte: u8) -> bool {
    matches!(byte, b'\n' | b'\r' | 0x0c)
}

fn decoded_name(text: &str) -> Option<String> {
    let mut cursor = Cursor::new(text);
    cursor.spaces().ok()?;
    let name = cursor.ident().ok()??;
    cursor.spaces().ok()?;
    cursor.rest.is_empty().then_some(name)
}

fn closes(open: u8, close: u8) -> bool {
    matches!((open, close), (b'(', b')') | (b'[', b']') | (b'{', b'}'))
}

fn escape_width(text: &str) -> usize {
    let rest = &text.as_bytes()[1..];
    let digits = rest
        .iter()
        .take(6)
        .take_while(|byte| byte.is_ascii_hexdigit())
        .count();
    if digits != 0 {
        let suffix = &rest[digits..];
        return 1
            + digits
            + if suffix.starts_with(b"\r\n") {
                2
            } else {
                usize::from(
                    suffix
                        .first()
                        .is_some_and(|&byte| byte.is_ascii() && is_css_space(char::from(byte))),
                )
            };
    }
    if rest.starts_with(b"\r\n") {
        return 3;
    }
    1 + text[1..].chars().next().map_or(0, char::len_utf8)
}

fn at_rule<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let mut cursor = Cursor::new(text.strip_prefix('@')?);
    let keyword = cursor.ident().ok()??;
    keyword
        .eq_ignore_ascii_case(name.strip_prefix('@')?)
        .then(|| cursor.rest.trim_matches(is_css_space))
}

fn at_rule_error(text: &str) -> String {
    let end = text[1..]
        .find(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_')))
        .map_or(text.len(), |end| end + 1);
    let advice = selector::unknown_name(
        "at-rule",
        &text[..end],
        &["@media", "@container", "@import"],
    );
    if let Some((_, hint)) = advice.split_once("; did you mean") {
        return format!("unsupported at-rule: {text}; did you mean{hint}");
    }
    format!("unsupported at-rule: {text}")
}

fn importance(text: &str) -> Result<(&str, bool), &'static str> {
    let mut chars = text.char_indices();
    let mut quote = None;
    let mut depth = 0usize;
    while let Some((index, ch)) = chars.next() {
        if ch == '\\' {
            chars.next();
        } else if let Some(open) = quote {
            if ch == open {
                quote = None;
            }
        } else {
            match ch {
                '\'' | '"' => quote = Some(ch),
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = depth.saturating_sub(1),
                '!' if depth == 0 => {
                    return if text[index + 1..]
                        .trim_matches(is_css_space)
                        .eq_ignore_ascii_case("important")
                    {
                        Ok((text[..index].trim_end_matches(is_css_space), true))
                    } else {
                        Err("expected !important at the end of the declaration")
                    };
                }
                _ => {}
            }
        }
    }
    Ok((text, false))
}

fn blank_comments(text: &str) -> (Cow<'_, str>, Option<usize>) {
    if !text.contains("/*") {
        return (Cow::Borrowed(text), None);
    }
    let mut cursor = 0;
    let mut quote = None;
    let mut bytes = text.as_bytes().to_vec();
    let mut unfinished = None;
    while let Some(&byte) = bytes.get(cursor) {
        if byte == b'\\' {
            cursor += escape_width(&text[cursor..]);
            continue;
        }
        if let Some(open) = quote {
            if byte == open || css_newline(byte) {
                quote = None;
            }
        } else if matches!(byte, b'\'' | b'"') {
            quote = Some(byte);
        } else if byte == b'/' && bytes.get(cursor + 1) == Some(&b'*') {
            let end = text[cursor + 2..].find("*/").map(|past| cursor + 4 + past);
            let boundary = end.unwrap_or(bytes.len());
            for byte in &mut bytes[cursor..boundary] {
                if *byte != b'\n' && *byte != b'\r' {
                    *byte = b' ';
                }
            }
            if end.is_none() {
                unfinished = Some(cursor);
            }
            cursor = boundary;
            continue;
        }
        cursor += 1;
    }
    (
        Cow::Owned(String::from_utf8(bytes).expect("blanking comments preserves UTF-8")),
        unfinished,
    )
}

#[cfg(test)]
#[path = "stylesheet_tests.rs"]
mod tests;
