//! The label widget: one block of static or reactive text.
//!
//! A [`Label`] lays its text out through the thread's [`TextSystem`] with one
//! [`TextStyle`], measures itself from the laid out lines, and paints the
//! resulting glyph runs. A change to the text, the font size, the weight,
//! the family or the line cap lays the label out again, and a change to the
//! color or the alignment only repaints it.
//!
//! Create one with [`label`]. Text properties inherit from the parent
//! unless a stylesheet or a builder such as [`Element::font_size`] sets
//! them. Import [`LabelExt`] to set a line cap.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use smudge_core::element::Element;
use smudge_core::element::Value;
use smudge_core::geometry::{Corners, Point, Rect, Size};
use smudge_core::paint::GlyphRun;
use smudge_core::paint::PaintOp;
use smudge_core::semantics::{Role, Semantics, TextSelection};
use smudge_core::style::{ComputedText, TextAlign, WritingDirection};
use smudge_core::tree::Dirty;
use smudge_core::widget::AvailableSpace;
use smudge_core::widget::MeasureInput;
use smudge_core::widget::PaintCx;
use smudge_core::widget::Widget;

use crate::a11y::{Hidden, scope_range, scope_selection, text_runs};
use crate::elide::{Truncate, elided};
use crate::layout::{LinePlacement, TextLayout};
use crate::shared::{LayoutKey, SharedLayout};
use crate::style::TextStyle;
use crate::system::TextSystem;

/// A block of text laid out with one text style.
///
/// Build one with [`label`]. The label keeps the layout of its current text
/// and rebuilds it only when the text, the style or the offered width
/// changes, and keeps the glyph runs of that layout for as long as the
/// layout stays.
pub struct Label {
    /// The text the label shows.
    text: String,
    /// Whether the label is a sign that a stylesheet can replace.
    sign: bool,
    /// What a stylesheet shows in the place of [`Label::text`], which
    /// assistive technology goes on to read.
    content: Option<Rc<str>>,
    /// The font and color computed for this label.
    style: TextStyle,
    /// The most lines the label shows, or `None` for every line.
    max_lines: Option<u32>,
    /// Which part is left out of a text that does not fit, or `None` while only
    /// [`Label::max_lines`] cuts it.
    truncate: Option<Truncate>,
    /// What cuts the text at its start or its middle. Only a label that asks for
    /// it has one, so an app without such a label does not contain that code.
    elide: Option<Elide>,
    /// What shows in the place of a text without its start or its middle.
    elided: Option<Rc<TextLayout>>,
    /// The layout of [`Label::text`], unavailable before the first measure
    /// and after every change that invalidates it.
    ///
    /// The layout holds the shaped text once; measuring at another offered
    /// width re-breaks its lines instead of shaping the text again, which is
    /// what keeps a layout engine's repeated measure calls for one node cheap.
    layout: LayoutSlot,
    direction: WritingDirection,
    align: TextAlign,
    /// Where the lines of the layout were last put.
    placed: Cell<LinePlacement>,
    reveal: Option<crate::selection::BlockReveal>,
    /// The width the lines of [`Label::layout`] were last broken at, `None`
    /// for max content, or `None` inside `None` when nothing is laid out.
    broken_width: Option<Option<f32>>,
    /// The size of the text wrapped at every opportunity, which is its
    /// min-content size, or `None` until it is asked for.
    ///
    /// It is cached apart from the line breaking, so answering a min-content
    /// request never depends on the width other calls measured at.
    min_content: Option<Size>,
    /// The glyph runs of the current layout. Paint operations share them
    /// through an `Arc`.
    runs: RefCell<Option<Vec<Arc<GlyphRun>>>>,
    /// The font generation the shaped text was laid out under.
    font_generation: u64,
}

/// Retains shaping storage without exposing invalidated geometry to paint,
/// accessibility or selection readers.
#[derive(Default)]
pub(crate) struct LabelLayout {
    /// Allocated buffers, whether or not their layout is still current. Labels
    /// with the same text can share a layout, and one that changes it takes a
    /// copy.
    storage: Option<Rc<TextLayout>>,
    /// Whether the buffers contain measured geometry for the current text.
    valid: bool,
}

