//! Per-line code spans and the syntax state that continues across lines.

use std::rc::Rc;

use smudge_core::element::Element;
use smudge_text::{RichText, Span, SpanStyle, TextStyle};

#[cfg(feature = "syntax-highlighting")]
use smudge_core::reactive::{provide_context, use_context};
#[cfg(feature = "syntax-highlighting")]
use smudge_core::theme::{ColorToken, ColorValue};
#[cfg(feature = "syntax-highlighting")]
use smudge_text::FontWeight;
#[cfg(feature = "syntax-highlighting")]
use std::ops::Range;
#[cfg(feature = "syntax-highlighting")]
use std::sync::{Arc, OnceLock};
#[cfg(feature = "syntax-highlighting")]
use syntect::highlighting::ScopeSelectors;
#[cfg(feature = "syntax-highlighting")]
use syntect::parsing::{MatchPower, ParseState, Scope, ScopeStack, SyntaxSet};

/// The grammars and the theme code views built under the current owner
/// highlight with.
///
/// Holds no set or theme when none was provided, which stands for the
/// bundled one, so options that are never shown load nothing.
#[derive(Clone, Default)]
pub(crate) struct CodeSyntaxes {
    #[cfg(feature = "syntax-highlighting")]
    set: Option<Arc<SyntaxSet>>,
    #[cfg(feature = "syntax-highlighting")]
    theme: Option<Arc<CodeTheme>>,
}

#[cfg(feature = "syntax-highlighting")]
#[derive(Clone)]
struct ProvidedSyntaxes(Arc<SyntaxSet>);

#[cfg(feature = "syntax-highlighting")]
#[derive(Clone)]
struct ProvidedTheme(Arc<CodeTheme>);

impl CodeSyntaxes {
    /// Returns the set and the theme the closest ancestors provided with
    /// [`provide_code_syntaxes`] and [`provide_code_theme`], or the bundled
    /// ones.
    pub(crate) fn current() -> Self {
        #[cfg(feature = "syntax-highlighting")]
        return Self {
            set: use_context::<ProvidedSyntaxes>().map(|provided| provided.0),
            theme: use_context::<ProvidedTheme>().map(|provided| provided.0),
        };
        #[cfg(not(feature = "syntax-highlighting"))]
        Self::default()
    }

    /// Whether the supplied theme can change line advances.
    pub(crate) fn changes_metrics(&self) -> bool {
        #[cfg(feature = "syntax-highlighting")]
        return self.theme.as_ref().is_some_and(|theme| {
            theme
                .rules
                .iter()
                .any(|(_, style)| style.weight.is_some() || style.italic.is_some())
        });
        #[cfg(not(feature = "syntax-highlighting"))]
        false
    }

    /// Whether both name the same set and the same theme.
    #[cfg(feature = "syntax-highlighting")]
    pub(crate) fn same(&self, other: &CodeSyntaxes) -> bool {
        fn same<T>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
            match (a, b) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        }
        same(&self.set, &other.set) && same(&self.theme, &other.theme)
    }

    #[cfg(feature = "syntax-highlighting")]
    fn resolve_theme(&self) -> Arc<CodeTheme> {
        match &self.theme {
            Some(theme) => Arc::clone(theme),
            None => {
                static THEME: OnceLock<Arc<CodeTheme>> = OnceLock::new();
                Arc::clone(THEME.get_or_init(|| Arc::new(CodeTheme::bundled())))
            }
        }
    }

    #[cfg(feature = "syntax-highlighting")]
    fn resolve(&self) -> Arc<SyntaxSet> {
        match &self.set {
            Some(set) => Arc::clone(set),
            None => bundled(),
        }
    }
}

/// Provides the grammars that code blocks, [`code_view`](crate::code_view),
/// [`code_editor`](crate::code_editor) and [`diff_view`](crate::diff_view)
/// built under the current owner highlight with.
///
/// `syntaxes` replaces the bundled collection for those views: a language it
/// lacks renders plain. Views built elsewhere keep the bundled collection.
/// A view reads the set when it is built, so a later call does not reach
/// views that already exist. The set is the one of the [`syntect`] crate this
/// crate re-exports, version 5.3. With the `syntax-highlighting` feature.
///
/// ```
/// use smudge_markdown::syntect::dumps::from_dump_file;
/// use smudge_markdown::syntect::parsing::SyntaxSet;
/// use smudge_markdown::{code_view, provide_code_syntaxes};
///
/// let build = || {
///     if let Ok(syntaxes) = from_dump_file::<SyntaxSet, _>("grammars.packdump") {
///         provide_code_syntaxes(syntaxes);
///     }
///     code_view("fn main() {}\n", "rust")
/// };
/// ```
#[cfg(feature = "syntax-highlighting")]
pub fn provide_code_syntaxes(syntaxes: SyntaxSet) {
    provide_context(ProvidedSyntaxes(Arc::new(syntaxes)));
}

