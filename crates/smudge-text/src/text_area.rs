//! The text area: multi-line editable text bound to a signal.
//!
//! A [`TextArea`] drives an [`Editor`](crate::Editor) the way a [`TextInput`](crate::TextInput)
//! does, over text that spans paragraphs: Enter inserts a line break and is
//! handled, so it does not bubble; a paste keeps its line breaks; Up, Down,
//! Page Up and Page Down move by visual line with the horizontal position
//! kept where the move can; Home and End move within the visual line; and
//! the text wraps at the width the area is given, scrolling up and down
//! inside itself so the caret stays visible, and under the wheel.
//!
//! Create one with [`text_area`] and shape it with the [`TextAreaExt`]
//! builder methods. The area fills the width it is offered and, without a
//! height from the style builders, grows with its wrapped text, never
//! shorter than one line or [`TextAreaExt::min_lines`] lines. Give it a
//! height to make it clip and scroll instead.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use smudge_core::editor::{EditorEdit, EditorState};
use smudge_core::element::{Element, Value};
use smudge_core::geometry::{Color, Corners, Point, Rect, Size};
use smudge_core::input::{Handled, Key, KeyEvent, TextTouch};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, Semantics, TextSelection};
use smudge_core::style::{ComputedText, Length, WritingDirection, lh};
use smudge_core::theme::ColorValue;
use smudge_core::tree::Dirty;
use smudge_core::widget::{AvailableSpace, MeasureInput, PaintCx, Panel, Widget};
use smudge_core::window::Cursor;

use crate::area_parts::{
    Changed, Colors, Draw, Gutter, Parts, TextPainter, gutter_node, inside_border,
};
use crate::chrome::{
    Direction, InputChrome, KeyFirst, ParagraphCache, Placeholder, apply_active, apply_move,
    caret_node, focus_by_click, follow_selection, handle_clipboard, handle_commit, handle_focus,
    handle_move, handle_preedit, handle_press, handle_wheel, is_shortcut, paint_paragraphs,
    paint_selection, types_text,
};
use crate::handles::{by_touch, handle_cancel, handle_lift};
use crate::style::TextStyle;
use crate::system::TextSystem;
use crate::{CaretRange, Editor, ParagraphChange, TextDocument};

/// The application's selection signal and what the area last synchronized
/// with it.
struct SelectionBinding {
    signal: RwSignal<CaretRange>,
    /// The last range the area read or published.
    synchronized: Option<CaretRange>,
    /// The signal's write revision at that range, which tells an application
    /// write that repeats the range from the area's own.
    revision: Option<u32>,
}

/// A callback that colors byte ranges without changing text layout.
type Highlights = Box<dyn Fn(&str) -> Vec<(Range<usize>, ColorValue)>>;

/// A block of editable text.
///
/// Build one with [`text_area`]. The area keeps the editor and the glyph
/// runs of the paragraphs it shows, and rebuilds the runs only when the
/// editor laid a paragraph out again, the area moved or scrolled, or the
/// resolved text color changed.
pub struct TextArea {
    /// The state shared with the handlers and the caret node.
    chrome: Rc<InputChrome>,
    /// The optional application selection, shared with the synchronization source.
    selection: Rc<RefCell<Option<SelectionBinding>>>,
    /// The selection from before the system ended the app, until there is an
    /// application selection that takes it over.
    restored: Option<CaretRange>,
    /// What the application selection was before that.
    replaced: Option<CaretRange>,
    /// The callback and its last text, so caret moves do not recompute colors.
    highlights: Option<Highlights>,
    highlighted_text: Option<String>,
    spans: Vec<(Range<usize>, ColorValue)>,
    /// Reused paint-time colors, resolved even when the glyph cache is valid.
    resolved_highlights: RefCell<Vec<(Range<usize>, Color)>>,
    /// Reused colors of the app for one paragraph.
    paragraph_colors: RefCell<Vec<(Range<usize>, ColorValue)>>,
    /// What the app added to the area.
    parts: Rc<Parts>,
    /// The text shown while the editor is empty.
    placeholder: RefCell<Placeholder>,
    /// The font and color computed for the area.
    style: TextStyle,
    /// The glyph runs of the editor's text, with everything they were built
    /// from.
    runs: RefCell<Option<ParagraphCache>>,
    /// The font generation the shaped text was laid out under.
    font_generation: u64,
    /// The height of the wrapped text as the body last measured it.
    measured: Rc<Cell<f32>>,
    /// Bumped when an edit changed the height of the wrapped text, which
    /// lays the body out again in the same frame.
    relayout: RwSignal<u64>,
}

impl TextArea {
    /// Writes the selection from before the system ended the app into that of
    /// the application, whichever of the two comes last. The application can
    /// change it from then on.
    fn publish_restored(&mut self) {
        if let Some(binding) = self.selection.borrow().as_ref()
            && let Some(restored) = self.restored.take()
        {
            self.replaced = Some(binding.signal.get());
            binding.signal.set(restored);
        }
    }

    fn invalidate_layout(&mut self) {
        self.chrome.set_style(&self.style);
        self.placeholder.get_mut().invalidate_style();
        *self.runs.get_mut() = None;
        self.relayout.update(|count| *count += 1);
        self.parts.follow();
    }

    /// Creates an area with an empty placeholder and the default style
    /// until its text style arrives at mount, sharing the measured height
    /// and the relayout counter with its body.
    fn new(
        chrome: Rc<InputChrome>,
        measured: Rc<Cell<f32>>,
        relayout: RwSignal<u64>,
        selection: Rc<RefCell<Option<SelectionBinding>>>,
    ) -> TextArea {
        TextArea {
            chrome,
            selection,
            restored: None,
            replaced: None,
            highlights: None,
            highlighted_text: None,
            spans: Vec::new(),
            resolved_highlights: RefCell::new(Vec::new()),
            paragraph_colors: RefCell::new(Vec::new()),
            parts: Rc::new(Parts::new()),
            placeholder: RefCell::new(Placeholder::new()),
            style: TextStyle::default(),
            runs: RefCell::new(None),
            font_generation: 0,
            measured,
            relayout,
        }
    }

    /// Lays the body out again when the wrapped text no longer has the
    /// height the body last measured, so an edit that adds or removes a
    /// line resizes the area in the frame that shows it, and one that does
    /// not runs no layout.
    fn relayout_if_resized(&self) {
        if self.chrome.editor.layout_size().height != self.measured.get() {
            self.relayout.update(|count| *count += 1);
        }
    }
}

