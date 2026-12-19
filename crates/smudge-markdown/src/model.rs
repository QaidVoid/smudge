//! What a block of markdown renders as, parsed with the link reference
//! definitions of the whole document.

use std::cell::RefCell;
use std::fmt;
use std::iter::Peekable;
use std::ops::Range;
use std::rc::Rc;

use pulldown_cmark::{
    Alignment, BrokenLink, CodeBlockKind, CowStr, Event, HeadingLevel, LinkType, Options, Parser,
    Tag, TagEnd,
};

use smudge_text::{Span, SpanStyle};

#[cfg(feature = "syntax-highlighting")]
use crate::code_view::view_spans;
#[cfg(feature = "syntax-highlighting")]
use crate::highlight::Highlighter;
use crate::highlight::{CodeLine, CodeSyntaxes};

/// The parser extensions every parse uses, the splitter's included, so a
/// block parses the same wherever it is read.
///
/// Math is left out, since it is a choice of each view. It changes how the
/// text inside a paragraph or a table cell reads and never where a block
/// starts or ends, so the splitter cuts alike with it or without it.
pub(crate) fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
}

/// The extensions of a parse with math or without.
fn options_with(math: bool) -> Options {
    if math {
        options() | Options::ENABLE_MATH
    } else {
        options()
    }
}

/// Whether TeX math is set inline, in the line of the text around it, or on
/// its own line as a display.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MathStyle {
    /// Math written between single dollar signs, `$x^2$`, set in the line.
    Inline,
    /// Math written between double dollar signs, `$$x^2$$`, set as a
    /// display: on its own, centered in the text column, when it is all its
    /// paragraph holds.
    Display,
}

/// Shared appendable code text with constant-time access to line boundaries.
///
/// Whole-block rendering of a 2,000-line CPU stream measured 9.916 ms per
/// end frame versus 0.741 ms near its start. Sharing the bytes and indexing
/// line starts avoids copying the block for each append. Layout and other
/// work over existing lines remain separate frame costs.
#[derive(Clone, Default)]
pub(crate) struct CodeText(Rc<RefCell<CodeStorage>>);

/// Code bytes and the starts of actual lines, without a trailing sentinel.
#[derive(Default)]
struct CodeStorage {
    text: String,
    starts: Vec<usize>,
    #[cfg(feature = "syntax-highlighting")]
    highlights: Option<CodeHighlights>,
}

#[cfg(feature = "syntax-highlighting")]
struct CodeHighlights {
    language: String,
    syntaxes: CodeSyntaxes,
    engine: Highlighter,
    lines: Vec<CodeLine>,
}

impl fmt::Debug for CodeText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("CodeText")
            .field(&self.0.borrow().text)
            .finish()
    }
}

impl PartialEq for CodeText {
    fn eq(&self, other: &Self) -> bool {
        self.shares(other) || self.0.borrow().text == other.0.borrow().text
    }
}

impl Eq for CodeText {}

fn line_slice<'a>(text: &'a str, starts: &[usize], index: usize) -> Option<&'a str> {
    let start = *starts.get(index)?;
    let end = starts.get(index + 1).copied().unwrap_or(text.len());
    let line = &text[start..end];
    Some(line.strip_suffix('\n').unwrap_or(line))
}

impl CodeText {
    /// The number of lines, including actual blank lines.
    pub(crate) fn lines_len(&self) -> usize {
        self.0.borrow().starts.len()
    }

    /// One line without its terminating line feed.
    pub(crate) fn line(&self, index: usize) -> Option<String> {
        #[cfg(test)]
        LINE_READS.set(LINE_READS.get() + 1);
        let storage = self.0.borrow();
        line_slice(&storage.text, &storage.starts, index).map(str::to_owned)
    }

    /// Code spans inherit the line's font family. Reuse highlighted spans
    /// even when a block returns to the viewport.
    pub(crate) fn spans(
        &self,
        index: usize,
        language: Option<&str>,
        syntaxes: &CodeSyntaxes,
    ) -> CodeLine {
        #[cfg(feature = "syntax-highlighting")]
        if let Some(language) = language {
            let mut storage = self.0.borrow_mut();
            let CodeStorage {
                text,
                starts,
                highlights,
            } = &mut *storage;
            if highlights
                .as_ref()
                .is_none_or(|cache| cache.language != language || !cache.syntaxes.same(syntaxes))
            {
                *highlights = Some(CodeHighlights {
                    language: language.to_owned(),
                    syntaxes: syntaxes.clone(),
                    engine: Highlighter::new(Some(language), syntaxes),
                    lines: Vec::new(),
                });
            }
            if let Some(cache) = highlights {
                while cache.lines.len() <= index {
                    let at = cache.lines.len();
                    let Some(line) = line_slice(text, starts, at) else {
                        return CodeLine::default();
                    };
                    #[cfg(test)]
                    LINE_READS.set(LINE_READS.get() + 1);
                    cache.lines.push(view_spans(cache.engine.line(at, line)));
                }
                return cache.lines[index].clone();
            }
        }
        #[cfg(not(feature = "syntax-highlighting"))]
        let _ = (language, syntaxes);
        CodeLine::single(Span::new(
            self.line(index).unwrap_or_default(),
            SpanStyle::default(),
        ))
    }

