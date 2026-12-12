//! The widget that shows a [`MarkdownSource`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use pulldown_cmark::Alignment;

use smudge_core::element::{AnyElement, Element, IntoElement, Slot, for_each};
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::path::{LineCap, LineJoin, Path, Stroke};
use smudge_core::reactive::{Memo, Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::semantics::{Announcer, Politeness, Role};
use smudge_core::style::{Align, Display, EdgeValues, Justify, Track, TrackSize, pct, px};
use smudge_core::theme::{ColorToken, RadiusToken};
use smudge_core::widget::{Panel, panel};
use smudge_core::window;
use smudge_image::ImageSource;
use smudge_text::{
    FontWeight, InlineImage, RichText, RichTextExt, SelectableExt, Span, SpanStyle,
    current_text_style, label, rich_text, selectable_rich_text_with_reveal,
    selection_scope_appending, selection_scope_appending_revealing,
};
use smudge_widgets::{
    SCROLLBAR_WIDTH, ScrollAxis, ScrollExt, button, canvas, image, row, scroll,
    virtual_column_keyed_revealing,
};

use crate::document::Footnotes;
use crate::highlight::CodeSyntaxes;
use crate::model::{CodeText, Inline, MathStyle, Node};
use crate::source::{
    BlockKey, Leaf, MarkdownSource, NOTES, children_at, inlines_at, leaf_at, node_at, node_start,
    run_text,
};

/// What a click on a link runs, with the link's destination.
type LinkHandler = Rc<dyn Fn(&str)>;
/// What a mounted image calls with its parsed destination.
type ImageResolver = Rc<dyn Fn(&str) -> ImageSource>;
/// What a view calls with the style and the TeX of the math it shows.
type MathResolver = Rc<dyn Fn(&(MathStyle, String)) -> Option<MathImage>>;
/// A piece of math, by its style and its TeX, and what it resolved to.
type ResolvedMath = ((MathStyle, String), Option<MathImage>);

/// What an app renders a piece of TeX math to, for
/// [`MarkdownOptions::math`].
///
/// ```
/// use smudge_markdown::MathImage;
///
/// let formula = MathImage {
///     image: smudge_image::load_image("assets/formula.png"),
///     depth: 4.0,
/// };
/// ```
#[derive(Clone)]
pub struct MathImage {
    /// The rendered math. It shows at its natural size in logical pixels,
    /// or scaled down to the text's width when it is wider.
    pub image: ImageSource,
    /// How far the math extends below its baseline, in logical pixels at
    /// the image's natural size, so inline math lines up with the text
    /// around it. A display ignores it.
    pub depth: f32,
}

/// How a [`markdown`] or [`markdown_blocks`] view behaves, built with its methods.
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_markdown::MarkdownOptions;
///
/// let options = MarkdownOptions::default()
///     .follow_end(RwSignal::new(true))
///     .on_link(|destination| println!("open {destination}"));
/// ```
#[derive(Clone, Default)]
pub struct MarkdownOptions {
    /// The signal the view follows the end of the document with.
    follow: Option<RwSignal<bool>>,
    /// What a click on a link runs.
    on_link: Option<LinkHandler>,
    /// How the view resolves the images it mounts.
    images: Option<ImageResolver>,
    /// Whether a screen reader speaks each block as it completes.
    announce: bool,
    /// Whether a code block shows a header with its language and a copy
    /// button.
    code_header: bool,
    /// Whether a link shows its destination in a tooltip on hover.
    link_hints: bool,
    /// The grammars and the theme code blocks highlight with, read when the
    /// view is built.
    syntaxes: CodeSyntaxes,
    /// How the view renders math, or `None` to leave dollar signs as text.
    math: Option<MathResolver>,
}

impl MarkdownOptions {
    /// Keeps the view at the end of the document while `follow` reads
    /// `true`, as [`ScrollExt::follow_end`] describes, so a streamed reply
    /// stays in view as it grows.
    ///
    /// Ignored by [`markdown_blocks`], which has no scroll view of its own.
    pub fn follow_end(mut self, follow: RwSignal<bool>) -> MarkdownOptions {
        self.follow = Some(follow);
        self
    }

    /// Has a screen reader speak each block once it completes, politely, so
    /// a reply that streams in is read as it arrives, a block at a time and
    /// never a token at a time.
    ///
    /// A block completes when the next one starts, or when
    /// [`MarkdownSource::finish`] runs, which a stream should call when it
    /// ends so its last block is spoken too. The blocks complete before the
    /// view mounts are not spoken, and neither is anything while the view is
    /// hidden. A document pushed in one piece after the view mounts is
    /// spoken whole, so leave this off for a view that shows documents
    /// rather than streams.
    pub fn announce_blocks(mut self) -> MarkdownOptions {
        self.announce = true;
        self
    }

    /// Shows a header row above each code block when `show` is `true`: the
    /// fence's language in [`ColorToken::TEXT_MUTED`], or nothing when the
    /// fence names none, and a Copy button at the end that puts the block's
    /// text on the app's clipboard, without the header and without the
    /// final line feed. Off by default.
    ///
    /// ```
    /// use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown};
    ///
    /// let source = MarkdownSource::new();
    /// source.push("```rust\nfn main() {}\n```\n");
    /// let view = markdown(&source, MarkdownOptions::default().code_header(true));
    /// ```
    pub fn code_header(mut self, show: bool) -> MarkdownOptions {
        self.code_header = show;
        self
    }

    /// Shows a link's destination in a tooltip while the pointer rests over
    /// the link, when `show` is `true`, as
    /// [`SpanStyle::hint`](smudge_text::SpanStyle::hint) describes. Links
    /// exist only with an [`on_link`](Self::on_link) handler, so without one
    /// no hint shows. Off by default.
    ///
    /// ```
    /// use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown};
    ///
    /// let source = MarkdownSource::new();
    /// source.push("Read [the guide](https://example.com/guide).\n");
    /// let options = MarkdownOptions::default()
    ///     .on_link(|destination| println!("open {destination}"))
    ///     .link_hints(true);
    /// let view = markdown(&source, options);
    /// ```
    pub fn link_hints(mut self, show: bool) -> MarkdownOptions {
        self.link_hints = show;
        self
    }

    /// Runs `handler` with a link's destination when the link is clicked,
    /// and keeps running its newest code across hot patches. Without a
    /// handler, links show as text.
    pub fn on_link(mut self, handler: impl Fn(&str) + 'static) -> MarkdownOptions {
        self.on_link = Some(Rc::new(smudge_core::hot::wrap1_ref::<str, (), _>(handler)));
        self
    }

    /// Resolves an image destination when the text holding it mounts.
    ///
    /// The resolver decides which destinations to load and how to load them.
    /// A ready image alone on its paragraph or list item displays at its
    /// natural size or shrinks to the text column's width, keeping its
    /// aspect ratio. A ready image inside prose, a heading, a link or a table
    /// cell shows in the line at its natural size, or scaled down to the
    /// text's width when it is wider, its bottom on the baseline. Until it
    /// is ready, or if it fails, the description shows as text, and it stays
    /// the text a screen reader reads and a copy takes.
    ///
    /// A streamed update resolves an image again only when its destination
    /// changes or it mounts again, for example after scrolling away.
    ///
    /// ```
    /// use smudge_markdown::MarkdownOptions;
    ///
    /// let options = MarkdownOptions::default().images(|destination| match destination {
    ///     "chart" => smudge_image::load_image("assets/chart.png"),
    ///     _ => smudge_image::load_image_bytes(Vec::new()),
    /// });
    /// ```
    pub fn images(mut self, resolve: impl Fn(&str) -> ImageSource + 'static) -> MarkdownOptions {
        self.images = Some(Rc::new(smudge_core::hot::wrap1_ref::<str, ImageSource, _>(
            resolve,
        )));
        self
    }

    /// Shows TeX math, which `resolve` renders, and keeps running its
    /// newest code across hot patches.
    ///
    /// Text between single dollar signs, `$x^2$`, is inline math, and
    /// between double ones, `$$x^2$$`, display math. `resolve` gets the TeX
    /// without its delimiters and its [`MathStyle`], and returns the image
    /// the math shows as, or `None` when it cannot render it. Inline math
    /// shows in its line, [`MathImage::depth`] below the baseline. Display
    /// math that is all its paragraph holds shows on its own, centered in
    /// the text column, and display math beside other text shows in the
    /// line. While the image loads, or when `resolve` returns `None` or the
    /// image fails, the math shows its source in the inline code style.
    /// Selection, copy and a screen reader read the source, delimiters
    /// included, either way. A paragraph resolves each piece of math once
    /// while it keeps it.
    ///
    /// Without this, dollar signs are text, since in prose they are more
    /// often money than math. It applies to this view alone. Another view
    /// of the same source shows the dollar signs as text.
    ///
    /// ```
    /// use smudge_markdown::{MarkdownOptions, MarkdownSource, MathImage, MathStyle, markdown};
    ///
    /// let source = MarkdownSource::new();
    /// source.push("The area is $\\pi r^2$.\n");
    /// let options = MarkdownOptions::default().math(|tex, style| {
    ///     let file = match style {
    ///         MathStyle::Inline => format!("math/inline/{tex}.png"),
    ///         MathStyle::Display => format!("math/display/{tex}.png"),
    ///     };
    ///     Some(MathImage {
    ///         image: smudge_image::load_image(file),
    ///         depth: 3.0,
    ///     })
    /// });
    /// let view = markdown(&source, options);
    /// ```
    pub fn math(
        mut self,
        resolve: impl Fn(&str, MathStyle) -> Option<MathImage> + 'static,
    ) -> MarkdownOptions {
        self.math = Some(Rc::new(smudge_core::hot::wrap1_ref::<
            (MathStyle, String),
            Option<MathImage>,
            _,
        >(move |(style, tex)| resolve(tex, *style))));
        self
    }
}

/// What a paragraph holds on its own, which decides how it shows.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Alone {
    /// One image, at this destination.
    Image(String),
    /// One piece of display math, of this TeX.
    Display(String),
    /// Anything else, which shows as text.
    Text,
}

