//! The widget that shows a [`MarkdownSource`].

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use pulldown_cmark::Alignment;

use smudge_core::element::{
    AnyElement, Element, FocusTarget, IntoElement, RevealOrder, Slot, for_each,
};
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::paint::PaintOp;
use smudge_core::path::{LineCap, LineJoin, Path, PathPaint, Stroke};
use smudge_core::reactive::{Memo, Owner, RenderEffect, RwSignal, prelude::*, write_back};
use smudge_core::semantics::{Announcer, Politeness, Role};
use smudge_core::style::{Align, Display, Justify, Track, TrackSize, lh, pct, px};
use smudge_core::theme::{SpaceToken, Spacing};
use smudge_core::widget::{PaintCx, Panel, Widget, panel};
use smudge_core::widget_text::WidgetText;
use smudge_core::window;
use smudge_image::ImageSource;
use smudge_text::{
    FontWeight, InlineImage, RichText, SelectableExt, Span, SpanStyle,
    begin_selection_scope_reveal, label, rich_sign, rich_text, selection_scope_appending,
    selection_scope_appending_revealing, sign,
};
use smudge_widgets::{
    ScrollAxis, ScrollExt, button, image, row, scroll, virtual_column_keyed_revealing,
};

use crate::document::Footnotes;
use crate::highlight::{CodeLine, CodeSyntaxes};
use crate::model::{CodeText, Inline, MathStyle, Node, Place};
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
    /// fence's language in the muted text color by default, or nothing when the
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
    /// One piece of display math inside a link, which stays in the text so
    /// the link keeps working.
    LinkedDisplay,
    /// Anything else, which shows as text.
    Text,
}

/// The height a block is assumed to have before it is measured.
const ESTIMATE: f32 = 32.0;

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
/// The `markdown` root contains `rich-text` leaves. Headings have classes
/// `.heading` and `.h1` through `.h6`. Target `rich-text.code-chips::code` for
/// inline code and math fallback, or `rich-text::link` for links. A `code-block`
/// holds a `scroll-view` for the monospace lines without chips. Its optional
/// `code-header` has a language `label` and a Copy `button`. Target the
/// scroll view's font to change the code without changing the header.
///
/// A `markdown-block.top-level` wraps each ordinary block. Nested groups use
/// `markdown-block`. Other parts are `thematic-break`, `blockquote` with
/// `blockquote-bar`, `markdown-table` with `markdown-cell` (`.header` in the
/// first row) and `footnotes` with `footnote-list` and `footnote` rows.
/// A `markdown-list` contains `markdown-list-item` or read-only `task-item`
/// rows. Use `task-item:checked` for a checked row. Its `task-box` contains
/// the `task-check` mark, which follows `width`, `height` and the stroke
/// properties and which `mark-path` replaces. A `content` replaces the bullet
/// of a `markdown-list-item` and the link of a `footnote` back to its
/// reference.
///
/// # Panics
///
/// Panics during thread shutdown if the thread's
/// [default stylesheet](crate::default_stylesheet) has begun to be destroyed.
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
    let follow = options.follow.clone();
    let view = selection_scope_appending_revealing(
        move || keys.leaves(math),
        move |leaf: &Leaf| texts.leaf_text_in(leaf, math),
        move |leaf: &Leaf| {
            let Some(row) = reveal_source.row_for_leaf(leaf, math) else {
                return false;
            };
            reveal_row.set(Some(row));
            true
        },
        follow,
        move || {
            let keys = rows.clone();
            let blocks = rows.clone();
            let jumps = Jumps::new(&rows, math, Some(reveal.clone()));
            let view = jumps.view.clone();
            let built = Rc::clone(&options);
            let column = virtual_column_keyed_revealing(
                move || keys.keys(math),
                |key| *key,
                ESTIMATE,
                move |key| {
                    jumps.mount(*key);
                    block_view(&blocks, *key, &built, &jumps)
                },
                reveal.clone(),
            )
            .focus_target(&view)
            .width(pct(100.0))
            .grow(1.0);
            match &options.follow {
                Some(follow) => column.follow_end(follow.clone()),
                None => column,
            }
        },
    )
    .style_name("markdown")
    .default_stylesheet(crate::default_stylesheet());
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
/// separate rows of the outer list. The `markdown` root, parts, classes and
/// `:checked` task state are the same as for [`markdown`].
///
/// Pass `transcript` as the app's build closure so the list is built
/// inside the app's owner.
///
/// # Panics
///
/// Panics during thread shutdown if the thread's
/// [default stylesheet](crate::default_stylesheet) has begun to be destroyed.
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
        move || keys.leaves(math),
        move |leaf: &Leaf| texts.leaf_text_in(leaf, math),
        move || {
            let keys = rows.clone();
            let blocks = rows.clone();
            let options = Rc::clone(&options);
            let jumps = Jumps::new(&rows, math, None);
            let view = jumps.view.clone();
            for_each(
                move || keys.keys(math).to_vec(),
                |key| *key,
                move |key| block_view(&blocks, key, &options, &jumps),
            )
            .focus_target(&view)
            .column()
            .width(pct(100.0))
            .shrink(0.0)
        },
    )
    .style_name("markdown")
    .default_stylesheet(crate::default_stylesheet())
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

