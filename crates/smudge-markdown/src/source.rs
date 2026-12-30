//! The growing markdown document a view shows, with the signals its rows
//! read.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use smudge_core::reactive::{Owner, RwSignal, prelude::*, write_back};
use smudge_text::SelectionKeys;

use crate::document::{Document, Footnotes};
use crate::model::{Inline, Node};

/// A markdown document that grows, such as a reply streamed in tokens,
/// which [`markdown`](crate::markdown) views show.
///
/// Clones share one document. [`MarkdownSource::push`] appends text and
/// parses only what it can change: the block still open at the end, and
/// the blocks that cite a label whose definition the push changed. Every
/// other block keeps its parse, and its row in a view keeps its widgets.
///
/// ```
/// use smudge_markdown::MarkdownSource;
///
/// let reply = MarkdownSource::new();
/// reply.push("# Answer\n\nThe build ");
/// reply.push("passed.\n");
/// assert_eq!(reply.text(), "# Answer\n\nThe build passed.\n");
/// ```
#[derive(Clone)]
pub struct MarkdownSource {
    /// The document, shared by every clone.
    shared: Rc<Shared>,
}

/// The state every clone of a source shares.
struct Shared {
    /// The owner of every signal the source creates.
    owner: Owner,
    /// The owner of the current document's block signals, a child of
    /// `owner` that [`MarkdownSource::clear`] replaces, which disposes the
    /// signals of the document before.
    blocks_owner: RefCell<Owner>,
    /// How many times the source was cleared, which tells the rows and
    /// leaves of one document from those of the next.
    generation: Cell<u32>,
    /// The source and its blocks.
    document: RefCell<Document>,
    /// The nodes of each block, in the order of the document's blocks, as
    /// signals the rows read.
    nodes: RefCell<Vec<RwSignal<Rc<[Node]>>>>,
    /// The nodes of each block with math, in the same order, as signals
    /// the rows of a view that shows math read.
    math_nodes: RefCell<Vec<RwSignal<Rc<[Node]>>>>,
    /// The footnotes that show, which footnote references read.
    footnotes: ShownNotes,
    /// Row and selection state for views that enable math.
    math: OnceCell<Box<MathRows>>,
    /// Math changes inline runs within a leaf, so both interpretations share
    /// leaf keys and paths, including those inside footnote definitions.
    paths: RefCell<Vec<Vec<Leaf>>>,
    /// The path of each leaf of a block, by block, made when a copy first
    /// asks for one and dropped when the block changes.
    lookups: RefCell<Vec<Option<LeafPaths>>>,
    /// The key of every block, which the list keys its rows by.
    keys: RwSignal<Rc<[BlockKey]>>,
    /// Every selectable leaf of the document, in reading order.
    leaves: RwSignal<SelectionKeys<Leaf>>,
    /// How many blocks, from the first, are complete: every closed block,
    /// and the open one too once [`MarkdownSource::finish`] ran.
    complete: RwSignal<usize>,
    /// How many selectable leaves this source constructed.
    #[cfg(test)]
    leaf_builds: Cell<usize>,
}

/// A math view shares the plain keys and selection order until they differ.
struct MathRows {
    footnotes: ShownNotes,
    keys: RwSignal<Option<Rc<[BlockKey]>>>,
    leaves: RwSignal<Option<SelectionKeys<Leaf>>>,
}

/// The visible notes and their indices sorted by definition block, so a
/// reparse can compare selectable positions only in the affected bodies.
struct ShownNotes {
    signal: RwSignal<Rc<Footnotes>>,
    /// A math view needs this index only while it has its own selection order.
    by_block: RefCell<Vec<usize>>,
}

/// The path of each leaf of one block, by leaf.
type LeafPaths = HashMap<Leaf, Rc<[u32]>>;

/// The start a [`BlockKey`] names the footnotes at the end of the document
/// by, which no block starts at.
pub(crate) const NOTES: usize = usize::MAX;

/// What names a block for as long as it exists: its start in the source,
/// and the generation of the document, so a block of the next document at
/// the same start is another block. The footnotes at the end of the
/// document are named by [`NOTES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct BlockKey {
    /// How many times the source was cleared before the block opened.
    pub(crate) generation: u32,
    /// Where the block starts in the source.
    pub(crate) start: usize,
}