    /// Whether `other` is this same text rather than an equal copy, so
    /// every line it had before is unchanged but the last.
    pub(crate) fn shares(&self, other: &CodeText) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// A copy of the full code text, including line endings.
    pub(crate) fn text(&self) -> String {
        self.0.borrow().text.clone()
    }

    /// Appends bytes while retaining every existing line's index.
    pub(crate) fn append(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut storage = self.0.borrow_mut();
        let offset = storage.text.len();
        if storage.text.is_empty() || storage.text.ends_with('\n') {
            storage.starts.push(offset);
        } else {
            #[cfg(feature = "syntax-highlighting")]
            {
                let index = storage.starts.len().saturating_sub(1);
                if let Some(cache) = &mut storage.highlights {
                    cache.lines.truncate(index);
                }
            }
        }
        storage.starts.extend(
            text.match_indices('\n')
                .filter_map(|(at, _)| (at + 1 < text.len()).then_some(offset + at + 1)),
        );
        storage.text.push_str(text);
    }
}

#[cfg(test)]
thread_local! {
    /// How many times [`CodeText::line`] has read a line on this thread.
    pub(crate) static LINE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl From<String> for CodeText {
    fn from(text: String) -> Self {
        let code = Self::default();
        code.append(&text);
        code
    }
}

impl From<&str> for CodeText {
    fn from(text: &str) -> Self {
        Self::from(text.to_owned())
    }
}

/// One run of inline text in one style.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Inline {
    /// The text the run shows.
    pub(crate) text: String,
    /// Whether the run is strong.
    pub(crate) strong: bool,
    /// Whether the run is emphasized.
    pub(crate) emphasis: bool,
    /// Whether the run is struck through.
    pub(crate) strikethrough: bool,
    /// Whether the run is inline code.
    pub(crate) code: bool,
    /// The destination of the link the run belongs to, if any.
    pub(crate) link: Option<String>,
    /// Which link of its block the run belongs to, counted from 1, or 0
    /// outside a link, which tells the runs of one link that its styles
    /// divide from the runs of a neighbouring link to the same place.
    pub(crate) link_number: u32,
    /// The destination of the image whose description the run is part of,
    /// if any.
    pub(crate) image: Option<String>,
    /// Which image of its block the run describes, counted from 1, or 0
    /// outside an image, which tells two neighbouring images apart.
    pub(crate) image_number: u32,
    /// The label of the footnote the run refers to, as written, when the
    /// run is a footnote reference, whose text is then its source.
    pub(crate) footnote: Option<String>,
    /// The style and the TeX of the math the run is, whose text is then
    /// its source with its delimiters.
    pub(crate) math: Option<(MathStyle, String)>,
}

impl Inline {
    /// Whether `self` and `other` share every style, so their text can
    /// form one run.
    fn same_style(&self, other: &Inline) -> bool {
        self.strong == other.strong
            && self.emphasis == other.emphasis
            && self.strikethrough == other.strikethrough
            && self.code == other.code
            && self.link == other.link
            && self.link_number == other.link_number
            && self.image == other.image
            && self.image_number == other.image_number
            && self.footnote.is_none()
            && other.footnote.is_none()
            && self.math.is_none()
            && other.math.is_none()
    }
}

/// A list item with optional task state and its block content.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ListItem {
    /// Whether the task is checked, or `None` for an ordinary list item.
    pub(crate) task: Option<bool>,
    /// The blocks the item holds, including any nested lists.
    pub(crate) blocks: Vec<Node>,
}