impl Widget for TextArea {
    fn text_changed(&mut self, text: &ComputedText) -> Dirty {
        if !self.style.update(text) {
            return Dirty::Paint;
        }
        self.invalidate_layout();
        Dirty::Layout
    }

    fn laid_out(&mut self, rect: Rect, content: Rect) {
        self.chrome.layout(rect, content);
        self.parts.follow();
    }

    fn switched_off(&mut self) {
        self.chrome.pastes.borrow_mut().clear();
    }

    fn writing_direction_changed(&mut self, direction: WritingDirection) {
        if self.chrome.set_direction(direction) {
            self.placeholder.get_mut().invalidate_style();
        }
    }

    /// Reports the area's placeholder as the accessible name and its text
    /// as the accessible value.
    ///
    /// An area with no placeholder reports no name, which leaves the
    /// announcement to the area's surroundings.
    ///
    /// It also reports its text line by line as it shows it, with the caret
    /// and the selection in it, so a reader can follow the caret. While an
    /// input method composes, the lines hold the preedit the area shows, and
    /// the value holds the committed text alone, which is what the area
    /// holds once the composition is cancelled.
    fn semantics(&self) -> Option<Semantics> {
        let label = (!self.placeholder.borrow().text().is_empty())
            .then(|| self.placeholder.borrow().text().into());
        let origin = self.chrome.text_origin();
        let (text_runs, selection) = self.chrome.editor.accessible_text(origin);
        Some(Semantics {
            placeholder: label.clone(),
            label,
            value: Some(self.chrome.editor.text()),
            text_runs,
            text_selection: Some(selection),
            ..Semantics::new(Role::MultilineTextInput)
        })
    }

    fn text_touch(&self) -> TextTouch {
        self.chrome.handles.touch(&self.chrome)
    }

    fn close_text_menu(&mut self) {
        self.chrome.handles.close_menu();
    }

    fn editor_state(&self) -> Option<&dyn EditorState> {
        self.chrome.editor_state()
    }

    fn apply_editor_edit(&mut self, edit: &EditorEdit) -> Option<Dirty> {
        self.chrome.apply_editor_edit(edit)
    }

    fn text_editable(&self) -> bool {
        true
    }

    fn set_text_selection(&mut self, selection: TextSelection) -> bool {
        self.chrome
            .accessible_edit(|editor| editor.set_accessible_selection(selection))
    }

    fn replace_selected_text(&mut self, text: &str) -> bool {
        self.chrome
            .accessible_edit(|editor| editor.replace_accessible_text(text, false))
    }

    fn set_text_value(&mut self, text: &str) -> bool {
        self.chrome
            .accessible_edit(|editor| editor.replace_accessible_text(text, true))
    }

    fn role(&self) -> Option<Role> {
        Some(Role::MultilineTextInput)
    }

    /// Paints the field's background and border, the way a panel does.
    ///
    /// The text and the selection paint in [`Widget::paint_inside`], clipped
    /// to the border, so scrolled or overflowing text never covers it.
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }

    /// Keeps text that scrolls sideways out of the gutter.
    fn paint_inside_clip(&self, inside: Rect) -> Rect {
        self.chrome.beside_gutter(inside)
    }

    /// Appends what the app draws behind, the selection, the underline under
    /// a composing preedit, the text or the placeholder, and what the app
    /// draws over them, in that order, for the paragraphs the content box
    /// shows.
    ///
    /// Painting also records the content box, which the pointer handlers
    /// and the next edit read, and places the caret against it. An edit has
    /// placed the caret already, so this only moves it when the box itself
    /// changed, and the caret node reads the placed geometry when it
    /// repaints.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`TextSystem::with`](crate::TextSystem::with),
    /// or when the glyph run cache is already borrowed on this thread,
    /// which the paint pass cannot do.
    fn paint_inside(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let color = cx.text().color;
        let content = self.chrome.text_box(cx.content);
        let scroll_x = self.chrome.scroll_x.get();
        let scroll_y = self.chrome.scroll_y.get();
        let text_origin = Point {
            x: content.x0 - scroll_x,
            y: content.y0 - scroll_y,
        };
        let draw = |draw: &RefCell<Option<Draw>>, out: &mut Vec<PaintOp>| {
            if let Some(draw) = draw.borrow().as_ref() {
                let area = self.chrome.beside_gutter(inside_border(cx));
                TextPainter::run(draw, &self.chrome, cx, area, content, out);
            }
        };

        draw(&self.parts.behind, out);
        paint_selection(
            &self.chrome,
            text_origin,
            (scroll_y, scroll_y + content.height()),
            cx,
            out,
        );

        // The composing text is underlined so the user can tell it apart
        // from text that is in the area for good.
        for area in self.chrome.editor.compose_geometry() {
            out.push(PaintOp::FillRect {
                rect: Rect::new(
                    text_origin.x + area.x0,
                    text_origin.y + area.y0,
                    text_origin.x + area.x1,
                    text_origin.y + area.y1,
                ),
                radius: Corners::ZERO,
                brush: color.into(),
            });
        }

        if self.chrome.editor.is_empty()
            && !self.chrome.editor.is_composing()
            && !self.placeholder.borrow().text().is_empty()
        {
            self.placeholder
                .borrow_mut()
                .paint(&self.style, &self.chrome, cx, out);
        } else {
            let top = scroll_y;
            let bottom = scroll_y + content.height();
            let mut highlights = self.resolved_highlights.borrow_mut();
            highlights.clear();
            highlights.extend(
                self.spans
                    .iter()
                    .map(|(range, color)| (range.clone(), color.resolve(cx.theme))),
            );
            paint_paragraphs(
                &mut self.runs.borrow_mut(),
                &self.chrome.editor,
                text_origin,
                color,
                (top, bottom),
                |paragraph, local| {
                    let bytes = paragraph.byte_range();
                    local.extend(highlights.iter().filter_map(|(range, color)| {
                        let start = range.start.max(bytes.start);
                        let end = range.end.min(bytes.end);
                        (start < end).then(|| (start - bytes.start..end - bytes.start, *color))
                    }));
                    if let Some(colors) = self.parts.colors.borrow_mut().as_mut() {
                        let mut own = self.paragraph_colors.borrow_mut();
                        own.clear();
                        colors(&self.chrome.editor, paragraph.index(), &mut own);
                        local.extend(own.iter().filter_map(|(range, color)| {
                            let end = range.end.min(bytes.len());
                            (range.start < end).then(|| (range.start..end, color.resolve(cx.theme)))
                        }));
                    }
                },
                out,
            );
        }
        draw(&self.parts.over, out);
    }

    /// Reports the area the input method anchors to while the area holds
    /// the focus.
    ///
    /// The area is the text the user is editing, which is the preedit while
    /// one is being composed and the selection otherwise, in paint
    /// coordinates.
    fn ime_area(&self) -> Option<Rect> {
        self.chrome.ime_area()
    }

    fn composing(&self) -> bool {
        self.chrome.editor.is_composing()
    }
}

