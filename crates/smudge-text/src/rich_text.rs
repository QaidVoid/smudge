//! The rich text widget: one wrapping paragraph of styled spans.
//!
//! A [`RichText`] lays its spans out as one block, each span in its own
//! weight, slant and family, and paints each span in its own color. Colors
//! and decorations stay out of the layout, so changing colors, backgrounds
//! or strikethrough repaints without laying the paragraph out again.
//! The `::link` part sets the default link color and underline. A link
//! shows the pointing cursor and runs its handler when clicked or
//! activated with Enter at its keyboard stop.
//!
//! Create one with [`rich_text`]. The paragraph inherits its text properties
//! from its parent. Each span can override the paragraph's defaults.

use std::any::Any;
use std::cell::{Cell, Ref, RefCell};
use std::fmt;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use parley::layout::Affinity;
use parley::{Cursor as ParleyCursor, FontWeight};
use smudge_core::brush::Brush;
use smudge_core::element::{Element, Value};
use smudge_core::geometry::{Color, Corners, Point, Rect, Size};
use smudge_core::image::Image;
use smudge_core::input::{Handled, Key, KeyEvent};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, Semantics, TextSelection};
use smudge_core::style::{
    ComputedText, FontFamily, Length, Part, Style, TextAlign, WritingDirection,
};
use smudge_core::text::{TextRole, TextScale, text_scale};
use smudge_core::theme::{ColorValue, RadiusToken};
use smudge_core::tree::Dirty;
use smudge_core::widget::{AvailableSpace, MeasureInput, PaintCx, Widget};
use smudge_core::window::Cursor;

use crate::a11y::{projected_text_runs, scope_range, scope_selection};
use crate::glyphs::{RichRuns, include_edges, include_positioned_ink, rich_glyph_runs};
use crate::label::wrap_width;
use crate::layout::{LinePlacement, RichLayout, RichLayoutOptions, SpanFont, caret_rect};
use crate::style::TextStyle;
use crate::system::TextSystem;
use crate::tooltip::tooltip_box;

/// One run of text in a [`rich_text`] paragraph, with the style it sets
/// over the paragraph's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    /// The text the span shows.
    pub text: String,
    /// What the span sets over the paragraph's style.
    pub style: SpanStyle,
    /// The image that stands in for the text, or `None` to show the text.
    ///
    /// The text stays in the paragraph's text, so selection, copy and a
    /// screen reader still read it, but it takes no space: the image takes
    /// its place, flowing with the line as one unit. Changing only the image
    /// repaints. Changing its size lays the paragraph out again.
    pub image: Option<InlineImage>,
}

/// An image shown inline in a [`rich_text`] paragraph, in place of a span's
/// text.
///
/// Its bottom sits [`descent`](Self::descent) below the line's baseline. A
/// selection that covers the span highlights the image, and a press on it
/// lands on the whole span.
#[derive(Clone, Debug, PartialEq)]
pub struct InlineImage {
    /// The pixels, stretched over the image's box.
    pub image: Image,
    /// The size of the image's box in logical pixels, which is the most it
    /// takes: when the paragraph is offered less width than this, the box
    /// scales down to that width, keeping its aspect ratio, and the line
    /// breaks around the scaled box.
    pub size: Size,
    /// How far the box extends below the baseline in logical pixels, such
    /// as the part of a formula under its text, zero to sit the box on the
    /// baseline. It scales with the box, and a value below zero or above
    /// the box's height is clamped to that range.
    ///
    /// ```
    /// use smudge_core::geometry::Size;
    /// use smudge_core::image::Image;
    /// use smudge_text::{InlineImage, Span};
    ///
    /// let pixels = Image::from_premultiplied_rgba(1, 1, vec![0, 0, 255, 255])
    ///     .expect("one pixel fills the buffer");
    /// let formula = Span::image(
    ///     "$x_1$",
    ///     InlineImage {
    ///         descent: 4.0,
    ///         ..InlineImage::new(pixels, Size { width: 20.0, height: 16.0 })
    ///     },
    /// );
    /// ```
    pub descent: f32,
}

impl InlineImage {
    /// Creates an image box of `size` in logical pixels whose bottom sits on
    /// the baseline.
    pub fn new(image: Image, size: Size) -> InlineImage {
        InlineImage {
            image,
            size,
            descent: 0.0,
        }
    }
}

impl Span {
    /// Creates a span of `text` with `style`.
    pub fn new(text: impl Into<String>, style: SpanStyle) -> Span {
        Span {
            text: text.into(),
            style,
            image: None,
        }
    }

    /// Creates a span that shows `image` in place of `description`, which
    /// selection, copy and a screen reader read instead.
    ///
    /// ```
    /// use smudge_core::geometry::Size;
    /// use smudge_core::image::Image;
    /// use smudge_text::{InlineImage, Span};
    ///
    /// let pixels = Image::from_premultiplied_rgba(1, 1, vec![0, 0, 255, 255])
    ///     .expect("one pixel fills the buffer");
    /// let badge = Span::image(
    ///     "build passing",
    ///     InlineImage::new(pixels, Size { width: 16.0, height: 16.0 }),
    /// );
    /// ```
    pub fn image(description: impl Into<String>, image: InlineImage) -> Span {
        Span {
            text: description.into(),
            style: SpanStyle::default(),
            image: Some(image),
        }
    }

    /// Creates a link of `text` whose click runs `handler`, and which keeps
    /// running the newest code of `handler` across hot patches.
    ///
    /// ```
    /// use smudge_text::Span;
    ///
    /// let guide = Span::link("guide", || println!("open the guide"));
    /// ```
    pub fn link(text: impl Into<String>, handler: impl Fn() + 'static) -> Span {
        Span {
            text: text.into(),
            style: SpanStyle {
                link: Some(Rc::new(smudge_core::hot::wrap(handler))),
                ..SpanStyle::default()
            },
            image: None,
        }
    }
}

/// What one [`Span`] sets over the style of its paragraph.
///
/// The default sets nothing, so the span reads like the rest of the
/// paragraph. Backgrounds and strikethrough affect paint only.
///
/// ```
/// use smudge_core::theme::ColorToken;
/// use smudge_text::{Span, SpanStyle, rich_text};
/// use std::rc::Rc;
///
/// let paragraph = rich_text(Rc::from([
///     Span::new("code", SpanStyle {
///         monospace: true,
///         background: Some(ColorToken::SURFACE_HOVER.into()),
///         ..SpanStyle::default()
///     }),
///     Span::new("obsolete", SpanStyle {
///         strikethrough: true,
///         ..SpanStyle::default()
///     }),
/// ]));
/// ```
///
/// Two styles compare equal when every field does and their links
/// are the same handler, compared by pointer.
#[derive(Clone, Default)]
pub struct SpanStyle {
    /// The weight, or `None` for the paragraph's.
    pub weight: Option<FontWeight>,
    /// Whether to request italics even when the paragraph is upright.
    pub italic: bool,
    /// Whether to use the `::code` part, which defaults to the generic
    /// monospace family. The part can also set a size, background and
    /// corner radii.
    pub monospace: bool,
    /// The color, or `None` for the paragraph's text color or the
    /// `::link` color when the span is a link.
    pub color: Option<ColorValue>,
    /// The background behind the span. With `None`, code spans take the
    /// `::code` background and other spans have no background.
    ///
    /// Each covered line paints a rectangle spanning its line box, the
    /// line's full extent as laid out, and the span's advance, without
    /// hanging whitespace or extra padding. The line box need not match the
    /// configured line height. Corners follow `rich-text::code` for
    /// monospace spans. Other explicit backgrounds use the theme's
    /// `--radius-small` independently of the paragraph's clip and shadow.
    /// Changing this only repaints.
    pub background: Option<ColorValue>,
    /// Whether a line strikes through the span in its foreground color.
    ///
    /// Placement and thickness follow the font's strikeout metrics. The
    /// font engine supplies fallback metrics when the font lacks them.
    /// Thickness is clamped to at least one logical pixel here.
    /// Changing this only repaints.
    pub strikethrough: bool,
    /// The handler a click on the span runs, which makes the span a link.
    ///
    /// A handler set here directly keeps the code it was built with until
    /// the view builds the spans again. [`Span::link`] wraps its handler so
    /// it runs the newest code after every hot patch.
    pub link: Option<Rc<dyn Fn()>>,
    /// The font size in logical pixels, before the size of text the person
    /// chose in the system's settings. Without one, a monospace span
    /// uses [`RichTextExt::code_size`] when set, then the `::code` size.
    /// Other spans use the paragraph's font size.
    ///
    /// The line height scales with it, so a line that mixes sizes is as
    /// tall as its largest run needs. Changing this lays the paragraph out
    /// again.
    pub size: Option<f32>,
    /// The text of a tooltip the paragraph shows while the pointer rests
    /// on the span's link, or `None` for no tooltip, as a link shows its
    /// destination. A span with no link ignores it.
    ///
    /// The tooltip is the one [`Element::tooltip_at`] shows, below the
    /// line of the link the pointer rests on, with the same delay.
    /// Changing this neither lays the paragraph out nor repaints it.
    pub hint: Option<Rc<str>>,
}