/// One block-level element.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Node {
    /// A heading of the given level, from 1 to 6.
    Heading {
        /// Where the heading starts in the source.
        at: usize,
        /// The heading's level.
        level: u8,
        /// The heading's text.
        text: Vec<Inline>,
    },
    /// A paragraph.
    Paragraph {
        /// Where the paragraph starts in the source.
        at: usize,
        /// The paragraph's text.
        text: Vec<Inline>,
        /// Destination when the paragraph contains only an image.
        image: Option<String>,
    },
    /// The text of a tight list item, which no paragraph wraps.
    Text {
        /// Where the text starts in the source.
        at: usize,
        /// The text.
        text: Vec<Inline>,
        /// Destination when the item text contains only an image.
        image: Option<String>,
    },
    /// A list, numbered from `start` when it is ordered.
    List {
        /// Where the list starts in the source.
        at: usize,
        /// The first number of an ordered list, or `None` for a bullet list.
        start: Option<u64>,
        /// Each item and its optional task state.
        items: Vec<ListItem>,
    },
    /// A block quote.
    Quote {
        /// Where the quote starts in the source.
        at: usize,
        /// The blocks the quote holds.
        children: Vec<Node>,
    },
    /// A fenced or indented code block.
    Code {
        /// Where the block starts in the source.
        at: usize,
        /// The block's text.
        text: CodeText,
        /// The first word of a fenced block's info string, which names the
        /// block's language, or `None` when the fence names none or the
        /// block is indented.
        language: Option<String>,
    },
    /// An HTML block, shown as its source.
    Html {
        /// Where the block starts in the source.
        at: usize,
        /// The block's source.
        text: String,
    },
    /// A thematic break.
    Rule,
    /// A footnote definition, which shows at the end of the document
    /// rather than where it is written.
    Footnote {
        /// Where the definition starts in the source.
        at: usize,
        /// The label the definition defines, as written.
        label: String,
        /// The blocks the definition holds.
        children: Vec<Node>,
    },
    /// A table.
    Table {
        /// Where the table starts in the source.
        at: usize,
        /// The alignment of each column.
        alignments: Vec<Alignment>,
        /// The cells of the header row.
        head: Vec<Vec<Inline>>,
        /// The cells of each body row.
        rows: Vec<Vec<Vec<Inline>>>,
    },
}

/// A link reference definition, written back as markdown that parses to
/// the same label, destination and title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Definition {
    /// The label, as the parser keys it.
    label: String,
    /// The definition's line, ending in a line feed.
    line: String,
}

impl Definition {
    /// The parser-normalized label, before Unicode case folding.
    pub(crate) fn label(&self) -> &str {
        &self.label
    }

    /// Extends a reusable prefix with this definition's canonical source.
    pub(crate) fn extend_prefix(&self, prefix: &mut String) {
        prefix.push_str(&self.line);
    }
}

/// A parsed block: what it renders as, the link reference definitions it
/// holds, and the labels it looked up.
#[derive(Debug, Default)]
pub(crate) struct Parsed {
    /// The block's elements.
    pub(crate) nodes: Vec<Node>,
    /// The definitions the block holds, in order.
    pub(crate) definitions: Vec<Definition>,
    /// Every label the parse looked a definition up for, found or not, with
    /// whitespace normalized by the parser for both IDs and broken links.
    /// A definition of another label cannot change
    /// the block, short of the parser's limit on how much text references
    /// expand to, which grows with the text a parse reads.
    pub(crate) labels: Vec<String>,
}

/// Parses `block` against the definitions of the blocks `before` it and
/// `after` it, so its references resolve as they do in the whole
/// document, where the first definition of a label wins.
///
/// A block that looks no label up parses alone, since no definition can
/// change it. Otherwise every definition goes ahead of the block, a blank
/// line apart, since text after the block could join what it leaves
/// open, such as a fence in a list item. A later block's definition is
/// left out when the block or an earlier one defines its label already.
pub(crate) fn parse(
    block: &str,
    base: usize,
    before: &[Definition],
    after: &[Definition],
) -> Parsed {
    let prefix: String = before
        .iter()
        .map(|definition| definition.line.as_str())
        .collect();
    parse_with(block, base, &prefix, after, false)
}

/// Parses with an already assembled prefix of preceding definitions,
/// without math.
#[cfg(test)]
pub(crate) fn parse_prefixed(
    block: &str,
    base: usize,
    before: &str,
    after: &[Definition],
) -> Parsed {
    parse_with(block, base, before, after, false)
}

