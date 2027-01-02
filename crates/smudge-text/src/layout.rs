//! A laid out block of text.
//!
//! [`TextLayout`] wraps parley's layout so that callers shape one style of
//! text against a maximum width and read back the resulting size and glyph
//! runs. Parley stays an implementation detail of the layout itself: the
//! rest of Smudge sees this wrapper, the font style types this crate
//! re-exports, and, through the run iterator, parley's own public run types.

use std::{borrow::Cow, collections::HashMap, ops::Range};

use icu_segmenter::GraphemeClusterSegmenter;

use crate::glyphs::{ellipsis_from_marks, ellipsis_glyph, marker_from_face};
use crate::machine::SEARCHES;
use crate::style::TextStyle;
use crate::system::TextSystem;
use parley::StyleProperty;
use parley::fontique::Synthesis;
use parley::layout::{Affinity, ClusterSide, FontMetrics, YieldData};
use parley::style::LineHeight;
use parley::{
    Alignment, BaseDirection, Brush, Cluster, Cursor, OverflowWrap, PositionedLayoutItem,
};
use smudge_core::geometry::{Point, Rect, Size};
use smudge_core::sort::sort_small;
use smudge_core::style::{TextAlign, WritingDirection};

/// A block of text laid out in logical pixels against one style.
///
/// The layout is computed eagerly by [`TextLayout::new`] and never changes
/// afterwards. A new layout replaces an old one rather than being edited. It
/// carries no color: layout runs without a theme, and the caller paints the
/// glyph runs in whatever color it resolves when it paints.
#[derive(Clone)]
pub struct TextLayout {
    /// The shaped and line-broken text.
    pub(crate) layout: parley::Layout<()>,
    /// The truncation the layout was last cut to, or `None` when it shows
    /// every line.
    ///
    /// The text stays shaped and broken whole: truncation only decides what
    /// [`TextLayout::size`] measures and which lines and glyphs the
    /// conversion reports, so a later re-break drops it for free.
    pub(crate) truncation: Option<Truncation>,
    /// The ellipsis of the style's primary font, which truncation falls
    /// back to when the font of the run it cuts maps none. `None` until a cut
    /// first needs it, and `Some(None)` when that font maps none either.
    ///
    /// It is resolved at most once per shaped text, since a style change
    /// lays the text out anew.
    fallback_ellipsis: Option<Option<Ellipsis>>,
    breaks: LineBreaks,
    /// Whether a search on the machine looks for a font that the text lacks.
    pub(crate) waits: bool,
}

/// The truncation of a laid out text block: how many lines survive and how
/// the last of them is cut.
#[derive(Clone, Debug)]
pub(crate) struct Truncation {
    /// The number of leading lines the truncated layout keeps.
    pub(crate) kept_lines: usize,
    /// The cut of the last kept line, or `None` when that line keeps all of
    /// itself because it has no glyph runs to cut.
    pub(crate) cut: Option<Cut>,
    /// The width the truncated layout reports.
    pub(crate) width: f32,
    /// The height the truncated layout reports.
    pub(crate) height: f32,
}

impl Truncation {
    /// The line that ends early and its cut.
    fn cut_row(&self) -> Option<(usize, &Cut)> {
        Some((self.kept_lines.checked_sub(1)?, self.cut.as_ref()?))
    }
}

/// The cut of one line: where its glyphs stop and the ellipsis that replaces
/// the rest.
#[derive(Clone, Debug)]
pub(crate) struct Cut {
    /// The index of the glyph run the cut falls into, counted over the glyph
    /// runs of the line in left-to-right order. The runs toward reading start
    /// survive whole.
    pub(crate) run: usize,
    /// The number of glyphs kept in this run, counted from reading start.
    pub(crate) glyphs: usize,
    /// The cut boundary relative to the line offset, which can change when
    /// the widget aligns the lines to its final content box.
    pub(crate) x: f32,
    /// The baseline of the cut line, relative to the layout's top edge.
    pub(crate) baseline: f32,
    /// The ellipsis at the reading end, or `None` when no font maps one.
    pub(crate) ellipsis: Option<Ellipsis>,
}

/// Placement of a cut against the final line geometry.
#[derive(Clone, Copy)]
pub(crate) struct CutPlacement {
    /// The boundary in the original layout coordinates.
    pub(crate) edge: f32,
    /// The horizontal translation of the kept text and its boundary.
    pub(crate) shift: f32,
}

impl Cut {
    /// Resolves the cut boundary after line alignment. A natural RTL
    /// paragraph in a left-aligned label keeps that alignment after chopping
    /// off its visual left side. Lines that have been `placed` make room for
    /// the marker themselves.
    pub(crate) fn place(&self, offset: f32, rtl: bool, placed: bool) -> CutPlacement {
        let edge = offset + self.x;
        let shift = if rtl && !placed {
            self.ellipsis_width() - edge
        } else {
            0.0
        };
        CutPlacement { edge, shift }
    }

    /// The advance reserved for the marker.
    pub(crate) fn ellipsis_width(&self) -> f32 {
        self.ellipsis.as_ref().map_or(0.0, Ellipsis::width)
    }
}

/// The ellipsis glyph truncation appends in place of cut text.
#[derive(Clone, Debug)]
pub(crate) struct Ellipsis {
    /// The font the glyph comes from.
    pub(crate) font: parley::FontData,
    /// The font size the glyph paints at.
    pub(crate) size: f32,
    /// The embolden and slant the face needs for the style that asked for
    /// the ellipsis.
    pub(crate) synthesis: Synthesis,
    /// The variable instance the glyph paints at, as
    /// [`GlyphRun::coords`](smudge_core::paint::GlyphRun::coords) carries it.
    pub(crate) coords: Vec<i16>,
    /// The glyph identifier of the horizontal ellipsis, or of the full stop
    /// when the font lacks one.
    pub(crate) glyph: u32,
    /// How many times the glyph paints: once for the ellipsis, three times
    /// for the full stops that stand in for it.
    pub(crate) dots: u32,
    /// The advance of one painted glyph in logical pixels.
    pub(crate) advance: f32,
}

impl Ellipsis {
    /// The advance of the whole ellipsis, every painted dot included.
    pub(crate) fn width(&self) -> f32 {
        self.advance * self.dots as f32
    }
}

/// The longest stretch from the reading start that fits with its marker.
struct Candidate {
    /// The glyph run the cut falls in.
    run: usize,
    /// The glyphs of that run the cut keeps.
    glyphs: usize,
    /// The cut boundary relative to the line offset.
    x: f32,
    /// The advance of the kept text and its marker.
    end: f32,
}

impl TextLayout {
    /// Lays out `text` with `style`, wrapping lines at `max_width` logical
    /// pixels, or not at all when it is `None`.
    ///
    /// Layout runs against the current thread's [`TextSystem`]. A memo,
    /// effect or binding that lays text out this way runs again when a font
    /// is registered or a family preferred, so what it computed follows the
    /// new fonts.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`TextSystem::with`], in particular
    /// when called from inside another `with` call on the same thread.
    pub fn new(text: &str, style: &TextStyle, max_width: Option<f32>) -> TextLayout {
        TextSystem::track_fonts();
        let layout = Self::new_directed(text, style, max_width, WritingDirection::LeftToRight);
        if layout.waits {
            TextSystem::track_found();
        }
        layout
    }

    /// Lays out widget text with the base direction of its node.
    pub(crate) fn new_directed(
        text: &str,
        style: &TextStyle,
        max_width: Option<f32>,
        direction: WritingDirection,
    ) -> TextLayout {
        TextSystem::with(|system| {
            let mut layout = Self::build(text, style, direction, system);
            layout.rebreak(max_width);
            layout
        })
    }

    /// Shapes `text` with `style` and the node direction, using the text
    /// system the caller already holds.
    ///
    /// [`TextLayout::new`] is this over the current thread's [`TextSystem`].
    /// The editor keeps one `with` call open across its work and builds its
    /// paragraph layouts through this, which a nested `with` would panic on.
    pub(crate) fn build(
        text: &str,
        style: &TextStyle,
        direction: WritingDirection,
        system: &mut TextSystem,
    ) -> TextLayout {
        let mut layout = Self::empty();
        layout.build_into(text, style, direction, system);
        layout
    }

    /// Provides storage for a layout that has not been shaped yet.
    pub(crate) fn empty() -> TextLayout {
        TextLayout {
            layout: parley::Layout::new(),
            truncation: None,
            fallback_ellipsis: None,
            breaks: LineBreaks::default(),
            waits: false,
        }
    }

    /// Shapes new text into this layout's existing buffers and forgets the
    /// old truncation and font fallback.
    ///
    /// Text that drew the missing glyph is shaped a second time when the
    /// host has a family for a character it lacked.
    pub(crate) fn build_into(
        &mut self,
        text: &str,
        style: &TextStyle,
        direction: WritingDirection,
        system: &mut TextSystem,
    ) {
        system.take_waits();
        self.build_into_with_fallback(text, style, direction, system, !text.is_ascii());
        self.waits = system.take_waits();
    }