/// One run of text a selection can cover: a heading, a paragraph, a code
/// line or a table cell. It is named by where its text starts in the
/// source, which stays the same when the block that holds it divides, so a
/// selection in the open block survives the block closing around it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Leaf {
    /// How many times the source was cleared before the leaf appeared.
    pub(crate) generation: u32,
    /// Where the leaf starts in the source: the start of the table that
    /// holds a cell, and the start of its list item for the first leaf of
    /// an item.
    pub(crate) at: usize,
    /// The row and the column of a table cell, the header row first.
    pub(crate) cell: Option<(u32, u32)>,
    /// The index of a code block's line, named by where the line starts.
    pub(crate) line: Option<u32>,
}

impl Default for MarkdownSource {
    fn default() -> Self {
        MarkdownSource::new()
    }
}

impl MarkdownSource {
    /// Creates an empty document.
    ///
    /// Its signals live under an owner made under the current one, so the
    /// source lasts as long as the owner current here, or for as long as
    /// a clone of it is kept when no owner is current.
    pub fn new() -> MarkdownSource {
        let owner = Owner::new();
        let blocks_owner = owner.child();
        let (first, first_math) =
            blocks_owner.with(|| (RwSignal::new(Rc::from([])), RwSignal::new(Rc::from([]))));
        let (keys, leaves, complete, footnotes) = owner.with(|| {
            (
                RwSignal::new(Rc::from([BlockKey {
                    generation: 0,
                    start: 0,
                }])),
                RwSignal::new(SelectionKeys::new(Vec::new())),
                RwSignal::new(0),
                ShownNotes::new(),
            )
        });
        MarkdownSource {
            shared: Rc::new(Shared {
                owner,
                blocks_owner: RefCell::new(blocks_owner),
                generation: Cell::new(0),
                document: RefCell::new(Document::default()),
                nodes: RefCell::new(vec![first]),
                math_nodes: RefCell::new(vec![first_math]),
                footnotes,
                math: OnceCell::new(),
                paths: RefCell::new(vec![Vec::new()]),
                lookups: RefCell::new(vec![None]),
                keys,
                leaves,
                complete,
                #[cfg(test)]
                leaf_builds: Cell::new(0),
            }),
        }
    }

    /// The key of the block that starts at `start` in the current document.
    fn key(&self, start: usize) -> BlockKey {
        BlockKey {
            generation: self.shared.generation.get(),
            start,
        }
    }