/// Parses with an already assembled prefix of preceding definitions, with
/// math when `math` is set.
///
/// The parser makes `[^label]` a footnote reference only when the text it
/// reads defines the label. A block's references must not depend on where
/// their definitions are, since a definition can sit in another block or
/// arrive later, so every label the block may refer to gets a stand-in
/// definition ahead of it. Each reference then reads as one, and the
/// document decides whether it shows as a link or as its source. The
/// stand-ins end before a line that closes them, so indented text that
/// opens the block cannot continue one.
pub(crate) fn parse_with(
    block: &str,
    base: usize,
    before: &str,
    after: &[Definition],
    math: bool,
) -> Parsed {
    let stand_ins = footnote_stand_ins(block);
    if stand_ins.is_empty() {
        let alone = parse_from(block, 0, base, math);
        if alone.labels.is_empty() || (before.is_empty() && after.is_empty()) {
            return alone;
        }
    }
    let mut prefix = before.to_owned();
    if !after.is_empty() {
        let mut probe = prefix.clone();
        if !probe.is_empty() {
            probe.push('\n');
        }
        probe.push_str(block);
        let defined = Parser::new_ext(&probe, options());
        let defined = defined.reference_definitions();
        for definition in after {
            if defined.get(&definition.label).is_none() {
                prefix.push_str(&definition.line);
            }
        }
    }
    prefix.push_str(&stand_ins);
    let mut text = prefix;
    if !text.is_empty() {
        text.push('\n');
    }
    let from = text.len();
    text.push_str(block);
    parse_from(&text, from, base, math)
}

/// A stand-in definition of every label `block` may refer to as a footnote,
/// each followed by a blank line, and a comment that closes the last, or
/// nothing when the block holds no `[^`.
///
/// A label runs from `[^` to the first `]` no backslash escapes, holds no
/// bracket and no line break, as the parser reads one, whatever its
/// length. The scan finds more than the parser does, in code spans or
/// labels past the parser's limit on characters outside ASCII for two,
/// which costs a stand-in that nothing reads.
fn footnote_stand_ins(block: &str) -> String {
    let mut out = String::new();
    let mut labels: Vec<&str> = Vec::new();
    let mut rest = block;
    while let Some(open) = rest.find("[^") {
        rest = &rest[open + 2..];
        let mut escaped = false;
        let mut end = None;
        for (at, ch) in rest.char_indices() {
            match ch {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                ']' => {
                    end = Some(at);
                    break;
                }
                '[' | '\n' => break,
                _ => {}
            }
        }
        let Some(end) = end else {
            continue;
        };
        let label = &rest[..end];
        if !label.trim().is_empty() && !labels.contains(&label) {
            labels.push(label);
            out.push_str("[^");
            out.push_str(label);
            out.push_str("]: x\n\n");
        }
    }
    if !out.is_empty() {
        out.push_str("<!-- -->\n");
    }
    out
}

/// Parses `text`, of which the block is the part from `from` on, and the
/// part before it only definitions. The block starts at `base` in the
/// source, which places its nodes there.
fn parse_from(text: &str, from: usize, base: usize, math: bool) -> Parsed {
    let missed = RefCell::new(Vec::new());
    let note_miss = |link: BrokenLink<'_>| -> Option<(CowStr<'_>, CowStr<'_>)> {
        missed.borrow_mut().push(link.reference.to_string());
        None
    };
    let parser = Parser::new_with_broken_link_callback(text, options_with(math), Some(note_miss));
    let mut own: Vec<(usize, Definition)> = parser
        .reference_definitions()
        .iter()
        .filter(|(_, definition)| definition.span.start >= from)
        .map(|(label, definition)| {
            let title = definition.title.as_deref();
            (
                definition.span.start,
                Definition {
                    label: String::from(label),
                    line: definition_line(label, &definition.dest, title),
                },
            )
        })
        .collect();
    own.sort_by_key(|(start, _)| *start);
    let mut labels = Vec::new();
    let events =
        parser
            .into_offset_iter()
            .filter(|(_, range)| range.start >= from)
            .inspect(|(event, _)| {
                if let Event::Start(
                    Tag::Link { link_type, id, .. } | Tag::Image { link_type, id, .. },
                ) = event
                    && matches!(
                        link_type,
                        LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut
                    )
                {
                    labels.push(id.to_string());
                }
            });
    let nodes = nodes_of(events, from, base);
    labels.extend(missed.into_inner());
    Parsed {
        nodes,
        definitions: own.into_iter().map(|(_, definition)| definition).collect(),
        labels,
    }
}

/// The structure the parse of a whole document gives, which the blocks of
/// a document must add up to.
pub(crate) fn document(text: &str) -> Vec<Node> {
    parse(text, 0, &[], &[]).nodes
}