impl LabelLayout {
    /// Returns the measured layout only while it reflects the current text
    /// and style.
    pub(crate) fn as_ref(&self) -> Option<&TextLayout> {
        self.storage.as_deref().filter(|_| self.valid)
    }

    /// Returns the current layout for adjustments that do not reshape it.
    fn as_mut(&mut self) -> Option<&mut TextLayout> {
        self.storage
            .as_mut()
            .filter(|_| self.valid)
            .map(Rc::make_mut)
    }

    /// Takes the layout out and leaves a copy of a current one to break again.
    fn set_aside(&mut self) -> LabelLayout {
        let copy = LabelLayout {
            storage: self.storage.clone().filter(|_| self.valid),
            valid: self.valid,
        };
        std::mem::replace(self, copy)
    }

    /// Hides obsolete geometry and releases the old buffers when the text
    /// shrinks, so shorter text does not hold on to a larger layout, and when
    /// another label has them too.
    fn invalidate(&mut self, text_len: usize) {
        self.valid = false;
        if self
            .storage
            .as_mut()
            .is_some_and(|old| Rc::get_mut(old).is_none_or(|old| old.layout.text_len() > text_len))
        {
            self.storage = None;
        }
    }
}

/// Returns what shows at a width instead of a layout that was cut.
type Elide = fn(&Label, Option<f32>) -> Option<Rc<TextLayout>>;

/// The lines of a label that a window shows, while the label is measured for
/// something else.
struct LabelAside {
    layout: LabelLayout,
    broken_width: Option<Option<f32>>,
    elided: Option<Rc<TextLayout>>,
    placed: LinePlacement,
    runs: Option<Vec<Arc<GlyphRun>>>,
}

/// Where a label keeps its layout: in itself, or, once a selection scope
/// made it selectable, in a cell the scope's drag handler reads too, next to
/// the range the scope selected. A label outside a scope pays only for the
/// choice.
pub(crate) enum LayoutSlot {
    /// The label alone holds the layout.
    Own(RefCell<LabelLayout>),
    /// The label shares the layout with its selection.
    Shared {
        /// The layout, which the scope's drag handler reads.
        layout: Rc<RefCell<LabelLayout>>,
        /// The byte range of the text the scope selected, painted under the
        /// glyphs, or `None`.
        selected: Option<TextSelection>,
    },
}

impl LayoutSlot {
    /// Runs `f` with the layout, when there is one.
    ///
    /// # Panics
    ///
    /// Panics when the layout is borrowed mutably. Measurement and paint
    /// finish changing the layout before borrowing it to read.
    fn with<R>(&self, f: impl FnOnce(Option<&TextLayout>) -> R) -> R {
        match self {
            LayoutSlot::Own(layout) => f(layout.borrow().as_ref()),
            LayoutSlot::Shared { layout, .. } => f(layout.borrow().as_ref()),
        }
    }

    /// Returns the range a selection scope selected, when the label is
    /// selectable and part of the selection.
    fn selected(&self) -> Option<&TextSelection> {
        match self {
            LayoutSlot::Own(_) => None,
            LayoutSlot::Shared { selected, .. } => selected.as_ref(),
        }
    }

    /// Runs `f` with the layout to change.
    ///
    /// # Panics
    ///
    /// Panics when a shared layout is already borrowed, which a handler
    /// reading it never is while the label measures.
    fn with_mut<R>(&self, f: impl FnOnce(&mut LabelLayout) -> R) -> R {
        match self {
            LayoutSlot::Own(layout) => f(&mut layout.borrow_mut()),
            LayoutSlot::Shared { layout, .. } => f(&mut layout.borrow_mut()),
        }
    }
}

impl Label {
    /// Creates a label with the default style until it mounts.
    pub(crate) fn new(text: String) -> Label {
        Label {
            text,
            sign: false,
            content: None,
            style: TextStyle::default(),
            max_lines: None,
            truncate: None,
            elide: None,
            elided: None,
            layout: LayoutSlot::Own(RefCell::default()),
            direction: WritingDirection::default(),
            align: TextAlign::default(),
            placed: Cell::default(),
            reveal: None,
            broken_width: None,
            min_content: None,
            runs: RefCell::new(None),
            font_generation: 0,
        }
    }