/// How code views style each grammar scope: an ordered list of rules.
///
/// Each rule pairs a scope selector with a [`CodeStyle`]. For every run of
/// code, each property is taken from the matching rule whose selector
/// matches the run's scopes most specifically, and on a tie from the later
/// rule. A property no matching rule sets keeps the code paragraph's
/// inherited color, weight or slant.
/// With the `syntax-highlighting` feature.
///
/// ```
/// use smudge_core::geometry::Color;
/// use smudge_core::theme::ColorToken;
/// use smudge_markdown::{CodeStyle, CodeTheme};
/// use smudge_text::FontWeight;
///
/// let theme = CodeTheme::bundled()
///     .rule(
///         "entity.name.function",
///         CodeStyle {
///             color: Some(Color::rgb(0x2a, 0x7a, 0xe2).into()),
///             ..CodeStyle::default()
///         },
///     )?
///     .rule(
///         "keyword, storage.modifier",
///         CodeStyle {
///             color: Some(ColorToken::CODE_KEYWORD.into()),
///             weight: Some(FontWeight::BOLD),
///             italic: None,
///         },
///     )?;
/// # Ok::<(), smudge_markdown::InvalidSelector>(())
/// ```
#[cfg(feature = "syntax-highlighting")]
#[derive(Clone, Debug, Default)]
pub struct CodeTheme {
    rules: Vec<(ScopeSelectors, CodeStyle)>,
}

/// The look a [`CodeTheme`] rule gives the code its selector matches.
///
/// A field left `None` leaves that property to the other rules.
/// With the `syntax-highlighting` feature.
#[cfg(feature = "syntax-highlighting")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CodeStyle {
    /// The text color: a code token, a token the app's themes define, or a
    /// literal color. A token follows theme switches without layout.
    pub color: Option<ColorValue>,
    /// The font weight.
    pub weight: Option<FontWeight>,
    /// Whether to use the italic face. `Some(false)` requests upright text
    /// even inside a paragraph that inherits an italic face.
    pub italic: Option<bool>,
}

/// The error [`CodeTheme::rule`] returns for a selector that does not parse.
/// With the `syntax-highlighting` feature.
#[cfg(feature = "syntax-highlighting")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidSelector {
    selector: String,
}

#[cfg(feature = "syntax-highlighting")]
impl std::fmt::Display for InvalidSelector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid scope selector {:?}", self.selector)
    }
}

#[cfg(feature = "syntax-highlighting")]
impl std::error::Error for InvalidSelector {}

#[cfg(feature = "syntax-highlighting")]
impl CodeTheme {
    /// Returns a theme with no rules, which shows code as plain monospace
    /// text.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the theme code views use when none is provided.
    ///
    /// It colors comments, strings, numbers, keywords, functions and types
    /// with the built-in code tokens. Extend it with [`rule`](Self::rule) to
    /// override a part of it.
    pub fn bundled() -> Self {
        use ColorToken as C;
        let rules = [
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
        ];
        rules
            .into_iter()
            .fold(Self::new(), |theme, (selector, token)| {
                theme
                    .rule(
                        selector,
                        CodeStyle {
                            color: Some(token.into()),
                            ..CodeStyle::default()
                        },
                    )
                    .expect("the bundled selectors parse")
            })
    }

    /// Adds a rule after the existing ones.
    ///
    /// `selector` uses the scope selector syntax of grammar themes:
    /// scopes such as `string.quoted` match every scope they prefix, a
    /// space-separated path such as `meta.function string` matches a scope
    /// nested in another, `-` excludes a path, and commas separate
    /// alternatives.
    /// An empty selector matches all code with the lowest specificity, so
    /// its rule sets a default that every other matching rule overrides.
    ///
    /// ```
    /// use smudge_markdown::{CodeStyle, CodeTheme};
    ///
    /// let theme = CodeTheme::new().rule(
    ///     "comment - comment.block.documentation",
    ///     CodeStyle {
    ///         italic: Some(true),
    ///         ..CodeStyle::default()
    ///     },
    /// )?;
    /// # Ok::<(), smudge_markdown::InvalidSelector>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`InvalidSelector`] when `selector` does not parse, for
    /// example when a scope has more than eight dot-separated parts.
    pub fn rule(mut self, selector: &str, style: CodeStyle) -> Result<CodeTheme, InvalidSelector> {
        let selectors = selector
            .parse::<ScopeSelectors>()
            .map_err(|_| InvalidSelector {
                selector: selector.to_owned(),
            })?;
        self.rules.push((selectors, style));
        Ok(self)
    }

