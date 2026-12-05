//! A markdown source that grows, divided into blocks that each parse again
//! only while they are open or when the definitions they read change.

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use unicase::UniCase;

use crate::model::{self, Definition, Node, Notes, Place};
use crate::split::Splitter;

/// The source and the blocks it divides into.
#[derive(Debug)]
pub(crate) struct Document {
    /// Everything pushed so far.
    text: String,
    /// The block boundaries found so far.
    splitter: Splitter,
    /// Every block, closed ones first and the open one last.
    blocks: Vec<Block>,
    /// Definitions in source order, extended when blocks close.
    definitions: Vec<Definition>,
    /// Canonical definition source, with each block retaining its prefix boundary.
    prefix: String,
    /// Reader blocks by parser-normalized label and Unicode case folding.
    readers: HashMap<UniCase<String>, BTreeSet<usize>>,
    /// The opening character of an unindented, isolated open code fence.
    fence: Option<u8>,
    /// Document-level parses, excluding the splitter's boundary probes.
    #[cfg(test)]
    parses: usize,
    /// Whether blocks also parse with math, for a view that shows it.
    math: bool,
    /// The labels of the footnotes that have shown, by number from 1. A
    /// number, once given, stays its label's.
    numbered: Vec<UniCase<String>>,
    /// The footnotes that show, as the blocks last gave them.
    footnotes: Rc<Footnotes>,
    /// Whether the last push ended in a carriage return, whose line feed,
    /// if one comes, is part of the same line ending.
    after_return: bool,
}

/// One block of the source.
#[derive(Debug)]
pub(crate) struct Block {
    /// Where the block starts in the source, which names it for as long as
    /// the source keeps growing.
    pub(crate) start: usize,
    /// What the block renders as.
    pub(crate) nodes: Rc<[Node]>,
    /// What the block renders as with math, the same nodes as `nodes`
    /// when math changes nothing in it or the document parses no math.
    pub(crate) math_nodes: Rc<[Node]>,
    /// The footnote references and definitions of the block.
    notes: Notes,
    /// Whether the last parse changed `notes`.
    notes_changed: bool,
    /// The definitions the block holds.
    definitions: Vec<Definition>,
    /// The labels the block's last parse looked up, so only a definition
    /// of one of them can change it.
    labels: Vec<String>,
    /// The number of definitions preceding this block.
    definitions_start: usize,
    /// The number of definitions through this block.
    definitions_end: usize,
    /// The byte length of the definition prefix preceding this block.
    prefix_start: usize,
}

impl Block {
    /// A block at `start` that has not been parsed.
    fn new(start: usize) -> Block {
        Block {
            start,
            nodes: Rc::from([]),
            math_nodes: Rc::from([]),
            notes: Notes::default(),
            notes_changed: false,
            definitions: Vec::new(),
            labels: Vec::new(),
            definitions_start: 0,
            definitions_end: 0,
            prefix_start: 0,
        }
    }
}

/// What one push changed.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Changes {
    /// How many blocks the push opened.
    pub(crate) opened: usize,
    /// The index of every block whose nodes changed, in order, and the
    /// last block's when the push opened any.
    pub(crate) changed: Vec<usize>,
    /// The code block extended in place, when this push took the append path.
    pub(crate) code_append: Option<CodeAppend>,
}

/// The footnotes that show: each label that the document both refers to
/// and defines, with the number it took.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Footnotes {
    /// Each footnote that shows, by number.
    pub(crate) notes: Vec<Footnote>,
}

/// One footnote that shows.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Footnote {
    /// The footnote's number, counted from 1 in the order its label was
    /// first both referred to and defined.
    pub(crate) number: u32,
    /// The label as its first definition writes it.
    pub(crate) label: String,
    /// The start of the block that holds the first definition, and the
    /// path of the definition's node in it.
    pub(crate) definition: (usize, Rc<[u32]>),
    /// The start of the block that holds the first reference, and where
    /// the reference sits.
    pub(crate) reference: (usize, Place),
}

impl Footnotes {
    /// The number the footnote `label` shows as, or `None` when it does
    /// not show and its references show their source.
    pub(crate) fn number(&self, label: &str) -> Option<u32> {
        let key = UniCase::new(label);
        self.notes
            .iter()
            .find(|note| UniCase::new(note.label.as_str()) == key)
            .map(|note| note.number)
    }
}