    /// Appends `text` to the document. Every line ending in it, a carriage
    /// return or a carriage return and line feed, becomes a line feed,
    /// even when the two arrive in separate pushes.
    pub fn push(&self, text: &str) {
        let changes = self.shared.document.borrow_mut().push(text);
        if changes.changed.is_empty() {
            return;
        }
        let document = self.shared.document.borrow();
        let blocks = document.blocks();
        let mut nodes = self.shared.nodes.borrow_mut();
        let mut math_nodes = self.shared.math_nodes.borrow_mut();
        let mut paths = self.shared.paths.borrow_mut();
        let mut lookups = self.shared.lookups.borrow_mut();
        let owner = self.shared.blocks_owner.borrow();
        while nodes.len() < blocks.len() {
            nodes.push(owner.with(|| RwSignal::new(Rc::from([]))));
            math_nodes.push(owner.with(|| RwSignal::new(Rc::from([]))));
            paths.push(Vec::new());
            lookups.push(None);
        }
        if let Some(append) = &changes.code_append
            && let [Node::Code { at, .. }] = blocks[append.block].nodes.as_ref()
        {
            nodes[append.block].set(Rc::clone(&blocks[append.block].nodes));
            math_nodes[append.block].set(Rc::clone(&blocks[append.block].math_nodes));
            let added: Vec<Leaf> = (append.old_lines..append.new_lines)
                .map(|line| Leaf {
                    generation: self.shared.generation.get(),
                    at: *at,
                    cell: None,
                    line: Some(line as u32),
                })
                .collect();
            #[cfg(test)]
            self.shared
                .leaf_builds
                .set(self.shared.leaf_builds.get() + added.len());
            paths[append.block].extend(added.iter().cloned());
            if !added.is_empty() {
                if let Some(math) = self.shared.math.get()
                    && math.leaves.read(Option::is_some)
                {
                    math.leaves.update(|order| {
                        if let Some(order) = order {
                            order.extend(added.iter().cloned());
                        }
                    });
                }
                self.shared.leaves.update(|leaves| leaves.extend(added));
            }
            return;
        }
        let mut leaves_changed = changes.opened > 0;
        let mut plain_body_changed = false;
        let mut math_body_changed = false;
        for &index in &changes.changed {
            let block = &blocks[index];
            let previous = nodes[index].read(Rc::clone);
            if !Rc::ptr_eq(&previous, &block.nodes) {
                lookups[index] = None;
                let leaves = leaves_of(self.generation(), &block.nodes);
                #[cfg(test)]
                self.shared
                    .leaf_builds
                    .set(self.shared.leaf_builds.get() + leaves.len());
                if leaves != paths[index] {
                    paths[index] = leaves;
                    leaves_changed = true;
                } else if !leaves_changed {
                    let math = self
                        .shared
                        .math
                        .get()
                        .filter(|math| !math_body_changed && math.leaves.read(Option::is_some));
                    let plain = (!plain_body_changed).then_some(&self.shared.footnotes);
                    let mut plain = plain
                        .into_iter()
                        .flat_map(|notes| notes.paths_in(block.start))
                        .peekable();
                    let mut math = math
                        .into_iter()
                        .flat_map(|math| math.footnotes.paths_in(block.start))
                        .peekable();
                    while let Some(path) =
                        plain.peek().into_iter().chain(math.peek()).min().cloned()
                    {
                        let in_plain = plain.next_if_eq(&path).is_some();
                        let in_math = math.next_if_eq(&path).is_some();
                        if (in_plain && !plain_body_changed || in_math && !math_body_changed)
                            && !same_body_keys(
                                children_at(&previous, &path).unwrap_or_default(),
                                children_at(&block.nodes, &path).unwrap_or_default(),
                            )
                        {
                            plain_body_changed |= in_plain;
                            math_body_changed |= in_math;
                        }
                    }
                }
                nodes[index].set(Rc::clone(&block.nodes));
            }
            if math_nodes[index].read(|shown| !Rc::ptr_eq(shown, &block.math_nodes)) {
                math_nodes[index].set(Rc::clone(&block.math_nodes));
            }
        }
        let notes = document.footnotes(false);
        let (row_changed, order_changed) = self.shared.footnotes.update(notes);
        if order_changed {
            self.shared.footnotes.index_by_block(notes);
        }
        if changes.opened > 0 || row_changed {
            self.shared.keys.set(self.block_keys(&document, false));
        }
        if leaves_changed || plain_body_changed || order_changed {
            self.shared
                .leaves
                .set(self.selection_order(&document, &paths, notes));
        }
        if let Some(math) = self.shared.math.get() {
            self.update_math_rows(
                &document,
                &paths,
                math,
                changes.opened > 0,
                leaves_changed || math_body_changed,
                order_changed,
            );
        }
        if changes.opened > 0 {
            self.complete_up_to(blocks_len(self) - 1);
        }
    }

    fn block_keys(&self, document: &Document, math: bool) -> Rc<[BlockKey]> {
        document
            .blocks()
            .iter()
            .map(|block| self.key(block.start))
            .chain((!document.footnotes(math).notes.is_empty()).then(|| self.key(NOTES)))
            .collect()
    }

    fn selection_order(
        &self,
        document: &Document,
        paths: &[Vec<Leaf>],
        notes: &Footnotes,
    ) -> SelectionKeys<Leaf> {
        let body = paths
            .iter()
            .flat_map(|leaves| leaves.iter().cloned())
            .collect();
        let mut tail = Vec::new();
        for note in &notes.notes {
            let (start, path) = &note.definition;
            if let Some(index) = document.index_of(*start) {
                let block = &document.blocks()[index];
                if let Some(Node::Footnote { children, .. }) = node_at(&block.nodes, path) {
                    collect_leaves(
                        self.generation(),
                        children,
                        &mut path.to_vec(),
                        false,
                        &mut |leaf, _| tail.push(leaf),
                    );
                }
            }
        }
        SelectionKeys::new(body).with_tail(tail)
    }