impl PartialEq for SpanStyle {
    fn eq(&self, other: &Self) -> bool {
        self.weight == other.weight
            && self.italic == other.italic
            && self.monospace == other.monospace
            && self.color == other.color
            && self.background == other.background
            && self.strikethrough == other.strikethrough
            && self.size == other.size
            && self.hint == other.hint
            && match (&self.link, &other.link) {
                (Some(first), Some(second)) => Rc::ptr_eq(first, second),
                (None, None) => true,
                _ => false,
            }
    }
}

impl fmt::Debug for SpanStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpanStyle")
            .field("weight", &self.weight)
            .field("italic", &self.italic)
            .field("monospace", &self.monospace)
            .field("color", &self.color)
            .field("background", &self.background)
            .field("strikethrough", &self.strikethrough)
            .field("link", &self.link.is_some())
            .field("size", &self.size)
            .field("hint", &self.hint)
            .finish()
    }
}

/// The link handler of each span of a paragraph, which the paragraph shares
/// with its pointer handlers.
type Links = Rc<RefCell<Vec<Option<Rc<dyn Fn()>>>>>;

/// The hint of each span of a paragraph, which the paragraph shares with its
/// pointer handlers.
type Hints = Rc<RefCell<Vec<Option<Rc<str>>>>>;

/// One link of a paragraph: the byte range it covers in the joined text and
/// what a press on it runs.
struct TextLink {
    bytes: Range<usize>,
    spans: Range<usize>,
    action: Rc<dyn Fn()>,
}

struct MetricsObserver {
    notify: Box<dyn Fn(&ComputedText)>,
    initial: bool,
}

/// A wrapping paragraph of styled spans.
///
/// Build one with [`rich_text`]. Like a label, it keeps the layout of its
/// spans and rebuilds it only when their text or font style, its block
/// style, or the offered width changes, and keeps the glyph runs of that
/// layout until the layout, the position of its content box or a resolved
/// color changes.
pub struct RichText {
    /// The spans the paragraph shows.
    spans: Rc<[Span]>,
    /// Explicit upright overrides that cannot be expressed by `SpanStyle::italic`.
    upright: Option<Rc<[bool]>>,
    /// The text of every span, joined.
    text: String,
    /// Whether the paragraph is a sign that a stylesheet can replace.
    sign: bool,
    /// What a stylesheet shows in the place of the only span, whose text
    /// assistive technology goes on to read.
    content: Option<Rc<str>>,
    /// The byte range of each span in [`RichText::text`].
    ranges: Vec<Range<usize>>,
    /// The paragraph's computed font and color.
    style: TextStyle,
    metrics_observer: Option<MetricsObserver>,
    /// The default size for monospace spans.
    code_size: Length,
    code_family: Option<parley::FontFamily<'static>>,
    part_size: Option<f32>,
    /// How large the person wants the sizes that spans name.
    scale: TextScale,
    /// The font generation the shaped text was laid out under.
    font_generation: u64,
    /// The layout of the spans, shared with the pointer handlers that look
    /// up the link under the pointer. `None` before the first measure and
    /// after every change that invalidates it.
    layout: Rc<RefCell<Option<RichLayout>>>,
    direction: WritingDirection,
    overflow_wrap_anywhere: bool,
    align: TextAlign,
    /// Where the lines of the layout were last put.
    placed: Cell<LinePlacement>,
    content_width: Cell<Option<f32>>,
    /// Local rectangles cached together for the current layout and link groups.
    link_geometry: RefCell<Option<Vec<Vec<Rect>>>>,
    reveal: Option<crate::selection::BlockReveal>,
    /// The width the lines were last broken at, `None` for max content, or
    /// `None` inside `None` when nothing is laid out.
    broken_width: Option<Option<f32>>,
    /// The size of the text wrapped at every opportunity, or `None` until it
    /// is asked for.
    min_content: Option<Size>,
    /// The link handler of each span, shared with the pointer handlers.
    links: Links,
    /// Logical links shared by Tab order, activation and accessibility.
    text_links: Vec<TextLink>,
    /// The hint of each span, shared with the pointer handlers.
    hints: Hints,
    /// The paint operations of the current layout, with the origin and the
    /// colors they were built at.
    painted: RefCell<Option<Painted>>,
    /// The byte range of the joined text a selection scope selected, painted
    /// under the glyphs, or `None`.
    selected: Option<TextSelection>,
    /// The offset of the content box from the top left of the node, as the
    /// paragraph last painted it, shared with the pointer handlers that look
    /// up the link under the pointer, whose positions are relative to the
    /// node.
    inset: Rc<Cell<Point>>,
}

/// The lines of a paragraph that a window shows, while the paragraph is
/// measured for something else.
struct RichAside {
    layout: Option<RichLayout>,
    broken_width: Option<Option<f32>>,
    placed: LinePlacement,
    link_geometry: Option<Vec<Vec<Rect>>>,
    painted: Option<Painted>,
}

/// The paint operations of one layout, with the origin and the resolved
/// span colors they were built at.
struct Painted {
    /// The origin the operations are absolute to.
    origin: Point,
    /// What the text of each span is painted with.
    colors: Vec<Brush>,
    /// The resolved background color of each span.
    backgrounds: Vec<Option<Color>>,
    underline_links: bool,
    /// Background corners for ordinary spans and inline code.
    radius: Corners,
    code_radius: Corners,
    /// Background operations, painted before selection and glyphs.
    background_ops: Vec<PaintOp>,
    /// The glyph runs, link underlines and strikethroughs.
    ops: Vec<PaintOp>,
    /// The glyph runs of the layout, which stay when only their place or their
    /// colors change.
    runs: RichRuns,
}

/// What a change of spans asks of the paragraph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SpanChange {
    /// Nothing that shows changed.
    Nothing,
    /// Only colors or decorations changed, so the paragraph repaints.
    Colors,
    /// Text or font style changed, so the paragraph lays out again.
    Layout,
}