/// The height a block is assumed to have before it is measured.
const ESTIMATE: f32 = 32.0;

/// How many times the paragraph's font size inline code is set at.
const INLINE_CODE_SCALE: f32 = 0.9;

/// How many times the font size a table column may grow to before its
/// cells wrap.
const COLUMN_CAP: f32 = 40.0;

/// The space between two blocks, and between the blocks inside a list
/// item or a quote.
const GAP: f32 = 8.0;

/// Shows `source` as one scrollable document, growing as it grows.
///
/// Use this for one long document. For many short documents inside a list,
/// use [`markdown_blocks`] so the outer list owns the vertical scroll.
///
/// The blocks render through a keyed virtual column, which mounts only the
/// blocks near the viewport and reports no list to the accessibility tree,
/// and sit in a selection scope, so the whole document selects and copies
/// across blocks. A closed block keeps its widgets, and the open one updates
/// its text in place.
///
/// Headings, paragraphs, emphasis, strong text, strikethrough, inline code
/// chips, links, lists, read-only task checkboxes, block quotes, code blocks,
/// thematic breaks and tables with aligned columns render.
/// HTML shows as its source. By default an image shows as its description.
/// Use [`MarkdownOptions::images`] to load images, and
/// [`MarkdownOptions::math`] to show TeX math.
///
/// A footnote reference, `[^label]`, shows as a superscript number that
/// links to its definition, `[^label]: text`, when the document defines its
/// label, and as its source otherwise. Footnotes are numbered in the order
/// they first show, which for a whole document is the order they are first
/// referred to, and the definitions show at the end
/// of the document, after a rule, each ending in a link back to its first
/// reference. A definition that nothing refers to does not show. While the
/// source streams, a definition that arrives later turns the references
/// before it into links, and a footnote keeps the number it showed with.
///
/// ```
/// use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown};
///
/// let reply = MarkdownSource::new();
/// let view = markdown(&reply, MarkdownOptions::default());
/// reply.push("**Done.** Three tests passed.\n");
/// ```
#[track_caller]
pub fn markdown(source: &MarkdownSource, options: MarkdownOptions) -> Element<Panel> {
    let keys = source.clone();
    let texts = source.clone();
    let rows = source.clone();
    let announce = options.announce;
    let math = options.math.is_some();
    if math {
        source.parse_math();
    }
    let options = Rc::new(MarkdownOptions {
        syntaxes: CodeSyntaxes::current(),
        ..options
    });
    let reveal = RwSignal::new(None);
    let reveal_row = reveal.clone();
    let reveal_source = source.clone();
    let jumps = Jumps::new(source, Some(reveal.clone()));
    let footnotes = Rc::clone(&jumps);
    let follow = options.follow.clone();
    let view = selection_scope_appending_revealing(
        move || keys.leaves(),
        move |leaf: &Leaf| texts.leaf_text_in(leaf, math),
        move |leaf: &Leaf| {
            // The keyboard request is deferred; it must not overwrite an
            // explicit footnote activation queued later in the same frame.
            if footnotes.row_pending() {
                return false;
            }
            let Some(row) = reveal_source.row_for_leaf(leaf) else {
                return false;
            };
            reveal_row.set(Some(row));
            true
        },
        follow,
        move || {
            let keys = rows.clone();
            let blocks = rows.clone();
            let jumps = Rc::clone(&jumps);
            let built = Rc::clone(&options);
            let column = virtual_column_keyed_revealing(
                move || keys.keys(),
                |key| *key,
                ESTIMATE,
                move |key| block_view(&blocks, *key, &built, &jumps),
                reveal.clone(),
            )
            .width(pct(100.0))
            .grow(1.0);
            match &options.follow {
                Some(follow) => column.follow_end(follow.clone()),
                None => column,
            }
        },
    );
    if announce {
        view.announcer(&block_announcer(source, math))
    } else {
        view
    }
}