    /// Normally the platform's ASCII families cover plain text. An ellipsis
    /// probe must also search for a missing ASCII full stop.
    fn build_into_with_fallback(
        &mut self,
        text: &str,
        style: &TextStyle,
        direction: WritingDirection,
        system: &mut TextSystem,
        search_missing: bool,
    ) {
        self.shape(text, style, direction, system);
        if search_missing
            && system.fallback.find_missing(
                &mut self.layout,
                text,
                &mut system.fonts,
                system.machine.as_deref_mut(),
            )
        {
            self.shape(text, style, direction, system);
        }
        self.truncation = None;
        self.fallback_ellipsis = None;
        self.breaks = LineBreaks::default();
    }

    /// Shapes `text` into this layout's buffers through the families the
    /// style names and those found for missing characters.
    fn shape(
        &mut self,
        text: &str,
        style: &TextStyle,
        direction: WritingDirection,
        system: &mut TextSystem,
    ) {
        let shown = with_blank_controls(text);
        self.shape_spaced(&shown, style, direction, system, &[]);
        if matches!(shown, Cow::Owned(_)) {
            let spacing = control_spacing(&mut self.layout, text);
            self.shape_spaced(&shown, style, direction, system, &spacing);
        }
    }

    /// Shapes `text` as [`TextLayout::shape`] does, with `spacing` added after
    /// the spaces at its ranges.
    fn shape_spaced(
        &mut self,
        text: &str,
        style: &TextStyle,
        direction: WritingDirection,
        system: &mut TextSystem,
        spacing: &[(Range<usize>, f32)],
    ) {
        // Layout units are logical pixels; scaling to a device happens in
        // the renderer, not here. Coordinates stay fractional so that a
        // renderer can quantize them itself.
        #[cfg(test)]
        SHAPES.with(|shapes| shapes.set(shapes.get() + 1));
        crate::counts::count(|counts| counts.shapes += 1);
        system.check_fonts(text, &style.family);
        let family = system.fallback.stack(&style.family);
        let mut builder = system
            .layouts
            .ranged_builder(&mut system.fonts, text, 1.0, false);
        if direction == WritingDirection::RightToLeft {
            builder.set_base_direction(BaseDirection::Rtl);
        }
        builder.push_default(StyleProperty::FontFamily(family));
        builder.push_default(StyleProperty::FontSize(style.size));
        builder.push_default(StyleProperty::FontWeight(style.weight));
        if style.italic {
            builder.push_default(StyleProperty::FontStyle(parley::FontStyle::Italic));
        }
        builder.push_default(StyleProperty::LineHeight(LineHeight::FontSizeRelative(
            style.line_height,
        )));
        builder.push_default(StyleProperty::LetterSpacing(style.letter_spacing));
        for (range, width) in spacing {
            builder.push(StyleProperty::WordSpacing(*width), range.clone());
        }

        builder.build_into(&mut self.layout, text);
    }

    /// Re-wraps the laid out text at `max_width` without shaping it again.
    ///
    /// Shaping runs once per text and style in [`TextLayout::new`]; the width
    /// only decides where lines break, so a layout engine that asks for the
    /// same text at several widths in one pass pays for the breaks alone. A
    /// width that breaks the lines where they are broken costs nothing.
    /// The lines start over, so a truncation cut by [`TextLayout::truncate`]
    /// is dropped.
    pub(crate) fn rebreak(&mut self, max_width: Option<f32>) {
        self.breaks.rebreak(&mut self.layout, max_width);
        self.truncation = None;
    }

    /// Returns the size of the text wrapped at every opportunity, which is that
    /// of its ellipsis when it shows one line at most. The lines are those of
    /// that size afterwards.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`TextLayout::truncate`].
    pub(crate) fn min_content(
        &mut self,
        text: &str,
        max_lines: Option<u32>,
        style: &TextStyle,
    ) -> Size {
        self.rebreak(Some(0.0));
        if matches!(max_lines, Some(0 | 1)) {
            self.truncate(text, max_lines, Some(0.0), style);
        }
        self.size()
    }

    /// Puts the text on lines as long as they get, and finds out at which
    /// other widths they stay, so that [`TextLayout::shows`] can tell.
    pub(crate) fn rebreak_to_share(&mut self) {
        self.rebreak(None);
        self.breaks.find_growth(&self.layout);
    }

    /// Whether the whole lines are already where [`TextLayout::rebreak`] at
    /// `max_width` would leave them.
    pub(crate) fn shows(&self, max_width: Option<f32>) -> bool {
        self.truncation.is_none() && self.breaks.hold(&self.layout, max_width)
    }

    /// Whether [`TextLayout::truncate`] would cut the lines.
    pub(crate) fn needs_cut(&self, max_lines: Option<u32>, width: Option<f32>) -> bool {
        max_lines.is_some_and(|max_lines| {
            let lines = self.layout.len();
            let last = self.layout.get(lines.saturating_sub(1));
            lines > max_lines as usize
                || last
                    .zip(width)
                    .is_some_and(|(line, width)| line_width(&line) > width)
        })
    }

    /// Moves the lines, broken at `wrap`, to where `placement` puts them. A
    /// cut stays as it is.
    pub(crate) fn place_lines(&mut self, wrap: Option<f32>, placement: LinePlacement) {
        let cut = self.truncation.as_ref().and_then(Truncation::cut_row);
        place_lines(&mut self.layout, wrap, placement, cut);
    }

    /// How far the line `row` still is from where `placement` puts it.
    pub(crate) fn line_shift(&self, row: usize, placement: LinePlacement) -> f32 {
        let cut = self.truncation.as_ref().and_then(Truncation::cut_row);
        line_shift(&self.layout, row, placement, cut)
    }

    /// Breaks editor lines and aligns them without reshaping.
    pub(crate) fn rebreak_editor(&mut self, wrap: Option<f32>, alignment: Option<f32>) {
        if let Some(width) = alignment {
            break_rtl(&mut self.layout, wrap, width);
        } else {
            self.rebreak(wrap);
        }
    }

    /// Cuts the layout to at most `max_lines` lines, ending the last kept
    /// line with an ellipsis that fits `width`.
    ///
    /// Lines after the `max_lines` first are dropped. When more lines than
    /// that result at `width`, or the last kept line is wider than `width`,
    /// the last kept line keeps whole clusters from the reading start that
    /// fit the width once the ellipsis is counted. The ellipsis replaces
    /// the rest of the line, on the left in a right-to-left layout. The
    /// cut does not keep whitespace next to the marker.
    /// The ellipsis is the horizontal ellipsis, or three full stops where a
    /// font lacks it, from the font of the run it ends, or from the style's
    /// primary font when that font maps neither. When no font maps one, the
    /// line ends without it. It stands alone when the width cannot fit even
    /// it.
    ///
    /// Without a width the last kept line stays whole and the ellipsis
    /// goes at its reading end.
    ///
    /// The text stays laid out whole, so a later [`TextLayout::rebreak`]
    /// undoes the cut without reshaping.
    ///
    /// `text` and `style` must match the shaped layout.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`TextSystem::with`] when the style's
    /// ellipsis has to be resolved, in particular when called from inside
    /// another `with` call on the same thread.
    pub(crate) fn truncate(
        &mut self,
        text: &str,
        max_lines: Option<u32>,
        width: Option<f32>,
        style: &TextStyle,
    ) {
        self.truncate_resolving(text, max_lines, width, style, &mut ellipsis_glyph);
    }