impl Jump {
    fn destination(self, notes: &Footnotes) -> Option<Destination> {
        let (Self::Definition(number) | Self::Reference(number)) = self;
        let note = notes.notes.iter().find(|note| note.number == number)?;
        Some(match self {
            Self::Definition(_) => Destination::Definition(number),
            Self::Reference(_) => Destination::Marker(note.reference.0, note.reference.1),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Destination {
    Definition(u32),
    Marker(usize, Place),
}

impl Destination {
    fn row(self, source: &MarkdownSource, math: bool) -> Option<BlockKey> {
        let generation = source.generation();
        match self {
            Self::Definition(_) => Some(BlockKey {
                generation,
                start: NOTES,
            }),
            Self::Marker(_, (at, cell)) => source.row_for_leaf(
                &Leaf {
                    generation,
                    at,
                    cell,
                    line: None,
                },
                math,
            ),
        }
    }
}

#[derive(Clone)]
struct Press {
    jump: Jump,
    generation: u32,
    order: RevealOrder,
    checked: Option<Rc<OnceCell<Weak<Offer>>>>,
}

type Offer = Cell<Option<Press>>;
type Bindings = RefCell<HashMap<(u32, Destination), Weak<Offer>>>;

#[derive(Default)]
struct Targets {
    bindings: Weak<Bindings>,
    accepted: Option<BlockKey>,
    mounting: Option<Press>,
    query: RefCell<Weak<(Destination, Press)>>,
}

impl Targets {
    fn pending(&self) -> Option<(BlockKey, Press)> {
        let row = self.accepted?;
        let press = self
            .mounting
            .clone()
            .or_else(|| self.query.borrow().upgrade().map(|active| active.1.clone()))?;
        Some((row, press))
    }

    fn cancel(&mut self) -> Option<BlockKey> {
        self.mounting = None;
        *self.query.get_mut() = Weak::new();
        self.accepted.take()
    }
}

/// The footnotes one view shows and the jumps between them.
struct Jumps {
    owner: Owner,
    /// The column that stays mounted when its virtual rows change.
    view: FocusTarget,
    /// Cancellation shared weakly with the enclosing selection scope.
    cancel: Rc<dyn Fn()>,
    /// The source the view shows.
    source: MarkdownSource,
    /// The footnotes that show.
    footnotes: RwSignal<Rc<Footnotes>>,
    /// Whether row lookup uses the math interpretation.
    math: bool,
    /// Virtual rows still in the column, including rows outside the viewport.
    mounted: RefCell<HashSet<BlockKey>>,
    targets: RwSignal<Targets>,
    /// The live destination until a widget in the accepted row supplies bounds.
    accepted_destination: Memo<Option<Destination>>,
    /// The row the view's virtual column brings into view, when it has
    /// one, since the jump's widget may not be mounted.
    rows: Option<RwSignal<Option<BlockKey>>>,
}

impl Jumps {
    /// The jumps of a view of `source` whose column brings the row `rows`
    /// holds into view, if it is virtual.
    fn new(
        source: &MarkdownSource,
        math: bool,
        rows: Option<RwSignal<Option<BlockKey>>>,
    ) -> Rc<Jumps> {
        let targets = RwSignal::new(Targets::default());
        let footnotes = source.footnotes(math);
        let accepted_destination = Memo::new({
            let source = source.clone();
            let targets = targets.clone();
            let notes = footnotes.clone();
            move || {
                let (row, press) = targets.with(Targets::pending)?;
                if source.generation() != row.generation {
                    return None;
                }
                let destination = notes.with(|notes| press.jump.destination(notes))?;
                (destination.row(&source, math) == Some(row)).then_some(destination)
            }
        });
        RenderEffect::new({
            let targets = targets.clone();
            let destination = accepted_destination.clone();
            move || {
                if destination.get().is_none() && targets.with(|state| state.accepted.is_some()) {
                    write_back(|| targets.update(Targets::cancel));
                }
            }
        });
        Rc::new_cyclic(|weak: &Weak<Self>| Jumps {
            owner: Owner::current().expect("the selection content has a mounted owner"),
            view: FocusTarget::default(),
            cancel: {
                let weak = weak.clone();
                Rc::new(move || {
                    if let Some(jumps) = weak.upgrade() {
                        jumps.cancel();
                    }
                })
            },
            source: source.clone(),
            footnotes,
            math,
            mounted: RefCell::default(),
            targets,
            accepted_destination,
            rows,
        })
    }

    fn mount(self: &Rc<Self>, row: BlockKey) {
        self.mounted.borrow_mut().insert(row);
        let jumps = Rc::downgrade(self);
        Owner::on_cleanup(move || {
            if let Some(jumps) = jumps.upgrade() {
                jumps.mounted.borrow_mut().remove(&row);
            }
        });
    }

    fn destination(&self, jump: Jump, generation: u32) -> Option<Destination> {
        if generation != self.source.generation() {
            return None;
        }
        self.footnotes.read(|notes| jump.destination(notes))
    }

    /// Brings the place `jump` names into view.
    fn go(self: &Rc<Self>, jump: Jump, generation: u32) {
        if generation != self.source.generation() {
            return;
        }
        let row_request = self
            .rows
            .as_ref()
            .map(|rows| (rows.clone(), RevealOrder::now()));
        let checked = (row_request.is_some() && matches!(jump, Jump::Definition(_)))
            .then(|| Rc::new(OnceCell::<Weak<Offer>>::new()));
        let press = Press {
            jump,
            generation,
            order: RevealOrder::now(),
            checked: checked.clone(),
        };
        let route = RevealOrder::now();
        let bindings = self
            .targets
            .read(|state| state.bindings.upgrade())
            .unwrap_or_else(|| {
                let bindings = Rc::new(Bindings::default());
                self.targets
                    .update(|state| state.bindings = Rc::downgrade(&bindings));
                bindings
            });
        self.owner.with(|| {
            let jumps = Rc::clone(self);
            if let Some((rows, order)) = row_request {
                let bindings = Rc::clone(&bindings);
                let jumps = Rc::clone(self);
                let activation = order.clone();
                order.prepare(Some(&self.view), move || {
                    let Some(destination) = jumps.destination(jump, generation) else {
                        return false;
                    };
                    let Some(row) = destination.row(&jumps.source, jumps.math) else {
                        return false;
                    };
                    if jumps.mounted.borrow().contains(&row) {
                        let Some(binding) = checked.as_ref().and_then(|check| check.get()) else {
                            return false;
                        };
                        if !bindings
                            .borrow()
                            .get(&(generation, destination))
                            .is_some_and(|live| live.ptr_eq(binding) && live.strong_count() != 0)
                        {
                            return false;
                        }
                    }
                    begin_selection_scope_reveal::<Leaf>(&jumps.cancel);
                    rows.set(Some(row));
                    jumps.targets.update(|state| {
                        state.accepted = Some(row);
                        state.mounting = Some(Press {
                            jump,
                            generation,
                            order: activation.clone(),
                            checked: None,
                        });
                    });
                    true
                });
            }
            route.prepare(Some(&self.view), move || {
                let Some(destination) = jumps.destination(jump, generation) else {
                    return false;
                };
                if let Some(offer) = bindings
                    .borrow()
                    .get(&(generation, destination))
                    .and_then(Weak::upgrade)
                {
                    jumps.targets.update(|_| offer.set(Some(press.clone())));
                }
                false
            });
        });
    }

    fn cancel(&self) {
        if self
            .targets
            .read(|state| state.query.borrow().strong_count() != 0 || state.accepted.is_some())
        {
            let pending = self.targets.update(Targets::cancel);
            if let Some(row) = pending
                && let Some(rows) = &self.rows
                && rows.read(|value| *value == Some(row))
            {
                rows.set(None);
            }
        }
    }

    fn bind<W: Widget, F>(
        self: Rc<Self>,
        element: Element<W>,
        destination: Destination,
        generation: u32,
        bounds: impl Fn(Jump) -> F + 'static,
    ) -> Element<W>
    where
        F: Fn(&W, f32) -> Option<Rect> + 'static,
    {
        let offer = OnceCell::<Rc<Offer>>::new();
        element.reveal_measured(move || {
            let active = self.targets.with(|state| {
                if let Some(bindings) = state.bindings.upgrade() {
                    let offer = offer.get_or_init(Rc::default);
                    bindings
                        .borrow_mut()
                        .insert((generation, destination), Rc::downgrade(offer));
                }
                state.query.borrow().upgrade()
            });
            let press = offer.get().and_then(|offer| offer.take());
            let first = Cell::new(press.is_some());
            let active = match press {
                Some(press) => Rc::new((destination, press)),
                None => self.delivery(destination, generation, active)?,
            };
            let binding = offer.get().map(Rc::downgrade).unwrap_or_default();
            let order = active.1.order.clone();
            let query = bounds(active.1.jump);
            let jumps = Rc::clone(&self);
            Some((order, move |widget: &W, height| {
                let press = &active.1;
                if jumps.destination(press.jump, generation)? != destination {
                    return None;
                }
                let rect = query(widget, height)?;
                if let Some(check) = &press.checked {
                    check.get_or_init(|| binding.clone());
                    return None;
                }
                if first.replace(false) {
                    jumps
                        .owner
                        .with(|| begin_selection_scope_reveal::<Leaf>(&jumps.cancel));
                    jumps
                        .targets
                        .read(|state| state.query.replace(Rc::downgrade(&active)));
                } else if jumps.targets.read(|state| {
                    state.accepted.is_some() && state.query.borrow().as_ptr() == Rc::as_ptr(&active)
                }) {
                    jumps.targets.update(|state| state.accepted = None);
                }
                Some(rect)
            }))
        })
    }

    fn delivery(
        &self,
        destination: Destination,
        generation: u32,
        active: Option<Rc<(Destination, Press)>>,
    ) -> Option<Rc<(Destination, Press)>> {
        if let Some(active) = active
            && active.0 == destination
            && active.1.generation == generation
        {
            return Some(active);
        }
        if let Some((row, press)) = self.targets.read(Targets::pending)
            && row.generation == generation
            && self.accepted_destination.get() == Some(destination)
        {
            let active = Rc::new((destination, press));
            write_back(|| {
                self.targets.update(|state| {
                    state.mounting = None;
                    *state.query.get_mut() = Rc::downgrade(&active);
                });
            });
            return Some(active);
        }
        None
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
    view.children(Rc::from([])).class("top-level").into_any()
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
            let note = row()
                .width(pct(100.0))
                .style_name("footnote")
                .child(label(format!("{number}.")).min_width(px(22.0)).shrink(0.0))
                .child(view.children(path).grow(1.0).shrink(1.0))
                .child(clear_of_scrollbar(
                    rich_sign(Span::link(BACK, move || {
                        back.go(Jump::Reference(number), key.generation)
                    }))
                    .class("code-chips"),
                ));
            jumps
                .clone()
                .bind(
                    note,
                    Destination::Definition(number),
                    key.generation,
                    |_| |_: &Panel, _| Some(Rect::new(0.0, 0.0, 1.0, 1.0)),
                )
                .into_any()
        },
    )
    .style_name("footnote-list")
    .column()
    .width(pct(100.0));
    panel()
        .style_name("footnotes")
        .column()
        .width(pct(100.0))
        .child(panel().style_name("thematic-break").width(pct(100.0)))
        .child(notes)
}

/// Keeps `link` as far from the reading end of its row as a scrollbar covers
/// it. The gap before the empty panel takes the width of the token.
fn clear_of_scrollbar(link: impl IntoElement) -> Element<Panel> {
    row()
        .gap(Spacing::xy(SpaceToken("scrollbar-width"), px(0.0)))
        .shrink(0.0)
        .child(link)
        .child(panel())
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
        .style_name("markdown-block")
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
        match node {
            Node::Heading { level, .. } => {
                let level = usize::from(level.clamp(1, 6));
                self.leaf(path)
                    .class("heading")
                    .class(["h1", "h2", "h3", "h4", "h5", "h6"][level - 1])
                    .role(Role::Heading)
                    .accessible_level(level)
                    .into_any()
            }
            Node::Paragraph { .. } | Node::Text { .. } => {
                if self.options.images.is_some() || self.options.math.is_some() {
                    self.image_or_leaf(path).into_any()
                } else {
                    self.leaf(path).into_any()
                }
            }
            Node::Footnote { .. } => panel().hidden(true).into_any(),
            Node::Html { .. } => self.leaf(path).into_any(),
            // A long line of code scrolls sideways rather than wrapping,
            // and a vertical wheel over it scrolls the document on. The
            // top and bottom padding sit inside the view, where its
            // scrollbar runs below the text rather than over the last line.
            Node::Code { .. } => {
                let block = panel().style_name("code-block").width(pct(100.0));
                let lines = scroll(self.code_lines(Rc::clone(&path))).axis(ScrollAxis::Horizontal);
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
                .style_name("thematic-break")
                .width(pct(100.0))
                .into_any(),
            Node::Quote { .. } => row()
                .style_name("blockquote")
                .width(pct(100.0))
                .align_items(Align::Stretch)
                .child(panel().style_name("blockquote-bar"))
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
        });
        let nodes = self.nodes.clone();
        let copy = button(|| WidgetText::COPY.get()).on_press(move || {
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
            .style_name("code-header")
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
        for_each(
            move || (0..count.get() as u32).collect(),
            |line| *line,
            move |line| {
                let text = lines
                    .borrow()
                    .texts
                    .get(line as usize)
                    .cloned()
                    .unwrap_or_else(|| RwSignal::new(CodeLine::default()));
                let mut line_path = path.to_vec();
                line_path.push(line);
                view.code_line(&line_path, text).min_height(lh(1.0))
            },
        )
        .display(Display::Block)
        .align_items(Align::Start)
    }

    /// One code line at `path`, selectable as one leaf, showing `text`.
    fn code_line(&self, path: &[u32], text: RwSignal<CodeLine>) -> Element<RichText> {
        let key = self
            .nodes
            .read(|nodes| leaf_at(self.block.generation, nodes, path));
        let line = CodeLine::paragraph(move || text.get());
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
                            Some(first) => label(format!("{}.", first + u64::from(item))),
                            None => sign("•"),
                        };
                        marker.min_width(px(22.0)).shrink(0.0).into_any()
                    }
                };
                let mut inside: Vec<u32> = path.to_vec();
                inside.push(item);
                let inside: Rc<[u32]> = Rc::from(inside);
                let row = row()
                    .width(pct(100.0))
                    .child(marker)
                    .child(view.children(Rc::clone(&inside)).grow(1.0).shrink(1.0));
                match task {
                    Some(checked) => {
                        let nodes = view.nodes.clone();
                        row.style_name("task-item")
                            .role(Role::CheckBox)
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
                    None => row.style_name("markdown-list-item"),
                }
            },
        )
        .column()
        .style_name("markdown-list")
        .width(pct(100.0))
    }