/// Shows every block of `source` in a column with its natural height.
///
/// Use this for many short documents inside a list. For one long document,
/// use [`markdown`], which virtualizes its blocks and scrolls them itself.
/// This view mounts every block and grows as the source grows. It has no
/// scroll view of its own, though code blocks still scroll horizontally.
/// [`MarkdownOptions::follow_end`] is ignored. Set following on the outer
/// list instead. Links, images, footnotes, math and block announcements
/// behave as in [`markdown`].
///
/// Text selects and copies across blocks within this view, but not across
/// separate rows of the outer list.
///
/// Pass `transcript` as the app's build closure so the list is built
/// inside the app's owner.
///
/// ```
/// use std::rc::Rc;
///
/// use smudge_markdown::{MarkdownOptions, MarkdownSource, markdown_blocks};
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_core::style::px;
/// use smudge_widgets::{ScrollExt, virtual_list_keyed};
///
/// let reply = MarkdownSource::new();
/// reply.push("**Done.** Three tests passed.");
/// let shown = reply.clone();
/// let transcript = move || {
///     let messages: RwSignal<Rc<[(u64, MarkdownSource)]>> =
///         RwSignal::new(Rc::from([(1, shown.clone())]));
///     virtual_list_keyed(
///         move || messages.get(),
///         |(id, _)| *id,
///         64.0,
///         |(_, source)| markdown_blocks(source, MarkdownOptions::default()),
///     )
///     .height(px(480.0))
///     .follow_end(RwSignal::new(true))
/// };
///
/// reply.push("\n\nThe reply keeps growing.");
/// ```
#[track_caller]
pub fn markdown_blocks(source: &MarkdownSource, options: MarkdownOptions) -> Element<Panel> {
    let keys = source.clone();
    let texts = source.clone();
    let rows = source.clone();
    let announce = options.announce;
    let math = options.math.is_some();
    if math {
        source.parse_math();
    }
    let options = Rc::new(MarkdownOptions {
        syntaxes: CodeSyntaxes::current(),
        ..options
    });
    let view = selection_scope_appending(
        move || keys.leaves(),
        move |leaf: &Leaf| texts.leaf_text_in(leaf, math),
        move || {
            let keys = rows.clone();
            let blocks = rows.clone();
            let options = Rc::clone(&options);
            let jumps = Jumps::new(&rows, None);
            for_each(
                move || keys.keys().to_vec(),
                |key| *key,
                move |key| block_view(&blocks, key, &options, &jumps),
            )
            .column()
            .width(pct(100.0))
            .shrink(0.0)
        },
    )
    .shrink(0.0);
    if announce {
        view.announcer(&block_announcer(source, math))
    } else {
        view
    }
}

/// An announcer that speaks each block of `source` as it completes, from
/// the blocks complete when it is made on, and from the first block of
/// each document after a clear.
fn block_announcer(source: &MarkdownSource, math: bool) -> Announcer {
    let announcer = Announcer::new();
    let speaker = announcer.clone();
    let source = source.clone();
    let spoken = Cell::new((source.generation(), source.complete_untracked()));
    RenderEffect::new(move || {
        let complete = source.complete();
        let generation = source.generation();
        let (seen, from) = spoken.get();
        let from = if seen == generation { from } else { 0 };
        for index in from..complete {
            speaker.announce(source.block_text(index, math), Politeness::Polite);
        }
        spoken.set((generation, from.max(complete)));
    });
    announcer
}

/// Where a click on a footnote link goes: the definition of the footnote of
/// a number, or its first reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Jump {
    /// The definition of the footnote of this number.
    Definition(u32),
    /// The first reference to the footnote of this number.
    Reference(u32),
}

#[derive(Clone, Copy)]
struct JumpRequest {
    jump: Jump,
    count: u64,
    row: BlockKey,
}

/// The footnotes one view shows and the jumps between them.
struct Jumps {
    /// The source the view shows.
    source: MarkdownSource,
    /// The footnotes that show.
    footnotes: RwSignal<Rc<Footnotes>>,
    /// The jump asked for last, with how many were asked for by then, so
    /// a row that mounts later does not take an old jump again.
    target: RwSignal<Option<JumpRequest>>,
    /// The count of the last jump a widget brought into view.
    served: Cell<u64>,
    /// The row the view's virtual column brings into view, when it has
    /// one, since the jump's widget may not be mounted.
    rows: Option<RwSignal<Option<BlockKey>>>,
}

impl Jumps {
    /// The jumps of a view of `source` whose column brings the row `rows`
    /// holds into view, if it is virtual.
    fn new(source: &MarkdownSource, rows: Option<RwSignal<Option<BlockKey>>>) -> Rc<Jumps> {
        Rc::new(Jumps {
            source: source.clone(),
            footnotes: source.footnotes(),
            target: RwSignal::new(None),
            served: Cell::new(0),
            rows,
        })
    }

    /// Gives an explicit jump priority only while the list's row request
    /// is in flight. The list also consumes requests for rows that vanished.
    fn row_pending(&self) -> bool {
        let Some(rows) = &self.rows else {
            return false;
        };
        let Some(target) = self.target.read(|target| *target) else {
            return false;
        };
        self.unserved(target) && rows.read(|row| *row == Some(target.row))
    }

    fn unserved(&self, target: JumpRequest) -> bool {
        target.row.generation == self.source.generation() && target.count > self.served.get()
    }

    /// Brings the place `jump` names into view.
    fn go(&self, jump: Jump) {
        let row = self.footnotes.with(|footnotes| {
            footnotes
                .notes
                .iter()
                .find(|note| match jump {
                    Jump::Definition(number) | Jump::Reference(number) => note.number == number,
                })
                .map(|note| match jump {
                    Jump::Definition(_) => NOTES,
                    Jump::Reference(_) => note.reference.0,
                })
        });
        let Some(start) = row else {
            return;
        };
        let row = BlockKey {
            generation: self.source.generation(),
            start,
        };
        if let Some(rows) = &self.rows {
            rows.set(Some(row));
        }
        let count = self
            .target
            .read(|target| target.map_or(0, |target| target.count))
            + 1;
        self.target.set(Some(JumpRequest { jump, count, row }));
    }