/// The line range affected by an in-place append to the last code block.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CodeAppend {
    /// The changed block's index.
    pub(crate) block: usize,
    /// Its line count before the append.
    pub(crate) old_lines: usize,
    /// Its line count after the append.
    pub(crate) new_lines: usize,
}

impl Default for Document {
    fn default() -> Self {
        Document {
            text: String::new(),
            splitter: Splitter::default(),
            blocks: vec![Block::new(0)],
            definitions: Vec::new(),
            prefix: String::new(),
            readers: HashMap::new(),
            fence: None,
            #[cfg(test)]
            parses: 0,
            math: false,
            numbered: Vec::new(),
            footnotes: Rc::default(),
            after_return: false,
        }
    }
}

impl Document {
    /// The source so far, with every line ending a line feed.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// The blocks, closed ones first and the open one last.
    pub(crate) fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// Whether blocks also parse with math.
    pub(crate) fn math(&self) -> bool {
        self.math
    }

    /// The footnotes that show.
    pub(crate) fn footnotes(&self) -> &Rc<Footnotes> {
        &self.footnotes
    }

    /// Parses every block with math too from now on, and returns the index
    /// of each block whose math nodes changed.
    pub(crate) fn parse_math(&mut self) -> Vec<usize> {
        if std::mem::replace(&mut self.math, true) {
            return Vec::new();
        }
        let mut changed = Vec::new();
        for index in 0..self.blocks.len() {
            if self.block_text(index).contains('$') {
                let after = self.blocks[index].definitions_end;
                let parsed = self.parse(index, after, true);
                let block = &mut self.blocks[index];
                if *parsed.nodes != *block.nodes {
                    block.math_nodes = Rc::from(parsed.nodes);
                    changed.push(index);
                }
            }
        }
        changed
    }

    /// The index of the block that starts at `start`, if one does.
    pub(crate) fn index_of(&self, start: usize) -> Option<usize> {
        self.blocks
            .binary_search_by_key(&start, |block| block.start)
            .ok()
    }

    /// The index of the block whose source holds `offset`, if one does.
    pub(crate) fn index_holding(&self, offset: usize) -> Option<usize> {
        self.blocks
            .partition_point(|block| block.start <= offset)
            .checked_sub(1)
    }

    /// The source of the block at `index`.
    fn block_text(&self, index: usize) -> &str {
        let start = self.blocks[index].start;
        let end = self
            .blocks
            .get(index + 1)
            .map_or(self.text.len(), |next| next.start);
        &self.text[start..end]
    }