    /// A table's cells, the header row first, in a grid whose columns are
    /// as wide as their widest cell up to the sheet's cap on the cell
    /// width, inside a horizontal scroll for a table wider than the view.
    fn table(&self, path: Rc<[u32]>) -> Element<Panel> {
        let nodes = self.nodes.clone();
        let at = Rc::clone(&path);
        let columns_at = Rc::clone(&path);
        let columns_of = self.nodes.clone();
        let view = self.clone();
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
                let text = view.leaf(Rc::from(cell));
                let nodes = view.nodes.clone();
                let at = Rc::clone(&path);
                panel()
                    .style_name("markdown-cell")
                    .class_if("header", row_index == 0)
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
        .style_name("markdown-table");
        sideways(scroll(grid).axis(ScrollAxis::Horizontal))
    }

    /// Shows the paragraph at `path` as a picture while it holds one image
    /// alone, as a display while it holds one piece of display math alone,
    /// and as text otherwise. Display math that is a working link shows
    /// centered in the text, which carries the link. A picture or a display keeps its mounted
    /// source while its destination or its TeX stays the same.
    fn image_or_leaf(&self, path: Rc<[u32]>) -> Element<Slot> {
        let nodes = self.nodes.clone();
        let at = Rc::clone(&path);
        let view = self.clone();
        let images = self.options.images.is_some();
        let math = self.options.math.is_some();
        let links = self.options.on_link.is_some();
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
                                        link,
                                        ..
                                    },
                                ],
                            ) if math => {
                                if links && link.is_some() {
                                    Alone::LinkedDisplay
                                } else {
                                    Alone::Display(tex.clone())
                                }
                            }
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
                (Alone::LinkedDisplay, ..) => panel()
                    .column()
                    .width(pct(100.0))
                    .align_items(Align::Center)
                    .child(view.leaf(Rc::clone(&path)))
                    .into_any(),
                _ => view.leaf(Rc::clone(&path)).into_any(),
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
                .child(self.leaf_with(path, false));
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
                self.leaf_with(path, false)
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
    /// update in place while the block stays open.
    fn leaf(&self, path: Rc<[u32]>) -> Element<RichText> {
        self.leaf_with(path, true)
    }

    /// The paragraph [`View::leaf`] builds, which shows the images inside
    /// it in its text when `inline_images` is set and the view resolves
    /// images, and their descriptions otherwise.
    fn leaf_with(&self, path: Rc<[u32]>, inline_images: bool) -> Element<RichText> {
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
            images: self.options.images.clone().filter(|_| inline_images),
            loaded: RefCell::new(Vec::new()),
            math: self.options.math.clone().filter(|_| inline_images),
            maths: RefCell::new(Vec::new()),
            jumps: Rc::clone(&self.jumps),
        };
        let shown = runs.clone();
        let generation = self.block.generation;
        let text = rich_text(move || shown.with(|runs| inlines.spans(runs, generation)))
            .class("code-chips");
        let Some(key) = key else {
            return text;
        };
        let jumps = Rc::clone(&self.jumps);
        let place = (key.at, key.cell);
        let start = self.block.start;
        let notes = jumps.footnotes.clone();
        jumps.bind(
            text.selectable(key),
            Destination::Marker(start, place),
            generation,
            move |jump| {
                let runs = runs.clone();
                let notes = notes.clone();
                RichText::text_run_bounds(move || {
                    let Jump::Reference(number) = jump else {
                        return None;
                    };
                    notes.read(|notes| runs.read(|runs| marker_position(runs, notes, number)))
                })
            },
        )
    }
}