    fn update_math_rows(
        &self,
        document: &Document,
        paths: &[Vec<Leaf>],
        math: &MathRows,
        opened: bool,
        leaves_changed: bool,
        plain_order_changed: bool,
    ) {
        let notes = document.footnotes(true);
        let plain = document.footnotes(false);
        let (row_changed, order_changed) = math.footnotes.update(notes);
        if opened || plain_order_changed || order_changed {
            if notes.notes.is_empty() != plain.notes.is_empty() {
                if opened || row_changed || math.keys.read(Option::is_none) {
                    math.keys.set(Some(self.block_keys(document, true)));
                }
            } else if math.keys.read(Option::is_some) {
                math.keys.set(None);
            }
        }
        if !leaves_changed && !plain_order_changed && !order_changed {
            return;
        }
        let had_order = math.leaves.read(Option::is_some);
        let needs_order = if plain_order_changed || order_changed {
            !notes.same_definitions(plain)
        } else {
            had_order
        };
        if needs_order {
            if !had_order || order_changed {
                math.footnotes.index_by_block(notes);
            }
            if !had_order || leaves_changed || order_changed {
                math.leaves
                    .set(Some(self.selection_order(document, paths, notes)));
            }
        } else if had_order {
            *math.footnotes.by_block.borrow_mut() = Vec::new();
            math.leaves.set(None);
        }
    }

    /// Marks every block so far complete, the last one included, for a
    /// view that announces blocks as they complete: call it when a streamed
    /// reply ends, so its last block is spoken too.
    ///
    /// A later push continues the document as usual. Text it adds to the
    /// block that was last when this ran is not announced again.
    pub fn finish(&self) {
        self.complete_up_to(blocks_len(self));
    }

    /// Raises the count of complete blocks to `count`, when it is lower.
    fn complete_up_to(&self, count: usize) {
        if self.shared.complete.read(|complete| *complete < count) {
            self.shared.complete.set(count);
        }
    }

    /// Empties the document, for a new one to be pushed. Every row of a
    /// view mounts again for the next document, and a selection in the
    /// last one ends.
    pub fn clear(&self) {
        let generation = self.shared.generation.get().wrapping_add(1);
        self.shared.generation.set(generation);
        let blocks_owner = self.shared.owner.child();
        let (first, first_math) =
            blocks_owner.with(|| (RwSignal::new(Rc::from([])), RwSignal::new(Rc::from([]))));
        *self.shared.blocks_owner.borrow_mut() = blocks_owner;
        let math = self.shared.document.borrow().math();
        *self.shared.document.borrow_mut() = Document::default();
        if math {
            self.shared.document.borrow_mut().parse_math();
        }
        *self.shared.nodes.borrow_mut() = vec![first];
        *self.shared.math_nodes.borrow_mut() = vec![first_math];
        self.shared.footnotes.clear();
        *self.shared.paths.borrow_mut() = vec![Vec::new()];
        *self.shared.lookups.borrow_mut() = vec![None];
        self.shared.keys.set(Rc::from([self.key(0)]));
        self.shared.leaves.set(SelectionKeys::new(Vec::new()));
        if let Some(math) = self.shared.math.get() {
            math.footnotes.clear();
            math.keys.set(None);
            math.leaves.set(None);
        }
        self.shared.complete.set(0);
    }

    /// The document's text so far, with every line ending a line feed.
    pub fn text(&self) -> String {
        String::from(self.shared.document.borrow().text())
    }

    /// The key of every block, which tracks the signal the list reads.
    pub(crate) fn keys(&self, math: bool) -> Rc<[BlockKey]> {
        if math && let Some(keys) = self.shared.math.get().and_then(|rows| rows.keys.get()) {
            return keys;
        }
        self.shared.keys.get()
    }

    /// How many blocks, from the first, are complete, which tracks the
    /// signal it reads.
    pub(crate) fn complete(&self) -> usize {
        self.shared.complete.get()
    }