/// The structure the parse of a whole document with math gives.
#[allow(
    dead_code,
    reason = "the fuzz target, which reads this module by path, calls it"
)]
pub(crate) fn document_with_math(text: &str) -> Vec<Node> {
    parse_with(text, 0, "", &[], true).nodes
}

/// Where a reference sits: the start of the leaf that holds it, and the
/// row and the column of the table cell, when a cell holds it.
pub(crate) type Place = (usize, Option<(u32, u32)>);

/// The footnote references and definitions of a block, in reading order.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Notes {
    /// References in source order, including those inside definitions.
    pub(crate) references: Vec<NoteReference>,
    /// The label of each definition and the path of its node.
    pub(crate) definitions: Vec<(String, Vec<u32>)>,
}

/// A reference and the definition body that must show for it to be visible.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NoteReference {
    /// The label as written.
    pub(crate) label: String,
    /// The selectable leaf containing the reference.
    pub(crate) place: Place,
    /// The index in this block's definitions, or none for ordinary text.
    pub(crate) owner: Option<usize>,
}

#[cfg(test)]
thread_local! {
    /// Number of note metadata walks on this test thread.
    pub(crate) static NOTE_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Notes {
    /// The footnote references and definitions of `nodes`.
    pub(crate) fn of(nodes: &[Node]) -> Notes {
        #[cfg(test)]
        NOTE_WALKS.set(NOTE_WALKS.get() + 1);
        let mut notes = Notes::default();
        notes.collect(nodes, &mut Vec::new(), None);
        notes
    }

    /// Adds the references and definitions of `nodes`, whose container is
    /// at `path`.
    fn collect(&mut self, nodes: &[Node], path: &mut Vec<u32>, owner: Option<usize>) {
        for (index, node) in nodes.iter().enumerate() {
            path.push(index as u32);
            match node {
                Node::Heading { at, text, .. }
                | Node::Paragraph { at, text, .. }
                | Node::Text { at, text, .. } => self.refer(text, (*at, None), owner),
                Node::List { items, .. } => {
                    for (item, children) in items.iter().enumerate() {
                        path.push(item as u32);
                        self.collect(&children.blocks, path, owner);
                        path.pop();
                    }
                }
                Node::Quote { children, .. } => self.collect(children, path, owner),
                Node::Footnote {
                    label, children, ..
                } => {
                    self.definitions.push((label.clone(), path.clone()));
                    self.collect(children, path, Some(self.definitions.len() - 1));
                }
                Node::Table { at, head, rows, .. } => {
                    for (row, cells) in std::iter::once(head).chain(rows).enumerate() {
                        for (column, cell) in cells.iter().enumerate() {
                            self.refer(cell, (*at, Some((row as u32, column as u32))), owner);
                        }
                    }
                }
                Node::Code { .. } | Node::Html { .. } | Node::Rule => {}
            }
            path.pop();
        }
    }

    /// Adds the references among `runs`, which sit at `place`.
    fn refer(&mut self, runs: &[Inline], place: Place, owner: Option<usize>) {
        for run in runs {
            if let Some(label) = &run.footnote {
                self.references.push(NoteReference {
                    label: label.clone(),
                    place,
                    owner,
                });
            }
        }
    }
}

/// A definition line that parses back to `label`, `dest` and `title`.
/// Every ASCII punctuation character of the destination and the title is
/// escaped, so none of them reads as markup or as an entity.
///
/// The label stays as it is, since labels match on their raw text. One
/// that ends in an odd run of backslashes would escape its closing
/// bracket, so a space, which matching trims, keeps them apart. An even
/// run escapes itself and gets no space, which a label of the longest
/// length could not take.
///
/// A label that starts with a caret and holds more would read as a
/// footnote definition, which a link definition's label avoids only by
/// breaking a line. A line break before the closing bracket, which
/// matching trims too, keeps it a link definition.
fn definition_line(label: &str, dest: &str, title: Option<&str>) -> String {
    let trailing = label.len() - label.trim_end_matches('\\').len();
    let gap = if label.len() > 1 && label.starts_with('^') {
        "\n"
    } else if trailing % 2 == 1 {
        " "
    } else {
        ""
    };
    let mut line = format!("[{label}{gap}]: <{}>", escaped(dest));
    if let Some(title) = title {
        line.push_str(" \"");
        line.push_str(&escaped(title));
        line.push('"');
    }
    line.push('\n');
    line
}

/// `text` with a backslash before every ASCII punctuation character.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            // A destination holds no line break, and a title no blank
            // line, so the breaks an entity decoded to go back as entities.
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            ch => {
                if ch.is_ascii_punctuation() {
                    out.push('\\');
                }
                out.push(ch);
            }
        }
    }
    out
}