    /// The rectangle a widget that `holds` the place of a jump brings into
    /// view, once for each jump to it, which tracks the jumps.
    fn reveal(&self, holds: impl Fn(Jump) -> bool) -> Option<Rect> {
        let target = self.target.get()?;
        if !self.unserved(target) || !holds(target.jump) {
            return None;
        }
        self.served.set(target.count);
        Some(Rect::new(0.0, 0.0, 1.0, 1.0))
    }
}

/// The row of the block `key` names.
fn block_view(
    source: &MarkdownSource,
    key: BlockKey,
    options: &Rc<MarkdownOptions>,
    jumps: &Rc<Jumps>,
) -> AnyElement {
    if key.start == NOTES {
        return notes_view(source, key, options, jumps).into_any();
    }
    let Some(nodes) = source.nodes(key, options.math.is_some()) else {
        return panel().into_any();
    };
    let view = View {
        nodes,
        block: key,
        options: Rc::clone(options),
        jumps: Rc::clone(jumps),
    };
    view.children(Rc::from([]))
        .padding_xy(Size {
            width: 0.0,
            height: GAP / 2.0,
        })
        .into_any()
}

/// The footnotes at the end of the document: a rule, then each footnote
/// that shows, by number, ending with a link back to its first reference.
fn notes_view(
    source: &MarkdownSource,
    key: BlockKey,
    options: &Rc<MarkdownOptions>,
    jumps: &Rc<Jumps>,
) -> Element<Panel> {
    let footnotes = jumps.footnotes.clone();
    let source = source.clone();
    let options = Rc::clone(options);
    let jumps = Rc::clone(jumps);
    let notes = for_each(
        move || {
            footnotes.with(|footnotes| {
                footnotes
                    .notes
                    .iter()
                    .map(|note| {
                        (
                            note.number,
                            note.definition.0,
                            Rc::clone(&note.definition.1),
                        )
                    })
                    .collect()
            })
        },
        |entry| entry.clone(),
        move |(number, start, path)| {
            let block = BlockKey {
                generation: key.generation,
                start,
            };
            let Some(nodes) = source.nodes(block, options.math.is_some()) else {
                return panel().into_any();
            };
            let view = View {
                nodes,
                block,
                options: Rc::clone(&options),
                jumps: Rc::clone(&jumps),
            };
            let back = Rc::clone(&jumps);
            let reveal = Rc::clone(&jumps);
            row()
                .width(pct(100.0))
                .gap(Size {
                    width: 6.0,
                    height: 0.0,
                })
                .child(label(format!("{number}.")).min_width(px(22.0)).shrink(0.0))
                .child(view.children(path).grow(1.0).shrink(1.0))
                .child(
                    rich_text(move || {
                        let back = Rc::clone(&back);
                        Rc::from([Span::link(BACK, move || back.go(Jump::Reference(number)))])
                    })
                    .shrink(0.0)
                    .padding_edges(EdgeValues::Logical {
                        top: 0.0,
                        bottom: 0.0,
                        start: 0.0,
                        end: SCROLLBAR_WIDTH,
                    }),
                )
                .reveal(move || reveal.reveal(|jump| jump == Jump::Definition(number)))
                .into_any()
        },
    )
    .column()
    .gap(Size {
        width: 0.0,
        height: GAP / 2.0,
    })
    .width(pct(100.0));
    panel()
        .column()
        .width(pct(100.0))
        .gap(Size {
            width: 0.0,
            height: GAP,
        })
        .padding_xy(Size {
            width: 0.0,
            height: GAP / 2.0,
        })
        .child(
            panel()
                .width(pct(100.0))
                .height(px(1.0))
                .background(ColorToken::BORDER),
        )
        .child(notes)
}

/// The text of the link at the end of a footnote back to its first
/// reference.
const BACK: &str = "^";

/// What every widget of one block's row reads from.
#[derive(Clone)]
struct View {
    /// The block's nodes.
    nodes: RwSignal<Rc<[Node]>>,
    /// The block's key, which names its leaves.
    block: BlockKey,
    /// The view's options.
    options: Rc<MarkdownOptions>,
    /// The footnotes the view shows and the jumps between them.
    jumps: Rc<Jumps>,
}

/// What kind of node sits at a place, which decides the widget built for
/// it, so a node that changes kind gets a new widget.
fn kind(node: &Node) -> u8 {
    match node {
        Node::Heading { level, .. } => *level,
        Node::Paragraph { .. } => 10,
        Node::Text { .. } => 11,
        Node::List { start: None, .. } => 12,
        Node::List { start: Some(_), .. } => 13,
        Node::Quote { .. } => 14,
        Node::Code { .. } => 15,
        Node::Html { .. } => 16,
        Node::Rule => 17,
        Node::Table { .. } => 18,
        Node::Footnote { .. } => 19,
    }
}

impl View {
    /// A column of the nodes the container at `path` holds, which mounts a
    /// widget for each node once and again only when its kind or its start
    /// in the source changes.
    ///
    /// Columns that can contain pictures may shrink below their content
    /// minimum, so a picture's natural width cannot force the column wider.
    /// Without a resolver, the text column keeps its usual minimum.
    fn children(&self, path: Rc<[u32]>) -> Element<Slot> {
        let nodes = self.nodes.clone();
        let at = Rc::clone(&path);
        let view = self.clone();
        let children = for_each(
            move || {
                nodes.with(|nodes| {
                    children_at(nodes, &at)
                        .map(|children| {
                            children
                                .iter()
                                .enumerate()
                                .map(|(index, node)| (index as u32, kind(node), node_start(node)))
                                .collect()
                        })
                        .unwrap_or_default()
                })
            },
            |entry| *entry,
            move |(index, _, _)| {
                let mut child: Vec<u32> = path.to_vec();
                child.push(index);
                view.node(Rc::from(child))
            },
        )
        .column()
        .gap(Size {
            width: 0.0,
            height: GAP,
        })
        .width(pct(100.0));
        if self.options.images.is_some() {
            children.min_width(px(0.0))
        } else {
            children
        }
    }