    /// How many blocks are complete, without tracking.
    pub(crate) fn complete_untracked(&self) -> usize {
        self.shared.complete.read(|complete| *complete)
    }

    /// How many times the source was cleared, which tells one document
    /// from the next.
    pub(crate) fn generation(&self) -> u32 {
        self.shared.generation.get()
    }

    /// Parses every block with math too, for a view that shows it.
    pub(crate) fn parse_math(&self) {
        if self.shared.math.get().is_some() {
            return;
        }
        let math = self.shared.math.get_or_init(|| {
            self.shared.owner.with(|| {
                Box::new(MathRows {
                    footnotes: ShownNotes::new(),
                    keys: RwSignal::new(None),
                    leaves: RwSignal::new(None),
                })
            })
        });
        let paths = self.shared.paths.borrow();
        let changed = self.shared.document.borrow_mut().parse_math();
        let document = self.shared.document.borrow();
        let math_nodes = self.shared.math_nodes.borrow();
        for index in changed {
            if let (Some(block), Some(signal)) =
                (document.blocks().get(index), math_nodes.get(index))
            {
                signal.set(Rc::clone(&block.math_nodes));
            }
        }
        self.update_math_rows(&document, &paths, math, true, true, true);
    }

    /// The footnotes that show, which tracks the signal they sit in.
    pub(crate) fn footnotes(&self, math: bool) -> RwSignal<Rc<Footnotes>> {
        if math && let Some(rows) = self.shared.math.get() {
            return rows.footnotes.signal.clone();
        }
        self.shared.footnotes.signal.clone()
    }

    /// The virtual row containing a selection leaf.
    pub(crate) fn row_for_leaf(&self, leaf: &Leaf, math: bool) -> Option<BlockKey> {
        if leaf.generation != self.generation() {
            return None;
        }
        let document = self.shared.document.borrow();
        let index = document.index_holding(leaf.at)?;
        if self.shared.paths.borrow().get(index)?.contains(leaf) {
            Some(self.key(document.blocks()[index].start))
        } else {
            (!document.footnotes(math).notes.is_empty()).then(|| self.key(NOTES))
        }
    }

    /// The text of the block at `index`, its leaves joined by line feeds,
    /// or an empty string when there is no such block, as a view that shows
    /// math when `math` is set reads it.
    pub(crate) fn block_text(&self, index: usize, math: bool) -> String {
        let nodes = if math {
            &self.shared.math_nodes
        } else {
            &self.shared.nodes
        };
        if let Some(nodes) = nodes.borrow().get(index)
            && let Some(mut text) = nodes.read(|nodes| match nodes.as_ref() {
                [Node::Code { text, .. }] => Some(text.text()),
                _ => None,
            })
        {
            if text.ends_with('\n') {
                text.pop();
            }
            return text;
        }
        let paths = self.shared.paths.borrow();
        let Some(leaves) = paths.get(index) else {
            return String::new();
        };
        let texts: Vec<String> = leaves
            .iter()
            .filter_map(|leaf| {
                let text = self.leaf_text_in(leaf, math);
                (leaf.line.is_some() || !text.is_empty()).then_some(text)
            })
            .collect();
        texts.join("\n")
    }

    /// Every selectable leaf, which tracks the signal the selection reads.
    pub(crate) fn leaves(&self, math: bool) -> SelectionKeys<Leaf> {
        if math && let Some(leaves) = self.shared.math.get().and_then(|rows| rows.leaves.get()) {
            return leaves;
        }
        self.shared.leaves.get()
    }

    /// The nodes of the block `key` names, with math when `math` is set,
    /// as the signal its row reads, or `None` once the block is gone.
    pub(crate) fn nodes(&self, key: BlockKey, math: bool) -> Option<RwSignal<Rc<[Node]>>> {
        if key.generation != self.shared.generation.get() {
            return None;
        }
        let index = self.shared.document.borrow().index_of(key.start)?;
        let nodes = if math {
            &self.shared.math_nodes
        } else {
            &self.shared.nodes
        };
        nodes.borrow().get(index).cloned()
    }