    /// Returns the text the label paints.
    fn shown(&self) -> &str {
        self.content.as_deref().unwrap_or(&self.text)
    }

    /// Returns the most lines that the label shows. A truncated one shows a
    /// single line unless it is cut at its end.
    fn lines_kept(&self) -> Option<u32> {
        match self.truncate {
            Some(Truncate::End) => self.max_lines.or(Some(1)),
            Some(_) => self.max_lines.min(Some(1)).or(Some(1)),
            None => self.max_lines,
        }
    }

    /// Returns what shows instead of a layout that was cut, when a part other
    /// than the end is to be left out. A label whose text can be selected ends
    /// early instead, because every position in the text is one on the screen
    /// there.
    fn without_part(&self, width: Option<f32>) -> Option<Rc<TextLayout>> {
        let LayoutSlot::Own(layout) = &self.layout else {
            return None;
        };
        let at = self.truncate.filter(|at| *at != Truncate::End)?;
        let cut = layout.borrow().as_ref()?.truncation.is_some();
        (cut && self.max_lines != Some(0))
            .then(|| Rc::new(elided(self.shown(), &self.style, self.direction, width, at)))
    }

    /// Invalidates the layout and drops the cached glyph runs and size.
    fn invalidate_layout(&mut self) {
        self.layout
            .with_mut(|layout| layout.invalidate(self.shown().len()));
        self.broken_width = None;
        self.elided = None;
        self.placed.take();
        self.min_content = None;
        *self.runs.borrow_mut() = None;
    }
}