    /// Cuts the layout as [`TextLayout::truncate`] does, with `own`
    /// resolving the ellipsis of a run's own font and the style's ellipsis
    /// standing in where it resolves none.
    ///
    /// The style's ellipsis is laid out the first time a cut needs it and
    /// kept with the shaped text, so later cuts and re-breaks reuse it.
    pub(crate) fn truncate_resolving(
        &mut self,
        text: &str,
        max_lines: Option<u32>,
        width: Option<f32>,
        style: &TextStyle,
        own: &mut dyn FnMut(&parley::Run<'_, ()>) -> Option<Ellipsis>,
    ) {
        let mut fallback = self.fallback_ellipsis.take();
        let resolved = fallback.is_some();
        self.truncate_with(text, max_lines, width, &mut |run| {
            own(run).or_else(|| {
                fallback
                    .get_or_insert_with(|| style_ellipsis(style))
                    .clone()
            })
        });
        if SEARCHES && !resolved && fallback.is_some() {
            self.waits |= TextSystem::with(TextSystem::take_waits);
        }
        self.fallback_ellipsis = fallback;
    }

    /// Cuts the layout as [`TextLayout::truncate`] does, with the ellipsis
    /// that `ellipsis_for` resolves for a run's font, size, synthesis and
    /// instance, or none when it returns `None`.
    pub(crate) fn truncate_with(
        &mut self,
        text: &str,
        max_lines: Option<u32>,
        width: Option<f32>,
        ellipsis_for: &mut dyn FnMut(&parley::Run<'_, ()>) -> Option<Ellipsis>,
    ) {
        self.truncation = None;
        let Some(max_lines) = max_lines else {
            return;
        };
        let kept_lines = (max_lines as usize).min(self.layout.len());
        if kept_lines == 0 {
            if !self.layout.is_empty() {
                self.truncation = Some(Truncation {
                    kept_lines: 0,
                    cut: None,
                    width: 0.0,
                    height: 0.0,
                });
            }
            return;
        }
        let Some(line) = self.layout.get(kept_lines - 1) else {
            return;
        };
        let overflows = width.is_some_and(|width| line_width(&line) > width);
        if self.layout.len() == kept_lines && !overflows {
            return;
        }
        let height = self.kept_height(kept_lines);
        let Some((cut, advance)) = cut_line(
            &line,
            text,
            self.layout.is_rtl(),
            width.unwrap_or(f32::INFINITY),
            ellipsis_for,
        ) else {
            // The cut line has no glyph runs, so there is nothing to cut and
            // no ellipsis to place; the lines after it still go.
            self.truncation = Some(Truncation {
                kept_lines,
                cut: None,
                width: self.kept_width(kept_lines),
                height,
            });
            return;
        };
        // The cut line reports the clusters it keeps plus the ellipsis, so
        // the lines before it alone decide the widest kept line.
        self.truncation = Some(Truncation {
            kept_lines,
            cut: Some(cut),
            width: self.kept_width(kept_lines - 1).max(advance),
            height,
        });
    }

    /// Returns the last kept line's cut in its current layout coordinates.
    pub(crate) fn last_cut(&self) -> Option<(usize, CutPlacement)> {
        let truncation = self.truncation.as_ref()?;
        let cut = truncation.cut.as_ref()?;
        let index = truncation.kept_lines.checked_sub(1)?;
        let line = self.layout.get(index)?;
        Some((
            index,
            cut.place(
                line.metrics().offset,
                self.layout.is_rtl(),
                placed(&self.layout),
            ),
        ))
    }

    /// Returns the widest advance of the first `kept_lines` lines, without
    /// the whitespace that hangs past a line's end, which is the measure
    /// [`parley::Layout::width`] reports.
    fn kept_width(&self, kept_lines: usize) -> f32 {
        self.layout
            .lines()
            .take(kept_lines)
            .map(|line| line_width(&line))
            .fold(0.0f32, f32::max)
    }

    /// Returns the summed line height of the first `kept_lines` lines.
    fn kept_height(&self, kept_lines: usize) -> f32 {
        self.layout
            .lines()
            .take(kept_lines)
            .map(|line| line.metrics().line_height)
            .sum()
    }

    /// Returns the width and height of the laid out text in logical pixels.
    ///
    /// The width is the longest line, without hanging whitespace. The height
    /// is the sum of the line heights. A layout cut by truncation reports
    /// the kept lines and the cut line's glyphs plus its ellipsis, so
    /// callers measure what paint draws.
    pub fn size(&self) -> Size {
        match &self.truncation {
            Some(truncation) => Size {
                width: truncation.width,
                height: truncation.height,
            },
            None => Size {
                width: self.layout.width(),
                height: self.layout.height(),
            },
        }
    }

    /// Returns the number of lines the text was broken into.
    ///
    /// A layout cut by truncation reports the lines it keeps.
    pub fn line_count(&self) -> usize {
        match &self.truncation {
            Some(truncation) => truncation.kept_lines,
            None => self.layout.len(),
        }
    }

    /// Iterates the glyph runs of every line, in visual order.
    ///
    /// A glyph run carries its font, size and positioned glyphs, and no color:
    /// the caller supplies it when drawing the runs of [`TextLayout::paint_runs`]. The
    /// item type is parley's, and its coordinates are relative to the top
    /// left of the layout. The runs of lines a truncation dropped are not
    /// yielded.
    pub fn glyph_runs(&self) -> impl Iterator<Item = parley::GlyphRun<'_, ()>> + Clone + '_ {
        let kept_lines = self
            .truncation
            .as_ref()
            .map_or(usize::MAX, |truncation| truncation.kept_lines);
        self.layout.lines().take(kept_lines).flat_map(|line| {
            line.items().filter_map(|item| match item {
                PositionedLayoutItem::GlyphRun(run) => Some(run),
                PositionedLayoutItem::InlineBox(_) => None,
            })
        })
    }

    /// Returns the rectangle under every glyph run of every kept line, in
    /// logical pixels offset by `origin`, for a widget that draws an
    /// underline beneath laid-out text.
    ///
    /// Each rectangle sits at the font's own underline offset and carries
    /// the font's underline thickness, at least one logical pixel. The
    /// whitespace a wrapped line ends with hangs past its end edge and is
    /// not underlined. On a truncated line the underlines cover only the
    /// text that survives and do not extend into the ellipsis.
    pub fn underlines(&self, origin: Point) -> Vec<Rect> {
        self.lines_along(origin, |font| (font.underline_offset, font.underline_size))
    }

    /// Returns the rectangle through every glyph run of every kept line, as
    /// [`TextLayout::underlines`] returns those beneath, at the font's own
    /// strikethrough offset and with its thickness.
    pub fn strikethroughs(&self, origin: Point) -> Vec<Rect> {
        self.lines_along(origin, strike)
    }

    /// Returns a rectangle along every glyph run of every kept line. `place`
    /// gives how far its top is above the baseline, and its thickness.
    fn lines_along(&self, origin: Point, place: fn(&FontMetrics) -> (f32, f32)) -> Vec<Rect> {
        let truncation = self.truncation.as_ref();
        let kept_lines = truncation.map_or(usize::MAX, |truncation| truncation.kept_lines);
        let rtl = self.layout.is_rtl();
        let mut rects = Vec::new();
        let aligned = placed(&self.layout);
        for (line_index, line) in self.layout.lines().enumerate().take(kept_lines) {
            let cut = truncation
                .filter(|_| line_index + 1 == kept_lines)
                .and_then(|truncation| truncation.cut.as_ref());
            let placed = cut.map(|cut| cut.place(line.metrics().offset, rtl, aligned));
            let hanging = line.metrics().hanging_advance;
            let items = line.items().count();
            let mut run_index = 0usize;
            for (at, item) in line.items().enumerate() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                // `Cut.run` counts the glyph runs of the line alone, the way
                // the paint conversion does, while the trim indices count
                // every item. No layout carries an inline box today, so the
                // two countings agree.
                let index = run_index;
                run_index += 1;
                if cut.is_some_and(|cut| !rtl && index > cut.run) {
                    break;
                }
                if cut.is_some_and(|cut| rtl && index < cut.run) {
                    continue;
                }
                let (offset, thickness) = place(run.run().font_metrics());
                let top = origin.y + run.baseline() - offset;
                let bottom = top + thickness.max(1.0);
                let mut left = run.offset();
                let mut right = left + run.advance();
                trim_hanging_whitespace(rtl, at, items, hanging, &mut left, &mut right);
                if let Some(placed) = placed {
                    if rtl {
                        left = left.max(placed.edge);
                    } else {
                        right = right.min(placed.edge);
                    }
                    left += placed.shift;
                    right += placed.shift;
                }
                if right > left {
                    rects.push(Rect::new(origin.x + left, top, origin.x + right, bottom));
                }
            }
        }
        rects
    }
}

/// Returns how far above the baseline a strikethrough starts, and its thickness,
/// which is that of an underline in a font that names none.
fn strike(font: &FontMetrics) -> (f32, f32) {
    let thickness = if font.strikethrough_size > 0.0 {
        font.strikethrough_size
    } else {
        font.underline_size
    };
    (font.strikethrough_offset, thickness)
}

/// Returns the advance of `line` without the whitespace that hangs past
/// its end, which is the measure [`parley::Layout::width`] reports.
fn line_width(line: &parley::Line<'_, ()>) -> f32 {
    let metrics = line.metrics();
    metrics.advance - metrics.hanging_advance
}

/// Trims the whitespace a wrapped line hangs past its end edge from the
/// edges of the run `at` of `items`, in a line that reads `rtl` or not.
/// [`TextLayout::underlines`] and [`crate::glyphs::rich_glyph_runs`] trim
/// individual runs. [`RichLayout::span_backgrounds`] and
/// [`RichLayout::strikethroughs`] pass `at = 0` and `items = 1` with the
/// line's edges to trim the whole line first, then clip each run to those
/// edges. This also excludes hanging whitespace that crosses span boundaries.
pub(crate) fn trim_hanging_whitespace(
    rtl: bool,
    at: usize,
    items: usize,
    hanging: f32,
    left: &mut f32,
    right: &mut f32,
) {
    if rtl && at == 0 {
        *left = (*left + hanging).min(*right);
    } else if !rtl && at + 1 == items {
        *right = (*right - hanging).max(*left);
    }
}

/// Returns cuts that would keep only part of a grapheme split by itemization.
/// The intervals count clusters visited from the visual right.
fn split_grapheme_cuts(
    runs: &[parley::GlyphRun<'_, ()>],
    text: &str,
    bytes: Range<usize>,
) -> Vec<Range<usize>> {
    if runs.len() < 2 {
        return Vec::new();
    }
    let boundaries: Vec<_> = GraphemeClusterSegmenter::new()
        .segment_str(&text[bytes.clone()])
        .map(|boundary| boundary + bytes.start)
        .collect();
    let mut parts: HashMap<usize, Range<usize>> = HashMap::new();
    let mut count = 0;
    for cluster in runs.iter().flat_map(|run| run.run().visual_clusters()) {
        let bytes = cluster.text_range();
        let index = boundaries.partition_point(|&at| at <= bytes.start);
        if index != 0
            && index < boundaries.len()
            && (boundaries[index - 1] != bytes.start || boundaries[index] != bytes.end)
        {
            let part = parts.entry(index).or_insert(count..count);
            part.end = count;
        }
        count += 1;
    }
    let mut cuts: Vec<_> = parts
        .into_values()
        .map(|part| count - part.end..count - part.start)
        .collect();
    sort_small(&mut cuts, |a, b| a.start < b.start);
    cuts
}

/// Walks a label line from its reading start. A ligature and its continuation
/// clusters count as one unit, and only nonblank units can border the marker.
fn cut_line(
    line: &parley::Line<'_, ()>,
    text: &str,
    rtl: bool,
    width: f32,
    ellipsis_for: &mut dyn FnMut(&parley::Run<'_, ()>) -> Option<Ellipsis>,
) -> Option<(Cut, f32)> {
    let mut best: Option<Candidate> = None;
    let mut best_ellipsis: Option<Ellipsis> = None;
    let mut spent = 0.0f32;
    let offset = line.metrics().offset;
    let runs = || {
        line.items().filter_map(|item| match item {
            PositionedLayoutItem::GlyphRun(run) => Some(run),
            PositionedLayoutItem::InlineBox(_) => None,
        })
    };
    // The public visual iterators are forward only. Only RTL cuts need the
    // scratch storage. An RTL run traversed backwards is already logical.
    let reversed = rtl.then(|| runs().collect::<Vec<_>>());
    let mut blocked = reversed
        .as_ref()
        .map(|runs| split_grapheme_cuts(runs, text, line.text_range()))
        .unwrap_or_default()
        .into_iter()
        .peekable();
    let mut visited = 0;
    let backwards = reversed
        .into_iter()
        .flat_map(|runs| runs.into_iter().enumerate().rev());
    let forwards = (!rtl).then(runs).into_iter().flatten().enumerate();
    let mut reverse_clusters = Vec::new();
    'line: for (run_index, glyph_run) in forwards.chain(backwards) {
        let run = glyph_run.run();
        let ellipsis = ellipsis_for(run);
        let dots = ellipsis.as_ref().map_or(0.0, Ellipsis::width);
        let first = glyph_run.offset() - offset;
        let edge = if rtl {
            first + glyph_run.advance()
        } else {
            first
        };
        if best.is_none() {
            best = Some(Candidate {
                run: run_index,
                glyphs: 0,
                x: edge,
                end: dots,
            });
            best_ellipsis.clone_from(&ellipsis);
        }
        let run_start = spent;
        let mut glyphs = 0usize;
        let mut unit_glyphs = 0usize;
        let mut unit_advance = 0.0f32;
        let mut unit_blank = true;
        reverse_clusters.clear();
        if rtl && !run.is_rtl() {
            reverse_clusters.extend(run.visual_clusters());
        }
        let visual = (!rtl).then(|| run.visual_clusters()).into_iter().flatten();
        let logical = (rtl && run.is_rtl())
            .then(|| run.clusters())
            .into_iter()
            .flatten();
        let mut clusters = visual
            .chain(logical)
            .chain(reverse_clusters.iter().rev().cloned())
            .peekable();
        while let Some(cluster) = clusters.next() {
            unit_glyphs += cluster.glyphs().count();
            unit_advance += cluster.advance();
            unit_blank &= if rtl {
                text[cluster.text_range()].chars().all(|ch| {
                    ch.is_whitespace() || matches!(ch, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                })
            } else {
                cluster.is_space_or_nbsp() || cluster.is_hard_line_break()
            };
            visited += 1;
            // A ligature's logical start is first when the traversal and
            // the run agree in direction, and last otherwise.
            let complete = if rtl == run.is_rtl() {
                clusters
                    .peek()
                    .is_none_or(|next| !next.is_ligature_continuation())
            } else {
                !cluster.is_ligature_continuation()
            };
            if !complete {
                continue;
            }
            // On a reverse walk, later kerning can reduce the accumulated advance.
            if !rtl && spent + unit_advance > width {
                break 'line;
            }
            spent += unit_advance;
            glyphs += unit_glyphs;
            while blocked.peek().is_some_and(|cut| cut.end <= visited) {
                blocked.next();
            }
            if !unit_blank
                && spent + dots <= width
                && blocked.peek().is_none_or(|cut| !cut.contains(&visited))
            {
                if best.as_ref().is_some_and(|best| best.run != run_index) {
                    best_ellipsis.clone_from(&ellipsis);
                }
                let kept = spent - run_start;
                best = Some(Candidate {
                    run: run_index,
                    glyphs,
                    x: if rtl { edge - kept } else { edge + kept },
                    end: spent + dots,
                });
            }
            unit_glyphs = 0;
            unit_advance = 0.0;
            unit_blank = true;
        }
    }
    let best = best?;
    Some((
        Cut {
            run: best.run,
            glyphs: best.glyphs,
            x: best.x,
            baseline: line.metrics().baseline,
            ellipsis: best_ellipsis,
        },
        best.end,
    ))
}

/// Looks for the ellipsis character through the full family chain, then
/// looks for a full stop through the same chain.
pub(crate) fn style_ellipsis(style: &TextStyle) -> Option<Ellipsis> {
    TextSystem::track_fonts();
    TextSystem::with(|system| {
        let mut layout = TextLayout::empty();
        for (text, mark, dots) in [("\u{2026}", '\u{2026}', 1), ("...", '.', 3)] {
            layout.build_into_with_fallback(
                text,
                style,
                WritingDirection::LeftToRight,
                system,
                true,
            );
            layout.rebreak(None);
            if let Some(marker) = layout
                .glyph_runs()
                .find_map(|run| ellipsis_from_marks(run.run(), &[(mark, dots)]))
            {
                return Some(marker);
            }
            for name in crate::fallback::ordered_family_names(&mut system.fonts) {
                let Some(family) = system.fonts.collection.family_by_name(&name) else {
                    continue;
                };
                let preferred =
                    family.match_index(Default::default(), style.slant(), style.weight, true);
                let others = (0..family.fonts().len()).filter(|&index| Some(index) != preferred);
                for index in preferred.into_iter().chain(others) {
                    if let Some(marker) = marker_from_face(
                        &family.fonts()[index],
                        &mut system.fonts.source_cache,
                        style,
                        mark,
                        dots,
                    ) {
                        return Some(marker);
                    }
                }
            }
        }
        None
    })
}

#[cfg(test)]
thread_local! {
    /// How many times this thread shaped text, which tests read to tell a
    /// re-break from a reshape.
    pub(crate) static SHAPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };

    /// How many times this thread broke the lines of a text.
    pub(crate) static BREAKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The widths at which the lines of a layout break where they are broken.
///
/// A line takes text for as long as it fits, so a narrower width breaks the
/// same lines while each of them still fits. That needs text whose position
/// only grows along a line: with an advance below zero, a line can have been
/// wider in its middle than it is at its end.
#[derive(Clone, Default)]
pub(crate) struct LineBreaks {
    /// The narrowest and the widest of these widths. No width is known to break
    /// the same lines when the first is larger, as after a line that does not
    /// fit.
    widths: Option<(f32, f32)>,
    /// Whether no advance of the text is below zero, once it was asked for.
    grows: Option<bool>,
}

impl LineBreaks {
    /// Breaks the lines at `width`, unless they are broken there already.
    pub(crate) fn rebreak<B: Brush>(&mut self, layout: &mut parley::Layout<B>, width: Option<f32>) {
        if self.are_at(width) {
            self.find_growth(layout);
        }
        if self.hold(layout, width) {
            return;
        }
        break_natural(layout, width);
        self.widths = Some((narrowest_width(layout), width.unwrap_or(f32::INFINITY)));
    }

    /// Whether `width` is one of the widths, for a text that only grows.
    fn are_at(&self, width: Option<f32>) -> bool {
        let at = width.unwrap_or(f32::INFINITY);
        self.widths
            .is_some_and(|(narrowest, widest)| narrowest <= at && at <= widest)
    }

    /// Whether the lines of `layout` are known to be those of a break at
    /// `width`.
    fn hold<B: Brush>(&self, layout: &parley::Layout<B>, width: Option<f32>) -> bool {
        self.are_at(width) && self.grows == Some(true) && !placed(layout)
    }

    /// Finds out whether the text only grows along its lines.
    fn find_growth<B: Brush>(&mut self, layout: &parley::Layout<B>) {
        self.grows.get_or_insert_with(|| grows(layout));
    }
}

/// Whether the position in `layout` never goes back along a line.
fn grows<B: Brush>(layout: &parley::Layout<B>) -> bool {
    let mut items = layout.lines().flat_map(|line| line.items());
    items.all(|item| match item {
        PositionedLayoutItem::GlyphRun(run) => run.glyphs().all(|glyph| glyph.advance >= 0.0),
        PositionedLayoutItem::InlineBox(inline) => inline.width >= 0.0,
    })
}

/// The width that the widest line of `layout` needs without the whitespace
/// that hangs past its end.
fn narrowest_width<B: Brush>(layout: &parley::Layout<B>) -> f32 {
    layout.lines().fold(0.0, |widest, line| {
        let metrics = line.metrics();
        let needed = if metrics.hanging_advance == 0.0 {
            metrics.advance
        } else {
            let rounding = metrics.advance * (4.0 * f32::EPSILON);
            metrics.advance - metrics.hanging_advance + rounding
        };
        widest.max(needed)
    })
}

/// Breaks lines without aligning inferred RTL text against the offered width.
fn break_natural<B: Brush>(layout: &mut parley::Layout<B>, width: Option<f32>) {
    #[cfg(test)]
    BREAKS.with(|breaks| breaks.set(breaks.get() + 1));
    layout.set_alignment(
        Alignment::Left,
        parley::AlignmentOptions {
            align_when_overflowing: true,
            ..Default::default()
        },
    );
    crate::counts::count(|counts| counts.line_breaks += 1);
    layout.break_all_lines(width);
}

/// Breaks RTL lines with independent widths for wrapping and placement.
/// All lines share a right edge. Content wider than the box overflows to
/// the left, where a field can reveal it with a negative scroll offset.
pub(crate) fn break_rtl<B: Brush>(layout: &mut parley::Layout<B>, wrap: Option<f32>, width: f32) {
    crate::counts::count(|counts| counts.line_breaks += 1);
    layout.set_alignment(Alignment::Start, Default::default());
    break_to_widths(layout, wrap, |_| width);
}

/// Where the lines of a text go in a content box of known width. The default
/// is the left edge, where breaking leaves them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LinePlacement {
    width: f32,
    align: TextAlign,
    direction: WritingDirection,
}

impl LinePlacement {
    /// The placement in a box `width` wide. Lines at the left edge have the
    /// same one at every width, so a new width does not break them again.
    pub(crate) fn new(width: f32, align: TextAlign, direction: WritingDirection) -> Self {
        let placement = Self {
            width,
            align,
            direction,
        };
        if placement.is_left() {
            Self::default()
        } else {
            placement
        }
    }

    /// Whether the lines stay at the left edge, where breaking leaves them.
    pub(crate) fn is_left(self) -> bool {
        self.align == TextAlign::Start && self.direction == WritingDirection::LeftToRight
    }

    /// The left edge of what a line shows over `visible` pixels.
    fn left(self, visible: f32) -> f32 {
        let slack = self.width - visible;
        let (start, end) = match self.direction {
            WritingDirection::LeftToRight => (0.0, slack),
            WritingDirection::RightToLeft => (slack, 0.0),
        };
        match self.align {
            TextAlign::Center if slack > 0.0 => slack / 2.0,
            TextAlign::End if slack > 0.0 => end,
            _ => start,
        }
    }

    /// The offset that shows the line there, which counts the whitespace that
    /// hangs on the left and the text that `cut` hides there.
    fn offset<B: Brush>(self, line: &parley::Line<'_, B>, rtl: bool, cut: Option<&Cut>) -> f32 {
        let advance = line.metrics().advance;
        if self.is_left() {
            return match cut {
                Some(cut) if rtl => cut.ellipsis_width() - cut.x,
                _ if rtl => -line.metrics().hanging_advance,
                _ => 0.0,
            };
        }
        if self.align == TextAlign::Start && rtl {
            return self.left(advance);
        }
        let (left, right) = hanging_sides(line, rtl);
        let (visible, hidden) = match (cut, rtl) {
            (None, _) => (advance - left - right, left),
            (Some(cut), false) => (cut.x + cut.ellipsis_width(), 0.0),
            (Some(cut), true) => {
                let hidden = cut.x - cut.ellipsis_width();
                (advance - hidden - right, hidden)
            }
        };
        self.left(visible) - hidden
    }
}

/// The advance of the space a wrapped line ends with at its left and at its
/// right edge. The layout counts it as hanging only at the edge where the
/// paragraph ends, and a word of the other direction leaves it at the other.
fn hanging_sides<B: Brush>(line: &parley::Line<'_, B>, rtl: bool) -> (f32, f32) {
    use parley::BreakReason::{Emergency, Regular};

    let hanging = line.metrics().hanging_advance;
    if hanging == 0.0 && matches!(line.break_reason(), Regular | Emergency) {
        let end = line.text_range().end;
        let clusters = line.runs().flat_map(|run| run.visual_clusters());
        return if rtl {
            let last = clusters.fold((0.0, 0), |(space, _), cluster| {
                let space = if cluster.is_space_or_nbsp() {
                    space + cluster.advance()
                } else {
                    0.0
                };
                (space, cluster.text_range().end)
            });
            (0.0, if last.1 == end { last.0 } else { 0.0 })
        } else {
            let mut clusters = clusters.peekable();
            let ends_line = clusters
                .peek()
                .is_some_and(|cluster| cluster.text_range().end == end);
            let space = clusters.take_while(|cluster| ends_line && cluster.is_space_or_nbsp());
            (space.map(|cluster| cluster.advance()).sum(), 0.0)
        };
    }
    if rtl { (hanging, 0.0) } else { (0.0, hanging) }
}

/// How far the line `row` still is from where `placement` puts it.
fn line_shift<B: Brush>(
    layout: &parley::Layout<B>,
    row: usize,
    placement: LinePlacement,
    cut: Option<(usize, &Cut)>,
) -> f32 {
    layout.get(row).map_or(0.0, |line| {
        let cut = cut.filter(|(at, _)| *at == row).map(|(_, cut)| cut);
        placement.offset(&line, layout.is_rtl(), cut) - line.metrics().offset
    })
}

/// Breaks the lines at `wrap`, where they are broken already, and puts each
/// where `placement` wants it.
///
/// Alignment to the right puts the end of a line, without the whitespace that
/// hangs there, at a width that is given for each line, so the widths are
/// where the lines shall end.
fn place_lines<B: Brush>(
    layout: &mut parley::Layout<B>,
    wrap: Option<f32>,
    placement: LinePlacement,
    cut: Option<(usize, &Cut)>,
) {
    if placement.is_left() {
        break_natural(layout, wrap);
        return;
    }
    if placement.align == TextAlign::Start {
        break_rtl(layout, wrap, placement.width);
        return;
    }
    let rtl = layout.is_rtl();
    let ends: Vec<f32> = layout
        .lines()
        .enumerate()
        .map(|(row, line)| {
            let metrics = line.metrics();
            let hanging = if rtl { 0.0 } else { metrics.hanging_advance };
            metrics.offset + line_shift(layout, row, placement, cut) + metrics.advance - hanging
        })
        .collect();
    let (alignment, align_when_overflowing) = match placement.direction {
        WritingDirection::LeftToRight => (Alignment::Right, true),
        WritingDirection::RightToLeft => (Alignment::Start, false),
    };
    layout.set_alignment(
        alignment,
        parley::AlignmentOptions {
            align_when_overflowing,
            ..Default::default()
        },
    );
    break_to_widths(layout, wrap, |row| {
        ends.get(row).copied().unwrap_or(placement.width)
    });
}

/// Breaks the lines at `wrap` and aligns each against a width of its own.
fn break_to_widths<B: Brush>(
    layout: &mut parley::Layout<B>,
    wrap: Option<f32>,
    width: impl Fn(usize) -> f32,
) {
    let advance = wrap.unwrap_or(f32::MAX);
    let mut lines = layout.break_lines();
    lines.state_mut().set_layout_max_advance(advance);
    lines.state_mut().set_line_max_advance(advance);
    let mut row = 0;
    while let Some(YieldData::LineBreak(_)) = lines.break_next() {
        lines.set_prior_line_width(width(row));
        row += 1;
    }
    lines.finish();
}

/// Whether the lines have been put somewhere, and not left at the left edge
/// where breaking puts them.
pub(crate) fn placed<B: Brush>(layout: &parley::Layout<B>) -> bool {
    layout.alignment() != Some(Alignment::Left)
}

/// The cluster and physical edge named by the caret's logical affinity.
pub(crate) fn rtl_caret_cluster<'a, B: parley::Brush>(
    layout: &'a parley::Layout<B>,
    cursor: Cursor,
) -> Option<(Cluster<'a, B>, bool)> {
    let [before, after] = cursor.logical_clusters(layout);
    if cursor.affinity() == Affinity::Upstream
        && let Some(before) = before
        && !before.is_hard_line_break()
    {
        return Some((before, !before.is_rtl()));
    }
    after.map(|cluster| (cluster, cluster.is_rtl()))
}

/// The visual line named by the caret, including an empty row after a break.
pub(crate) fn rtl_line_index<B: parley::Brush>(
    layout: &parley::Layout<B>,
    cursor: Cursor,
) -> Option<usize> {
    let last = layout.len().checked_sub(1)?;
    if let Some((cluster, _)) = rtl_caret_cluster(layout, cursor) {
        return Some(cluster.path().line_index());
    }
    Some(cursor.upstream_cluster(layout).map_or(last, |cluster| {
        (cluster.path().line_index() + usize::from(cluster.is_hard_line_break())).min(last)
    }))
}

/// Resolves the caret using its cluster, not a visual neighbor that may
/// be on a different line.
pub(crate) fn caret_rect<B: Brush>(
    layout: &parley::Layout<B>,
    cursor: Cursor,
    width: f32,
    aligned: bool,
) -> Rect {
    if aligned && let Some(line) = rtl_line_index(layout, cursor).and_then(|row| layout.get(row)) {
        let metrics = line.metrics();
        let x = rtl_caret_cluster(layout, cursor)
            .and_then(|(cluster, right)| {
                let start = cluster.visual_offset()?;
                Some(if right {
                    start + cluster.advance()
                } else {
                    start
                })
            })
            .unwrap_or(metrics.offset + metrics.advance);
        return Rect::new(
            x,
            metrics.block_min_coord.min(metrics.content_block_min_coord),
            x + width,
            metrics.block_max_coord.max(metrics.content_block_max_coord),
        );
    }
    let area = cursor.geometry(layout, width);
    Rect::new(
        area.x0 as f32,
        area.y0 as f32,
        area.x1 as f32,
        area.y1 as f32,
    )
}

/// The logical start or end of the visual row containing the RTL caret.
pub(crate) fn rtl_logical_end<B: Brush>(
    layout: &parley::Layout<B>,
    cursor: Cursor,
    end: bool,
) -> Cursor {
    let Some(line) = rtl_line_index(layout, cursor).and_then(|row| layout.get(row)) else {
        return cursor;
    };
    let bytes = line.text_range();
    let (byte, side) = if !end {
        (bytes.start, Affinity::Downstream)
    } else if line.break_reason() == parley::BreakReason::Explicit
        && let Some(br) = bytes
            .end
            .checked_sub(1)
            .and_then(|end| Cluster::from_byte_index(layout, end))
    {
        (br.text_range().start, Affinity::Downstream)
    } else {
        (bytes.end, Affinity::Upstream)
    };
    Cursor::from_byte_index(layout, byte, side)
}

/// Whether the text runs right to left and its lines have been put somewhere,
/// so that there can be room beside them.
pub(crate) fn aligned_rtl<B: Brush>(layout: &parley::Layout<B>) -> bool {
    layout.is_rtl() && placed(layout)
}

/// The cursor at a physical edge of a cluster. A separator itself marks
/// the end of its line, never the start of the next one.
pub(crate) fn rtl_cluster_edge<B: Brush>(
    layout: &parley::Layout<B>,
    cluster: Cluster<'_, B>,
    right: bool,
) -> Cursor {
    let bytes = cluster.text_range();
    let (byte, affinity) = if right != cluster.is_rtl() && !cluster.is_hard_line_break() {
        (bytes.end, Affinity::Upstream)
    } else {
        (bytes.start, Affinity::Downstream)
    };
    Cursor::from_byte_index(layout, byte, affinity)
}

/// Uses the same cluster edges for hit testing and navigation, so a hit
/// on a hard separator stays on the row whose space the user pointed at.
pub(crate) fn cursor_at_point<B: Brush>(layout: &parley::Layout<B>, x: f32, y: f32) -> Cursor {
    if aligned_rtl(layout)
        && let Some((cluster, side)) = Cluster::from_point(layout, x, y)
    {
        return rtl_cluster_edge(layout, cluster, side == ClusterSide::Right);
    }
    Cursor::from_point(layout, x, y)
}

/// Returns the width of the highlight at a selected explicit line break.
pub(crate) fn rtl_break_cue<B: Brush>(line: &parley::Line<'_, B>, range: &Range<usize>) -> f32 {
    let bytes = line.text_range();
    if line.break_reason() == parley::BreakReason::Explicit
        && range.start < bytes.end
        && range.end >= bytes.end
    {
        let metrics = line.metrics();
        (metrics.content_block_max_coord - metrics.content_block_min_coord) * 0.25
    } else {
        0.0
    }
}

/// Emits the selected pieces of an RTL layout, using the logical byte
/// ranges of its lines rather than the visual positions of its endpoints.
pub(crate) fn rtl_range_rects<B: Brush>(
    layout: &parley::Layout<B>,
    range: Range<usize>,
    mut emit: impl FnMut(Rect, usize),
) {
    for (index, line) in layout.lines().enumerate() {
        let bytes = line.text_range();
        if bytes.start >= range.end {
            break;
        }
        if bytes.end <= range.start {
            continue;
        }
        let metrics = line.metrics();
        let top = metrics.block_min_coord.min(metrics.content_block_min_coord);
        let bottom = metrics.block_max_coord.max(metrics.content_block_max_coord);
        let mut piece = |left, right| {
            if left < right {
                emit(Rect::new(left, top, right, bottom), index);
            }
        };
        let left = metrics.offset;
        piece(left - rtl_break_cue(&line, &range), left);
        if range.start <= bytes.start && range.end >= bytes.end {
            piece(left, left + metrics.advance);
            continue;
        }
        let mut x = left;
        let mut start = None;
        for cluster in line.runs().flat_map(|run| run.visual_clusters()) {
            let bytes = cluster.text_range();
            if range.start < bytes.end && bytes.start < range.end {
                start.get_or_insert(x);
            } else if let Some(start) = start.take() {
                piece(start, x);
            }
            x += cluster.advance();
        }
        if let Some(start) = start {
            piece(start, x);
        }
    }
}

/// The font style one span of a [`RichLayout`] sets over the base style.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct SpanFont {
    /// The weight, or `None` for the base style's.
    pub(crate) weight: Option<parley::FontWeight>,
    /// The span's slant, or `None` for the base style's.
    pub(crate) italic: Option<bool>,
    /// Whether the span uses the code part's family.
    pub(crate) monospace: bool,
    /// Whether the span is underlined, which a link is.
    pub(crate) underline: bool,
    /// The font size in logical pixels, or `None` for the base style's.
    pub(crate) size: Option<f32>,
    /// The size in logical pixels of the box that stands in for the span's
    /// text, or `None` when the span shows its text.
    pub(crate) inline_box: Option<Size>,
    /// How far the inline box extends below the baseline at its natural
    /// size, in logical pixels.
    pub(crate) inline_descent: f32,
}