/// The elements `events` describe.
fn nodes_of<'a>(
    events: impl Iterator<Item = (Event<'a>, Range<usize>)>,
    from: usize,
    base: usize,
) -> Vec<Node> {
    Reader {
        events: events.peekable(),
        depth: 0,
        from,
        base,
        start: 0,
        item: None,
        task: None,
    }
    .blocks()
}

/// How deep lists and quotes nest in the model. The contents of a
/// container deeper than this join the container around it, so reading,
/// showing and dropping a document recurse a bounded number of times.
const MAX_DEPTH: usize = 32;

/// Whether `tag` opens a block that holds other blocks.
fn is_container(tag: &Tag<'_>) -> bool {
    is_block(tag)
        && !matches!(
            tag,
            Tag::Paragraph
                | Tag::Heading { .. }
                | Tag::CodeBlock(_)
                | Tag::HtmlBlock
                | Tag::Table(_)
        )
}

/// Whether `tag` opens a block-level element rather than inline markup.
fn is_block(tag: &Tag<'_>) -> bool {
    !matches!(
        tag,
        Tag::Emphasis
            | Tag::Strong
            | Tag::Strikethrough
            | Tag::Superscript
            | Tag::Subscript
            | Tag::Link { .. }
            | Tag::Image { .. }
    )
}

/// Builds elements from a stream of parser events.
struct Reader<'a, I: Iterator<Item = (Event<'a>, Range<usize>)>> {
    /// The events left to read, each with its range in the parsed text.
    events: Peekable<I>,
    /// How many containers enclose the elements being read.
    depth: usize,
    /// Where the block starts in the parsed text.
    from: usize,
    /// Where the block starts in the source.
    base: usize,
    /// Where the event read last starts in the parsed text.
    start: usize,
    /// Where the list item being read starts in the source, until its first
    /// leaf takes it as its own start. A tight item's text starts at its
    /// first inline and a loose item's paragraph before it, so the item's
    /// start keeps the leaf's identity when the list turns loose.
    item: Option<usize>,
    /// The current retained item's task state, or `None` outside an item.
    task: Option<Option<bool>>,
}