impl Widget for Label {
    fn text_changed(&mut self, text: &ComputedText) -> Dirty {
        if self.align != text.align {
            self.align = text.align;
            if let Some(reveal) = &self.reveal {
                reveal.set_align(text.align);
            }
        }
        if self.style.update(text) {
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

    /// Reports the text as the accessible value.
    ///
    /// The role is what an accessibility backend maps a static text to, and
    /// such a node takes its name from its value there, so the text rides in
    /// the value and the label stays empty.
    fn semantics(&self) -> Option<Semantics> {
        let text_runs = self.layout.with(|layout| {
            layout
                .filter(|_| self.content.is_none() && self.elided.is_none())
                .map(|layout| {
                    let hidden = layout.truncation.as_ref().map(|truncation| Hidden {
                        kept_lines: truncation.kept_lines,
                        cut: layout.last_cut().map(|(_, cut)| cut),
                    });
                    text_runs(&layout.layout, &self.text, Point::default(), hidden, &[])
                })
                .unwrap_or_default()
        });
        Some(Semantics {
            value: Some(self.text.clone()),
            text_runs,
            text_selection: self.layout.selected().and_then(|range| {
                scope_selection(
                    *range,
                    self.text.len(),
                    self.direction == WritingDirection::RightToLeft,
                )
            }),
            ..Semantics::new(Role::Label)
        })
    }

    fn role(&self) -> Option<Role> {
        Some(Role::Label)
    }

    /// Lays the text out against the offered width and returns its size.
    ///
    /// A definite [`AvailableSpace::Definite`] wraps the text at that width,
    /// and [`AvailableSpace::MaxContent`] lays it out on one line. An
    /// [`AvailableSpace::MinContent`] request gets the text wrapped at every
    /// opportunity, whose width is its longest unbreakable word, so a label
    /// in a row too narrow for it can shrink and wrap instead of overflowing
    /// and squeezing its siblings. A label capped to one line can answer
    /// with its ellipsis alone and one line of height when ellipsis
    /// truncation is supported. Under a cap of more lines, the min-content height stays
    /// the full text's, since it answers what the text needs rather than what
    /// the cap shows; the line cap reports its height at a definite width.
    ///
    /// The text is shaped once and kept; a call that offers another width
    /// than the last one re-breaks the shaped text's lines, because the
    /// layout engine measures one node at several widths within a pass. The
    /// min-content answer breaks the same shaped text at every opportunity
    /// and then breaks it back at the width the label was last measured at,
    /// so once the label has been measured at one, the answer never changes
    /// the lines paint draws. The glyph runs are dropped whenever the shaped text
    /// or its line breaking changed, so paint rebuilds them from the lines the
    /// last call left.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`TextSystem::with`](crate::TextSystem::with),
    /// in particular when called from inside another `with` call on the same
    /// thread.
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        if input.available_width == AvailableSpace::MinContent && input.known_width.is_none() {
            self.shape();
            if self.min_content.is_none() {
                let painted = self.broken_width;
                let (max_lines, style, text) = (self.lines_kept(), &self.style, self.shown());
                let size = self.layout.with_mut(|layout| {
                    layout
                        .as_mut()
                        .expect("the layout was just built or is cached")
                        .min_content(text, max_lines, style)
                });
                self.min_content = Some(size);
                // Paint draws the lines the layout holds, so they go back to
                // the width the label was last measured at, truncated as the
                // label was last shown. A label measured nowhere yet goes
                // back to max content, so the cache key the next measure
                // reads never describes a state the label was not left in.
                self.shape_and_show(painted.unwrap_or(None));
            } else {
                crate::counts::count(|counts| counts.text_cache_hits += 1);
            }
            return self.min_content;
        }
        let max_width = wrap_width(input.available_width);
        if self.broken_width != Some(max_width) {
            self.shape_and_show(max_width);
        } else {
            crate::counts::count(|counts| counts.text_cache_hits += 1);
        }
        if let Some(elided) = &self.elided {
            return Some(elided.size());
        }
        Some(self.layout.with(|layout| {
            layout
                .expect("the layout was just built or is cached")
                .size()
        }))
    }

    fn layout_mark_keeps_size_if_measure_does(&self) -> bool {
        true
    }

    fn set_measured_aside(&mut self) -> Option<Box<dyn Any>> {
        Some(Box::new(LabelAside {
            layout: self.layout.with_mut(LabelLayout::set_aside),
            broken_width: self.broken_width,
            elided: self.elided.clone(),
            placed: self.placed.get(),
            runs: self.runs.take(),
        }))
    }

    fn restore_measured(&mut self, kept: Box<dyn Any>) {
        if let Ok(kept) = kept.downcast::<LabelAside>() {
            let kept = *kept;
            self.layout.with_mut(|layout| *layout = kept.layout);
            self.broken_width = kept.broken_width;
            self.elided = kept.elided;
            self.placed.set(kept.placed);
            self.runs.replace(kept.runs);
        }
    }

    /// Appends one [`PaintOp::Glyphs`] per run of the current layout.
    ///
    /// The runs are rebuilt when they were invalidated. The operations carry
    /// the position of the content box and the resolved text color, which can
    /// change with the theme or an ancestor's state.
    ///
    /// # Panics
    ///
    /// Panics when the glyph runs are already borrowed on this thread, which
    /// the paint pass cannot do: it paints one node at a time and a widget
    /// never paints its own node again from inside the call.
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let width = cx.content.width().max(0.0);
        let placement = LinePlacement::new(width, self.align, self.direction);
        if let Some(elided) = &self.elided {
            let mut origin = cx.content.origin();
            origin.x += elided.line_shift(0, placement);
            return self.paint_runs(elided, origin, cx, out);
        }
        if self.placed.get() != placement {
            self.layout.with_mut(|layout| {
                if let Some(layout) = layout.as_mut() {
                    layout.place_lines(self.broken_width.flatten(), placement);
                    self.placed.set(placement);
                    *self.runs.borrow_mut() = None;
                }
            });
        }
        self.layout
            .with(|layout| self.paint_layout(layout, cx, out));
        if let Some(reveal) = &self.reveal {
            reveal.painted(width);
        }
    }
}

impl Label {
    /// Forgets how the lines are broken and cut, but not the shaped text.
    fn cut_anew(&mut self) -> Dirty {
        self.broken_width = None;
        self.elided = None;
        self.min_content = None;
        *self.runs.borrow_mut() = None;
        Dirty::Layout
    }