/// Compares two span lists and answers what the change from `old` to `new`
/// asks of the paragraph.
///
/// The text, the weight, the slant, the family, the size and whether a span
/// is a link shape the layout. Colors, backgrounds, strikethroughs, hints
/// and which handler a link runs do not.
pub(crate) fn span_change(old: &[Span], new: &[Span]) -> SpanChange {
    if old.len() != new.len() {
        return SpanChange::Layout;
    }
    let mut change = SpanChange::Nothing;
    for (old, new) in old.iter().zip(new) {
        if old.text != new.text || span_font(old) != span_font(new) {
            return SpanChange::Layout;
        }
        if old.image != new.image {
            change = SpanChange::Colors;
        }
        if old.style.color != new.style.color
            || old.style.background != new.style.background
            || old.style.strikethrough != new.style.strikethrough
        {
            change = SpanChange::Colors;
        }
    }
    change
}

/// The font style `span` sets and the size of its image, which is what the
/// layout depends on.
fn span_font(span: &Span) -> SpanFont {
    let style = &span.style;
    SpanFont {
        weight: style.weight,
        italic: style.italic.then_some(true),
        monospace: style.monospace,
        underline: style.link.is_some(),
        size: style.size,
        inline_box: span.image.as_ref().map(|image| image.size),
        inline_descent: span.image.as_ref().map_or(0.0, |image| image.descent),
    }
}

fn apply_upright(fonts: &mut [(Range<usize>, SpanFont)], upright: &[bool]) {
    if !upright.is_empty() && upright.len() == fonts.len() {
        for ((_, font), force) in fonts.iter_mut().zip(upright) {
            if *force {
                font.italic = Some(false);
            }
        }
    }
}

impl RichText {
    /// Creates a paragraph like [`rich_text`] with explicit upright spans.
    ///
    /// The closure supplies the spans and an optional mask in one binding.
    /// Each `true` forces the corresponding span upright, even in an italic
    /// paragraph or when [`SpanStyle::italic`] is set. A `false` keeps the
    /// usual span style. An absent mask or one with the wrong number of
    /// entries leaves every span unchanged.
    ///
    /// ```
    /// use std::rc::Rc;
    /// use smudge_text::{RichText, Span, SpanStyle};
    ///
    /// let spans = Rc::from([
    ///     Span::new("Emphasis ", SpanStyle::default()),
    ///     Span::new("upright", SpanStyle::default()),
    /// ]);
    /// let paragraph = RichText::with_upright_spans(move || {
    ///     (Rc::clone(&spans), Some(Rc::from([false, true])))
    /// }).italic(true);
    /// ```
    ///
    /// The `rich-text` name and `::link`, `::code` and `::selection` parts
    /// are the same as for [`rich_text`].
    ///
    /// # Panics
    ///
    /// Panics if called during thread shutdown after this thread's
    /// [default stylesheet](crate::default_stylesheet) has started being destroyed.
    #[track_caller]
    pub fn with_upright_spans(
        spans: impl Fn() -> (Rc<[Span]>, Option<Rc<[bool]>>) + 'static,
    ) -> Element<RichText> {
        paragraph().bind(SpansKey, spans, set_upright_spans)
    }

    /// Measures the widest line of `spans` in logical pixels without soft
    /// wrapping. This is the max-content width of a [`rich_text`] paragraph
    /// with the default writing direction, default code styling and no
    /// [`RichTextExt::code_size`] override. Font registration and preference
    /// changes invalidate a memo or binding that reads this width.
    ///
    /// # Panics
    ///
    /// Panics when called inside [`TextSystem::with`] on the same thread.
    pub fn unwrapped_width(spans: &[Span], style: &TextStyle) -> f32 {
        Self::unwrapped_width_with_upright(spans, style, &[])
    }

    /// Measures [`Self::unwrapped_width`] with the same upright mask as
    /// [`Self::with_upright_spans`]. An empty or mismatched mask is ignored.
    ///
    /// # Panics
    ///
    /// Panics when called inside [`TextSystem::with`] on the same thread.
    pub fn unwrapped_width_with_upright(
        spans: &[Span],
        style: &TextStyle,
        upright: &[bool],
    ) -> f32 {
        TextSystem::track_fonts();
        let mut text = String::new();
        let mut fonts = Vec::with_capacity(spans.len());
        for span in spans {
            let start = text.len();
            text.push_str(&span.text);
            fonts.push((start..text.len(), span_font(span)));
        }
        apply_upright(&mut fonts, upright);
        let layout = RichLayout::new(&text, style, &fonts, None, RichLayoutOptions::default());
        if layout.waits {
            TextSystem::track_found();
        }
        layout.size().width
    }

    /// Returns each link of the paragraph: the byte range it covers in
    /// the joined text and what a press on it runs, in order. Neighbouring
    /// spans that share a handler are one link.
    fn collect_text_links(&self) -> Vec<TextLink> {
        let handlers = self.links.borrow();
        let mut links: Vec<TextLink> = Vec::new();
        let mut contiguous = false;
        for (index, (range, handler)) in self.ranges.iter().zip(handlers.iter()).enumerate() {
            if range.is_empty() && self.spans[index].image.is_none() {
                continue;
            }
            let Some(handler) = handler else {
                contiguous = false;
                continue;
            };
            if contiguous
                && let Some(last) = links.last_mut()
                && Rc::ptr_eq(&last.action, handler)
            {
                last.bytes.end = range.end;
                last.spans.end = index + 1;
            } else {
                links.push(TextLink {
                    bytes: range.clone(),
                    spans: index..index + 1,
                    action: Rc::clone(handler),
                });
            }
            contiguous = true;
        }
        links
    }

    /// Line boxes for every link, relative to the laid-out content. Compute
    /// them in one pass so a reader can request every link without
    /// repeatedly walking all the shaped spans.
    fn collect_link_boxes(&self, layout: &RichLayout) -> Vec<Vec<Rect>> {
        let mut owners = vec![None; self.spans.len()];
        for (index, link) in self.text_links.iter().enumerate() {
            owners[link.spans.clone()].fill(Some(index));
        }
        let mut groups = vec![Vec::new(); self.text_links.len()];
        let origin = Point::default();
        for (rect, span) in layout
            .span_backgrounds(origin)
            .into_iter()
            .chain(layout.inline_boxes(origin))
        {
            if let Some(Some(index)) = owners.get(span) {
                groups[*index].push(rect);
            }
        }
        groups
            .into_iter()
            .zip(&self.text_links)
            .map(|(mut boxes, link)| {
                boxes.sort_by(|a, b| a.y0.total_cmp(&b.y0).then_with(|| a.x0.total_cmp(&b.x0)));
                let mut joined: Vec<Rect> = Vec::new();
                for rect in boxes {
                    if let Some(last) = joined.last_mut()
                        && last.y0 == rect.y0
                        && last.y1 == rect.y1
                        && rect.x0 <= last.x1 + 0.01
                    {
                        *last = last.union(rect);
                    } else {
                        joined.push(rect);
                    }
                }
                if joined.is_empty() && !link.bytes.is_empty() {
                    let index = layout.shaped_offset(link.bytes.start);
                    let cursor =
                        ParleyCursor::from_byte_index(&layout.layout, index, Affinity::Downstream);
                    let mut rect = caret_rect(
                        &layout.layout,
                        cursor,
                        8.0,
                        self.direction == WritingDirection::RightToLeft
                            && !self.placed.get().is_left(),
                    );
                    let width = self
                        .content_width
                        .get()
                        .unwrap_or_else(|| layout.size().width);
                    // A sign that shows nothing has no width, and its link
                    // goes on to take the focus.
                    let width = if self.content.is_some() {
                        width.max(8.0)
                    } else {
                        width
                    };
                    rect.x0 = rect.x0.clamp(0.0, (width - 8.0).max(0.0));
                    rect.x1 = (rect.x0 + 8.0).min(width);
                    if !rect.is_empty() {
                        joined.push(rect);
                    }
                }
                joined
            })
            .collect()
    }