/// A block of text whose spans each set their own font style, laid out in
/// logical pixels.
///
/// Every glyph run carries the index of the span it belongs to as its brush,
/// so parley splits the runs where a span ends, even between two spans that
/// differ only in color, and paint colors each run by its span. Like
/// [`TextLayout`], it carries no color itself.
#[derive(Clone)]
pub(crate) struct RichLayout {
    /// The shaped and line-broken text.
    pub(crate) layout: parley::Layout<u32>,
    /// The index and the byte range of every span an inline box stands in
    /// for, with the box's natural size.
    boxed: Vec<(usize, Range<usize>, Size)>,
    /// The width the inline boxes were scaled to fit, or `None` when they
    /// keep their natural size.
    boxed_width: Option<f32>,
    /// Inline objects compress their source spans to single characters when shaping.
    offsets: Vec<InlineOffsets>,
    breaks: LineBreaks,
    /// Whether a search on the machine looks for a font that the text lacks.
    pub(crate) waits: bool,
}

/// The width of a tab in spaces of its font.
const TAB_SPACES: f32 = 4.0;

/// How many ranges of word spacing one layout gets at most. The layout library
/// panics at more than 65,535 styles, and a range inside a span takes two.
const MAX_SPACINGS: usize = 16_384;

/// Whether `c` is a control character that ends no line. A font without a glyph
/// for it would draw the box of a missing glyph.
fn is_blank_control(c: char) -> bool {
    c.is_control() && !matches!(c, '\n' | '\r')
}