    /// The text `leaf` shows, or an empty string once it is gone.
    #[cfg(test)]
    pub(crate) fn leaf_text(&self, leaf: &Leaf) -> String {
        self.leaf_text_in(leaf, false)
    }

    /// The text `leaf` shows in a view that shows math when `math` is set,
    /// or an empty string once it is gone.
    pub(crate) fn leaf_text_in(&self, leaf: &Leaf, math: bool) -> String {
        if leaf.generation != self.shared.generation.get() {
            return String::new();
        }
        let Some(index) = self.shared.document.borrow().index_holding(leaf.at) else {
            return String::new();
        };
        let signals = if math {
            &self.shared.math_nodes
        } else {
            &self.shared.nodes
        };
        let Some(nodes) = signals.borrow().get(index).cloned() else {
            return String::new();
        };
        if let Some(line) = leaf.line
            && let Some(text) = nodes.read(|nodes| match nodes.as_ref() {
                [Node::Code { at, text, .. }] if *at == leaf.at => text.line(line as usize),
                _ => None,
            })
        {
            return text;
        }
        nodes.read(|nodes| {
            let path = self.shared.lookups.borrow_mut()[index]
                .get_or_insert_with(|| {
                    let mut lookup = HashMap::new();
                    collect_leaves(
                        leaf.generation,
                        nodes,
                        &mut Vec::new(),
                        true,
                        &mut |leaf, path| {
                            lookup.entry(leaf).or_insert_with(|| Rc::from(path));
                        },
                    );
                    lookup
                })
                .get(leaf)
                .cloned();
            let Some(inlines) = path.and_then(|path| inlines_at(nodes, &path)) else {
                return String::new();
            };
            if inlines.iter().all(|inline| inline.footnote.is_none()) {
                return inlines.iter().map(|inline| inline.text.as_str()).collect();
            }
            self.footnotes(math).with(|footnotes| {
                inlines
                    .iter()
                    .map(|inline| run_text(inline, footnotes))
                    .collect()
            })
        })
    }
}

impl ShownNotes {
    fn new() -> Self {
        Self {
            signal: RwSignal::new(Rc::default()),
            by_block: RefCell::default(),
        }
    }

    fn clear(&self) {
        write_back(|| self.signal.set(Rc::default()));
        *self.by_block.borrow_mut() = Vec::new();
    }

    /// Publishes changed link targets and reports changes to the note row
    /// and the order of its definitions.
    fn update(&self, notes: &Rc<Footnotes>) -> (bool, bool) {
        let previous = self.signal.read(Rc::clone);
        if Rc::ptr_eq(&previous, notes) {
            return (false, false);
        }
        let order_changed = !previous.same_definitions(notes);
        write_back(|| self.signal.set(Rc::clone(notes)));
        (
            previous.notes.is_empty() != notes.notes.is_empty(),
            order_changed,
        )
    }

    fn index_by_block(&self, notes: &Footnotes) {
        let mut indices = self.by_block.borrow_mut();
        indices.clear();
        indices.extend(0..notes.notes.len());
        indices.sort_unstable_by_key(|&index| &notes.notes[index].definition);
    }

    /// Sorted paths let two selection orders compare a shared definition once.
    fn paths_in(&self, start: usize) -> impl Iterator<Item = Rc<[u32]>> + '_ {
        let indices = self.by_block.borrow();
        let notes = self.signal.read(Rc::clone);
        let first = indices.partition_point(|&i| notes.notes[i].definition.0 < start);
        (first..indices.len()).map_while(move |i| {
            let (block, path) = &notes.notes[indices[i]].definition;
            (*block == start).then(|| Rc::clone(path))
        })
    }
}