/// Creates an area that edits `value`.
///
/// The area writes every edit to `value`, and a write to `value` from
/// outside replaces the text and moves the caret to the end, so the two
/// always agree. Each edit copies the entire text into the signal. For long
/// documents use [`text_area_document`] to share the text instead.
/// With [`TextAreaExt::selection`], the bound selection instead
/// determines where the caret lands after a replacement:
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_text::{TextAreaExt, text_area};
///
/// let draft = RwSignal::new(String::from("Dear reader,\n"));
/// let field = text_area(draft.clone()).min_lines(4);
///
/// // An outside write replaces the text.
/// draft.set(String::from("Dear editor,\n"));
/// ```
///
/// Enter inserts a line break and is handled, so it does not reach a
/// parent's key handler. With Control, Alt or the Meta key held, Enter
/// bubbles instead and inserts nothing, so a parent can take it as a
/// shortcut, such as one that submits the text.
///
/// Without a height from the style builders, the area is as tall as its
/// text wrapped at the area's width, and grows and shrinks with it in the
/// frame an edit lands, never below its one-line or
/// [`TextAreaExt::min_lines`] floor. The layout engine measures the text at
/// the width it gives the area, in the same pass, so the area shows the
/// right height from its first frame and right after a width change. A
/// height set with a style builder replaces that: the area keeps the
/// height, and the text clips and scrolls inside it.
///
/// The wheel scrolls the text while the pointer is over the area, and the
/// area takes a wheel event that moves its text, so a scroll view around the
/// area does not scroll with it. A wheel that cannot move the text, because
/// it fits or sits at its limit in the wheel's direction, passes on to the
/// area's ancestors, so a page around the area keeps scrolling.
///
/// Only the field that holds the focus shows its selection. A field that
/// loses the focus keeps the selection and shows it again when the focus
/// returns. While the window is in the background, the focused field keeps
/// the focus but hides its caret and its selection and stops blinking, and
/// both show again when the window comes back.
///
/// The style name is `text-area`. The field paints `::selection` and
/// `::placeholder`. Its `text-caret` child uses the field's text color
/// unless the caret has a `background-color`. The default sheet sets
/// only the border color for `:invalid`. Give the field a border width
/// to show it. There is no border by default.
///
/// # Panics
///
/// Panics if called during thread shutdown after this thread's
/// [default stylesheet](crate::default_stylesheet) has started being destroyed.
#[track_caller]
pub fn text_area(value: RwSignal<String>) -> Element<TextArea> {
    build_area(Editor::new(value))
}

/// Creates an area that edits a shared document without copying its entire text on each edit.
///
/// The input, layout and selection behavior is the same as [`text_area`]. An
/// outside revision replaces the text. The editor normalizes carriage returns
/// to line feeds, as it does for a string binding. Convert the document to a
/// string when the caller needs a contiguous copy. A configured
/// [`TextAreaExt::highlights`] callback still receives the full displayed text.
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_text::{TextAreaExt, TextDocument, text_area_document};
///
/// let draft = RwSignal::new(TextDocument::from("First line\nSecond line"));
/// let field = text_area_document(draft.clone()).min_lines(4);
/// let saved = draft.get().to_string();
/// ```
///
/// This has the same `text-area` style name, `text-caret` child,
/// `::selection`, `::placeholder` and `:invalid` styling as [`text_area`].
///
/// # Panics
///
/// Panics if called during thread shutdown after this thread's
/// [default stylesheet](crate::default_stylesheet) has started being destroyed.
#[track_caller]
pub fn text_area_document(document: RwSignal<TextDocument>) -> Element<TextArea> {
    build_area(Editor::document(document))
}

#[track_caller]
fn build_area(editor: Editor) -> Element<TextArea> {
    let chrome = Rc::new(InputChrome::with_editor(editor, true));
    let measured = Rc::new(Cell::new(0.0));
    let relayout = crate::signal(0u64);
    let relayout_source = relayout.clone();

    let key_chrome = Rc::clone(&chrome);
    let clipboard_chrome = Rc::clone(&chrome);
    let press_chrome = Rc::clone(&chrome);
    let move_chrome = Rc::clone(&chrome);
    let up_chrome = Rc::clone(&chrome);
    let cancel_chrome = Rc::clone(&chrome);
    let wheel_chrome = Rc::clone(&chrome);
    let focus_chrome = Rc::clone(&chrome);
    let active_chrome = Rc::clone(&chrome);
    let commit_chrome = Rc::clone(&chrome);
    let preedit_chrome = Rc::clone(&chrome);
    let caret_chrome = Rc::clone(&chrome);
    let sync_chrome = Rc::clone(&chrome);
    let selection = Rc::new(RefCell::new(None::<SelectionBinding>));
    let tracked_selection = Rc::clone(&selection);
    let arrange_chrome = Rc::clone(&chrome);
    let arranged_selection = Rc::clone(&selection);

    let body = Element::new(Body {
        chrome: Rc::clone(&chrome),
        measured: Rc::clone(&measured),
    })
    .width(Length::pct(100.0))
    .bind(
        RelayoutKey,
        move || relayout_source.get(),
        |_, _| Dirty::Layout,
    );

    let area = Element::new(TextArea::new(
        Rc::clone(&chrome),
        measured,
        relayout,
        selection,
    ))
    .style_name("text-area")
    .default_stylesheet(crate::default_stylesheet())
    .clip(true)
    .cursor(Cursor::Text)
    .column()
    .min_height(lh(1.0))
    .bind(
        FontGenerationKey,
        TextSystem::font_generation,
        apply_font_generation,
    )
    .bind(
        ValueKey,
        move || track(&sync_chrome, &tracked_selection),
        synchronize,
    )
    .bind_late(
        ArrangeKey,
        move || track(&arrange_chrome, &arranged_selection),
        arrange,
    )
    .bind(
        ActiveKey,
        move || active_chrome.track_active(),
        |area: &mut TextArea, active| {
            area.parts.follow();
            apply_active(area, active)
        },
    )
    .on_key(move |event| follow_selection(&key_chrome, event, handle_key))
    .on_clipboard(move |action| handle_clipboard(&clipboard_chrome, action))
    .on_pointer_down(move |position| handle_press(&press_chrome, position))
    .keep_pointer_drag()
    .on_pointer_move(move |position| handle_move(&move_chrome, position))
    .on_pointer_up(move |_| handle_lift(&up_chrome))
    .on_pointer_cancel(move || handle_cancel(&cancel_chrome))
    .on_wheel(move |delta| handle_wheel(&wheel_chrome, delta))
    .on_focus(move |focused| handle_focus(&focus_chrome, focused))
    .on_ime_commit(move |text| handle_commit(&commit_chrome, text))
    .on_ime_preedit(move |text, cursor| handle_preedit(&preedit_chrome, text, cursor))
    .child(body)
    .child(caret_node(&caret_chrome));
    by_touch(focus_by_click(area, &chrome), &chrome)
}