    fn resolve(&self, scopes: &[Scope]) -> CodeStyle {
        fn take<T>(winner: &mut Option<(MatchPower, T)>, power: MatchPower, value: Option<T>) {
            if let Some(value) = value
                && winner.as_ref().is_none_or(|(best, _)| power >= *best)
            {
                *winner = Some((power, value));
            }
        }
        let (mut color, mut weight, mut italic) = (None, None, None);
        for (selector, style) in &self.rules {
            if let Some(power) = selector.does_match(scopes) {
                take(&mut color, power, style.color);
                take(&mut weight, power, style.weight);
                take(&mut italic, power, style.italic);
            }
        }
        CodeStyle {
            color: color.map(|(_, value)| value),
            weight: weight.map(|(_, value)| value),
            italic: italic.map(|(_, value)| value),
        }
    }
}

/// Provides the theme that code blocks, [`code_view`](crate::code_view),
/// [`code_editor`](crate::code_editor) and [`diff_view`](crate::diff_view)
/// built under the current owner are styled with. An editor takes the colors
/// alone.
///
/// `theme` replaces [`CodeTheme::bundled`] for those views. Views built
/// elsewhere keep the bundled theme. A view reads the theme when it is
/// built, so a later call does not reach views that already exist.
/// With the `syntax-highlighting` feature.
///
/// ```
/// use smudge_core::theme::ColorToken;
/// use smudge_markdown::{CodeStyle, CodeTheme, code_view, provide_code_theme};
///
/// let build = || -> Result<_, smudge_markdown::InvalidSelector> {
///     provide_code_theme(CodeTheme::bundled().rule(
///         "variable.parameter",
///         CodeStyle {
///             color: Some(ColorToken::CODE_TYPE.into()),
///             italic: Some(true),
///             ..CodeStyle::default()
///         },
///     )?);
///     Ok(code_view("fn id(n: u32) -> u32 { n }\n", "rust"))
/// };
/// ```
#[cfg(feature = "syntax-highlighting")]
pub fn provide_code_theme(theme: CodeTheme) {
    provide_context(ProvidedTheme(Arc::new(theme)));
}

/// A code line keeps an upright override separate from the inherited
/// slant of ordinary spans. The mask has one entry per span and is absent
/// unless a rule explicitly requested upright text.
#[derive(Clone, Default)]
pub(crate) struct CodeLine {
    pub(crate) spans: Rc<[Span]>,
    pub(crate) upright: Option<Rc<[bool]>>,
}

impl CodeLine {
    pub(crate) fn single(span: Span) -> Self {
        Self {
            spans: Rc::from([span]),
            upright: None,
        }
    }

    pub(crate) fn paragraph(read: impl Fn() -> Self + 'static) -> Element<RichText> {
        RichText::with_upright_spans(move || {
            let line = read();
            (line.spans, line.upright)
        })
    }

    pub(crate) fn width(&self, style: &TextStyle) -> f32 {
        RichText::unwrapped_width_with_upright(
            &self.spans,
            style,
            self.upright.as_deref().unwrap_or_default(),
        )
    }
}

impl std::ops::Deref for CodeLine {
    type Target = [Span];

    fn deref(&self) -> &[Span] {
        &self.spans
    }
}

impl PartialEq for CodeLine {
    fn eq(&self, other: &Self) -> bool {
        (Rc::ptr_eq(&self.spans, &other.spans) || self.spans == other.spans)
            && self.upright == other.upright
    }
}

/// A code block's syntax state, indexed by physical line.
#[derive(Default)]
pub(crate) struct Highlighter {
    #[cfg(feature = "syntax-highlighting")]
    set: Option<Arc<SyntaxSet>>,
    #[cfg(feature = "syntax-highlighting")]
    theme: Option<Arc<CodeTheme>>,
    #[cfg(feature = "syntax-highlighting")]
    checkpoints: Vec<Checkpoint>,
}