impl<'a, I: Iterator<Item = (Event<'a>, Range<usize>)>> Reader<'a, I> {
    /// Takes the next event, noting where it starts.
    fn next(&mut self) -> Option<Event<'a>> {
        let (event, range) = self.events.next()?;
        self.start = range.start;
        Some(event)
    }

    /// The next event, left to read.
    fn peek(&mut self) -> Option<&Event<'a>> {
        self.events.peek().map(|(event, _)| event)
    }

    /// The start a leaf found at `at` takes: that of the list item it is
    /// the first leaf of, if it is one.
    fn anchor(&mut self, at: usize) -> usize {
        self.item.take().unwrap_or(at)
    }

    /// Where the event read last starts in the source.
    fn last(&self) -> usize {
        self.base + self.start.saturating_sub(self.from)
    }

    /// Where the next event, or else the event read last, starts in the
    /// source.
    fn here(&mut self) -> usize {
        let start = self
            .events
            .peek()
            .map_or(self.start, |(_, range)| range.start);
        self.base + start.saturating_sub(self.from)
    }

    /// Reads elements up to the end of the container they sit in, which it
    /// consumes, or to the end of the events.
    fn blocks(&mut self) -> Vec<Node> {
        let mut nodes = Vec::new();
        while let Some(event) = self.peek() {
            match event {
                Event::End(_) => {
                    self.next();
                    break;
                }
                Event::Rule => {
                    self.next();
                    nodes.push(Node::Rule);
                }
                Event::Start(tag) if is_block(tag) => {
                    let at = self.here();
                    let Some(Event::Start(tag)) = self.next() else {
                        break;
                    };
                    if is_container(&tag) && self.depth >= MAX_DEPTH {
                        self.flatten(&mut nodes);
                    } else {
                        self.depth += 1;
                        nodes.push(self.block(tag, at));
                        self.depth -= 1;
                    }
                }
                _ => {
                    let at = self.here();
                    let at = self.anchor(at);
                    let (text, image) = self.inlines(false);
                    nodes.push(Node::Text { at, text, image });
                }
            }
        }
        nodes
    }

    /// Reads the contents of a container whose start was just read onto
    /// `nodes`, up to and including its end, with every container inside
    /// it read the same way, so nothing nests further.
    fn flatten(&mut self, nodes: &mut Vec<Node>) {
        let task = self.task.take();
        let mut open = 1usize;
        while open > 0 {
            let Some(event) = self.peek() else {
                break;
            };
            match event {
                Event::End(end) => {
                    // An item that ends with no leaf leaves its start to no
                    // one, as the list reader does.
                    if matches!(end, TagEnd::Item) {
                        self.item = None;
                    }
                    self.next();
                    open -= 1;
                }
                Event::Rule => {
                    self.next();
                    nodes.push(Node::Rule);
                }
                Event::Start(tag) if is_container(tag) => {
                    let item = matches!(tag, Tag::Item);
                    self.next();
                    if item {
                        self.item = Some(self.last());
                    }
                    open += 1;
                }
                Event::Start(tag) if is_block(tag) => {
                    let at = self.here();
                    let Some(Event::Start(tag)) = self.next() else {
                        break;
                    };
                    nodes.push(self.block(tag, at));
                }
                _ => {
                    let at = self.here();
                    let at = self.anchor(at);
                    let (text, image) = self.inlines(false);
                    nodes.push(Node::Text { at, text, image });
                }
            }
        }
        self.task = task;
    }

    /// Reads the element `tag` opened at `at` in the source, up to and
    /// including its end.
    fn block(&mut self, tag: Tag<'a>, at: usize) -> Node {
        match tag {
            Tag::Paragraph => {
                let at = self.anchor(at);
                let (text, image) = self.inlines(true);
                Node::Paragraph { at, text, image }
            }
            Tag::Heading { level, .. } => Node::Heading {
                at: self.anchor(at),
                level: heading_level(level),
                text: self.inlines(true).0,
            },
            Tag::CodeBlock(kind) => Node::Code {
                at: self.anchor(at),
                text: self.raw().into(),
                language: match kind {
                    CodeBlockKind::Fenced(info) => info.split_whitespace().next().map(String::from),
                    CodeBlockKind::Indented => None,
                },
            },
            Tag::HtmlBlock => Node::Html {
                at: self.anchor(at),
                text: self.raw(),
            },
            Tag::List(start) => {
                let mut items = Vec::new();
                while let Some(event) = self.next() {
                    match event {
                        Event::Start(Tag::Item) => {
                            self.item = Some(self.last());
                            let parent_task = self.task.replace(None);
                            let blocks = self.blocks();
                            let task = self.task.take().flatten();
                            items.push(ListItem { task, blocks });
                            self.task = parent_task;
                            self.item = None;
                        }
                        Event::End(_) => break,
                        _ => {}
                    }
                }
                Node::List { at, start, items }
            }
            Tag::Table(alignments) => {
                let mut head = Vec::new();
                let mut rows = Vec::new();
                while let Some(event) = self.next() {
                    match event {
                        Event::Start(Tag::TableHead) => head = self.cells(),
                        Event::Start(Tag::TableRow) => rows.push(self.cells()),
                        Event::End(_) => break,
                        _ => {}
                    }
                }
                Node::Table {
                    at: self.anchor(at),
                    alignments,
                    head,
                    rows,
                }
            }
            Tag::FootnoteDefinition(label) => Node::Footnote {
                at: self.anchor(at),
                label: label.into_string(),
                children: self.blocks(),
            },
            // Block quotes, and the containers the options leave off,
            // hold blocks.
            _ => Node::Quote {
                at,
                children: self.blocks(),
            },
        }
    }

    /// Reads the cells of a table row, up to and including the row's end.
    fn cells(&mut self) -> Vec<Vec<Inline>> {
        let mut cells = Vec::new();
        while let Some(event) = self.next() {
            match event {
                Event::Start(Tag::TableCell) => cells.push(self.inlines(true).0),
                Event::End(_) => break,
                _ => {}
            }
        }
        cells
    }

    /// Reads the text of a code or HTML block, up to and including its end.
    fn raw(&mut self) -> String {
        let mut text = String::new();
        while let Some(event) = self.next() {
            match event {
                Event::Text(part) | Event::Html(part) => text.push_str(&part),
                Event::End(_) => break,
                _ => {}
            }
        }
        text
    }

    /// Reads inline content. With `to_end`, it reads up to and including
    /// the end of the element it belongs to. Without, it stops before the
    /// next block-level event, as the text of a tight list item does.
    fn inlines(&mut self, to_end: bool) -> (Vec<Inline>, Option<String>) {
        let mut runs: Vec<Inline> = Vec::new();
        let mut open: Vec<Tag<'a>> = Vec::new();
        let mut links = 0u32;
        let mut images = 0u32;
        let mut image = None;
        let mut standalone = true;
        while let Some(event) = self.peek() {
            match event {
                Event::Start(tag) if is_block(tag) => break,
                Event::Rule => break,
                Event::End(_) if open.is_empty() => {
                    if to_end {
                        self.next();
                    }
                    break;
                }
                _ => {}
            }
            let Some(event) = self.next() else {
                break;
            };
            let (text, code) = match event {
                Event::Start(tag) => {
                    if standalone && open.is_empty() {
                        match &tag {
                            Tag::Image { dest_url, .. } if image.is_none() => {
                                image = Some(dest_url.to_string());
                            }
                            _ => standalone = false,
                        }
                    }
                    if matches!(tag, Tag::Link { .. }) {
                        links += 1;
                    }
                    if matches!(tag, Tag::Image { .. }) {
                        images += 1;
                    }
                    open.push(tag);
                    continue;
                }
                Event::End(_) => {
                    if let Some(Tag::Image { .. }) = open.last()
                        && runs.last().is_none_or(|run| run.image_number != images)
                    {
                        runs.push(styled_run(&open, String::new(), false, (links, images)));
                    }
                    open.pop();
                    continue;
                }
                Event::Rule => continue,
                Event::FootnoteReference(label) => {
                    if open.is_empty() {
                        standalone = false;
                    }
                    let mut run = styled_run(&open, format!("[^{label}]"), false, (links, images));
                    run.footnote = Some(label.into_string());
                    runs.push(run);
                    continue;
                }
                Event::InlineMath(tex) => {
                    if open.is_empty() {
                        standalone = false;
                    }
                    runs.push(math_run(&open, MathStyle::Inline, tex, (links, images)));
                    continue;
                }
                Event::DisplayMath(tex) => {
                    if open.is_empty() {
                        standalone = false;
                    }
                    runs.push(math_run(&open, MathStyle::Display, tex, (links, images)));
                    continue;
                }
                Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                    (text.into_string(), false)
                }
                Event::Code(text) => (text.into_string(), true),
                Event::SoftBreak => (String::from(" "), false),
                Event::HardBreak => (String::from("\n"), false),
                Event::TaskListMarker(done) => {
                    if let Some(task) = &mut self.task {
                        *task = Some(done);
                    }
                    continue;
                }
            };
            if open.is_empty() && !text.trim().is_empty() {
                standalone = false;
            }
            push_run(&mut runs, &open, text, code, (links, images));
        }
        (runs, image.filter(|_| standalone))
    }
}