/// The childless node inside an area that the layout engine measures.
///
/// The area itself carries its body and its caret, and the layout engine
/// measures childless nodes only, so the body is what tells the engine how
/// tall the text wraps at the width the area gives it, in the pass that
/// gives that width. The area paints the text over its own content box;
/// the body paints nothing.
struct Body {
    /// The state the area shares with its handlers and caret.
    chrome: Rc<InputChrome>,
    /// The height the last measure answered, which the area compares an
    /// edit's height against.
    measured: Rc<Cell<f32>>,
}

impl Widget for Body {
    /// Wraps the editor at the offered width and returns the wrapped text's
    /// width and height.
    ///
    /// A definite width re-breaks the text's lines without shaping them
    /// again, and the same width as before changes nothing. A request for
    /// the intrinsic width answers zero, since an area fills the width it is
    /// offered, with the height the text has at the width it last wrapped
    /// at.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`TextSystem::with`](crate::TextSystem::with).
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        let offered = input.known_width.or(match input.available_width {
            AvailableSpace::Definite(width) => Some(width),
            AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
        });
        let editor = &self.chrome.editor;
        let wraps = self.chrome.wrap.get();
        if !wraps {
            editor.set_wrap_width(None);
        } else if let Some(width) = offered {
            let width = width - self.chrome.gutter.get().width();
            editor.set_wrap_width(Some(width.max(0.0)));
        }
        let height = editor.layout_size().height;
        if let Some((content, _)) = self.chrome.laid_out.get() {
            editor.set_view_width(content.width(), wraps);
        }
        self.measured.set(height);
        Some(Size {
            width: offered.unwrap_or(0.0).max(0.0),
            height,
        })
    }

    fn set_measured_aside(&mut self) -> Option<Box<dyn Any>> {
        Some(Box::new(self.measured.get()))
    }

    fn restore_measured(&mut self, kept: Box<dyn Any>) {
        if let Ok(height) = kept.downcast::<f32>() {
            self.measured.set(*height);
        }
    }

    fn paint(&self, _cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {}
}