    /// Paints `layout`, the label's current layout when it has one, as
    /// [`Widget::paint`] describes, with the selected range under the glyphs.
    fn paint_layout(&self, layout: Option<&TextLayout>, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let Some(layout) = layout else {
            return;
        };
        if let Some(range) = self.layout.selected() {
            crate::selection::paint_selected(
                &layout.layout,
                scope_range(*range),
                Some(layout.size().height),
                self.direction,
                layout.last_cut(),
                cx,
                out,
            );
        }
        self.paint_runs(layout, cx.content.origin(), cx, out);
    }

    /// Paints the glyphs of `layout` with its top left
    /// corner at `origin`, and the lines under and through them.
    fn paint_runs(
        &self,
        layout: &TextLayout,
        origin: Point,
        cx: &PaintCx<'_>,
        out: &mut Vec<PaintOp>,
    ) {
        let brush = cx.text_brush();
        let mut runs = self.runs.borrow_mut();
        let runs =
            runs.get_or_insert_with(|| layout.paint_runs().into_iter().map(Arc::new).collect());
        out.extend(runs.iter().map(|run| PaintOp::Glyphs {
            origin,
            brush: brush.clone(),
            run: Arc::clone(run),
        }));
        let paint = &cx.style.paint;
        let under = paint.underline.then(|| layout.underlines(origin));
        let through = paint.strikethrough.then(|| layout.strikethroughs(origin));
        let lines = under.into_iter().chain(through).flatten();
        out.extend(lines.map(|rect| PaintOp::FillRect {
            rect,
            radius: Corners::ZERO,
            brush: brush.clone(),
        }));
    }
}

impl Label {
    /// Shapes [`Label::text`] with [`Label::style`] when no shaped layout is
    /// kept, breaks its lines at `max_width`, and cuts the lines to
    /// [`Label::max_lines`].
    ///
    /// Lines that are at `max_width` already stay, and so do the cached glyph
    /// runs, which bake the line positions in.
    fn shape_and_show(&mut self, max_width: Option<f32>) {
        self.shape();
        self.broken_width = Some(max_width);
        let (max_lines, style, text) = (self.lines_kept(), &self.style, self.shown());
        let stays = |layout: &TextLayout| {
            layout.shows(max_width) && !layout.needs_cut(max_lines, max_width)
        };
        if self.layout.with(|layout| layout.is_some_and(stays)) {
            if self.elided.take().is_some() {
                *self.runs.borrow_mut() = None;
            }
            return;
        }
        self.layout.with_mut(|cache| {
            let layout = cache.as_mut().expect("the layout was just shaped");
            layout.rebreak(max_width);
            layout.truncate(text, max_lines, max_width, style);
        });
        self.elided = self.elide.and_then(|elide| elide(self, max_width));
        self.placed.take();
        *self.runs.borrow_mut() = None;
    }

    /// Shapes [`Label::text`] with [`Label::style`] when no shaped layout is
    /// kept, or takes the layout of a label with the same text, whose lines are
    /// those of max content.
    fn shape(&mut self) {
        if self.layout.with(|layout| layout.is_some()) {
            return;
        }
        let key = LayoutKey {
            text: self.shown(),
            style: &self.style,
            direction: self.direction,
            max_lines: self.lines_kept(),
        };
        // The web build goes without the code of the shared layouts, because
        // its size counts more there.
        let shared = if cfg!(target_arch = "wasm32") {
            None
        } else {
            SharedLayout::find(key)
        };
        let min_content = shared.as_ref().map(|shared| shared.min_content);
        self.layout.with_mut(|cache| {
            if let Some(shared) = shared {
                cache.storage = Some(shared.layout);
            } else {
                let storage = cache
                    .storage
                    .get_or_insert_with(|| Rc::new(TextLayout::empty()));
                TextSystem::with(|system| {
                    Rc::make_mut(storage).build_into(key.text, key.style, key.direction, system);
                });
            }
            cache.valid = true;
        });
        self.placed.take();
        *self.runs.borrow_mut() = None;
        if min_content.is_some() {
            self.min_content = min_content;
            self.broken_width = Some(None);
        }
    }
}