    fn link_boxes(&self, layout: &RichLayout, index: usize) -> Ref<'_, [Rect]> {
        if self.link_geometry.borrow().is_none() {
            *self.link_geometry.borrow_mut() = Some(self.collect_link_boxes(layout));
        }
        Ref::map(self.link_geometry.borrow(), |boxes| {
            boxes
                .as_ref()
                .and_then(|boxes| boxes.get(index))
                .map(Vec::as_slice)
                .unwrap_or_default()
        })
    }

    fn update_content_width(&self, width: f32) {
        if self.content_width.replace(Some(width)) != Some(width) {
            self.link_geometry.borrow_mut().take();
        }
        let placement = LinePlacement::new(width, self.align, self.direction);
        if self.placed.get() != placement
            && let Some(layout) = self.layout.borrow_mut().as_mut()
        {
            layout.place_lines(self.broken_width.flatten(), placement);
            self.placed.set(placement);
            self.link_geometry.borrow_mut().take();
            *self.painted.borrow_mut() = None;
        }
    }

    /// Creates an empty paragraph that shares `layout`, `links` and `hints` with its
    /// pointer handlers.
    fn new(
        layout: Rc<RefCell<Option<RichLayout>>>,
        links: Links,
        hints: Hints,
        inset: Rc<Cell<Point>>,
    ) -> RichText {
        RichText {
            spans: Rc::from([]),
            upright: None,
            text: String::new(),
            sign: false,
            content: None,
            ranges: Vec::new(),
            style: TextStyle::default(),
            metrics_observer: None,
            code_size: Length::Auto,
            code_family: None,
            part_size: None,
            scale: TextScale::default(),
            font_generation: 0,
            layout,
            direction: WritingDirection::default(),
            overflow_wrap_anywhere: false,
            align: TextAlign::default(),
            placed: Cell::default(),
            content_width: Cell::new(None),
            link_geometry: RefCell::new(None),
            reveal: None,
            broken_width: None,
            min_content: None,
            links,
            text_links: Vec::new(),
            hints,
            painted: RefCell::new(None),
            selected: None,
            inset,
        }
    }

    /// Drops the layout, the paint operations built from it and the cached
    /// min-content size.
    fn invalidate_layout(&mut self) {
        *self.layout.borrow_mut() = None;
        self.broken_width = None;
        self.placed.take();
        self.link_geometry.get_mut().take();
        self.min_content = None;
        *self.painted.borrow_mut() = None;
    }

    fn inline_code_size(&self) -> Option<f32> {
        match self.code_size {
            Length::Px(size) => Some(self.scale.scaled(size, TextRole::Body)),
            Length::Em(factor) => Some(self.style.size * factor),
            _ => None,
        }
        .filter(|size| size.is_finite() && *size >= 0.0)
    }

    /// Shapes the spans when no layout is kept or its inline boxes need
    /// another size at `max_width`, and breaks its lines at
    /// `max_width`.
    fn shape_and_break(&mut self, max_width: Option<f32>) {
        let mut layout = self.layout.borrow_mut();
        match &mut *layout {
            Some(layout) if layout.boxes_fit(max_width) => layout.rebreak(max_width),
            _ => {
                let mut has_code = false;
                let code_size = self.inline_code_size().or(self.part_size);
                let mut fonts: Vec<(Range<usize>, SpanFont)> = self
                    .ranges
                    .iter()
                    .zip(self.spans.iter())
                    .map(|(range, span)| {
                        let mut font = span_font(span);
                        font.size = font
                            .size
                            .map(|size| self.scale.scaled(size, TextRole::Body));
                        if font.monospace {
                            has_code = true;
                            font.size = font.size.or(code_size);
                        }
                        (range.clone(), font)
                    })
                    .collect();
                if let Some(upright) = &self.upright {
                    apply_upright(&mut fonts, upright);
                }
                let text = match &self.content {
                    Some(content) => {
                        for (range, _) in &mut fonts {
                            *range = 0..content.len();
                        }
                        content
                    }
                    None => self.text.as_str(),
                };
                *layout = Some(RichLayout::new(
                    text,
                    &self.style,
                    &fonts,
                    max_width,
                    RichLayoutOptions {
                        direction: self.direction,
                        overflow_wrap_anywhere: self.overflow_wrap_anywhere,
                        code_family: self.code_family.as_ref().filter(|_| has_code),
                    },
                ));
            }
        }
        self.broken_width = Some(max_width);
        self.placed.take();
        self.link_geometry.get_mut().take();
        *self.painted.borrow_mut() = None;
    }

    /// Returns the color of the span `span` under the current theme: its own
    /// color, the link color for a link, or otherwise `base`.
    fn span_color(span: &Span, base: &Brush, cx: &PaintCx<'_>) -> Brush {
        match (&span.style.color, &span.style.link) {
            (Some(color), _) => color.resolve(cx.theme).into(),
            (None, Some(_)) => cx
                .part(Part::Link)
                .text
                .color
                .map_or_else(|| base.clone(), |value| value.resolve(cx.theme).into()),
            (None, None) => base.clone(),
        }
    }

    fn span_background(span: &Span, cx: &PaintCx<'_>) -> Option<Color> {
        let color = match (span.style.background, span.style.monospace) {
            (None, true) => cx.part(Part::Code).paint.background,
            (own, _) => own,
        };
        color.map(|value| value.resolve(cx.theme))
    }
}

impl RichText {
    /// Creates a measured reveal query for the styled span containing a source byte.
    /// The query reads the byte at delivery, so edits can move its destination.
    /// On the byte's line, the content-relative bounds include the span's
    /// horizontal advance and estimated ink across positioned font runs. The
    /// query reads outline metrics, color layers or clip boxes, and strike
    /// dimensions at the current window scale. Resampling margins, transparent
    /// pixels and renderer fallback can affect how closely these estimates
    /// fit the visible glyph.
    /// The bounds also include ascent and descent unless the combined vertical box
    /// exceeds the available scroll height. In that case the query uses the
    /// ink height. Glyphs with unavailable bounds still contribute their run's
    /// ascent and descent, even when the run has zero advance.
    /// A cluster spanning a style boundary supplies the line. Only glyph runs
    /// belonging to the requested source span on that line contribute bounds.
    /// A span with no run there has no bounds. Extra line spacing is excluded.
    /// Bytes in image descriptions, bytes outside the paragraph and text awaiting
    /// measurement have no bounds. Returning no byte skips the reveal.
    ///
    /// # Panics
    ///
    /// A panic from the byte callback propagates when the query runs.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::rc::Rc;
    /// use smudge_core::element::RevealOrder;
    /// use smudge_text::{RichText, Span, rich_text};
    ///
    /// let text = rich_text(Rc::from([Span::link("¹", || {})]));
    /// let marker = text.reveal_measured(|| {
    ///     Some((RevealOrder::now(), RichText::text_run_bounds(|| Some(0))))
    /// });
    /// ```
    pub fn text_run_bounds(
        byte: impl Fn() -> Option<usize>,
    ) -> impl Fn(&Self, f32) -> Option<Rect> {
        let coords = RefCell::new(Vec::new());
        move |text, height| {
            let byte = byte()?;
            let span = text.ranges.partition_point(|range| range.end <= byte);
            if text.spans.get(span)?.image.is_some() {
                return None;
            }
            text.layout.borrow().as_ref()?.text_run_bounds(
                byte,
                u32::try_from(span).ok()?,
                height,
                text.content_width
                    .get()
                    .map(|width| LinePlacement::new(width, text.align, text.direction)),
                &mut coords.borrow_mut(),
            )
        }
    }
}