    /// Appends `chunk` to the source and parses what it changed: the
    /// blocks it closed, the open block, and, when it changed a definition,
    /// every block that looked that definition's label up.
    pub(crate) fn push(&mut self, chunk: &str) -> Changes {
        if chunk.is_empty() {
            return Changes::default();
        }
        // CommonMark ends a line at a line feed, a carriage return or both,
        // and the parser reads past a lone carriage return when it decides
        // a line's meaning, so every ending becomes a line feed here. A
        // carriage return at the end of a push already ended its line, and
        // a line feed opening the next push belongs to the same ending.
        let chunk = if std::mem::take(&mut self.after_return) {
            chunk.strip_prefix('\n').unwrap_or(chunk)
        } else {
            chunk
        };
        if chunk.is_empty() {
            return Changes::default();
        }
        self.after_return = chunk.ends_with('\r');
        let normalized;
        let chunk = if chunk.contains('\r') {
            normalized = normalize_line_endings(chunk);
            normalized.as_str()
        } else {
            chunk
        };
        let was_open = self.blocks.len() - 1;
        let defined_before = self.blocks[was_open].definitions.clone();
        let old_end = self.text.len();
        let scan_from = self.text.rfind('\n').map_or(0, |at| at + 1);
        self.text.push_str(chunk);
        let mut starts = Vec::new();
        if chunk.contains('\n') {
            self.splitter.advance(&self.text, &mut starts);
        }
        let opened = starts.len();
        for start in starts {
            self.blocks.push(Block::new(start));
        }
        if let Some(fence) = self.fence
            && opened == 0
            && !chunk.contains('\0')
            && !unfinished_indent(&self.text)
            && !closing_candidate(&self.text[scan_from..], fence)
            && let [Node::Code { text, .. }] = self.blocks[was_open].nodes.as_ref()
        {
            let old_lines = text.lines_len();
            text.append(&self.text[old_end..]);
            return Changes {
                opened: 0,
                changed: vec![was_open],
                code_append: Some(CodeAppend {
                    block: was_open,
                    old_lines,
                    new_lines: text.lines_len(),
                }),
            };
        }
        self.fence = None;
        let mut changed = Vec::new();
        self.definitions
            .truncate(self.blocks[was_open].definitions_start);
        self.prefix.truncate(self.blocks[was_open].prefix_start);
        let open = self.blocks.len() - 1;
        for index in was_open..=open {
            self.blocks[index].definitions_start = self.definitions.len();
            self.blocks[index].prefix_start = self.prefix.len();
            if self.reparse(index, self.definitions.len()) || (index == open && opened > 0) {
                changed.push(index);
            }
            for definition in &self.blocks[index].definitions {
                definition.extend_prefix(&mut self.prefix);
                self.definitions.push(definition.clone());
            }
            self.blocks[index].definitions_end = self.definitions.len();
        }
        for index in was_open..open {
            if !self.blocks[index].labels.is_empty()
                && self.blocks[index].definitions_end < self.definitions.len()
                && self.reparse(index, self.blocks[index].definitions_end)
            {
                changed.push(index);
            }
        }
        let defined_after = &self.definitions[self.blocks[was_open].definitions_start..];
        if defined_after != defined_before {
            let mut touched: Vec<Definition> = defined_before
                .iter()
                .filter(|definition| !defined_after.contains(definition))
                .cloned()
                .collect();
            touched.extend(
                defined_after
                    .iter()
                    .filter(|definition| !defined_before.contains(definition))
                    .cloned(),
            );
            self.sweep(&touched, &mut changed);
        }
        self.fence = self.open_fence();
        changed.sort_unstable();
        changed.dedup();
        if changed
            .iter()
            .any(|&index| self.blocks[index].notes_changed)
        {
            self.number_footnotes();
        }
        for &index in &changed {
            self.blocks[index].notes_changed = false;
        }
        Changes {
            opened,
            changed,
            code_append: None,
        }
    }

    /// Numbers each label first both referred to and defined, in the order
    /// of its first reference, after the labels numbered before, and
    /// gathers the footnotes that show, replacing the shared list only when
    /// they changed.
    fn number_footnotes(&mut self) {
        let mut definitions: HashMap<UniCase<&str>, (&str, usize, &[u32])> = HashMap::new();
        let mut references: Vec<(UniCase<&str>, usize, Place)> = Vec::new();
        for block in &self.blocks {
            for (label, path) in &block.notes.definitions {
                definitions.entry(UniCase::new(label.as_str())).or_insert((
                    label.as_str(),
                    block.start,
                    path.as_slice(),
                ));
            }
            for (label, place) in &block.notes.references {
                let key = UniCase::new(label.as_str());
                if !references.iter().any(|(known, _, _)| *known == key) {
                    references.push((key, block.start, *place));
                }
            }
        }
        for (key, _, _) in &references {
            if definitions.contains_key(key)
                && !self
                    .numbered
                    .iter()
                    .any(|known| UniCase::new(known.as_str()) == *key)
            {
                self.numbered.push(UniCase::new(key.to_string()));
            }
        }
        let notes = self
            .numbered
            .iter()
            .zip(1..)
            .filter_map(|(label, number)| {
                let key = UniCase::new(label.as_str());
                let (label, block, path) = definitions.get(&key)?;
                let (_, start, place) = references.iter().find(|(known, _, _)| *known == key)?;
                Some(Footnote {
                    number,
                    label: (*label).to_owned(),
                    definition: (*block, Rc::from(*path)),
                    reference: (*start, *place),
                })
            })
            .collect();
        let footnotes = Footnotes { notes };
        if footnotes != *self.footnotes {
            self.footnotes = Rc::new(footnotes);
        }
    }