    /// The widget of the node at `path`.
    fn node(&self, path: Rc<[u32]>) -> AnyElement {
        let node = self.nodes.read(|nodes| node_at(nodes, &path).cloned());
        let Some(node) = node else {
            return panel().into_any();
        };
        let base = current_text_style().size;
        match node {
            Node::Heading { level, .. } => {
                let scale = [2.0, 1.6, 1.3, 1.15, 1.0, 0.9][usize::from(level.clamp(1, 6)) - 1];
                self.leaf(path, scale)
                    .text_size(base * scale)
                    .weight(FontWeight::BOLD)
                    .role(Role::Heading)
                    .accessible_level(usize::from(level.clamp(1, 6)))
                    .into_any()
            }
            Node::Paragraph { .. } | Node::Text { .. } => {
                if self.options.images.is_some() || self.options.math.is_some() {
                    self.image_or_leaf(path).into_any()
                } else {
                    self.leaf(path, 1.0).into_any()
                }
            }
            Node::Footnote { .. } => panel().hidden(true).into_any(),
            Node::Html { .. } => self.leaf(path, 1.0).into_any(),
            // A long line of code scrolls sideways rather than wrapping,
            // and a vertical wheel over it scrolls the document on. The
            // top and bottom padding sit inside the view, where its
            // scrollbar runs below the text rather than over the last line.
            Node::Code { .. } => {
                let block = panel()
                    .width(pct(100.0))
                    .padding_xy(Size {
                        width: 8.0,
                        height: 0.0,
                    })
                    .corner_radius(RadiusToken::MEDIUM)
                    .background(ColorToken::SURFACE_HOVER);
                let lines = scroll(self.code_lines(Rc::clone(&path)))
                    .axis(ScrollAxis::Horizontal)
                    .padding_xy(Size {
                        width: 0.0,
                        height: 8.0,
                    });
                if self.options.code_header {
                    block
                        .column()
                        .child(self.code_header(path))
                        .child(sideways(lines))
                        .into_any()
                } else {
                    block.child(sideways(lines)).into_any()
                }
            }
            Node::Rule => panel()
                .width(pct(100.0))
                .height(px(1.0))
                .background(ColorToken::BORDER)
                .into_any(),
            Node::Quote { .. } => row()
                .width(pct(100.0))
                .gap(Size {
                    width: 10.0,
                    height: 0.0,
                })
                .align_items(Align::Stretch)
                .child(panel().width(px(3.0)).background(ColorToken::BORDER))
                .child(self.children(path).grow(1.0))
                .into_any(),
            Node::List { start, .. } => self.list(path, start).into_any(),
            Node::Table { .. } => self.table(path).into_any(),
        }
    }

    /// The language and copy button above the code block at `path`.
    fn code_header(&self, path: Rc<[u32]>) -> Element<Panel> {
        let nodes = self.nodes.clone();
        let at = Rc::clone(&path);
        let language = label(move || {
            nodes.with(|nodes| match node_at(nodes, &at) {
                Some(Node::Code { language, .. }) => language.clone().unwrap_or_default(),
                _ => String::new(),
            })
        })
        .text_color(ColorToken::TEXT_MUTED);
        let nodes = self.nodes.clone();
        let copy = button("Copy").on_press(move || {
            let text = nodes.with(|nodes| match node_at(nodes, &path) {
                Some(Node::Code { text, .. }) => {
                    let mut text = text.text();
                    if text.ends_with('\n') {
                        text.pop();
                    }
                    Some(text)
                }
                _ => None,
            });
            if let Some(text) = text {
                smudge_core::clipboard::with(|clipboard| clipboard.try_set(text));
            }
        });
        row()
            .width(pct(100.0))
            .padding_xy(Size {
                width: 0.0,
                height: 6.0,
            })
            .justify_content(Justify::SpaceBetween)
            .align_items(Align::Center)
            .child(language)
            .child(copy)
    }

    /// A keyed column whose leaves each shape one code line.
    ///
    /// The lines sit in a block rather than a flex column. Each container
    /// around a code block asks the column for its size under its own
    /// constraints, and a flex column that changed answers every such
    /// question by sizing each line again. A block asks an unchanged line
    /// the same few questions every time, which the layout engine answers
    /// from what it kept, so a push that adds a line measures little more
    /// than the new line.
    ///
    /// Each line reads its own text signal. The block writes a line's
    /// signal only when that line's text changes, which while the block
    /// streams is the last line before a push and the lines it adds, so a
    /// push recomputes those lines and not the others.
    fn code_lines(&self, path: Rc<[u32]>) -> Element<Slot> {
        let lines = Rc::new(RefCell::new(CodeLines {
            owner: Owner::current(),
            ..CodeLines::default()
        }));
        let count = RwSignal::new(0usize);
        let nodes = self.nodes.clone();
        let at = Rc::clone(&path);
        let written = Rc::clone(&lines);
        let total = count.clone();
        let syntaxes = self.options.syntaxes.clone();
        RenderEffect::new(move || {
            let code = nodes.with(|nodes| match node_at(nodes, &at) {
                Some(Node::Code { text, language, .. }) => Some((text.clone(), language.clone())),
                _ => None,
            });
            let len = written.borrow_mut().update(code, &syntaxes);
            if total.read(|total| *total != len) {
                total.set(len);
            }
        });
        let view = self.clone();
        let style = current_text_style();
        for_each(
            move || (0..count.get() as u32).collect(),
            |line| *line,
            move |line| {
                let text = lines
                    .borrow()
                    .texts
                    .get(line as usize)
                    .cloned()
                    .unwrap_or_else(|| RwSignal::new(Rc::from([])));
                let mut line_path = path.to_vec();
                line_path.push(line);
                view.code_line(&line_path, text)
                    .min_height(px(style.size * style.line_height))
            },
        )
        .display(Display::Block)
        .align_items(Align::Start)
    }

    /// One code line at `path`, selectable as one leaf, showing `text`.
    fn code_line(&self, path: &[u32], text: RwSignal<Rc<[Span]>>) -> Element<RichText> {
        let key = self
            .nodes
            .read(|nodes| leaf_at(self.block.generation, nodes, path));
        let line = rich_text(move || text.get());
        match key {
            Some(key) => line.selectable(key),
            None => line,
        }
    }