/// Appends `text` in the style the `open` inline elements give it to
/// `runs`, joining the last run when the styles match. The last argument
/// holds the links and the images begun so far, which number the ones `text`
/// sits in.
fn push_run(
    runs: &mut Vec<Inline>,
    open: &[Tag<'_>],
    text: String,
    code: bool,
    (links, images): (u32, u32),
) {
    if text.is_empty() {
        return;
    }
    let run = styled_run(open, text, code, (links, images));
    match runs.last_mut() {
        Some(last) if last.same_style(&run) => last.text.push_str(&run.text),
        _ => runs.push(run),
    }
}

/// A run of `text` in the style the `open` inline elements give it, in the
/// link and the image the counts of those begun so far number.
fn styled_run(open: &[Tag<'_>], text: String, code: bool, (links, images): (u32, u32)) -> Inline {
    let mut run = Inline {
        text,
        code,
        ..Inline::default()
    };
    for tag in open {
        match tag {
            Tag::Strong => run.strong = true,
            Tag::Emphasis => run.emphasis = true,
            Tag::Strikethrough => run.strikethrough = true,
            Tag::Link { dest_url, .. } => {
                run.link = Some(dest_url.to_string());
                run.link_number = links;
            }
            Tag::Image { dest_url, .. } => {
                run.image = Some(dest_url.to_string());
                run.image_number = images;
            }
            _ => {}
        }
    }
    run
}

/// A run of math in `style` whose TeX is `tex`, its text the source with
/// its delimiters, in the style the `open` inline elements give it.
fn math_run(open: &[Tag<'_>], style: MathStyle, tex: CowStr<'_>, numbers: (u32, u32)) -> Inline {
    let fence = match style {
        MathStyle::Inline => "$",
        MathStyle::Display => "$$",
    };
    let mut run = styled_run(open, format!("{fence}{tex}{fence}"), false, numbers);
    run.math = Some((style, tex.into_string()));
    run
}

/// A heading level as a number from 1 to 6.
fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