/// Returns `text` with a space of the same length in bytes in place of every
/// control character that ends no line, so offsets stay valid.
fn with_blank_controls(text: &str) -> Cow<'_, str> {
    if !text.contains(is_blank_control) {
        return text.into();
    }
    let blank = |c: char| match c {
        c if !is_blank_control(c) => c,
        c if c.is_ascii() => ' ',
        _ => '\u{a0}',
    };
    text.chars().map(blank).collect()
}

/// Returns the word spacing that gives every control character of `text` its
/// width, which is that of [`TAB_SPACES`] spaces for a tab and none for others.
///
/// Word spacing widens nothing but spaces, so neighbors of one width share a
/// range when no space of the text lies between them. Past [`MAX_SPACINGS`]
/// ranges, a control character keeps the width of one space.
///
/// `layout` holds the text of [`with_blank_controls`] without any spacing. Its
/// lines start over.
fn control_spacing<B: parley::Brush>(
    layout: &mut parley::Layout<B>,
    text: &str,
) -> Vec<(Range<usize>, f32)> {
    layout.break_all_lines(None);
    let mut spacing: Vec<(Range<usize>, f32)> = Vec::new();
    for line in layout.lines() {
        for run in line.runs() {
            for cluster in run.clusters() {
                let at = cluster.text_range().start;
                let Some(c) = text[at..].chars().next().filter(|c| is_blank_control(*c)) else {
                    continue;
                };
                let spaces = if c == '\t' { TAB_SPACES } else { 0.0 };
                spacing.push((at..at + c.len_utf8(), (spaces - 1.0) * cluster.advance()));
            }
        }
    }
    sort_small(&mut spacing, |(a, _), (b, _)| a.start < b.start);
    spacing.dedup_by(|(next, width), (last, last_width)| {
        let shared = width == last_width && !text[last.end..next.start].contains([' ', '\u{a0}']);
        if shared {
            last.end = next.end;
        }
        shared
    });
    spacing.truncate(MAX_SPACINGS);
    spacing
}