/// The byte where the first displayed marker for this note begins.
fn marker_position(runs: &[Inline], footnotes: &Footnotes, number: u32) -> Option<usize> {
    let mut offset = 0;
    for run in runs {
        if let Some(shown) = run
            .footnote
            .as_deref()
            .and_then(|label| footnotes.number(label))
        {
            if shown == number {
                return Some(offset);
            }
            let mut digits = shown;
            loop {
                offset += if matches!(digits % 10, 1..=3) { 2 } else { 3 };
                digits /= 10;
                if digits == 0 {
                    break;
                }
            }
        } else {
            offset += run.text.len();
        }
    }
    None
}

/// How a paragraph turns its runs into spans.
struct Inlines {
    /// What a click on a link runs.
    on_link: Option<LinkHandler>,
    /// Whether a link shows its destination as a hint.
    link_hints: bool,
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
    texts: Vec<RwSignal<CodeLine>>,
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
                        if line.read(|line| *line != text) {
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
    fn spans(&self, runs: &[Inline], generation: u32) -> Rc<[Span]> {
        let mut current: Option<(u32, Rc<dyn Fn()>)> = None;
        let footnotes = runs
            .iter()
            .any(|run| run.footnote.is_some())
            .then(|| self.jumps.footnotes.get());
        let plain: Vec<Span> = runs
            .iter()
            .map(|run| {
                if let Some(footnotes) = &footnotes
                    && let Some(span) = self.footnote(run, footnotes, generation)
                {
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
                let hint = run
                    .link
                    .as_deref()
                    .filter(|_| self.link_hints)
                    .map(Rc::from);
                if run.math.is_some() {
                    return self.math(
                        run,
                        SpanStyle {
                            hint,
                            link,
                            ..SpanStyle::default()
                        },
                    );
                }
                Span::new(
                    run.text.clone(),
                    SpanStyle {
                        weight: run.strong.then_some(FontWeight::BOLD),
                        italic: run.emphasis,
                        monospace: run.code,
                        hint,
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
    fn footnote(&self, run: &Inline, footnotes: &Footnotes, generation: u32) -> Option<Span> {
        let number = footnotes.number(run.footnote.as_deref()?)?;
        let jumps = Rc::clone(&self.jumps);
        Some(Span::link(run_text(run, footnotes), move || {
            jumps.go(Jump::Definition(number), generation)
        }))
    }

    /// The span of the math `run` in `style`, which carries its link: its
    /// image once it has rendered, and its source in the inline code style
    /// until then.
    fn math(&self, run: &Inline, style: SpanStyle) -> Span {
        let image = self.math_image(run);
        Span {
            text: run.text.clone(),
            style: SpanStyle {
                monospace: image.is_none(),
                ..style
            },
            image,
        }
    }

    /// The image of the math `run` once it has rendered. The first call for
    /// a piece of math resolves it under the paragraph's widget.
    fn math_image(&self, run: &Inline) -> Option<InlineImage> {
        let query = run.math.as_ref()?;
        let resolve = self.math.as_ref()?;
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
        }?;
        let image = math.image.image()?;
        let scale = window::scale();
        let (width, height) = image.natural_size();
        Some(InlineImage {
            size: Size {
                width: width as f32 / scale,
                height: height as f32 / scale,
            },
            image,
            descent: math.depth,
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

/// The check of a done task, drawn across its content box, or nothing for an
/// open one.
struct TaskCheck {
    checked: bool,
}

impl Widget for TaskCheck {
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        if !self.checked {
            return;
        }
        let area = cx.content;
        let at = |x: f32, y: f32| Point {
            x: area.x0 + x * area.width() / 12.0,
            y: area.y0 + y * area.height() / 12.0,
        };
        let stroke = cx.style.paint.styled_stroke(
            Stroke::new(1.8, cx.text().color)
                .with_cap(LineCap::Round)
                .with_join(LineJoin::Round),
        );
        let path = Path::polyline([at(2.0, 6.0), at(5.0, 9.0), at(10.0, 3.0)]);
        let shown = cx
            .style
            .paint
            .styled_mark(area, PathPaint::stroked(path, stroke));
        out.push(PaintOp::Path(Arc::new(shown)));
    }
}

/// A read-only task indicator, matching the checkbox colors without its actions.
fn task_marker(checked: bool) -> Element<Panel> {
    panel().width(px(22.0)).shrink(0.0).child(
        row()
            .style_name("task-box")
            .justify_content(Justify::Center)
            .align_items(Align::Center)
            .child(Element::new(TaskCheck { checked }).style_name("task-check")),
    )
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