    /// A list's items, each a marker beside the item's nodes.
    fn list(&self, path: Rc<[u32]>, start: Option<u64>) -> Element<Slot> {
        let nodes = self.nodes.clone();
        let at = Rc::clone(&path);
        let view = self.clone();
        for_each(
            move || {
                nodes.with(|nodes| match node_at(nodes, &at) {
                    Some(Node::List { items, .. }) => items
                        .iter()
                        .enumerate()
                        .map(|(index, item)| (index as u32, item.task))
                        .collect(),
                    _ => Vec::new(),
                })
            },
            |item| *item,
            move |(item, task)| {
                let marker = match task {
                    Some(checked) => task_marker(checked).into_any(),
                    None => {
                        let marker = match start {
                            Some(first) => format!("{}.", first + u64::from(item)),
                            None => String::from("•"),
                        };
                        label(marker).min_width(px(22.0)).shrink(0.0).into_any()
                    }
                };
                let mut inside: Vec<u32> = path.to_vec();
                inside.push(item);
                let inside: Rc<[u32]> = Rc::from(inside);
                let row = row()
                    .width(pct(100.0))
                    .gap(Size {
                        width: 6.0,
                        height: 0.0,
                    })
                    .child(marker)
                    .child(view.children(Rc::clone(&inside)).grow(1.0).shrink(1.0));
                match task {
                    Some(checked) => {
                        let nodes = view.nodes.clone();
                        row.role(Role::CheckBox)
                            .accessible_checked(checked)
                            .accessible_label(move || {
                                nodes.with(|nodes| {
                                    children_at(nodes, &inside)
                                        .unwrap_or_default()
                                        .iter()
                                        .enumerate()
                                        .filter_map(|(index, node)| match node {
                                            Node::Code { text, .. } => {
                                                let mut text = text.text();
                                                if text.ends_with('\n') {
                                                    text.pop();
                                                }
                                                Some(text)
                                            }
                                            _ => {
                                                let mut at = inside.to_vec();
                                                at.push(index as u32);
                                                inlines_at(nodes, &at).map(|runs| {
                                                    runs.into_iter()
                                                        .map(|run| run.text)
                                                        .collect::<String>()
                                                })
                                            }
                                        })
                                        .collect::<Vec<_>>()
                                        .join("\n")
                                })
                            })
                    }
                    None => row,
                }
            },
        )
        .column()
        .gap(Size {
            width: 0.0,
            height: GAP / 2.0,
        })
        .width(pct(100.0))
    }

    /// A table's cells, the header row first, in a grid whose columns are
    /// as wide as their widest cell up to [`COLUMN_CAP`] times the font
    /// size, inside a horizontal scroll for a table wider than the view.
    fn table(&self, path: Rc<[u32]>) -> Element<Panel> {
        let nodes = self.nodes.clone();
        let at = Rc::clone(&path);
        let columns_at = Rc::clone(&path);
        let columns_of = self.nodes.clone();
        let view = self.clone();
        let cap = current_text_style().size * COLUMN_CAP;
        let grid = for_each(
            move || {
                nodes.with(|nodes| match node_at(nodes, &at) {
                    Some(Node::Table { head, rows, .. }) => std::iter::once(head)
                        .chain(rows.iter())
                        .enumerate()
                        .flat_map(|(row, cells)| {
                            (0..cells.len() as u32).map(move |column| (row as u32, column))
                        })
                        .collect(),
                    _ => Vec::new(),
                })
            },
            |entry| *entry,
            move |(row_index, column)| {
                let mut cell: Vec<u32> = path.to_vec();
                cell.extend([row_index, column]);
                let text = view.leaf(Rc::from(cell), 1.0);
                let text = if row_index == 0 {
                    text.weight(FontWeight::BOLD)
                } else {
                    text
                };
                let nodes = view.nodes.clone();
                let at = Rc::clone(&path);
                panel()
                    .justify_content(move || {
                        nodes.with(|nodes| match node_at(nodes, &at) {
                            Some(Node::Table { alignments, .. }) => {
                                match alignments.get(column as usize) {
                                    Some(Alignment::Center) => Justify::Center,
                                    Some(Alignment::Right) => Justify::End,
                                    _ => Justify::Start,
                                }
                            }
                            _ => Justify::Start,
                        })
                    })
                    .align_items(Align::Start)
                    .max_width(px(cap))
                    .padding(px(6.0))
                    .border(1.0)
                    .border_color(ColorToken::BORDER)
                    .child(text)
            },
        )
        .display(Display::Grid)
        .grid_columns(move || {
            columns_of.with(|nodes| match node_at(nodes, &columns_at) {
                Some(Node::Table { head, .. }) => vec![Track::MaxContent; head.len()],
                _ => Vec::new(),
            })
        })
        .border(1.0)
        .border_color(ColorToken::BORDER);
        sideways(scroll(grid).axis(ScrollAxis::Horizontal))
    }

    /// Shows the paragraph at `path` as a picture while it holds one image
    /// alone, as a display while it holds one piece of display math alone,
    /// and as text otherwise. A picture or a display keeps its mounted
    /// source while its destination or its TeX stays the same.
    fn image_or_leaf(&self, path: Rc<[u32]>) -> Element<Slot> {
        let nodes = self.nodes.clone();
        let at = Rc::clone(&path);
        let view = self.clone();
        let images = self.options.images.is_some();
        let math = self.options.math.is_some();
        for_each(
            move || {
                vec![nodes.with(|nodes| match node_at(nodes, &at) {
                    Some(Node::Paragraph { image, text, .. } | Node::Text { image, text, .. }) => {
                        match (image, text.as_slice()) {
                            (Some(destination), _) if images => Alone::Image(destination.clone()),
                            (
                                None,
                                [
                                    Inline {
                                        math: Some((MathStyle::Display, tex)),
                                        ..
                                    },
                                ],
                            ) if math => Alone::Display(tex.clone()),
                            _ => Alone::Text,
                        }
                    }
                    _ => Alone::Text,
                })]
            },
            Alone::clone,
            move |alone| match (alone, &view.options.images, &view.options.math) {
                (Alone::Image(destination), Some(resolve), _) => view
                    .picture(Rc::clone(&path), Some(resolve(&destination)), false)
                    .into_any(),
                (Alone::Display(tex), _, Some(resolve)) => {
                    let image = match Owner::widget_binding() {
                        Some(owner) => owner.with(|| resolve(&(MathStyle::Display, tex))),
                        None => resolve(&(MathStyle::Display, tex)),
                    };
                    view.picture(Rc::clone(&path), image.map(|math| math.image), true)
                        .into_any()
                }
                _ => view.leaf(Rc::clone(&path), 1.0).into_any(),
            },
        )
        .column()
        .width(pct(100.0))
    }

    /// Shows the text of the paragraph at `path` until the pixels of
    /// `source` can replace it, centered in the column when `centered` is
    /// set.
    fn picture(
        &self,
        path: Rc<[u32]>,
        source: Option<ImageSource>,
        centered: bool,
    ) -> Element<Panel> {
        let Some(source) = source else {
            return panel()
                .column()
                .width(pct(100.0))
                .child(self.leaf_with(path, 1.0, false));
        };
        let read = source.clone();
        let width = Memo::new(move || {
            read.image()
                .map(|image| image.natural_size().0 as f32 / window::scale())
        });
        let fallback = width.clone();
        let ready = width.clone();
        let nodes = self.nodes.clone();
        let alt_at = Rc::clone(&path);
        panel()
            .column()
            .width(pct(100.0))
            .align_items(if centered {
                Align::Center
            } else {
                Align::Stretch
            })
            .child(
                self.leaf_with(path, 1.0, false)
                    .hidden(move || fallback.get().is_some()),
            )
            .child(
                image(source)
                    .role(Role::Image)
                    .accessible_label(move || {
                        nodes.with(|nodes| {
                            inlines_at(nodes, &alt_at)
                                .unwrap_or_default()
                                .into_iter()
                                .map(|run| run.text)
                                .collect::<String>()
                        })
                    })
                    .width(pct(100.0))
                    .max_width(move || px(width.get().unwrap_or(0.0)))
                    .hidden(move || ready.get().is_none()),
            )
    }