/// The source and shaped byte ranges occupied by one inline image.
#[derive(Clone)]
struct InlineOffsets {
    source: Range<usize>,
    shaped: Range<usize>,
}

/// Shapes images as objects without changing their public description text.
fn object_text<'a>(
    source: &'a str,
    spans: &[(Range<usize>, SpanFont)],
) -> (Cow<'a, str>, Vec<InlineOffsets>) {
    if !spans.iter().any(|(_, font)| font.inline_box.is_some()) {
        return (source.into(), Vec::new());
    }
    let mut shaped = String::new();
    let mut offsets = Vec::new();
    let mut at = 0;
    for (range, font) in spans {
        if font.inline_box.is_none() {
            continue;
        }
        shaped.push_str(&source[at..range.start]);
        let start = shaped.len();
        shaped.push('\u{fffc}');
        offsets.push(InlineOffsets {
            source: range.clone(),
            shaped: start..shaped.len(),
        });
        at = range.end;
    }
    shaped.push_str(&source[at..]);
    (shaped.into(), offsets)
}

#[derive(Default)]
pub(crate) struct RichLayoutOptions<'a> {
    pub(crate) direction: WritingDirection,
    pub(crate) overflow_wrap_anywhere: bool,
    pub(crate) code_family: Option<&'a parley::FontFamily<'static>>,
}