impl RichLayout {
    /// Bounds of the source span’s glyph runs on the line containing the byte.
    pub(crate) fn text_run_bounds(
        &self,
        byte: usize,
        span: u32,
        height: f32,
        placement: Option<LinePlacement>,
        coords: &mut Vec<skrifa::instance::NormalizedCoord>,
    ) -> Option<Rect> {
        if byte >= self.source_offset(self.layout.text_len()) {
            return None;
        }
        let index = self.shaped_offset(byte + 1).checked_sub(1)?;
        let cluster = parley::layout::Cluster::from_byte_index(&self.layout, index)?;
        let source = cluster.text_range();
        if !(self.source_offset(source.start)..self.source_offset(source.end)).contains(&byte) {
            return None;
        }
        let line = cluster.line();
        let mut bounds = None;
        let mut ink = None;
        for item in line.items() {
            let parley::PositionedLayoutItem::GlyphRun(run) = item else {
                continue;
            };
            if run.style().brush != span {
                continue;
            }
            let font = run.run().font_metrics();
            let advance = Rect::new(
                run.offset(),
                run.baseline() - font.ascent,
                run.offset() + run.advance(),
                run.baseline() + font.descent,
            );
            bounds = Some(bounds.map_or(advance, |bounds| include_edges(bounds, advance)));
            include_positioned_ink(&run, coords, advance, &mut ink);
        }
        let mut bounds = bounds?;
        if let Some(ink) = ink {
            bounds = include_edges(bounds, ink);
            if bounds.height() > height {
                bounds.y0 = ink.y0;
                bounds.y1 = ink.y1;
            }
        }
        if let Some(placement) = placement {
            let shift = self.line_shift(cluster.path().line_index(), placement);
            bounds.x0 += shift;
            bounds.x1 += shift;
        }
        Some(bounds)
    }
}