/// Creates a label that shows `text`. Its style name is `label`.
///
/// A tab is as wide as four spaces and does not align to columns. Other control
/// characters, except line breaks, show nothing and take no room.
///
/// A selectable label paints its highlight from `label::selection`.
/// The text can be fixed or read from signals:
///
/// ```
/// use smudge_core::reactive::{prelude::*, signal_local};
/// use smudge_text::label;
///
/// let (name, set_name) = signal_local("World".to_owned());
/// let greeting = label(move || format!("Hello, {}", name.get()));
/// set_name.set("Smudge".to_owned());
/// ```
///
/// # Panics
///
/// Panics if called during thread shutdown after this thread's
/// [default stylesheet](crate::default_stylesheet) has started being destroyed.
#[track_caller]
pub fn label(text: impl Into<Value<String>>) -> Element<Label> {
    Element::new(Label::new(String::new()))
        .style_name("label")
        .default_stylesheet(crate::default_stylesheet())
        .bind(
            FontGenerationKey,
            TextSystem::font_generation,
            apply_font_generation,
        )
        .bind(TextKey, text, set_text)
}

struct SignKey;

/// Creates a [`label`] that is the sign of a control, such as the cross that
/// closes it. The `content` of a stylesheet replaces what it shows, and
/// assistive technology goes on to read `text`.
#[doc(hidden)]
#[track_caller]
pub fn sign(text: impl Into<Value<String>>) -> Element<Label> {
    label(text).bind(SignKey, Value::Static(true), |label, sign| {
        label.sign = sign;
        Dirty::Clean
    })
}

/// Sets the wrapping limit of a [`label`] element.
pub trait LabelExt: Sized {
    /// Caps the lines the label shows at `max_lines`.
    ///
    /// A layout that breaks into more lines, or whose last kept line is
    /// wider than the label, keeps its first `max_lines` and ends the last
    /// one with an ellipsis, cut back on a cluster boundary so the whole fits
    /// the width the label wraps at. A width below the ellipsis's own advance
    /// leaves it standing alone and past the width. The ellipsis is on the
    /// left in a right-to-left paragraph, including Latin text in a
    /// right-to-left subtree. Text in fonts that map neither an ellipsis nor a full stop
    /// is truncated without an ellipsis. `None`, the default, shows
    /// every line. The accessible value keeps the full text either way. The
    /// cap can change what the label measures, so the node is laid out
    /// again, without shaping the text again.
    ///
    /// ```
    /// use smudge_text::LabelExt;
    /// use smudge_text::label;
    ///
    /// let capped = label("Hello").max_lines(Some(2));
    /// let uncapped = label("Hello").max_lines(None);
    /// ```
    fn max_lines(self, max_lines: impl Into<Value<Option<u32>>>) -> Self;

    /// Keeps the text on one line and leaves out the part that `truncate` names
    /// when it does not fit.
    ///
    /// An ellipsis takes the place of that part. The cut never goes through a
    /// character with its combining marks, and the text next to it has no
    /// whitespace there. A line break shows as a space. The start of the text is
    /// its reading start, which is on the right for text that reads from right
    /// to left. The accessible value keeps the full text.
    ///
    /// With [`Truncate::End`] the text can have more lines up to the
    /// [`max_lines`](Self::max_lines) of the label. A label whose text can be
    /// selected is always cut at its end.
    ///
    /// ```
    /// use smudge_text::{LabelExt, Truncate, label};
    ///
    /// let path = label("/home/ada/projects/orbit/notes.md").truncate(Truncate::Start);
    /// let id = label("7f3c91d2e8a04b56").truncate(Truncate::Middle);
    /// ```
    fn truncate(self, truncate: impl Into<Value<Truncate>>) -> Self;
}

/// The key of a label's text binding.
struct TextKey;

/// The key of a label's line cap binding.
struct MaxLinesKey;

/// The key of a label's truncation binding.
struct TruncateKey;