/// Only the positions emitted by `collect_leaves` contribute to a note's
/// selection order. Nested definitions contribute under their own paths.
fn same_body_keys(old: &[Node], new: &[Node]) -> bool {
    let selectable = |node: &&Node| !matches!(node, Node::Rule | Node::Footnote { .. });
    let mut after = new.iter().filter(selectable);
    old.iter().filter(selectable).all(|before| {
        let Some(after) = after.next() else {
            return false;
        };
        match (before, after) {
            (
                Node::Heading { at, .. }
                | Node::Paragraph { at, .. }
                | Node::Text { at, .. }
                | Node::Html { at, .. },
                Node::Heading { at: next, .. }
                | Node::Paragraph { at: next, .. }
                | Node::Text { at: next, .. }
                | Node::Html { at: next, .. },
            ) => at == next,
            (
                Node::Code { at, text, .. },
                Node::Code {
                    at: next,
                    text: other,
                    ..
                },
            ) => at == next && text.lines_len() == other.lines_len(),
            (
                Node::Table { at, head, rows, .. },
                Node::Table {
                    at: next,
                    head: header,
                    rows: body,
                    ..
                },
            ) => {
                at == next
                    && head.len() == header.len()
                    && rows.iter().map(Vec::len).eq(body.iter().map(Vec::len))
            }
            (Node::List { items, .. }, Node::List { items: next, .. }) => {
                items.len() == next.len()
                    && items
                        .iter()
                        .zip(next)
                        .all(|(item, next)| same_body_keys(&item.blocks, &next.blocks))
            }
            (Node::Quote { children, .. }, Node::Quote { children: next, .. }) => {
                same_body_keys(children, next)
            }
            _ => false,
        }
    }) && after.next().is_none()
}

/// The text `run` shows: a footnote reference's number in superscript
/// digits when its footnote shows, and otherwise the run's own text.
pub(crate) fn run_text(run: &Inline, footnotes: &Footnotes) -> String {
    match run
        .footnote
        .as_deref()
        .and_then(|label| footnotes.number(label))
    {
        Some(number) => superscript(number),
        None => run.text.clone(),
    }
}

/// `number` in superscript digits.
fn superscript(number: u32) -> String {
    const DIGITS: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    number
        .to_string()
        .bytes()
        .map(|digit| DIGITS[usize::from(digit - b'0')])
        .collect()
}

/// How many blocks the document of `source` has, the open one included.
fn blocks_len(source: &MarkdownSource) -> usize {
    source.shared.document.borrow().blocks().len()
}

/// The leaf at `path` in `nodes`, of the document of `generation`, or
/// `None` when no leaf is there.
pub(crate) fn leaf_at(generation: u32, nodes: &[Node], path: &[u32]) -> Option<Leaf> {
    let leaf = |at: usize, cell: Option<(u32, u32)>, line: Option<u32>| Leaf {
        generation,
        at,
        cell,
        line,
    };
    match node_at(nodes, path) {
        Some(Node::Code { .. }) => None,
        Some(node) => node_start(node).map(|at| leaf(at, None, None)),
        None => {
            let (line, code) = path.split_last()?;
            if let Some(Node::Code { at, text, .. }) = node_at(nodes, code) {
                return ((*line as usize) < text.lines_len()).then(|| leaf(*at, None, Some(*line)));
            }
            let (table, cell) = path.split_at(path.len().checked_sub(2)?);
            match node_at(nodes, table)? {
                Node::Table { at, .. } => Some(leaf(*at, Some((cell[0], cell[1])), None)),
                _ => None,
            }
        }
    }
}

/// Where a node starts in the source, or `None` for a thematic break,
/// which holds nothing that needs a widget of its own.
pub(crate) fn node_start(node: &Node) -> Option<usize> {
    match node {
        Node::Heading { at, .. }
        | Node::Paragraph { at, .. }
        | Node::Text { at, .. }
        | Node::Code { at, .. }
        | Node::Html { at, .. }
        | Node::Table { at, .. }
        | Node::List { at, .. }
        | Node::Quote { at, .. }
        | Node::Footnote { at, .. } => Some(*at),
        Node::Rule => None,
    }
}

/// The selectable leaves of `nodes`, of the document of `generation`, in
/// reading order.
fn leaves_of(generation: u32, nodes: &[Node]) -> Vec<Leaf> {
    let mut out = Vec::new();
    collect_leaves(generation, nodes, &mut Vec::new(), false, &mut |leaf, _| {
        out.push(leaf)
    });
    out
}