impl Widget for RichText {
    fn measured_parts(&self) -> &'static [Part] {
        &[Part::Code]
    }

    fn part_changed(&mut self, part: Part, style: &Style) -> Dirty {
        if part != Part::Code {
            return Dirty::Clean;
        }
        let family = match style.text.family.as_deref() {
            Some([FontFamily::Monospace]) => None,
            other => Some(crate::style::resolved_family(other)),
        };
        let family_changed = self.code_family != family;
        let size_changed = self.part_size != style.text.size && self.inline_code_size().is_none();
        self.code_family = family;
        self.part_size = style.text.size;
        if self.spans.iter().any(|span| {
            span.style.monospace && (family_changed || (size_changed && span.style.size.is_none()))
        }) {
            self.invalidate_layout();
            Dirty::Layout
        } else {
            Dirty::Paint
        }
    }

    fn text_changed(&mut self, text: &ComputedText) -> Dirty {
        if self.align != text.align {
            self.align = text.align;
            if let Some(reveal) = &self.reveal {
                reveal.set_align(text.align);
            }
        }
        let changed = self.style.update(text);
        let scale = text_scale();
        let rescaled = std::mem::replace(&mut self.scale, scale) != scale;
        if let Some(observer) = &mut self.metrics_observer
            && (observer.initial || changed)
        {
            observer.initial = false;
            (observer.notify)(text);
        }
        if changed || rescaled {
            self.invalidate_layout();
            Dirty::Layout
        } else {
            Dirty::Paint
        }
    }

    fn content_changed(&mut self, content: Option<&Rc<str>>) -> Dirty {
        if !self.sign {
            return Dirty::Clean;
        }
        self.content = content.cloned();
        self.invalidate_layout();
        Dirty::Layout
    }

    fn laid_out(&mut self, rect: Rect, content: Rect) {
        self.update_content_width(content.width().max(0.0));
        if !content.is_empty()
            && let Some(reveal) = &self.reveal
        {
            reveal.set_inset(Point {
                x: content.x0 - rect.x0,
                y: content.y0 - rect.y0,
            });
            reveal.measured(content.width());
        }
    }

    fn writing_direction_changed(&mut self, direction: WritingDirection) {
        if self.direction != direction {
            self.direction = direction;
            if let Some(reveal) = &self.reveal {
                reveal.set_direction(direction);
            }
            self.invalidate_layout();
        }
    }

    /// Reports the joined text as the accessible value, as a label does.
    fn semantics(&self) -> Option<Semantics> {
        let links: Vec<Range<usize>> = self
            .text_links
            .iter()
            .map(|link| link.bytes.clone())
            .collect();
        let mut breaks: Vec<usize> = links
            .iter()
            .flat_map(|range| [range.start, range.end])
            .collect();
        breaks.dedup();
        let text_runs = self
            .layout
            .borrow()
            .as_ref()
            .filter(|_| self.content.is_none())
            .map(|layout| {
                projected_text_runs(
                    &layout.layout,
                    &self.text,
                    Point::default(),
                    None,
                    &breaks,
                    |offset| layout.source_offset(offset),
                )
            })
            .unwrap_or_default();
        Some(Semantics {
            value: Some(self.text.clone()),
            text_runs,
            text_selection: self.selected.as_ref().and_then(|range| {
                scope_selection(
                    *range,
                    self.text.len(),
                    self.direction == WritingDirection::RightToLeft,
                )
            }),
            links,
            ..Semantics::new(Role::Label)
        })
    }

    fn link_action(&self, index: usize) -> Option<Rc<dyn Fn()>> {
        self.text_links
            .get(index)
            .map(|link| Rc::clone(&link.action))
    }

    fn focus_stops(&self) -> usize {
        self.text_links.len()
    }

    fn stop_rect(&self, index: usize) -> Option<Rect> {
        if let Some(width) = self.content_width.get() {
            self.update_content_width(width);
        }
        let layout = self.layout.borrow();
        let layout = layout.as_ref()?;
        self.link_boxes(layout, index)
            .iter()
            .copied()
            .reduce(Rect::union)
    }

    fn key_at_stop(&mut self, index: usize, event: &KeyEvent) -> Handled {
        if event.pressed
            && !event.repeat
            && event.key == Key::Enter
            && let Some(action) = self.link_action(index)
        {
            action();
            Handled::Yes
        } else {
            Handled::No
        }
    }

    fn role(&self) -> Option<Role> {
        Some(Role::Label)
    }

    /// Lays the spans out against the offered width and returns their size,
    /// answering the offered widths the way a label does.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of
    /// [`TextSystem::with`](crate::TextSystem::with), in particular when
    /// called from inside another `with` call on the same thread.
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        if input.available_width == AvailableSpace::MinContent && input.known_width.is_none() {
            if self.min_content.is_none() {
                let painted = self.broken_width;
                self.shape_and_break(Some(0.0));
                self.min_content = self.layout.borrow().as_ref().map(RichLayout::size);
                self.shape_and_break(painted.unwrap_or(None));
            } else {
                crate::counts::count(|counts| counts.text_cache_hits += 1);
            }
            return self.min_content;
        }
        let max_width = wrap_width(input.available_width);
        if self.broken_width != Some(max_width) {
            self.shape_and_break(max_width);
        } else {
            crate::counts::count(|counts| counts.text_cache_hits += 1);
        }
        self.layout.borrow().as_ref().map(RichLayout::size)
    }

    fn layout_mark_keeps_size_if_measure_does(&self) -> bool {
        true
    }

    fn set_measured_aside(&mut self) -> Option<Box<dyn Any>> {
        let mut layout = self.layout.borrow_mut();
        let copy = layout.clone();
        Some(Box::new(RichAside {
            layout: std::mem::replace(&mut *layout, copy),
            broken_width: self.broken_width,
            placed: self.placed.get(),
            link_geometry: self.link_geometry.take(),
            painted: self.painted.take(),
        }))
    }

    fn restore_measured(&mut self, kept: Box<dyn Any>) {
        if let Ok(kept) = kept.downcast::<RichAside>() {
            self.layout.replace(kept.layout);
            self.broken_width = kept.broken_width;
            self.placed.set(kept.placed);
            self.link_geometry.replace(kept.link_geometry);
            self.painted.replace(kept.painted);
        }
    }

    /// Appends the glyph runs of every span, each in its span's color, and
    /// the underlines requested by the `::link` part.
    ///
    /// The operations are rebuilt when they were invalidated, when the
    /// content box paints at another position, or when a resolved span
    /// color changed, from glyph runs that stay as long as the layout does.
    /// Resolving a token marks the node to repaint on a theme switch.
    ///
    /// # Panics
    ///
    /// Panics if paint operations are already borrowed, or if RTL
    /// realignment cannot borrow the layout exclusively. The pointer
    /// handlers finish reading the shared layout before paint starts.
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        self.update_content_width(cx.content.width().max(0.0));
        let layout = self.layout.borrow();
        let Some(layout) = layout.as_ref() else {
            return;
        };
        if let Some(reveal) = &self.reveal {
            reveal.painted(cx.content.width());
        }
        let base = &cx.text_brush();
        let origin = cx.content.origin();
        self.inset.set(Point {
            x: origin.x - cx.rect.x0,
            y: origin.y - cx.rect.y0,
        });
        let underline_links = !self.text_links.is_empty() && cx.part(Part::Link).paint.underline;
        let radius = if self
            .spans
            .iter()
            .any(|span| !span.style.monospace && span.style.background.is_some())
        {
            Corners::all(cx.theme.radius(RadiusToken::SMALL))
        } else {
            Corners::ZERO
        };
        let code_radius = if self
            .spans
            .iter()
            .any(|span| span.style.monospace && Self::span_background(span, cx).is_some())
        {
            cx.part(Part::Code)
                .paint
                .corner_radius
                .resolve(cx.writing_direction, cx.theme)
        } else {
            Corners::ZERO
        };
        let mut painted = self.painted.borrow_mut();
        let current = painted.as_ref().is_some_and(|painted| {
            painted.origin == origin
                && painted.underline_links == underline_links
                && painted.radius == radius
                && painted.code_radius == code_radius
                && painted.colors.len() == self.spans.len()
                && self
                    .spans
                    .iter()
                    .zip(&painted.colors)
                    .all(|(span, color)| Self::span_color(span, base, cx) == *color)
                && self
                    .spans
                    .iter()
                    .zip(&painted.backgrounds)
                    .all(|(span, color)| Self::span_background(span, cx) == *color)
        });
        if !current {
            let colors: Vec<Brush> = self
                .spans
                .iter()
                .map(|span| Self::span_color(span, base, cx))
                .collect();
            let backgrounds: Vec<Option<Color>> = self
                .spans
                .iter()
                .map(|span| Self::span_background(span, cx))
                .collect();
            let mut background_ops = Vec::new();
            if backgrounds.iter().any(Option::is_some) {
                for (rect, span) in layout.span_backgrounds(origin) {
                    if let Some(color) = backgrounds.get(span).copied().flatten() {
                        let radius = if self.spans[span].style.monospace {
                            code_radius
                        } else {
                            radius
                        };
                        background_ops.push(PaintOp::FillRect {
                            rect,
                            radius,
                            brush: color.into(),
                        });
                    }
                }
            }
            let runs = painted
                .take()
                .map_or_else(|| rich_glyph_runs(layout), |painted| painted.runs);
            let ink = |span: usize| colors.get(span).cloned().unwrap_or(Color::BLACK.into());
            let mut ops: Vec<PaintOp> = self.image_ops(layout, origin);
            ops.extend(runs.runs.iter().map(|(run, span)| PaintOp::Glyphs {
                origin,
                brush: ink(*span),
                run: Arc::clone(run),
            }));
            if underline_links {
                ops.extend(
                    runs.underlines
                        .iter()
                        .map(|&(rect, span)| PaintOp::FillRect {
                            rect: rect.translated(origin),
                            radius: Corners::ZERO,
                            brush: ink(span),
                        }),
                );
            }
            if self.spans.iter().any(|span| span.style.strikethrough) {
                for (rect, span) in layout.strikethroughs(origin) {
                    if self
                        .spans
                        .get(span)
                        .is_some_and(|span| span.style.strikethrough)
                    {
                        ops.push(PaintOp::FillRect {
                            rect,
                            radius: Corners::ZERO,
                            brush: colors[span].clone(),
                        });
                    }
                }
            }
            *painted = Some(Painted {
                origin,
                colors,
                backgrounds,
                underline_links,
                radius,
                code_radius,
                background_ops,
                ops,
                runs,
            });
        }
        if let Some(painted) = painted.as_ref() {
            out.extend(painted.background_ops.iter().cloned());
        }
        if let Some(range) = &self.selected {
            crate::selection::paint_rich_selected(
                layout,
                scope_range(*range),
                self.direction,
                cx,
                out,
            );
        }
        if let Some(painted) = painted.as_ref() {
            out.extend(painted.ops.iter().cloned());
        }
        if let Some(range) = &self.selected {
            self.paint_selected_images(layout, scope_range(*range), cx, out);
        }
        if let Some(index) = cx.focused_stop() {
            let link = cx.part(Part::Link);
            let widths = link.layout.border_width.resolve(cx.writing_direction);
            let sides = [widths.top, widths.right, widths.bottom, widths.left];
            if let Some(color) = link.paint.border_color
                && sides.iter().any(|&width| width > 0.0)
            {
                let color = color.resolve(cx.theme);
                let radius = link
                    .paint
                    .corner_radius
                    .resolve(cx.writing_direction, cx.theme);
                let uniform = sides.iter().all(|&width| width == widths.top);
                for &rect in self.link_boxes(layout, index).iter() {
                    let rect = rect.translated(origin);
                    out.push(if uniform {
                        PaintOp::StrokeRect {
                            rect,
                            radius,
                            width: widths.top,
                            brush: color.into(),
                        }
                    } else {
                        PaintOp::StrokeSides {
                            rect,
                            radius,
                            widths,
                            brush: color.into(),
                        }
                    });
                }
            }
        }
    }
}

impl RichText {
    /// Returns an operation that paints each span's image over its inline
    /// box, offset by `origin`.
    fn image_ops(&self, layout: &RichLayout, origin: Point) -> Vec<PaintOp> {
        if self.spans.iter().all(|span| span.image.is_none()) {
            return Vec::new();
        }
        layout
            .inline_boxes(origin)
            .into_iter()
            .filter_map(|(rect, span)| {
                let image = self.spans.get(span)?.image.as_ref()?;
                Some(PaintOp::Image {
                    rect,
                    radius: Corners::ZERO,
                    image: image.image.clone(),
                    tint: None,
                })
            })
            .collect()
    }