    /// The paragraph of text at `path`, selectable as one leaf, whose runs
    /// update in place while the block stays open, set at `scale` times the
    /// ambient font size.
    fn leaf(&self, path: Rc<[u32]>, scale: f32) -> Element<RichText> {
        self.leaf_with(path, scale, true)
    }

    /// The paragraph [`View::leaf`] builds, which shows the images inside
    /// it in its text when `inline_images` is set and the view resolves
    /// images, and their descriptions otherwise.
    fn leaf_with(&self, path: Rc<[u32]>, scale: f32, inline_images: bool) -> Element<RichText> {
        let nodes = self.nodes.clone();
        let at = Rc::clone(&path);
        let runs =
            Memo::new(move || nodes.with(|nodes| inlines_at(nodes, &at).unwrap_or_default()));
        let key = self
            .nodes
            .read(|nodes| leaf_at(self.block.generation, nodes, &path));
        let inlines = Inlines {
            on_link: self.options.on_link.clone(),
            link_hints: self.options.link_hints,
            code_chips: key.as_ref().is_none_or(|leaf| leaf.line.is_none()),
            code_size: current_text_style().size * scale * INLINE_CODE_SCALE,
            images: self.options.images.clone().filter(|_| inline_images),
            loaded: RefCell::new(Vec::new()),
            math: self.options.math.clone().filter(|_| inline_images),
            maths: RefCell::new(Vec::new()),
            jumps: Rc::clone(&self.jumps),
        };
        let text = rich_text(move || runs.with(|runs| inlines.spans(runs)));
        let Some(key) = key else {
            return text;
        };
        let jumps = Rc::clone(&self.jumps);
        let place = (key.at, key.cell);
        let start = self.block.start;
        selectable_rich_text_with_reveal(text, key, move || {
            jumps.reveal(|jump| match jump {
                Jump::Reference(number) => jumps.footnotes.with(|footnotes| {
                    footnotes
                        .notes
                        .iter()
                        .any(|note| note.number == number && note.reference == (start, place))
                }),
                Jump::Definition(_) => false,
            })
        })
    }
}

/// How a paragraph turns its runs into spans.
struct Inlines {
    /// What a click on a link runs.
    on_link: Option<LinkHandler>,
    /// Whether a link shows its destination as a hint.
    link_hints: bool,
    /// Whether inline code sits on a chip at its smaller size, which it
    /// does outside code blocks.
    code_chips: bool,
    /// The font size of inline code.
    code_size: f32,
    /// How the paragraph resolves the images inside it, or `None` to show
    /// their descriptions.
    images: Option<ImageResolver>,
    /// The source of each image destination in the paragraph, resolved once
    /// while the destination stays.
    loaded: RefCell<Vec<(String, ImageSource)>>,
    /// How the paragraph renders the math inside it, or `None` to show its
    /// source.
    math: Option<MathResolver>,
    /// What each piece of math in the paragraph resolved to, resolved once
    /// while the paragraph keeps it.
    maths: RefCell<Vec<ResolvedMath>>,
    /// The footnotes the view shows and the jumps between them.
    jumps: Rc<Jumps>,
}

/// The text of each line of one code block, as its lines last showed it.
#[derive(Default)]
struct CodeLines {
    /// The block's owner, under which every line signal is created, so the
    /// signals are disposed with the block. A line dropped by a shorter
    /// text stays owned by the block until then, since a signal has no
    /// dispose of its own.
    owner: Option<Owner>,
    /// The code text and language the lines were last read from.
    code: Option<(CodeText, Option<String>)>,
    /// One signal per line, holding the line's styled text.
    texts: Vec<RwSignal<Rc<[Span]>>>,
}

impl CodeLines {
    /// Brings the line signals up to `code` and returns its line count.
    ///
    /// When `code` is the text read last time, appending left every line
    /// unchanged but the last one read, so only that line and the lines
    /// after it are read again. Otherwise every line is.
    fn update(
        &mut self,
        code: Option<(CodeText, Option<String>)>,
        syntaxes: &CodeSyntaxes,
    ) -> usize {
        let len = code.as_ref().map_or(0, |(code, _)| code.lines_len());
        let appended = matches!((&self.code, &code),
            (Some((old, old_language)), Some((new, new_language)))
                if old.shares(new) && old_language == new_language);
        let from = if appended {
            self.texts.len().saturating_sub(1)
        } else {
            0
        };
        self.texts.truncate(len);
        if let Some((code, language)) = &code {
            for index in from..len {
                let text = code.spans(index, language.as_deref(), syntaxes);
                match self.texts.get(index) {
                    Some(line) => {
                        if line.read(|line| !Rc::ptr_eq(line, &text) && *line != text) {
                            line.set(text);
                        }
                    }
                    None => {
                        let line = match &self.owner {
                            Some(owner) => owner.with(|| RwSignal::new(text)),
                            None => RwSignal::new(text),
                        };
                        self.texts.push(line);
                    }
                }
            }
        }
        self.code = code;
        len
    }
}