impl LabelExt for Element<Label> {
    fn max_lines(self, max_lines: impl Into<Value<Option<u32>>>) -> Self {
        self.bind(MaxLinesKey, max_lines, set_max_lines)
    }

    fn truncate(self, truncate: impl Into<Value<Truncate>>) -> Self {
        self.bind(TruncateKey, truncate, set_truncate)
    }
}

/// Writes `text` into the label and relays it out when it changed.
pub(crate) fn set_text(label: &mut Label, text: String) -> Dirty {
    if label.text == text {
        return Dirty::Clean;
    }
    label.text = text;
    label.invalidate_layout();
    Dirty::Layout
}

/// Writes the line cap into the label and relays it out when it changed.
///
/// The shaped text stays: only its lines are broken and cut again.
fn set_max_lines(label: &mut Label, max_lines: Option<u32>) -> Dirty {
    if label.max_lines == max_lines {
        return Dirty::Clean;
    }
    label.max_lines = max_lines;
    label.cut_anew()
}

/// Writes which part to leave out into the label and relays it out when it
/// changed.
pub(crate) fn set_truncate(label: &mut Label, truncate: Truncate) -> Dirty {
    if label.truncate == Some(truncate) {
        return Dirty::Clean;
    }
    label.truncate = Some(truncate);
    label.elide = Some(Label::without_part);
    label.cut_anew()
}

/// How far past a definite width a line may run before it wraps.
///
/// A parent sized to the label's one-line width hands that width back after
/// adding and subtracting its padding and border, which can come back a
/// rounding error short of the text and wrap it at its last space.
const WRAP_TOLERANCE: f32 = 0.01;

/// The maximum width a layout wraps at for the space offered on the x axis.
///
/// A definite space wraps the text at that width, give or take
/// [`WRAP_TOLERANCE`], a max-content request lays it out on one line, and a
/// min-content request wraps it at every opportunity. `measure` answers
/// min-content from its own cache before it gets here, so the last arm only
/// keeps the mapping right for any other caller.
pub(crate) fn wrap_width(space: AvailableSpace) -> Option<f32> {
    match space {
        AvailableSpace::Definite(width) => Some(width + WRAP_TOLERANCE),
        AvailableSpace::MaxContent => None,
        AvailableSpace::MinContent => Some(0.0),
    }
}

/// Moves the label's layout into `shared`, which its selection reads, so a
/// drag over the label can find the character under the pointer.
pub(crate) fn share_layout(
    label: &mut Label,
    (shared, reveal): (Rc<RefCell<LabelLayout>>, crate::selection::BlockReveal),
) -> Dirty {
    reveal.set_direction(label.direction);
    reveal.set_align(label.align);
    label.reveal = Some(reveal);
    if let LayoutSlot::Own(layout) = &mut label.layout {
        *shared.borrow_mut() = std::mem::take(layout.get_mut());
        label.layout = LayoutSlot::Shared {
            layout: shared,
            selected: None,
        };
    }
    Dirty::Clean
}

/// Writes the range a selection scope selected, and repaints when it changed.
pub(crate) fn set_selected(label: &mut Label, range: Option<TextSelection>) -> Dirty {
    let LayoutSlot::Shared { selected, .. } = &mut label.layout else {
        return Dirty::Clean;
    };
    if *selected == range {
        return Dirty::Clean;
    }
    *selected = range;
    Dirty::Paint
}

/// The key of the binding that lays the text out again after a font change.
struct FontGenerationKey;

/// Lays the text out again with the fonts of `generation` when they changed
/// since the last layout. Fonts that were found for text that lacked something
/// concern no other text.
fn apply_font_generation(label: &mut Label, generation: u64) -> Dirty {
    if label.font_generation == generation {
        return Dirty::Clean;
    }
    let since = std::mem::replace(&mut label.font_generation, generation);
    if !TextSystem::changed_for_all(since)
        && !label
            .layout
            .with(|layout| layout.is_some_and(|layout| layout.waits))
    {
        return Dirty::Clean;
    }
    label.invalidate_layout();
    Dirty::Layout
}

#[cfg(test)]
#[path = "label_tests.rs"]
mod tests;