    /// Highlights the inline box of every span that `range` of the joined
    /// text covers, over its image.
    fn paint_selected_images(
        &self,
        layout: &RichLayout,
        range: Range<usize>,
        cx: &PaintCx<'_>,
        out: &mut Vec<PaintOp>,
    ) {
        if range.is_empty() || self.spans.iter().all(|span| span.image.is_none()) {
            return;
        }
        let color = crate::selection::selection_color(cx);
        for (rect, span) in layout.inline_boxes(cx.content.origin()) {
            let covered = self
                .ranges
                .get(span)
                .is_some_and(|text| text.start < range.end && range.start < text.end);
            if covered {
                out.push(PaintOp::FillRect {
                    rect,
                    radius: Corners::ZERO,
                    brush: color.into(),
                });
            }
        }
    }
}

/// Creates a paragraph that shows `spans`, wrapped as one block.
///
/// The spans can be fixed or read from signals. A change that touches only
/// span colors, backgrounds or strikethrough repaints the paragraph without
/// laying it out, and a change to hints does neither. A change to the text,
/// the font style, a size or which spans are links lays it out again.
///
/// The style name is `rich-text`. The `::code` part styles monospace
/// spans and `::selection` paints the highlight in a selection scope.
/// The `::link` border color, widths and corner radii draw the keyboard
/// focus ring around the focused link only, without changing layout.
///
/// A link uses the `::link` part's underline and color unless the span
/// overrides the color. It shows the pointing cursor while the pointer
/// is over it. A press and a release over the same link run its
/// handler once. A link with a hint shows it in a tooltip below its line
/// while the pointer rests on it. The paragraph responds to the pointer
/// over its links alone, so a press or a hover anywhere else reaches the
/// nearest ancestor that responds. The accessible value is the joined text of every span.
///
/// ```
/// use std::rc::Rc;
///
/// use smudge_text::{FontWeight, Span, SpanStyle, rich_text};
///
/// let paragraph = rich_text(Rc::from([
///     Span::new("Read the ", SpanStyle::default()),
///     Span::new(
///         "guide",
///         SpanStyle {
///             link: Some(Rc::new(|| println!("open the guide"))),
///             ..SpanStyle::default()
///         },
///     ),
///     Span::new(
///         " first.",
///         SpanStyle {
///             weight: Some(FontWeight::BOLD),
///             ..SpanStyle::default()
///         },
///     ),
/// ]));
/// ```
///
/// # Panics
///
/// Panics if called during thread shutdown after this thread's
/// [default stylesheet](crate::default_stylesheet) has started being destroyed.
#[track_caller]
pub fn rich_text(spans: impl Into<Value<Rc<[Span]>>>) -> Element<RichText> {
    paragraph().bind(SpansKey, spans, set_spans)
}

struct SignKey;

/// Creates a [`rich_text`] of one span that is the sign of a control, such as
/// a link that is an arrow. The `content` of a stylesheet replaces what it
/// shows, and assistive technology goes on to read the text of `span`.
#[doc(hidden)]
#[track_caller]
pub fn rich_sign(span: Span) -> Element<RichText> {
    let spans: Rc<[Span]> = Rc::from([span]);
    paragraph()
        .bind(SpansKey, Value::Static(spans), set_spans)
        .bind(SignKey, Value::Static(true), |rich, sign| {
            rich.sign = sign;
            Dirty::Clean
        })
}

#[track_caller]
fn paragraph() -> Element<RichText> {
    let layout: Rc<RefCell<Option<RichLayout>>> = Rc::new(RefCell::new(None));
    let links: Links = Rc::new(RefCell::new(Vec::new()));
    let hints: Hints = Rc::new(RefCell::new(Vec::new()));
    let pressed: Rc<Cell<Option<usize>>> = Rc::new(Cell::new(None));
    let inset = Rc::new(Cell::new(Point { x: 0.0, y: 0.0 }));
    let span_at: Rc<dyn Fn(Point) -> Option<usize>> = {
        let layout = Rc::clone(&layout);
        let inset = Rc::clone(&inset);
        Rc::new(move |point: Point| {
            let inset = inset.get();
            layout
                .borrow()
                .as_ref()?
                .span_at(point.x - inset.x, point.y - inset.y)
        })
    };
    let link_at: Rc<dyn Fn(Point) -> Option<usize>> = {
        let span_at = Rc::clone(&span_at);
        let links = Rc::clone(&links);
        Rc::new(move |point: Point| {
            let span = span_at(point)?;
            links.borrow().get(span)?.as_ref()?;
            Some(span)
        })
    };
    let hovered: RwSignal<Option<(Rc<str>, Rect)>> = RwSignal::new(None);

    let down_link = Rc::clone(&link_at);
    let down_pressed = Rc::clone(&pressed);
    let cancel_pressed = Rc::clone(&pressed);
    let up_links = Rc::clone(&links);
    let region_link = Rc::clone(&link_at);
    let move_link = Rc::clone(&link_at);
    let move_hints = Rc::clone(&hints);
    let move_layout = Rc::clone(&layout);
    let move_inset = Rc::clone(&inset);
    let (anchor_hint, text_hint, hidden_hint) = (hovered.clone(), hovered.clone(), hovered.clone());
    let rich = RichText::new(
        Rc::clone(&layout),
        Rc::clone(&links),
        Rc::clone(&hints),
        inset,
    );
    // The cursor shows only where the paragraph responds, over its links.
    Element::new(rich)
        .style_name("rich-text")
        .default_stylesheet(crate::default_stylesheet())
        .bind(
            FontGenerationKey,
            TextSystem::font_generation,
            apply_font_generation,
        )
        .cursor(Cursor::Pointer)
        .responds_at(move |point| region_link(point).is_some())
        .on_pointer_move(move |point| {
            let hint = move_link(point).and_then(|span| {
                let hint = move_hints.borrow().get(span).cloned().flatten()?;
                let line = hinted_line(&move_layout, move_inset.get(), span, point)?;
                Some((hint, line))
            });
            if hovered.with(|shown| *shown != hint) {
                hovered.set(hint);
            }
        })
        .on_pointer_down(move |point| down_pressed.set(down_link(point)))
        .on_pointer_cancel(move || cancel_pressed.set(None))
        .on_pointer_up(move |point| {
            let Some(span) = pressed.take() else {
                return;
            };
            if link_at(point) != Some(span) {
                return;
            }
            // The handler runs with no borrow held, so it can write signals
            // that hand the paragraph new spans.
            let handler = up_links.borrow().get(span).cloned().flatten();
            if let Some(handler) = handler {
                handler();
            }
        })
        .tooltip_at(
            move || anchor_hint.with(|hint| hint.as_ref().map(|(_, line)| *line)),
            move || {
                let (text, hidden) = (text_hint.clone(), hidden_hint.clone());
                tooltip_box(move || {
                    text.with(|hint| {
                        hint.as_ref()
                            .map_or_else(String::new, |(hint, _)| hint.to_string())
                    })
                })
                .hidden(move || hidden.with(Option::is_none))
            },
        )
}

/// Returns the rectangle of the piece of span `span`, its text or the image
/// in its place, that lies on the line under `point`, relative to the node,
/// or `None` when there is none.
fn hinted_line(
    layout: &RefCell<Option<RichLayout>>,
    inset: Point,
    span: usize,
    point: Point,
) -> Option<Rect> {
    let layout = layout.borrow();
    let layout = layout.as_ref()?;
    let on_line =
        |(rect, piece): &(Rect, usize)| *piece == span && (rect.y0..rect.y1).contains(&point.y);
    layout
        .span_backgrounds(inset)
        .into_iter()
        .find(on_line)
        .or_else(|| layout.inline_boxes(inset).into_iter().find(on_line))
        .map(|(rect, _)| rect)
}