impl RichLayout {
    /// Lays out `text` with `base`, giving the byte range of each span the
    /// font style it sets, and wraps lines at `max_width` logical pixels, or
    /// not at all when it is `None`. An inline box wider than `max_width` is
    /// scaled down to it, keeping its aspect ratio.
    ///
    /// The spans' ranges must lie on character boundaries of `text`.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`TextSystem::with`], in particular
    /// when called from inside another `with` call on the same thread.
    pub(crate) fn new(
        text: &str,
        base: &TextStyle,
        spans: &[(Range<usize>, SpanFont)],
        max_width: Option<f32>,
        options: RichLayoutOptions<'_>,
    ) -> RichLayout {
        let (text, offsets) = object_text(text, spans);
        let shown = with_blank_controls(&text);
        TextSystem::with(|system| {
            system.take_waits();
            system.check_fonts(&shown, &base.family);
            if spans.iter().any(|(_, font)| font.monospace) {
                system.finish_scan();
            }
            if let Some(code_family) = options.code_family {
                system.check_fonts(&shown, code_family);
            }
            let build = |system: &mut TextSystem, spacing: &[(Range<usize>, f32)]| {
                let family = system.fallback.stack(&base.family);
                let code_family = SEARCHES.then(|| {
                    let monospace = parley::GenericFamily::Monospace.into();
                    system
                        .fallback
                        .stack(options.code_family.unwrap_or(&monospace))
                });
                let code_family = code_family.as_ref().or(options.code_family);
                let mut builder =
                    system
                        .rich_layouts
                        .ranged_builder(&mut system.fonts, &shown, 1.0, false);
                if options.direction == WritingDirection::RightToLeft {
                    builder.set_base_direction(BaseDirection::Rtl);
                }
                if options.overflow_wrap_anywhere {
                    builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
                }
                builder.push_default(StyleProperty::FontFamily(family));
                builder.push_default(StyleProperty::FontSize(base.size));
                builder.push_default(StyleProperty::FontWeight(base.weight));
                if base.italic {
                    builder.push_default(StyleProperty::FontStyle(parley::FontStyle::Italic));
                }
                builder.push_default(StyleProperty::LineHeight(LineHeight::FontSizeRelative(
                    base.line_height,
                )));
                builder.push_default(StyleProperty::LetterSpacing(base.letter_spacing));
                let mut objects = offsets.iter();
                for (index, (range, font)) in spans.iter().enumerate() {
                    let range = if font.inline_box.is_some() {
                        objects
                            .next()
                            .expect("each image has a shaped range")
                            .shaped
                            .clone()
                    } else {
                        let start = translate_offset(&offsets, range.start, false, true);
                        start..start + range.len()
                    };
                    let brush = u32::try_from(index).unwrap_or(u32::MAX);
                    builder.push(StyleProperty::Brush(brush), range.clone());
                    if let Some(weight) = font.weight {
                        builder.push(StyleProperty::FontWeight(weight), range.clone());
                    }
                    if let Some(italic) = font.italic {
                        let slant = if italic {
                            parley::FontStyle::Italic
                        } else {
                            parley::FontStyle::Normal
                        };
                        builder.push(StyleProperty::FontStyle(slant), range.clone());
                    }
                    if font.monospace {
                        match code_family {
                            Some(parley::FontFamily::List(names)) => {
                                let family = parley::FontFamily::from(names.as_ref());
                                builder.push(StyleProperty::FontFamily(family), range.clone());
                            }
                            Some(family) => builder
                                .push(StyleProperty::FontFamily(family.clone()), range.clone()),
                            None => builder.push(
                                StyleProperty::FontFamily(parley::GenericFamily::Monospace.into()),
                                range.clone(),
                            ),
                        }
                    }
                    if font.underline {
                        builder.push(StyleProperty::Underline(true), range.clone());
                    }
                    if let Some(size) = font.size {
                        builder.push(StyleProperty::FontSize(size), range.clone());
                    }
                    if let Some(size) = font.inline_box {
                        let box_size = fitted(size, max_width);
                        let descent = font.inline_descent * scale_of(size, box_size);
                        push_inline_box(&mut builder, index, range.clone(), box_size, descent);
                    }
                }
                for (range, width) in spacing {
                    builder.push(StyleProperty::WordSpacing(*width), range.clone());
                }
                crate::counts::count(|counts| counts.shapes += 1);
                builder.build(&shown)
            };
            let build_spaced = |system: &mut TextSystem| {
                let mut layout = build(system, &[]);
                if matches!(shown, Cow::Owned(_)) {
                    let spacing = control_spacing(&mut layout, &text);
                    layout = build(system, &spacing);
                }
                layout
            };
            let mut layout = build_spaced(system);
            if SEARCHES
                && !text.is_ascii()
                && system.machine.is_some()
                && system.fallback.find_missing(
                    &mut layout,
                    &text,
                    &mut system.fonts,
                    system.machine.as_deref_mut(),
                )
            {
                layout = build_spaced(system);
            }
            let waits = system.take_waits();
            let mut breaks = LineBreaks::default();
            breaks.rebreak(&mut layout, max_width);
            let boxed = spans
                .iter()
                .enumerate()
                .filter_map(|(index, (range, font))| Some((index, range.clone(), font.inline_box?)))
                .collect();
            RichLayout {
                layout,
                boxed,
                boxed_width: max_width,
                offsets,
                breaks,
                waits,
            }
        })
    }