    /// Parses again every block that looked up a label one of `touched`
    /// defines, against the definitions of all the others, and adds the
    /// index of each one whose nodes changed to `changed`.
    fn sweep(&mut self, touched: &[Definition], changed: &mut Vec<usize>) {
        let mut readers = BTreeSet::new();
        for definition in touched {
            if let Some(indices) = self
                .readers
                .get(&UniCase::new(definition.label().to_owned()))
            {
                readers.extend(indices.iter().copied());
            }
        }
        for index in readers {
            if self.reparse(index, self.blocks[index].definitions_end) {
                changed.push(index);
            }
        }
    }

    /// Parses the block at `index` against its retained prefix and the
    /// definitions from `after` on, with math when `math` is set.
    fn parse(&self, index: usize, after: usize, math: bool) -> model::Parsed {
        model::parse_with(
            self.block_text(index),
            self.blocks[index].start,
            &self.prefix[..self.blocks[index].prefix_start],
            &self.definitions[after..],
            math,
        )
    }

    /// Parses a block against its retained prefix and the indicated later definitions.
    fn reparse(&mut self, index: usize, after: usize) -> bool {
        #[cfg(test)]
        {
            self.parses += 1;
        }
        let mut parsed = self.parse(index, after, false);
        let math = (self.math && self.block_text(index).contains('$')).then(|| {
            let math = self.parse(index, after, true);
            parsed.labels.extend(math.labels);
            math.nodes
        });
        let block = &mut self.blocks[index];
        for label in &block.labels {
            let key = UniCase::new(label.clone());
            if let Some(indices) = self.readers.get_mut(&key) {
                indices.remove(&index);
                if indices.is_empty() {
                    self.readers.remove(&key);
                }
            }
        }
        for label in &parsed.labels {
            self.readers
                .entry(UniCase::new(label.clone()))
                .or_default()
                .insert(index);
        }
        block.labels = parsed.labels;
        block.definitions = parsed.definitions;
        let same_math = match &math {
            Some(math) => *block.math_nodes == **math,
            None => Rc::ptr_eq(&block.math_nodes, &block.nodes),
        };
        if *block.nodes == *parsed.nodes && same_math {
            return false;
        }
        if *block.nodes != *parsed.nodes {
            block.nodes = Rc::from(parsed.nodes);
            let notes = Notes::of(&block.nodes);
            if notes != block.notes {
                block.notes = notes;
                block.notes_changed = true;
            }
        }
        block.math_nodes = match math {
            Some(math) if *math != *block.nodes => Rc::from(math),
            _ => Rc::clone(&block.nodes),
        };
        true
    }

    /// Recognizes only isolated zero-indent fences whose raw contents append unchanged.
    fn open_fence(&self) -> Option<u8> {
        let index = self.blocks.len() - 1;
        let [Node::Code { at, .. }] = self.blocks[index].nodes.as_ref() else {
            return None;
        };
        if *at != self.blocks[index].start {
            return None;
        }
        let source = self.block_text(index);
        let (opening, content) = source.split_once('\n')?;
        let fence = *opening.as_bytes().first()?;
        if !matches!(fence, b'`' | b'~') {
            return None;
        }
        let count = opening.bytes().take_while(|&byte| byte == fence).count();
        if count < 3
            || (fence == b'`' && opening[count..].contains('`'))
            || source.contains('\0')
            || unfinished_indent(source)
            || closing_candidate(content, fence)
        {
            return None;
        }
        Some(fence)
    }
}

/// Whether the parser can still withhold an incomplete line's indentation.
fn unfinished_indent(text: &str) -> bool {
    let last = text.rsplit('\n').next().unwrap_or("");
    !last.is_empty() && last.bytes().all(|byte| matches!(byte, b' ' | b'\t'))
}

/// A conservative closing candidate, including an incomplete last line.
/// Runs of three suffice even when the opening fence is longer. Suffixes
/// deliberately remain candidates so uncertain input takes the parser path.
fn closing_candidate(text: &str, fence: u8) -> bool {
    text.split('\n').any(|line| {
        let indent = line.bytes().take_while(|&byte| byte == b' ').count();
        indent < 4
            && line.as_bytes()[indent..]
                .iter()
                .take_while(|&&byte| byte == fence)
                .count()
                >= 3
    })
}

/// `text` with every carriage return and line feed pair, and every lone
/// carriage return, turned into a line feed.
pub(crate) fn normalize_line_endings(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

#[cfg(test)]
#[path = "document_tests.rs"]
mod tests;