/// Additional text styling for a [`rich_text`] paragraph.
pub trait RichTextExt: Sized {
    /// Sets the default size of spans marked [`SpanStyle::monospace`].
    /// A span's own size takes precedence. Pass pixels or an `em` factor
    /// relative to the paragraph's computed font size. Other units,
    /// negative and nonfinite values fall back to the `::code` size,
    /// which inherits from the paragraph by default.
    ///
    /// ```
    /// use std::rc::Rc;
    /// use smudge_core::style::em;
    /// use smudge_text::{RichTextExt, Span, SpanStyle, rich_text};
    ///
    /// let paragraph = rich_text(Rc::from([Span::new("code", SpanStyle {
    ///     monospace: true,
    ///     ..SpanStyle::default()
    /// })])).code_size(em(0.9));
    /// ```
    fn code_size(self, size: Length) -> Self;

    /// Reports the paragraph's computed text on mount and whenever its
    /// font family, size, weight, slant or line height changes. Color alone
    /// never triggers the handler. A binding or stylesheet can revise the
    /// initial metrics before the first layout.
    ///
    /// Use this to size another view to match the paragraph. Do not feed
    /// the reported metrics back into the paragraph's own text style.
    /// For changes to available fonts, track [`TextSystem::font_generation`]
    /// separately. The last handler set wins.
    fn on_text_metrics(self, handler: impl Fn(&ComputedText) + 'static) -> Self;
}

struct CodeSizeKey;
struct MetricsKey;

impl RichTextExt for Element<RichText> {
    fn code_size(self, size: Length) -> Self {
        self.bind(CodeSizeKey, Value::Static(size), |rich, size| {
            rich.code_size = size;
            Dirty::Layout
        })
    }

    fn on_text_metrics(self, handler: impl Fn(&ComputedText) + 'static) -> Self {
        let observer = MetricsObserver {
            notify: Box::new(smudge_core::hot::wrap1_ref(handler)),
            initial: true,
        };
        self.bind(MetricsKey, Value::Static(observer), |rich, observer| {
            rich.metrics_observer = Some(observer);
            Dirty::Clean
        })
    }
}

/// Builder method for emergency line breaks in a [`rich_text`] element.
///
/// Import this trait to enable wrapping long unbroken text:
///
/// ```
/// use std::rc::Rc;
///
/// use smudge_text::{RichTextWrapExt, Span, SpanStyle, rich_text};
///
/// let paragraph = rich_text(Rc::from([Span::new("VeryLongIdentifier", SpanStyle::default())]))
///     .overflow_wrap_anywhere(true);
/// ```
pub trait RichTextWrapExt: Sized {
    /// Allows extra breaks inside otherwise unbreakable text when needed to
    /// fit the available width. This is off by default and does not modify the
    /// underlying text. Changing the setting lays the paragraph out again.
    fn overflow_wrap_anywhere(self, enabled: impl Into<Value<bool>>) -> Self;
}

struct OverflowWrapKey;

impl RichTextWrapExt for Element<RichText> {
    fn overflow_wrap_anywhere(self, enabled: impl Into<Value<bool>>) -> Self {
        self.bind(OverflowWrapKey, enabled, |rich, enabled| {
            if rich.overflow_wrap_anywhere == enabled {
                return Dirty::Clean;
            }
            rich.overflow_wrap_anywhere = enabled;
            rich.invalidate_layout();
            Dirty::Layout
        })
    }
}

/// The key of a paragraph's spans binding.
struct SpansKey;

fn set_upright_spans(
    rich: &mut RichText,
    (spans, upright): (Rc<[Span]>, Option<Rc<[bool]>>),
) -> Dirty {
    let upright = upright.filter(|mask| mask.len() == spans.len() && mask.iter().any(|flag| *flag));
    let changed = rich.upright != upright;
    rich.upright = upright;
    let dirty = set_spans(rich, spans);
    if changed && dirty != Dirty::Layout {
        rich.invalidate_layout();
        Dirty::Layout
    } else {
        dirty
    }
}

/// Writes `spans` into the paragraph, and lays it out again or repaints it
/// as far as the change asks.
fn set_spans(rich: &mut RichText, spans: Rc<[Span]>) -> Dirty {
    if Rc::ptr_eq(&rich.spans, &spans) {
        return Dirty::Clean;
    }
    let change = span_change(&rich.spans, &spans);
    {
        let mut links = rich.links.borrow_mut();
        links.clear();
        links.extend(spans.iter().map(|span| span.style.link.clone()));
        let mut hints = rich.hints.borrow_mut();
        hints.clear();
        hints.extend(spans.iter().map(|span| span.style.hint.clone()));
    }
    if change == SpanChange::Layout {
        rich.text.clear();
        rich.ranges.clear();
        for span in spans.iter() {
            let start = rich.text.len();
            rich.text.push_str(&span.text);
            rich.ranges.push(start..rich.text.len());
        }
        rich.spans = spans;
        rich.text_links = rich.collect_text_links();
        rich.invalidate_layout();
        return Dirty::Layout;
    }
    // Which spans join into one link decides the links a screen reader
    // reaches, so a change there projects the paragraph again.
    rich.spans = spans;
    let links = rich.collect_text_links();
    let relinked = rich
        .text_links
        .iter()
        .map(|link| (&link.bytes, &link.spans))
        .ne(links.iter().map(|link| (&link.bytes, &link.spans)));
    rich.text_links = links;
    if relinked {
        rich.link_geometry.get_mut().take();
    }
    match change {
        SpanChange::Colors => {
            *rich.painted.borrow_mut() = None;
            Dirty::Paint
        }
        _ if relinked => Dirty::Paint,
        _ => Dirty::Clean,
    }
}

/// The layout of a paragraph, shared with its pointer handlers.
pub(crate) type SharedLayout = Rc<RefCell<Option<RichLayout>>>;

/// Where a paragraph hands its shared layout to a selection scope.
pub(crate) type LayoutSink = Rc<RefCell<Option<SharedLayout>>>;

/// Hands the paragraph's layout to `sink`, so a selection scope can find the
/// character under a drag.
pub(crate) fn share_layout(
    rich: &mut RichText,
    (sink, reveal): (LayoutSink, crate::selection::BlockReveal),
) -> Dirty {
    reveal.set_direction(rich.direction);
    reveal.set_align(rich.align);
    rich.reveal = Some(reveal);
    *sink.borrow_mut() = Some(Rc::clone(&rich.layout));
    Dirty::Clean
}

/// Writes the range a selection scope selected, and repaints when it changed.
pub(crate) fn set_selected(rich: &mut RichText, selected: Option<TextSelection>) -> Dirty {
    if rich.selected == selected {
        return Dirty::Clean;
    }
    rich.selected = selected;
    Dirty::Paint
}

/// The key of the binding that lays the text out again after a font change.
struct FontGenerationKey;

/// Lays the text out again with the fonts of `generation` when they changed
/// since the last layout. Fonts that were found for text that lacked something
/// concern no other text.
fn apply_font_generation(rich: &mut RichText, generation: u64) -> Dirty {
    if rich.font_generation == generation {
        return Dirty::Clean;
    }
    let since = std::mem::replace(&mut rich.font_generation, generation);
    if !TextSystem::changed_for_all(since)
        && !rich
            .layout
            .borrow()
            .as_ref()
            .is_some_and(|layout| layout.waits)
    {
        return Dirty::Clean;
    }
    rich.invalidate_layout();
    Dirty::Layout
}

#[cfg(test)]
#[path = "rich_text_tests.rs"]
mod tests;