impl Highlighter {
    /// Starts a block with the named grammar from `syntaxes`, or plain
    /// monospace if none is available.
    pub(crate) fn new(language: Option<&str>, syntaxes: &CodeSyntaxes) -> Self {
        #[cfg(feature = "syntax-highlighting")]
        if let Some(language) = language
            .map(str::trim)
            .filter(|language| !language.is_empty())
        {
            let set = syntaxes.resolve();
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
                let parser = ParseState::new(syntax);
                return Self {
                    set: Some(Arc::clone(&set)),
                    theme: Some(syntaxes.resolve_theme()),
                    checkpoints: vec![Checkpoint {
                        parser,
                        scopes: ScopeStack::new(),
                    }],
                };
            }
        }
        #[cfg(not(feature = "syntax-highlighting"))]
        let _ = (language, syntaxes);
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
    pub(crate) fn advance(&mut self, text: &str) -> CodeLine {
        #[cfg(feature = "syntax-highlighting")]
        if let (Some(set), Some(theme), Some(checkpoint)) =
            (&self.set, &self.theme, self.checkpoints.last_mut())
        {
            let mut next = checkpoint.clone();
            if let Some(spans) = next.line(text, set, theme) {
                *checkpoint = next;
                return spans;
            }
        }
        CodeLine::single(code_span(text))
    }

    /// Styles one complete physical line, without its line ending in `text`.
    ///
    /// Start at zero and pass successive lines in order. To replace a suffix,
    /// start again at its first changed line. A gap with no checkpoint is plain.
    pub(crate) fn line(&mut self, index: usize, text: &str) -> CodeLine {
        #[cfg(feature = "syntax-highlighting")]
        if let (Some(set), Some(theme)) = (&self.set, &self.theme)
            && self.checkpoints.len() > index
        {
            self.checkpoints.truncate(index + 1);
            let mut next = self.checkpoints[index].clone();
            if let Some(spans) = next.line(text, set, theme) {
                self.checkpoints.push(next);
                return spans;
            }
            self.checkpoints.push(self.checkpoints[index].clone());
        }
        #[cfg(not(feature = "syntax-highlighting"))]
        let _ = index;
        CodeLine::single(code_span(text))
    }
}

fn code_span(text: &str) -> Span {
    Span::new(
        text,
        SpanStyle {
            monospace: true,
            ..SpanStyle::default()
        },
    )
}

#[cfg(feature = "syntax-highlighting")]
fn bundled() -> Arc<SyntaxSet> {
    static SET: OnceLock<Arc<SyntaxSet>> = OnceLock::new();
    Arc::clone(SET.get_or_init(|| Arc::new(two_face::syntax::extra_newlines())))
}