impl Inlines {
    /// The spans that show `runs`. The runs of one link share one handler,
    /// so the paragraph keeps them one link where styles divide it.
    ///
    /// The runs of an image that has loaded join into one span that shows
    /// the image in place of its description.
    ///
    /// A footnote reference whose footnote shows is a link to it, its number
    /// in superscript digits, and otherwise its source. Inside a link, a
    /// footnote that shows takes the press, rather than the link. Math that has
    /// rendered shows as its image, and otherwise as its source in the
    /// inline code style.
    fn spans(&self, runs: &[Inline]) -> Rc<[Span]> {
        let mut current: Option<(u32, Rc<dyn Fn()>)> = None;
        let footnotes = runs
            .iter()
            .any(|run| run.footnote.is_some())
            .then(|| self.jumps.footnotes.get());
        let plain: Vec<Span> = runs
            .iter()
            .map(|run| {
                if let Some(footnotes) = &footnotes
                    && let Some(span) = self.footnote(run, footnotes)
                {
                    return span;
                }
                if let Some(span) = self.math(run) {
                    return span;
                }
                let link = match (&run.link, &self.on_link) {
                    (Some(dest), Some(on_link)) => match &current {
                        Some((number, open)) if *number == run.link_number => Some(Rc::clone(open)),
                        _ => {
                            let dest = dest.clone();
                            let on_link = Rc::clone(on_link);
                            let open: Rc<dyn Fn()> = Rc::new(move || on_link(&dest));
                            current = Some((run.link_number, Rc::clone(&open)));
                            Some(open)
                        }
                    },
                    _ => None,
                };
                Span::new(
                    run.text.clone(),
                    SpanStyle {
                        weight: run.strong.then_some(FontWeight::BOLD),
                        italic: run.emphasis,
                        monospace: run.code,
                        size: (run.code && self.code_chips).then_some(self.code_size),
                        hint: run
                            .link
                            .as_deref()
                            .filter(|_| self.link_hints)
                            .map(Rc::from),
                        background: (run.code && self.code_chips)
                            .then_some(ColorToken::SURFACE_HOVER.into()),
                        strikethrough: run.strikethrough,
                        link,
                        ..SpanStyle::default()
                    },
                )
            })
            .collect();
        let mut spans: Vec<Span> = Vec::with_capacity(runs.len());
        let mut shown_image = 0;
        for (run, mut span) in runs.iter().zip(plain) {
            let image = run
                .image
                .as_deref()
                .and_then(|destination| self.image(destination));
            match (image, spans.last_mut()) {
                (Some(_), Some(last)) if shown_image == run.image_number => {
                    last.text.push_str(&run.text);
                }
                (Some(image), _) => {
                    span.image = Some(image);
                    shown_image = run.image_number;
                    spans.push(span);
                }
                (None, _) => {
                    shown_image = 0;
                    spans.push(span);
                }
            }
        }
        if self.images.is_some() {
            self.loaded.borrow_mut().retain(|(destination, _)| {
                runs.iter()
                    .any(|run| run.image.as_deref() == Some(destination.as_str()))
            });
        }
        if self.math.is_some() {
            self.maths
                .borrow_mut()
                .retain(|(query, _)| runs.iter().any(|run| run.math.as_ref() == Some(query)));
        }
        Rc::from(spans)
    }

    /// The link of the footnote reference `run`, or `None` when the run is
    /// not one or its footnote does not show, and it shows as its text.
    fn footnote(&self, run: &Inline, footnotes: &Footnotes) -> Option<Span> {
        let number = footnotes.number(run.footnote.as_deref()?)?;
        let jumps = Rc::clone(&self.jumps);
        Some(Span::link(run_text(run, footnotes), move || {
            jumps.go(Jump::Definition(number))
        }))
    }

    /// The span of the math `run`: its image once it has rendered, and its
    /// source in the inline code style until then, or `None` when the run
    /// is not math.
    fn math(&self, run: &Inline) -> Option<Span> {
        let query = run.math.as_ref()?;
        let source = Span::new(
            run.text.clone(),
            SpanStyle {
                monospace: true,
                size: self.code_chips.then_some(self.code_size),
                background: self.code_chips.then_some(ColorToken::SURFACE_HOVER.into()),
                ..SpanStyle::default()
            },
        );
        let Some(resolve) = &self.math else {
            return Some(source);
        };
        let known = self
            .maths
            .borrow()
            .iter()
            .find(|(known, _)| known == query)
            .map(|(_, math)| math.clone());
        let math = match known {
            Some(math) => math,
            None => {
                let math = match Owner::widget_binding() {
                    Some(owner) => owner.with(|| resolve(query)),
                    None => resolve(query),
                };
                self.maths.borrow_mut().push((query.clone(), math.clone()));
                math
            }
        };
        let Some(math) = math else {
            return Some(source);
        };
        let Some(image) = math.image.image() else {
            return Some(source);
        };
        let scale = window::scale();
        let (width, height) = image.natural_size();
        Some(Span {
            text: run.text.clone(),
            style: SpanStyle::default(),
            image: Some(InlineImage {
                size: Size {
                    width: width as f32 / scale,
                    height: height as f32 / scale,
                },
                image,
                descent: math.depth,
            }),
        })
    }

    /// The image at `destination` sized in logical pixels, once it has
    /// loaded. The first call for a destination resolves it under the
    /// paragraph's widget, so the load lives as long as the paragraph keeps
    /// the destination.
    fn image(&self, destination: &str) -> Option<InlineImage> {
        let resolve = self.images.as_ref()?;
        let known = self
            .loaded
            .borrow()
            .iter()
            .find(|(known, _)| known == destination)
            .map(|(_, source)| source.clone());
        let source = match known {
            Some(source) => source,
            None => {
                let source = match Owner::widget_binding() {
                    Some(owner) => owner.with(|| resolve(destination)),
                    None => resolve(destination),
                };
                self.loaded
                    .borrow_mut()
                    .push((destination.to_owned(), source.clone()));
                source
            }
        };
        let image = source.image()?;
        let scale = window::scale();
        let (width, height) = image.natural_size();
        Some(InlineImage::new(
            image,
            Size {
                width: width as f32 / scale,
                height: height as f32 / scale,
            },
        ))
    }
}

/// A full-width box around a sideways scroller, which stays as wide as its
/// content up to the box's width. The box's one grid column starts at zero
/// width, so a long line or a wide table never widens a parent that keeps
/// at least its content's narrowest width, and it still asks for the
/// scroller's full width from a parent that fits its content.
fn sideways(scroller: impl IntoElement) -> Element<Panel> {
    panel()
        .width(pct(100.0))
        .display(Display::Grid)
        .grid_columns(vec![Track::MinMax(TrackSize::Px(0.0), TrackSize::Fr(1.0))])
        .child(panel().child(scroller))
}

/// A read-only task indicator, matching the checkbox colors without its actions.
fn task_marker(checked: bool) -> Element<Panel> {
    let fill = if checked {
        ColorToken::ACCENT
    } else {
        ColorToken::SURFACE
    };
    let border = if checked {
        ColorToken::ACCENT
    } else {
        ColorToken::BORDER
    };
    panel().width(px(22.0)).shrink(0.0).child(
        row()
            .width(px(16.0))
            .height(px(16.0))
            .border(1.5)
            .corner_radius(RadiusToken::SMALL)
            .background(fill)
            .border_color(border)
            .justify_content(Justify::Center)
            .align_items(Align::Center)
            .child(
                canvas(move |painter| {
                    if checked {
                        let color = painter.theme().color(ColorToken::ACCENT_TEXT);
                        let path = Path::new()
                            .move_to(Point { x: 2.0, y: 6.0 })
                            .line_to(Point { x: 5.0, y: 9.0 })
                            .line_to(Point { x: 10.0, y: 3.0 });
                        painter.stroke(
                            &path,
                            Stroke::new(1.8, color)
                                .with_cap(LineCap::Round)
                                .with_join(LineJoin::Round),
                        );
                    }
                })
                .width(px(12.0))
                .height(px(12.0)),
            ),
    )
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