/// Calls `found` with each leaf of `nodes`, whose path is `path`, and the
/// leaf's own path, in reading order, the leaves of footnote definitions
/// included when `notes` is set.
fn collect_leaves(
    generation: u32,
    nodes: &[Node],
    path: &mut Vec<u32>,
    notes: bool,
    found: &mut impl FnMut(Leaf, &[u32]),
) {
    for (index, node) in nodes.iter().enumerate() {
        path.push(index as u32);
        match node {
            Node::Heading { at, .. }
            | Node::Paragraph { at, .. }
            | Node::Text { at, .. }
            | Node::Html { at, .. } => found(
                Leaf {
                    generation,
                    at: *at,
                    cell: None,
                    line: None,
                },
                path,
            ),
            Node::Code { at, text, .. } => {
                for line in 0..text.lines_len() {
                    path.push(line as u32);
                    found(
                        Leaf {
                            generation,
                            at: *at,
                            cell: None,
                            line: Some(line as u32),
                        },
                        path,
                    );
                    path.pop();
                }
            }
            Node::List { items, .. } => {
                for (item, children) in items.iter().enumerate() {
                    path.push(item as u32);
                    collect_leaves(generation, &children.blocks, path, notes, found);
                    path.pop();
                }
            }
            Node::Quote { children, .. } => {
                collect_leaves(generation, children, path, notes, found)
            }
            Node::Footnote { children, .. } => {
                if notes {
                    collect_leaves(generation, children, path, notes, found);
                }
            }
            Node::Table { at, head, rows, .. } => {
                let all = std::iter::once(head).chain(rows.iter());
                for (row, cells) in all.enumerate() {
                    for column in 0..cells.len() {
                        let cell = (row as u32, column as u32);
                        path.extend([cell.0, cell.1]);
                        found(
                            Leaf {
                                generation,
                                at: *at,
                                cell: Some(cell),
                                line: None,
                            },
                            path,
                        );
                        path.truncate(path.len() - 2);
                    }
                }
            }
            Node::Rule => {}
        }
        path.pop();
    }
}

/// The nodes a container at `path` holds: the top-level nodes for an
/// empty path, an item's nodes after a list and an item index, and a
/// quote's nodes.
pub(crate) fn children_at<'a>(nodes: &'a [Node], path: &[u32]) -> Option<&'a [Node]> {
    let mut list = nodes;
    let mut at = 0;
    while at < path.len() {
        match list.get(path[at] as usize)? {
            Node::List { items, .. } => {
                list = &items.get(*path.get(at + 1)? as usize)?.blocks;
                at += 2;
            }
            Node::Quote { children, .. } | Node::Footnote { children, .. } => {
                list = children;
                at += 1;
            }
            _ => return None,
        }
    }
    Some(list)
}

/// The node at `path`, the last index naming it in its container.
pub(crate) fn node_at<'a>(nodes: &'a [Node], path: &[u32]) -> Option<&'a Node> {
    let (last, container) = path.split_last()?;
    children_at(nodes, container)?.get(*last as usize)
}

/// The inline runs of the leaf at `path`: a code line or HTML block is
/// one run.
pub(crate) fn inlines_at(nodes: &[Node], path: &[u32]) -> Option<Vec<Inline>> {
    let plain = |text: &str, code: bool| {
        vec![Inline {
            text: String::from(text),
            code,
            ..Inline::default()
        }]
    };
    match node_at(nodes, path) {
        Some(
            Node::Heading { text, .. } | Node::Paragraph { text, .. } | Node::Text { text, .. },
        ) => Some(text.clone()),
        Some(Node::Code { .. }) => None,
        Some(Node::Html { text, .. }) => {
            Some(plain(text.strip_suffix('\n').unwrap_or(text), false))
        }
        Some(_) => None,
        None => {
            let (line, code) = path.split_last()?;
            if let Some(Node::Code { text, .. }) = node_at(nodes, code) {
                return text.line(*line as usize).map(|text| plain(&text, true));
            }
            let (table, cell) = path.split_at(path.len().checked_sub(2)?);
            let Node::Table { head, rows, .. } = node_at(nodes, table)? else {
                return None;
            };
            let row = match cell[0] {
                0 => head,
                row => rows.get(row as usize - 1)?,
            };
            row.get(cell[1] as usize).cloned()
        }
    }
}

#[cfg(test)]
#[path = "source_tests.rs"]
mod tests;