#[cfg(all(test, feature = "syntax-highlighting"))]
thread_local! {
    /// Counts physical lines submitted to the parser on this thread.
    pub(crate) static HIGHLIGHTED_LINES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What the parser knows before a line, which decides how it reads the line.
#[cfg(feature = "syntax-highlighting")]
#[derive(Clone, PartialEq)]
struct Checkpoint {
    parser: ParseState,
    scopes: ScopeStack,
}

#[cfg(feature = "syntax-highlighting")]
impl Checkpoint {
    /// Reads `text` as the next line and hands `piece` its parts with the
    /// scopes that the grammar gives them. An empty line is one empty part.
    fn read(
        &mut self,
        text: &str,
        set: &SyntaxSet,
        mut piece: impl FnMut(Range<usize>, &[Scope]),
    ) -> Option<()> {
        let mut physical = String::with_capacity(text.len() + 1);
        physical.push_str(text);
        physical.push('\n');
        #[cfg(test)]
        HIGHLIGHTED_LINES.with(|count| count.set(count.get() + 1));
        let changes = self.parser.parse_line(&physical, set).ok()?;
        let mut start = 0;
        for (offset, op) in changes {
            let end = offset.min(text.len());
            if !physical.is_char_boundary(offset) || end < start {
                return None;
            }
            if end != start {
                piece(start..end, self.scopes.as_slice());
                start = end;
            }
            self.scopes.apply(&op).ok()?;
        }
        if start < text.len() || text.is_empty() {
            piece(start..text.len(), self.scopes.as_slice());
        }
        Some(())
    }

    fn line(&mut self, text: &str, set: &SyntaxSet, theme: &CodeTheme) -> Option<CodeLine> {
        let mut spans = Vec::<Span>::new();
        let mut upright = Vec::new();
        self.read(text, set, |range, scopes| {
            let style = theme.resolve(scopes);
            add_span(&mut spans, &mut upright, &text[range], style);
        })?;
        Some(CodeLine {
            spans: spans.into(),
            upright: (!upright.is_empty()).then(|| upright.into()),
        })
    }

    /// Returns the colors of the next line, or `None` when it cannot be read.
    fn colors(&mut self, text: &str, set: &SyntaxSet, theme: &CodeTheme) -> Option<Colors> {
        let mut colors = Colors::new();
        self.read(text, set, |range, scopes| {
            let Some(color) = theme.resolve(scopes).color else {
                return;
            };
            match colors.last_mut() {
                Some((last, same)) if last.end == range.start && *same == color => {
                    last.end = range.end;
                }
                _ => colors.push((range, color)),
            }
        })?;
        Some(colors)
    }
}

/// The colored byte ranges of one line.
#[cfg(feature = "syntax-highlighting")]
type Colors = Vec<(Range<usize>, ColorValue)>;

/// The colors of a text that is edited, line by line.
///
/// A line is read when its colors are asked for. After an edit, the lines
/// below it keep their colors from the first one on that the parser reaches
/// in the state it was in before.
#[cfg(feature = "syntax-highlighting")]
pub(crate) struct LineColors {
    set: Arc<SyntaxSet>,
    theme: Arc<CodeTheme>,
    start: Rc<Checkpoint>,
    /// One entry per line, which is empty until the line is read.
    lines: Vec<Option<ColoredLine>>,
    /// How many lines from the first on have the colors of the present text.
    current: usize,
}

#[cfg(feature = "syntax-highlighting")]
struct ColoredLine {
    before: Rc<Checkpoint>,
    after: Rc<Checkpoint>,
    colors: Colors,
}

#[cfg(feature = "syntax-highlighting")]
impl LineColors {
    /// Returns the colors of `language`, or `None` when no grammar is known
    /// for it.
    pub(crate) fn new(language: &str, syntaxes: &CodeSyntaxes) -> Option<LineColors> {
        let highlighter = Highlighter::new(Some(language), syntaxes);
        Some(LineColors {
            set: highlighter.set?,
            theme: highlighter.theme?,
            start: Rc::new(highlighter.checkpoints.into_iter().next()?),
            lines: Vec::new(),
            current: 0,
        })
    }

    /// Follows a text in which `inserted` lines stand in the place of the
    /// `removed` ones from `first` on.
    pub(crate) fn replace(&mut self, first: usize, removed: usize, inserted: usize) {
        let first = first.min(self.lines.len());
        let end = first.saturating_add(removed).min(self.lines.len());
        self.lines
            .splice(first..end, std::iter::repeat_with(|| None).take(inserted));
        self.current = self.current.min(first);
    }

    /// Returns the colors of the line `index`, whose text and that of the
    /// lines above it `text` returns.
    pub(crate) fn line(&mut self, index: usize, text: impl Fn(usize) -> String) -> &Colors {
        const NONE: &Colors = &Colors::new();
        let end = self.lines.len().min(index.saturating_add(1));
        while self.current < end {
            let above = self.current.checked_sub(1);
            let above = above.and_then(|above| self.lines[above].as_ref());
            let before = Rc::clone(above.map_or(&self.start, |line| &line.after));
            let line = &mut self.lines[self.current];
            let same = |old: &Rc<Checkpoint>| Rc::ptr_eq(old, &before) || *old == before;
            if !line.as_ref().is_some_and(|line| same(&line.before)) {
                let mut next = (*before).clone();
                let read = next.colors(&text(self.current), &self.set, &self.theme);
                let after = match &read {
                    Some(_) if next != *before => Rc::new(next),
                    _ => Rc::clone(&before),
                };
                *line = Some(ColoredLine {
                    before,
                    after,
                    colors: read.unwrap_or_default(),
                });
            }
            self.current += 1;
        }
        let line = self.lines.get(index).and_then(Option::as_ref);
        line.map_or(NONE, |line| &line.colors)
    }
}

#[cfg(feature = "syntax-highlighting")]
fn add_span(spans: &mut Vec<Span>, upright: &mut Vec<bool>, text: &str, style: CodeStyle) {
    let italic = style.italic.unwrap_or(false);
    let force_upright = style.italic == Some(false);
    if let Some(last) = spans.last_mut()
        && last.style.color == style.color
        && last.style.weight == style.weight
        && last.style.italic == italic
        && upright.last().copied().unwrap_or(false) == force_upright
    {
        last.text.push_str(text);
    } else {
        if force_upright || !upright.is_empty() {
            upright.resize(spans.len(), false);
            upright.push(force_upright);
        }
        spans.push(Span::new(
            text,
            SpanStyle {
                monospace: true,
                color: style.color,
                weight: style.weight,
                italic,
                ..SpanStyle::default()
            },
        ));
    }
}

#[cfg(test)]
#[path = "highlight_tests.rs"]
mod tests;