    /// Returns the byte offset in the source for a boundary in the shaped text.
    pub(crate) fn source_offset(&self, offset: usize) -> usize {
        translate_offset(&self.offsets, offset, true, false)
    }

    /// Returns the shaped offset for a source boundary.
    ///
    /// An offset within an image description maps to the leading edge of its box.
    pub(crate) fn shaped_offset(&self, offset: usize) -> usize {
        translate_offset(&self.offsets, offset, false, false)
    }

    /// Re-wraps the laid out text at `max_width` without shaping it again.
    pub(crate) fn rebreak(&mut self, max_width: Option<f32>) {
        self.breaks.rebreak(&mut self.layout, max_width);
    }

    /// Moves the lines, broken at `wrap`, to where `placement` puts them.
    pub(crate) fn place_lines(&mut self, wrap: Option<f32>, placement: LinePlacement) {
        place_lines(&mut self.layout, wrap, placement, None);
    }

    /// How far the line `row` still is from where `placement` puts it.
    pub(crate) fn line_shift(&self, row: usize, placement: LinePlacement) -> f32 {
        line_shift(&self.layout, row, placement, None)
    }

    /// Returns the size of the laid out text in logical pixels.
    pub(crate) fn size(&self) -> Size {
        Size {
            width: self.layout.width(),
            height: self.layout.height(),
        }
    }

    /// Returns the rectangles covered by each span across the laid-out line box.
    /// Contiguous visual runs of the same span share a rectangle. Hanging
    /// whitespace is excluded even when it crosses span boundaries.
    pub(crate) fn span_backgrounds(&self, origin: Point) -> Vec<(Rect, usize)> {
        let mut rects: Vec<(Rect, usize)> = Vec::new();
        for line in self.layout.lines() {
            let metrics = line.metrics();
            let mut left = metrics.offset;
            let mut right = left + metrics.advance;
            trim_hanging_whitespace(
                self.layout.is_rtl(),
                0,
                1,
                metrics.hanging_advance,
                &mut left,
                &mut right,
            );
            let line_start = rects.len();
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                let x0 = run.offset().max(left);
                let x1 = (run.offset() + run.advance()).min(right);
                if x1 <= x0 {
                    continue;
                }
                let span = run.style().brush as usize;
                let rect = Rect::new(
                    origin.x + x0,
                    origin.y + metrics.block_min_coord,
                    origin.x + x1,
                    origin.y + metrics.block_max_coord,
                );
                if rects.len() > line_start
                    && let Some((previous, previous_span)) = rects.last_mut()
                    && *previous_span == span
                {
                    previous.x1 = rect.x1;
                } else {
                    rects.push((rect, span));
                }
            }
        }
        rects
    }

    /// Returns strike rectangles and their span indices using each run's
    /// font metrics, with at least one logical pixel of thickness.
    pub(crate) fn strikethroughs(&self, origin: Point) -> Vec<(Rect, usize)> {
        let mut rects = Vec::new();
        for line in self.layout.lines() {
            let metrics = line.metrics();
            let mut left = metrics.offset;
            let mut right = left + metrics.advance;
            trim_hanging_whitespace(
                self.layout.is_rtl(),
                0,
                1,
                metrics.hanging_advance,
                &mut left,
                &mut right,
            );
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                let x0 = run.offset().max(left);
                let x1 = (run.offset() + run.advance()).min(right);
                if x1 <= x0 {
                    continue;
                }
                let (offset, thickness) = strike(run.run().font_metrics());
                let top = origin.y + run.baseline() - offset;
                let bottom = top + thickness.max(1.0);
                rects.push((
                    Rect::new(origin.x + x0, top, origin.x + x1, bottom),
                    run.style().brush as usize,
                ));
            }
        }
        rects
    }

    /// Returns the span under the point `(x, y)`, relative to the layout's
    /// top left, or `None` when the point is over no glyph and no inline box.
    ///
    /// parley maps a point above the first line to that line, and one below
    /// the last line to that one, so the point is checked against the text's
    /// height first.
    pub(crate) fn span_at(&self, x: f32, y: f32) -> Option<usize> {
        if let Some((_, span)) = self.inline_box_at(x, y) {
            return Some(span);
        }
        if !(0.0..self.layout.height()).contains(&y) {
            return None;
        }
        let (cluster, _) = parley::Cluster::from_point_exact(&self.layout, x, y)?;
        Some(cluster.style().brush as usize)
    }

    /// Returns the rectangle of every inline box, offset by `origin`, with
    /// the index of the span it stands in for.
    pub(crate) fn inline_boxes(&self, origin: Point) -> Vec<(Rect, usize)> {
        let mut boxes = Vec::new();
        for line in self.layout.lines() {
            for item in line.items() {
                if let PositionedLayoutItem::InlineBox(inline) = item {
                    let x = origin.x + inline.x;
                    let y = origin.y + inline.y;
                    boxes.push((
                        Rect::new(x, y, x + inline.width, y + inline.height),
                        usize::try_from(inline.id).unwrap_or(usize::MAX),
                    ));
                }
            }
        }
        boxes
    }

    /// Returns the inline box under the point `x`, `y`, relative to the top
    /// left of the layout, with the index of the span it stands in for.
    pub(crate) fn inline_box_at(&self, x: f32, y: f32) -> Option<(Rect, usize)> {
        if self.boxed.is_empty() {
            return None;
        }
        self.inline_boxes(Point { x: 0.0, y: 0.0 })
            .into_iter()
            .find(|(rect, _)| (rect.x0..rect.x1).contains(&x) && (rect.y0..rect.y1).contains(&y))
    }

    /// Returns the byte range of the text of span `span` when an inline box
    /// stands in for it.
    pub(crate) fn boxed_range(&self, span: usize) -> Option<Range<usize>> {
        self.boxed
            .iter()
            .find(|(index, _, _)| *index == span)
            .map(|(_, range, _)| range.clone())
    }

    /// Whether breaking the lines at `max_width` leaves every inline box at
    /// the size it was laid out at, so the text need not be shaped again.
    pub(crate) fn boxes_fit(&self, max_width: Option<f32>) -> bool {
        self.boxed
            .iter()
            .all(|(_, _, size)| fitted(*size, self.boxed_width) == fitted(*size, max_width))
    }
}

/// Projects a byte offset between the shaped layout and its original text.
fn translate_offset(
    offsets: &[InlineOffsets],
    offset: usize,
    to_source: bool,
    after_empty: bool,
) -> usize {
    fn ranges(image: &InlineOffsets, to_source: bool) -> (&Range<usize>, &Range<usize>) {
        if to_source {
            (&image.shaped, &image.source)
        } else {
            (&image.source, &image.shaped)
        }
    }

    let at = offsets.partition_point(|image| {
        let (from, _) = ranges(image, to_source);
        from.end < offset || (from.end == offset && (after_empty || !from.is_empty()))
    });
    if let Some(image) = offsets.get(at) {
        let (from, to) = ranges(image, to_source);
        if from.start <= offset {
            return to.start;
        }
    }
    at.checked_sub(1).map_or(offset, |previous| {
        let (from, to) = ranges(&offsets[previous], to_source);
        to.end + (offset - from.end)
    })
}

/// Returns `size` scaled down to `max_width`, keeping its aspect ratio, when
/// it is wider, and `size` itself otherwise.
fn fitted(size: Size, max_width: Option<f32>) -> Size {
    match max_width {
        Some(width) if size.width > width && size.width > 0.0 => Size {
            width: width.max(0.0),
            height: size.height * width.max(0.0) / size.width,
        },
        _ => size,
    }
}

/// How many times its natural height `size` was scaled to fit as `fitted`.
fn scale_of(size: Size, fitted: Size) -> f32 {
    if size.height > 0.0 {
        fitted.height / size.height
    } else {
        1.0
    }
}

/// Places the box at the shaped object character, with its bottom the
/// requested descent below the baseline.
fn push_inline_box(
    builder: &mut parley::RangedBuilder<'_, u32>,
    index: usize,
    range: Range<usize>,
    size: Size,
    descent: f32,
) {
    let height = size.height.max(0.0);
    let descent = if descent.is_finite() {
        descent.clamp(0.0, height)
    } else {
        0.0
    };
    builder.push_inline_box(parley::InlineBox {
        id: index as u64,
        kind: parley::InlineBoxKind::InFlow,
        index: range.start,
        width: size.width.max(0.0),
        height,
        baseline: Some(height - descent),
        vertical_align: parley::VerticalAlign::BASELINE,
    });
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