/// Builder methods on a [`text_area`] element.
///
/// Import the trait to use them:
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_text::TextAreaExt;
/// use smudge_text::text_area;
///
/// let field = text_area(RwSignal::new(String::new()))
///     .placeholder("Notes")
///     .min_lines(3);
/// ```
pub trait TextAreaExt: Sized {
    /// Runs `handler` before the field handles a key.
    ///
    /// Returning [`Handled::Yes`] prevents the field from editing or moving
    /// its caret and stops the event from bubbling. [`Handled::No`] keeps
    /// normal handling. The handler receives presses, releases and repeats,
    /// inside the field's owner, so it can read context and write signals.
    /// Calling this again replaces the previous handler.
    ///
    /// While the editor is composing input-method text, the handler is
    /// skipped and keys follow the field's normal handling. Enter used to
    /// confirm a composing candidate therefore does not reach this handler
    /// as a send action. Input-method commits are separate from key events.
    ///
    /// Send on pressed Enter without Shift and leave Shift+Enter to insert
    /// a line break:
    ///
    /// ```
    /// use smudge_core::input::{Handled, Key};
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_text::{TextAreaExt, text_area};
    ///
    /// let draft = RwSignal::new(String::new());
    /// let submitted = RwSignal::new(String::new());
    /// let current = draft.clone();
    /// let field = text_area(draft).on_key_first(move |event| {
    ///     if event.pressed && event.key == Key::Enter && !event.modifiers.shift {
    ///         submitted.set(current.get());
    ///         return Handled::Yes;
    ///     }
    ///     Handled::No
    /// });
    /// ```
    fn on_key_first(self, handler: impl FnMut(&KeyEvent) -> Handled + 'static) -> Self;

    /// Runs `handler` with the editor before the field handles a key.
    ///
    /// This is `on_key_first` for a handler that reads or changes the text,
    /// and it runs under the same rules. The two share one place, so the last
    /// call of either replaces the handler. What the handler changes shows in
    /// the next frame with the caret in sight, as after a typed key.
    ///
    /// ```
    /// use smudge_core::input::{Handled, Key};
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_text::{CaretRange, TextAreaExt, text_area};
    ///
    /// // Control and D puts a copy of the paragraph below it.
    /// let field = text_area(RwSignal::new(String::new())).on_editor_key(|editor, event| {
    ///     let duplicate = matches!(&event.key, Key::Character(key) if key == "d");
    ///     if !event.pressed || !event.modifiers.control || !duplicate {
    ///         return Handled::No;
    ///     }
    ///     let caret = editor.caret_range().caret;
    ///     let paragraph = editor.paragraph_range(editor.paragraph_at(caret));
    ///     let copy = format!("\n{}", editor.text_in(paragraph.clone()));
    ///     editor.replace_ranges(
    ///         &[(paragraph.end..paragraph.end, &copy)],
    ///         CaretRange::at(caret + copy.len()),
    ///     );
    ///     Handled::Yes
    /// });
    /// ```
    fn on_editor_key(self, handler: impl FnMut(&Editor, &KeyEvent) -> Handled + 'static) -> Self;

    /// Reads and sets the selection as directed byte offsets into the displayed text.
    ///
    /// Edits and caret moves update `signal` before the next frame paints. External
    /// writes clamp both ends down to character boundaries. When value and
    /// selection are written before a flush, the selection applies to the new
    /// text, regardless of write order. With this binding, a value replacement
    /// keeps the bound range, clamped to the replacement.
    ///
    /// Complete only a collapsed selection: inspect the text before `caret`,
    /// find the token, then write the new value and its new selection from the
    /// same handler. Writes before a flush merge without a batching call.
    /// During composition offsets include the displayed preedit. An external
    /// selection write ends composition before applying its offsets, even when
    /// it repeats the range the signal already holds.
    ///
    /// ```
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_text::{CaretRange, TextAreaExt, text_area};
    ///
    /// let draft = RwSignal::new(String::from("/he rest"));
    /// let selection = RwSignal::new(CaretRange::at(3));
    /// let field = text_area(draft.clone()).selection(selection.clone());
    /// let range = selection.get();
    /// if range.anchor == range.caret {
    ///     let mut text = draft.get();
    ///     if text.get(..range.caret).is_some_and(|before| before.ends_with("/he")) {
    ///         text.replace_range(range.caret - 3..range.caret, "/help");
    ///         draft.set(text);
    ///         selection.set(CaretRange::at(range.caret + 2));
    ///     }
    /// }
    /// ```
    fn selection(self, signal: RwSignal<CaretRange>) -> Self;

    /// Colors byte ranges returned by `spans` whenever the displayed text changes.
    ///
    /// Ranges can arrive in any order. Later ranges win overlaps. Both ends
    /// clamp to the text length and down to character boundaries. Empty and
    /// reversed ranges color nothing. A glyph cluster, including a ligature,
    /// takes the last range intersecting it and is painted only once.
    /// Offsets include any input-method preedit. Tokens resolve at paint time,
    /// so a theme switch changes colors without laying text out again.
    /// Calling this again replaces the previous callback.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_core::theme::ColorToken;
    /// use smudge_text::{TextAreaExt, text_area};
    ///
    /// let field = text_area(RwSignal::new(String::from("Hello @reader")))
    ///     .highlights(|text| {
    ///         text.match_indices("@reader")
    ///             .map(|(start, word)| (start..start + word.len(), ColorToken::ACCENT.into()))
    ///             .collect()
    ///     });
    /// ```
    fn highlights(self, spans: impl Fn(&str) -> Vec<(Range<usize>, ColorValue)> + 'static) -> Self;

    /// Colors the paragraphs in sight, one at a time.
    ///
    /// This is [`TextAreaExt::highlights`] for long texts. `colors` gets the
    /// editor and the index of a paragraph, and adds the colored byte ranges
    /// of the paragraph to the empty buffer. The ranges count from the start of the paragraph and follow
    /// the rules of `highlights`, over whose colors they win. It runs while
    /// the area paints, for the paragraphs that show, and must not write
    /// signals.
    ///
    /// The colors usually come from what
    /// [`TextAreaExt::on_paragraphs_changed`] keeps up to date. When they
    /// change without the text, a binding paints the area again:
    ///
    /// ```
    /// use std::cell::RefCell;
    /// use std::rc::Rc;
    ///
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_core::theme::ColorToken;
    /// use smudge_core::tree::Dirty;
    /// use smudge_text::{TextAreaExt, text_area};
    ///
    /// struct Marked;
    ///
    /// // Every line that begins with a hash sign, as long as `marked` says so.
    /// let marked = RwSignal::new(true);
    /// let comments = Rc::new(RefCell::new(Vec::<Option<usize>>::new()));
    /// let (kept, shown) = (comments.clone(), marked.clone());
    /// let field = text_area(RwSignal::new(String::from("# Title\ntext")))
    ///     .on_paragraphs_changed(move |editor, change| {
    ///         let gone = change.first..change.first + change.removed;
    ///         let new = change.first..change.first + change.inserted;
    ///         kept.borrow_mut().splice(
    ///             gone,
    ///             new.map(|index| {
    ///                 let line = editor.text_in(editor.paragraph_range(index));
    ///                 line.starts_with('#').then_some(line.len())
    ///             }),
    ///         );
    ///     })
    ///     .paragraph_highlights(move |_, index, colors| {
    ///         if let Some(length) = comments.borrow()[index].filter(|_| shown.get()) {
    ///             colors.push((0..length, ColorToken::ACCENT.into()));
    ///         }
    ///     })
    ///     .bind(Marked, move || marked.get(), |_, _| Dirty::Paint);
    /// ```
    fn paragraph_highlights(
        self,
        colors: impl FnMut(&Editor, usize, &mut Vec<(Range<usize>, ColorValue)>) + 'static,
    ) -> Self;

    /// Runs `handler` with the paragraphs that were replaced, once in each
    /// frame that shows another text.
    ///
    /// The first call reports all paragraphs as new. Several edits before a
    /// frame come as one change that covers them. The displayed text counts,
    /// with the preedit of an input method. The handler runs before the area
    /// paints and before [`TextAreaExt::paragraph_highlights`] asks for
    /// colors. It must not change the text.
    ///
    /// ```
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_text::{TextAreaExt, text_area};
    ///
    /// let touched = RwSignal::new(0);
    /// let field = text_area(RwSignal::new(String::new()))
    ///     .on_paragraphs_changed(move |_, change| touched.set(change.first));
    /// ```
    fn on_paragraphs_changed(self, handler: impl FnMut(&Editor, ParagraphChange) + 'static)
    -> Self;

    /// Sets whether lines that are longer than the area wrap, which they do
    /// until this turns it off.
    ///
    /// Without wrapping every paragraph is one line. The area scrolls
    /// sideways to keep the caret in sight, and with the wheel and a finger.
    ///
    /// This has nothing to do with
    /// [`Element::wrap`](smudge_core::element::Element::wrap), which is about
    /// the children of an element.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_text::{TextAreaExt, text_area};
    ///
    /// let log = text_area(RwSignal::new(String::new())).wrap_lines(false);
    /// ```
    fn wrap_lines(self, wrap: impl Into<Value<bool>>) -> Self;

    /// Puts `gutter` beside the text, at the start edge of the area.
    ///
    /// See [`Gutter`] for what it can do and an example. Calling this again
    /// replaces the gutter.
    fn gutter(self, gutter: Gutter) -> Self;

    /// Draws behind the selection and the text.
    ///
    /// `paint` runs whenever the area paints and must not write signals. It
    /// can read the editor and the paragraphs in sight from the
    /// [`TextPainter`]. The area paints again after a change of the text, the
    /// selection, the scrolling, the focus or the theme. When the drawing
    /// also depends on something else, a binding paints it again, as
    /// [`TextAreaExt::paragraph_highlights`] shows.
    ///
    /// ```
    /// use smudge_core::geometry::{Corners, Rect};
    /// use smudge_core::paint::PaintOp;
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_core::theme::ColorToken;
    /// use smudge_text::{TextAreaExt, text_area};
    ///
    /// // Every other line of a table has a background.
    /// let rows = text_area(RwSignal::new(String::new())).paint_behind(|painter| {
    ///     let (area, top) = (painter.area(), painter.origin().y);
    ///     painter.paragraphs(|row| {
    ///         if row.index() % 2 == 1 {
    ///             let y0 = top + row.offset().y;
    ///             painter.push(PaintOp::FillRect {
    ///                 rect: Rect::new(area.x0, y0, area.x1, y0 + row.size().height),
    ///                 radius: Corners::ZERO,
    ///                 brush: painter.theme().color(ColorToken::SURFACE_HOVER).into(),
    ///             });
    ///         }
    ///     });
    /// });
    /// ```
    fn paint_behind(self, paint: impl Fn(&TextPainter) + 'static) -> Self;

    /// Draws over the text and under the caret, as
    /// [`TextAreaExt::paint_behind`] draws behind it.
    ///
    /// ```
    /// use smudge_core::geometry::{Corners, Rect};
    /// use smudge_core::paint::PaintOp;
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_core::theme::ColorToken;
    /// use smudge_text::{TextAreaExt, text_area};
    ///
    /// // Strikes out the first four bytes of the text.
    /// let field = text_area(RwSignal::new(String::from("done"))).paint_over(|painter| {
    ///     let origin = painter.origin();
    ///     painter.paragraphs(|paragraph| {
    ///         paragraph.range_rects(0..4, |rect| {
    ///             let y = origin.y + (rect.y0 + rect.y1) / 2.0;
    ///             painter.push(PaintOp::FillRect {
    ///                 rect: Rect::new(origin.x + rect.x0, y, origin.x + rect.x1, y + 1.0),
    ///                 radius: Corners::ZERO,
    ///                 brush: painter.theme().color(ColorToken::TEXT).into(),
    ///             });
    ///         });
    ///     });
    /// });
    /// ```
    fn paint_over(self, paint: impl Fn(&TextPainter) + 'static) -> Self;

    /// Takes no more than `characters` characters from the person.
    ///
    /// A letter beyond that does nothing, and a paste, a word of an input
    /// method or a screen reader's text brings as much as still fits, without
    /// a part of an emoji or another visible character. It counts `char`s, so
    /// an emoji of several parts counts more than once. Undo goes back to no
    /// text that is too long.
    ///
    /// Text that the app writes stays whole. While it is too long, a person
    /// can only make it shorter. The same goes for a limit that becomes
    /// smaller than the text.
    ///
    /// A preedit is not part of the text yet, so on the desktop and the web
    /// it can go beyond the limit until its word is finished. A phone's
    /// keyboard composes in the text itself, which is cut at once, and that
    /// finishes the word.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_text::TextAreaExt;
    /// use smudge_text::text_area;
    ///
    /// let field = text_area(RwSignal::new(String::new())).max_length(1_000);
    /// ```
    fn max_length(self, characters: impl Into<Value<usize>>) -> Self;

    /// Sets the text shown while the area is empty.
    ///
    /// The `::placeholder` part sets its color, which defaults to the
    /// theme's muted text color.
    fn placeholder(self, text: impl Into<Value<String>>) -> Self;

    /// Keeps the area's text from the input method when `sensitive`, such as
    /// the words that recover an account.
    ///
    /// The input method still learns how long the text is and where the
    /// caret is, and edits it by position. The area shows its text as usual.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_text::{TextAreaExt, text_area};
    ///
    /// let words = text_area(RwSignal::new(String::new())).sensitive(true);
    /// ```
    fn sensitive(self, sensitive: bool) -> Self;

    /// Keeps the text, the selection and the scrolling of the area under `key`
    /// when the system ends the app in the background, as Android does to
    /// apps that nobody sees. They are there again when the person comes
    /// back, before the first frame, and the text is in the bound signal.
    ///
    /// A key names the thing that is edited and not the area, so use
    /// `format!("note-{id}")` for a note, or the text of one note opens in
    /// another. Of two elements in a window with the same key, only the first
    /// is kept. An area that keeps its text secret keeps nothing.
    ///
    /// Elsewhere than on Android this does nothing.
    ///
    /// ```
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_text::{TextAreaExt, text_area};
    ///
    /// let id = 7;
    /// let note = text_area(RwSignal::new(String::new())).restore_key(format!("note-{id}"));
    /// ```
    fn restore_key(self, key: impl Into<String>) -> Self;

    /// Sets the height floor of the area, in lines, which is one line until
    /// this sets it.
    ///
    /// The area measures at least `lines` lines of its style tall, and
    /// taller when its text or a style builder's height needs more. The
    /// text scrolls inside whatever height the area ends up with.
    fn min_lines(self, lines: impl Into<Value<u32>>) -> Self;
}

/// The key of the field's first key handler.
struct KeyFirstKey;

/// The key under which the area is kept.
struct RestoreKey;

/// The key of the area's sensitivity binding.
struct SensitiveKey;

/// The key of the area's value binding.
struct ValueKey;

/// The key of what the area works out from its text in a frame.
struct ArrangeKey;

/// The key of the area's selection configuration.
struct SelectionKey;

/// The key of the area's highlight callback.
struct HighlightsKey;

/// The key of the area's binding that shows and hides its caret and selection.
struct ActiveKey;

/// The key of the area's binding for its longest text.
struct MaxLengthKey;

/// The key of whether the area wraps its lines.
struct WrapKey;

/// The key of what the app draws behind the selection.
struct BehindKey;

/// The key of what the app draws over the text.
struct OverKey;

/// The key of the app's colors for the paragraphs in sight.
struct ParagraphHighlightsKey;

/// The key of what hears about replaced paragraphs.
struct ParagraphsChangedKey;

/// The key of the area's placeholder binding.
struct PlaceholderKey;

/// The key of the body's relayout binding.
struct RelayoutKey;

impl TextAreaExt for Element<TextArea> {
    fn selection(self, signal: RwSignal<CaretRange>) -> Self {
        self.bind(SelectionKey, Value::Static(signal), |area, signal| {
            *area.selection.borrow_mut() = Some(SelectionBinding {
                signal,
                synchronized: None,
                revision: None,
            });
            area.publish_restored();
            Dirty::Clean
        })
    }

    fn highlights(self, spans: impl Fn(&str) -> Vec<(Range<usize>, ColorValue)> + 'static) -> Self {
        let spans: Highlights = Box::new(smudge_core::hot::wrap1_ref(spans));
        self.bind(HighlightsKey, Value::Static(spans), |area, spans| {
            area.highlights = Some(spans);
            area.highlighted_text = None;
            Dirty::Paint
        })
    }

    fn on_key_first(self, handler: impl FnMut(&KeyEvent) -> Handled + 'static) -> Self {
        let mut handler = smudge_core::hot::wrap1_ref_mut(handler);
        let handler: KeyFirst = Box::new(move |_, event| handler(event));
        self.bind(KeyFirstKey, Value::Static(handler), |field, handler| {
            *field.chrome.key_first.borrow_mut() = Some(handler);
            Dirty::Clean
        })
    }

    fn paragraph_highlights(
        self,
        colors: impl FnMut(&Editor, usize, &mut Vec<(Range<usize>, ColorValue)>) + 'static,
    ) -> Self {
        let colors: Colors = Box::new(smudge_core::hot::wrap3_ref_into_mut(colors));
        self.bind(
            ParagraphHighlightsKey,
            Value::Static(colors),
            |area, colors| {
                area.parts.colors.replace(Some(colors));
                Dirty::Paint
            },
        )
    }

    fn on_paragraphs_changed(
        self,
        handler: impl FnMut(&Editor, ParagraphChange) + 'static,
    ) -> Self {
        let handler: Changed = Box::new(smudge_core::hot::wrap2_ref_mut(handler));
        self.bind(
            ParagraphsChangedKey,
            Value::Static(handler),
            |area, handler| {
                area.parts.set_changed(handler);
                Dirty::Paint
            },
        )
    }

    fn wrap_lines(self, wrap: impl Into<Value<bool>>) -> Self {
        self.bind(WrapKey, wrap, |area, wrap| {
            if area.chrome.wrap.replace(wrap) == wrap {
                return Dirty::Clean;
            }
            area.chrome.follow_caret.set(true);
            area.chrome.lay_out_again();
            area.relayout.update(|count| *count += 1);
            area.parts.follow();
            Dirty::Layout
        })
    }

    fn gutter(self, gutter: Gutter) -> Self {
        let area = self.widget();
        if !area.parts.set_gutter(gutter) {
            return self;
        }
        let node = gutter_node(&area.chrome, &area.parts, area.relayout.clone());
        self.focus_on_descendant_press().child(node)
    }

    fn paint_behind(self, paint: impl Fn(&TextPainter) + 'static) -> Self {
        let paint: Draw = Box::new(smudge_core::hot::wrap1_ref(paint));
        self.bind(BehindKey, Value::Static(paint), |area, paint| {
            area.parts.behind.replace(Some(paint));
            Dirty::Paint
        })
    }

    fn paint_over(self, paint: impl Fn(&TextPainter) + 'static) -> Self {
        let paint: Draw = Box::new(smudge_core::hot::wrap1_ref(paint));
        self.bind(OverKey, Value::Static(paint), |area, paint| {
            area.parts.over.replace(Some(paint));
            Dirty::Paint
        })
    }

    fn sensitive(self, sensitive: bool) -> Self {
        self.bind(SensitiveKey, Value::Static(sensitive), |area, sensitive| {
            area.chrome.editor.set_sensitive(sensitive);
            Dirty::Clean
        })
    }

    fn on_editor_key(self, handler: impl FnMut(&Editor, &KeyEvent) -> Handled + 'static) -> Self {
        let handler: KeyFirst = Box::new(smudge_core::hot::wrap2_refs_mut(handler));
        self.bind(KeyFirstKey, Value::Static(handler), |field, handler| {
            *field.chrome.key_first.borrow_mut() = Some(handler);
            Dirty::Clean
        })
    }

    fn max_length(self, characters: impl Into<Value<usize>>) -> Self {
        self.bind(MaxLengthKey, characters, |area, characters| {
            area.chrome.editor.set_max_length(characters);
            Dirty::Clean
        })
    }

    fn placeholder(self, text: impl Into<Value<String>>) -> Self {
        self.bind(PlaceholderKey, text, set_placeholder)
    }

    fn restore_key(self, key: impl Into<String>) -> Self {
        self.bind(RestoreKey, Value::Static(key.into()), |area, key| {
            if let Some(binding) = area.selection.borrow().as_ref()
                && let Some(replaced) = area.replaced.take()
            {
                binding.signal.set(replaced);
            }
            area.restored = crate::restore::keep(&area.chrome, key);
            area.publish_restored();
            Dirty::Clean
        })
    }

    fn min_lines(self, lines: impl Into<Value<u32>>) -> Self {
        match lines.into() {
            Value::Static(count) => self.min_height(lh(count as f32)),
            Value::Dynamic(get) => self.min_height(move || lh(get() as f32)),
        }
    }
}

/// Reads everything that can change the text or the selection.
fn track(chrome: &InputChrome, selection: &RefCell<Option<SelectionBinding>>) {
    chrome.editor.track_binding();
    chrome.edits.get();
    if let Some(binding) = selection.borrow().as_ref() {
        binding.signal.with(|_| ());
    }
}

/// Applies the latest text before the selection, then publishes local caret moves.
fn synchronize(area: &mut TextArea, (): ()) -> Dirty {
    let replaced = area.chrome.editor.synchronize_binding();
    if replaced {
        area.chrome.handles.hide();
        area.chrome.follow_caret.set(true);
    }
    if let Some(binding) = area.selection.borrow_mut().as_mut() {
        let requested = binding.signal.read(|range| *range);
        let revision = binding.signal.write_revision();
        let repeated =
            revision.is_some() && revision != binding.revision && area.chrome.editor.is_composing();
        if replaced || binding.synchronized != Some(requested) || repeated {
            if area.chrome.editor.caret_range() != requested {
                area.chrome.kept.scroll.set(None);
            }
            area.chrome.editor.set_caret_range(requested);
            area.chrome.follow_caret.set(true);
        }
        let actual = area.chrome.editor.caret_range();
        binding.synchronized = Some(actual);
        binding.revision = revision;
        if requested != actual {
            binding.revision = revision.map(|revision| revision.wrapping_add(1));
            binding.signal.set(actual);
        }
    }
    Dirty::Paint
}

/// Colors the latest text, places the caret in it, and lays the area out
/// again when the text needs another height.
fn arrange(area: &mut TextArea, (): ()) -> Dirty {
    if let Some(highlights) = &area.highlights
        && area
            .highlighted_text
            .as_deref()
            .is_none_or(|text| !area.chrome.editor.has_raw_text(text))
    {
        let text = area.chrome.editor.raw_text();
        let boundary = |offset: usize| {
            let mut offset = offset.min(text.len());
            while !text.is_char_boundary(offset) {
                offset -= 1;
            }
            offset
        };
        let spans = highlights(&text)
            .into_iter()
            .filter_map(|(range, color)| {
                let range = boundary(range.start)..boundary(range.end);
                (!range.is_empty()).then_some((range, color))
            })
            .collect::<Vec<_>>();
        area.spans = spans;
        area.highlighted_text = Some(text);
    }
    area.parts.report(&area.chrome.editor);
    area.chrome.place_before_paint();
    area.relayout_if_resized();
    area.parts.follow();
    Dirty::Paint
}

/// Writes the placeholder into the area.
fn set_placeholder(area: &mut TextArea, text: String) -> Dirty {
    let mut placeholder = area.placeholder.borrow_mut();
    if placeholder.text() == text {
        return Dirty::Clean;
    }
    placeholder.set_text(text);
    Dirty::Paint
}

/// The number of lines one page of the area holds, from the content box and
/// the current line height.
///
/// A page is at least one line, so a page key moves even inside a squashed
/// area or before the first paint.
fn visible_lines(chrome: &InputChrome) -> isize {
    let content = chrome
        .laid_out
        .get()
        .map(|(content, _)| content.height())
        .unwrap_or(0.0);
    let line = chrome.line_height.read(|line| line.max(1.0));
    ((content / line) as isize).max(1)
}

/// Edits the keyboard makes while the area holds the focus.
///
/// Enter inserts a line break and is handled, so it does not bubble, and
/// with Control, Alt or Meta held it bubbles without editing. A paste keeps
/// the line breaks of its text, because the area holds several lines. Up
/// and Down move by visual line with the horizontal position kept where the
/// move can, Page Up and Page Down move a page of lines, Home and End move
/// to the ends of the visual line, and with Control or Meta to the ends of
/// the text, and the rest works as the single-line input's keys do.
fn handle_key(chrome: &InputChrome, event: &KeyEvent) -> Handled {
    if !chrome.editor.is_composing()
        && let Some(handler) = chrome.key_first.borrow_mut().as_mut()
        && chrome.lend(|editor| handler(editor, event)) == Handled::Yes
    {
        return Handled::Yes;
    }
    if !event.pressed || chrome.holds_press() {
        return Handled::No;
    }
    let modifiers = event.modifiers;
    let by_word = modifiers.control || modifiers.alt;
    match &event.key {
        Key::Character(text) if is_shortcut(modifiers) && text.eq_ignore_ascii_case("a") => {
            chrome.editor.select_all();
            chrome.touched();
            Handled::Yes
        }
        Key::Character(text) if is_shortcut(modifiers) && text.eq_ignore_ascii_case("z") => {
            if modifiers.shift {
                chrome.editor.redo();
            } else {
                chrome.editor.undo();
            }
            chrome.touched();
            Handled::Yes
        }
        Key::Character(text)
            if cfg!(not(target_os = "macos"))
                && is_shortcut(modifiers)
                && text.eq_ignore_ascii_case("y") =>
        {
            chrome.editor.redo();
            chrome.touched();
            Handled::Yes
        }
        Key::Enter if modifiers.control || modifiers.alt || modifiers.meta => Handled::No,
        Key::Enter => {
            chrome.editor.insert("\n");
            chrome.touched();
            Handled::Yes
        }
        Key::Backspace => {
            if by_word {
                chrome.editor.backspace_word();
            } else {
                chrome.editor.backspace();
            }
            chrome.touched();
            Handled::Yes
        }
        Key::Delete => {
            if by_word {
                chrome.editor.delete_word();
            } else {
                chrome.editor.delete();
            }
            chrome.touched();
            Handled::Yes
        }
        Key::ArrowLeft => {
            apply_move(chrome, modifiers.shift, by_word, Direction::Left);
            Handled::Yes
        }
        Key::ArrowRight => {
            apply_move(chrome, modifiers.shift, by_word, Direction::Right);
            Handled::Yes
        }
        Key::ArrowUp => {
            if modifiers.shift {
                chrome.editor.extend_up();
            } else {
                chrome.editor.move_up();
            }
            chrome.touched();
            Handled::Yes
        }
        Key::ArrowDown => {
            if modifiers.shift {
                chrome.editor.extend_down();
            } else {
                chrome.editor.move_down();
            }
            chrome.touched();
            Handled::Yes
        }
        Key::PageUp => {
            let lines = visible_lines(chrome);
            if modifiers.shift {
                chrome.editor.extend_lines(-lines);
            } else {
                chrome.editor.move_lines(-lines);
            }
            chrome.touched();
            Handled::Yes
        }
        Key::PageDown => {
            let lines = visible_lines(chrome);
            if modifiers.shift {
                chrome.editor.extend_lines(lines);
            } else {
                chrome.editor.move_lines(lines);
            }
            chrome.touched();
            Handled::Yes
        }
        Key::Home => {
            let editor = &chrome.editor;
            match (modifiers.shift, modifiers.control || modifiers.meta) {
                (false, false) => editor.move_to_line_start(),
                (true, false) => editor.extend_to_line_start(),
                (false, true) => editor.move_to_start(),
                (true, true) => editor.extend_to_start(),
            }
            chrome.touched();
            Handled::Yes
        }
        Key::End => {
            let editor = &chrome.editor;
            match (modifiers.shift, modifiers.control || modifiers.meta) {
                (false, false) => editor.move_to_line_end(),
                (true, false) => editor.extend_to_line_end(),
                (false, true) => editor.move_to_end(),
                (true, true) => editor.extend_to_end(),
            }
            chrome.touched();
            Handled::Yes
        }
        Key::Character(text) => {
            if !types_text(modifiers) {
                return Handled::No;
            }
            chrome.editor.insert(text);
            chrome.touched();
            Handled::Yes
        }
        Key::Space => {
            if !types_text(modifiers) {
                return Handled::No;
            }
            chrome.editor.insert(" ");
            chrome.touched();
            Handled::Yes
        }
        _ => Handled::No,
    }
}

/// The key of the binding that lays the text out again after a font change.
struct FontGenerationKey;

/// Lays the text out again with the fonts of `generation` when they changed
/// since the last layout. Fonts that were found for text that lacked something
/// concern no other text.
fn apply_font_generation(area: &mut TextArea, generation: u64) -> Dirty {
    if area.font_generation == generation {
        return Dirty::Clean;
    }
    let since = std::mem::replace(&mut area.font_generation, generation);
    if !TextSystem::changed_for_all(since)
        && !(area.chrome.editor.waits() || area.placeholder.borrow().waits())
    {
        return Dirty::Clean;
    }
    area.invalidate_layout();
    Dirty::Layout
}

#[cfg(test)]
#[path = "text_area_tests.rs"]
mod tests;
