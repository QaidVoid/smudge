//! State shared by the editing widgets.
//!
//! [`TextInput`](crate::TextInput) and [`TextArea`](crate::TextArea) drive
//! an [`Editor`] the same way: both paint the selection, the text and a
//! placeholder, keep a caret node that blinks on its own, and turn presses,
//! drags, double clicks, input-method events and the clipboard into edits.
//! This module holds what the two share. Each widget owns its key handling,
//! its paste rule and its measurement.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ops::{Range, RangeInclusive};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use smudge_core::clipboard;
use smudge_core::dropped_text::DroppedText;
use smudge_core::editor::{EditorEdit, EditorState};
use smudge_core::element::Element;
use smudge_core::geometry::{Color, Corners, Point, Rect, Size};
use smudge_core::input::{
    ButtonEvent, ClipboardAction, Handled, KeyEvent, Modifiers, PointerButton, TextTouch,
    event_time,
};
use smudge_core::paint::GlyphRun;
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::{Edges, LayoutProps, Length, Part, TextAlign, WritingDirection, px};
use smudge_core::timer::{self, TimerHandle};
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Widget};
use smudge_core::window;
use web_time::Instant;

use crate::handles::{Handles, copied};
use crate::input::{Editor, EditorParagraph, READ_BY_INPUT_METHODS, caret_left};
use crate::layout::{TextLayout, break_rtl};
use crate::style::TextStyle;

/// How long the caret stays visible or hidden in one blink.
pub(crate) const BLINK_PERIOD: Duration = Duration::from_millis(530);

/// How long after a click a second click still counts as a double click.
pub(crate) const DOUBLE_CLICK_TIME: Duration = Duration::from_millis(400);

/// How close to the first click a double click has to land, in logical
/// pixels.
pub(crate) const DOUBLE_CLICK_DISTANCE: f32 = 4.0;

/// A key handler that runs before the field edits, outside composition.
pub(crate) type KeyFirst = Box<dyn FnMut(&Editor, &KeyEvent) -> Handled>;

/// The state one editing widget shares between its widget, its handlers and
/// its caret node.
pub(crate) struct InputChrome {
    /// How wide the stylesheet makes the caret, in logical pixels.
    pub(crate) caret_width: Cell<f32>,
    /// The application's first chance to take a key, except during composition.
    pub(crate) key_first: RefCell<Option<KeyFirst>>,
    /// The editor the widget drives.
    pub(crate) editor: Editor,
    /// Bumped whenever the editor's state changed, so the widget repaints
    /// and reports a new caret even when the text did not change.
    pub(crate) edits: RwSignal<u64>,
    /// The caret rectangle in paint coordinates, placed by layout or an edit.
    pub(crate) caret: RwSignal<Option<Rect>>,
    /// The blink phase: `true` while the caret shows.
    pub(crate) caret_on: RwSignal<bool>,
    /// Whether the widget holds the keyboard focus.
    pub(crate) focused: RwSignal<bool>,
    /// Whether the caret and the selection show, which they do while the
    /// widget holds the focus and the window holds the input focus, as
    /// [`InputChrome::track_active`] last saw it.
    pub(crate) active: Cell<bool>,
    /// The box of the text in paint coordinates and its inset from the
    /// widget, as the last layout left them. Presses use the inset to reach
    /// editor coordinates and editors use the box to place their caret. It is
    /// the content box without the room of a gutter.
    pub(crate) laid_out: Cell<Option<(Rect, Point)>>,
    /// The rectangle and the content box of the widget at the last layout.
    boxes: Cell<Option<(Rect, Rect)>>,
    /// The gutter beside the text, in paint coordinates, which is empty while
    /// there is none.
    pub(crate) gutter: Cell<Rect>,
    /// Whether an area wraps its lines at its width. A one-line input never
    /// does.
    pub(crate) wrap: Cell<bool>,
    /// The physical horizontal scroll offset. Negative values bring left
    /// overflow into view in a right-to-left field.
    pub(crate) scroll_x: Cell<f32>,
    /// How far the text is scrolled up, in logical pixels, which stays at
    /// zero in a one-line input.
    pub(crate) scroll_y: Cell<f32>,
    /// What a restore key keeps of the field.
    pub(crate) kept: crate::restore::Kept,
    /// The alignment the field draws its line with along its box, which
    /// [`InputChrome::place`] turns into the offsets in [`Self::align_x`]
    /// and [`Self::align_y`].
    pub(crate) align: Cell<TextAlign>,
    /// How far alignment pushes the text right, in logical pixels, as the
    /// last [`InputChrome::place`] computed it.
    pub(crate) align_x: Cell<f32>,
    /// How far centering pushes the text down, in logical pixels, as the
    /// last [`InputChrome::place`] computed it. A one-line input centers
    /// its line in the box's height; a scrolling area keeps its lines at
    /// the top, so this stays zero there.
    pub(crate) align_y: Cell<f32>,
    /// Whether the text scrolls up and down, which only a multi-line area
    /// does: a one-line input keeps its first line at the top even while a
    /// preedit holds a line break.
    pub(crate) scrolls_vertically: bool,
    /// The field's line height. Its strut measures the field's own
    /// line even if a selector styles the strut's text differently.
    pub(crate) line_height: RwSignal<f32>,
    /// Whether the pointer is held down on the widget, which turns moves
    /// into selection extensions.
    pub(crate) dragging: Cell<bool>,
    /// When and where the last click landed, for double click detection.
    pub(crate) last_click: Cell<Option<(Instant, Point)>>,
    /// The handle of the blink timer, present only while the widget is
    /// active, as [`InputChrome::track_active`] last saw it, and the caret
    /// blinks.
    pub(crate) blink: RefCell<Option<TimerHandle>>,
    /// The time a stylesheet gives a whole blink.
    pub(crate) blink_time: RwSignal<Option<Duration>>,
    /// How long the caret stays visible or hidden in one blink, or zero for a
    /// caret that is always visible.
    pub(crate) blink_half: Cell<Duration>,
    /// When the current half of the blink began.
    pub(crate) blink_since: Rc<Cell<Instant>>,
    /// Whether placing the caret scrolls the text to keep it visible. A
    /// wheel turns this off, so the paint after it keeps the scroll the
    /// wheel chose, and the next caret change turns it back on.
    pub(crate) follow_caret: Cell<bool>,
    /// Whether the text is a password, also while the field shows it, so a
    /// copy marks it as a secret.
    pub(crate) password: Cell<bool>,
    /// The selection rectangles the last paint built, kept so the next
    /// paint fills the same buffer.
    pub(crate) selection: RefCell<Vec<Rect>>,
    /// The press a widget outside holds back, present only when the widget
    /// was built with [`TextInputExt::press_hold`](crate::TextInputExt::press_hold).
    pub(crate) hold: RwSignal<Option<Rc<HoldSlot>>>,
    /// What a finger does to the text, and the handles it leaves.
    pub(crate) handles: Handles,
    /// The pastes whose text did not come yet, in the order the person asked for
    /// them.
    pub(crate) pastes: RefCell<VecDeque<Rc<Waiting>>>,
    /// Whether a key changed the selection since the last key came up.
    pub(crate) selects: Cell<bool>,
    /// Set while a middle click wants the keyboard focus for the widget.
    pub(crate) wants_focus: RwSignal<bool>,
}

/// A paste that waits for its text, or for that of an earlier one.
#[derive(Default)]
pub(crate) struct Waiting {
    /// What came for it. The inner `None` stands for no text.
    text: RefCell<Option<Option<String>>>,
}

/// What answers the end of a hold, installed by the input: it places the
/// caret at the point the hold kept, or, for `None`, forgets the press as
/// a click, because the hold ended as a drag. The answer runs while the
/// slot holds it borrowed, so it must not end the same hold again.
type Answer = Box<dyn FnMut(Option<(Instant, Point)>)>;

/// The shared state of a
/// [`PressHold`](crate::text_input::PressHold), which one input and the
/// widget that answers its presses see at once.
pub(crate) struct HoldSlot {
    /// Whether the press is held.
    pub(crate) claimed: RwSignal<bool>,
    /// When and where the held press began, relative to the input's
    /// rectangle, stamped with the time of the press so a click that ends the
    /// hold sits in the same double-click time a direct click does.
    pub(crate) held: Cell<Option<(Instant, Point)>>,
    /// The input the answer serves, which tells a stale answer left by an
    /// input that is gone from a second input's claim on the same hold.
    pub(crate) owner: RefCell<Weak<InputChrome>>,
    /// What answers the end of the hold.
    pub(crate) answer: RefCell<Option<Answer>>,
}

impl HoldSlot {
    /// Returns whether the press is held, tracking the claim.
    pub(crate) fn holds_press(&self) -> bool {
        self.claimed.with(|claimed| *claimed)
    }

    /// Drops the held press: the input shows its caret and answers presses
    /// again, and forgets the press as a click when the input heard it, so
    /// a drag that took a click's place makes no double click of the next
    /// one.
    pub(crate) fn let_go(&self) {
        let held = self.held.take();
        self.claimed.set(false);
        if held.is_some()
            && let Some(answer) = self.answer.borrow_mut().as_mut()
        {
            answer(None);
        }
    }
}

impl InputChrome {
    /// Creates the state of a widget that edits `value`, with the caret
    /// hidden until the widget takes the focus.
    ///
    /// A multi-line widget scrolls up and down and its editor keeps line
    /// breaks; a one-line widget does neither, and its editor turns every
    /// line break into a space.
    pub(crate) fn new(value: RwSignal<String>, multi_line: bool) -> InputChrome {
        let editor = if multi_line {
            Editor::new(value)
        } else {
            Editor::single_line(value)
        };
        Self::with_editor(editor, multi_line)
    }

    /// Creates the shared widget state for an existing editor.
    pub(crate) fn with_editor(editor: Editor, multi_line: bool) -> Self {
        InputChrome {
            caret_width: Cell::new(0.0),
            key_first: RefCell::new(None),
            editor,
            edits: RwSignal::new(0),
            caret: RwSignal::new(None),
            caret_on: RwSignal::new(true),
            focused: RwSignal::new(false),
            active: Cell::new(false),
            laid_out: Cell::new(None),
            boxes: Cell::new(None),
            gutter: Cell::new(Rect::default()),
            wrap: Cell::new(multi_line),
            scroll_x: Cell::new(0.0),
            scroll_y: Cell::new(0.0),
            kept: crate::restore::Kept::default(),
            align: Cell::new(TextAlign::Start),
            align_x: Cell::new(0.0),
            align_y: Cell::new(0.0),
            scrolls_vertically: multi_line,
            line_height: RwSignal::new({
                let style = TextStyle::default();
                style.size * style.line_height
            }),
            dragging: Cell::new(false),
            last_click: Cell::new(None),
            blink: RefCell::new(None),
            blink_time: RwSignal::new(None),
            blink_half: Cell::new(BLINK_PERIOD),
            blink_since: Rc::new(Cell::new(timer::now())),
            follow_caret: Cell::new(true),
            password: Cell::new(false),
            selection: RefCell::new(Vec::new()),
            hold: RwSignal::new(None),
            handles: Handles::new(),
            pastes: RefCell::default(),
            selects: Cell::new(false),
            wants_focus: RwSignal::new(false),
        }
    }

    /// Answers an edit or a caret move that no finger made, which also hides
    /// the handles.
    pub(crate) fn touched(&self) {
        self.handles.hide();
        self.moved();
    }

    /// Restarts the blink after an edit: the caret shows at once and the
    /// blink phase starts over.
    ///
    /// The edit counter rises so the next frame places the caret and
    /// repaints the widget together.
    pub(crate) fn moved(&self) {
        self.follow_caret.set(true);
        self.caret_on.set(true);
        if self.blink.borrow().is_some() {
            self.run_blink(self.blink_half.get());
        }
        self.edits.update(|edits| *edits += 1);
    }

    pub(crate) fn accessible_edit(&self, apply: impl FnOnce(&Editor) -> bool) -> bool {
        if !apply(&self.editor) {
            return false;
        }
        self.touched();
        true
    }

    /// Returns the editor for an input method to read, where one can.
    pub(crate) fn editor_state(&self) -> Option<&dyn EditorState> {
        if READ_BY_INPUT_METHODS {
            Some(&self.editor)
        } else {
            None
        }
    }

    /// Applies an input method's edit, unless a hold owns the text. What it
    /// makes out of date follows from the edit counter, like a typed key's.
    ///
    /// An edit that only marks text leaves the handles alone, and one that
    /// selects other text while the menu is open takes both along.
    pub(crate) fn apply_editor_edit(&self, edit: &EditorEdit) -> Option<Dirty> {
        if !READ_BY_INPUT_METHODS || self.holds_press() {
            return None;
        }
        let menu = self.handles.touch(self) == TextTouch::Menu;
        let before = self.editor.caret_range();
        self.editor.apply_edit(edit);
        let after = self.editor.caret_range();
        if !edit.replace.is_empty() || (after != before && (!menu || after.range().is_empty())) {
            self.touched();
            return Some(Dirty::Clean);
        }
        if after != before {
            self.handles.select(self);
        }
        self.moved();
        Some(Dirty::Clean)
    }

    /// Returns whether a hold keeps the caret hidden.
    ///
    /// Read where the caret's visibility binds, so it follows the hold's
    /// claim and the hold arriving or leaving.
    pub(crate) fn holds_press(&self) -> bool {
        self.hold
            .with(|hold| hold.as_ref().map(|hold| hold.holds_press()))
            .unwrap_or_default()
    }

    /// Starts the blink timer, when none runs yet.
    pub(crate) fn start_blink(&self) {
        if self.blink.borrow().is_none() {
            self.run_blink(self.blink_half.get());
        }
    }

    /// Runs the timer that toggles the blink phase, with `left` until the
    /// current half ends. A caret that is always visible has no timer.
    fn run_blink(&self, left: Duration) {
        let half = self.blink_half.get();
        let timer = (!half.is_zero()).then(|| {
            let now = timer::now();
            let begun = now.checked_sub(half.saturating_sub(left));
            self.blink_since.set(begun.unwrap_or(now));
            let (on, since) = (self.caret_on.clone(), Rc::clone(&self.blink_since));
            timer::every_after(left, half, move || {
                since.set(timer::now());
                on.update(|shown| *shown = !*shown);
            })
        });
        *self.blink.borrow_mut() = timer;
    }

    /// Makes each half of a blink take `half` from now on, or leaves the caret
    /// visible for zero. A blink that runs keeps the share of its half that is
    /// left.
    fn set_blink_half(&self, half: Duration) {
        let old = self.blink_half.replace(half);
        if old == half || !self.active.get() {
            return;
        }
        if half.is_zero() {
            self.stop_blink();
            self.caret_on.set(true);
            return;
        }
        let share = if old.is_zero() {
            0.0
        } else {
            let ran = timer::now().saturating_duration_since(self.blink_since.get());
            ran.div_duration_f64(old).min(1.0)
        };
        self.run_blink(half.saturating_sub(half.mul_f64(share)));
    }

    /// Follows the time a stylesheet gives a blink. Reduced motion lets it
    /// slow the blink down or stop it, and never speed it up.
    fn track_blink(&self) {
        let half = match self.blink_time.get() {
            None => BLINK_PERIOD,
            Some(time) => {
                let half = time / 2;
                if !half.is_zero() && window::reduced_motion() {
                    half.max(BLINK_PERIOD)
                } else {
                    half
                }
            }
        };
        self.set_blink_half(half);
    }

    /// Stops the blink timer.
    pub(crate) fn stop_blink(&self) {
        *self.blink.borrow_mut() = None;
    }

    /// Returns whether the caret and the selection show, tracking the
    /// widget's focus and the window's, and on every run either stops the
    /// blink or shows the caret and restarts the blink.
    ///
    /// The widget's activity binding calls this as its source, so it reruns
    /// as either focus changes, and the blink timer it starts belongs to the
    /// widget's node. A window in the background stops the blink, so it
    /// schedules no frames, and the caret shows at once when the window
    /// comes back. The window's focus moves no caret and keeps the scroll.
    ///
    /// Every rerun that ends active shows the caret and restarts the blink,
    /// even when the widget was active at the last run: a focus that leaves
    /// and comes back before a frame reruns this once, and the caret must
    /// still show at once rather than keep a hidden blink phase.
    pub(crate) fn track_active(&self) -> bool {
        let active = self.focused.get() && window::focused();
        self.active.set(active);
        self.stop_blink();
        if active {
            self.caret_on.set(true);
            self.start_blink();
            if let Some((content, _)) = self.laid_out.get() {
                self.handles.place(self, content);
            }
        } else if self.focused.read(|focused| *focused) {
            self.handles.pause();
        } else {
            self.handles.hide();
        }
        active
    }

    /// Updates the field direction and starts the new geometry at its caret.
    pub(crate) fn set_direction(&self, direction: WritingDirection) -> bool {
        if !self.editor.set_direction(direction) {
            return false;
        }
        self.scroll_x.set(0.0);
        self.follow_caret.set(true);
        self.lay_out_again();
        true
    }

    /// Updates editor metrics and caret placement before the next paint.
    pub(crate) fn set_style(&self, style: &TextStyle) {
        let height = style.size * style.line_height;
        if self.line_height.read(|old| *old) != height {
            self.line_height.set(height);
        }
        self.editor.set_style(style);
        self.place_in_frame();
    }

    /// Applies the actual content width, then positions text and caret.
    pub(crate) fn layout(&self, rect: Rect, content: Rect) {
        if rect.is_empty() {
            return;
        }
        self.boxes.set(Some((rect, content)));
        let content = self.text_box(content);
        self.laid_out.set(Some((
            content,
            Point {
                x: content.x0 - rect.x0,
                y: content.y0 - rect.y0,
            },
        )));
        self.editor.set_view_width(content.width(), self.wrap.get());
        if let Some(scroll) = self.kept.begin() {
            self.scroll_x.set(scroll.x);
            self.scroll_y.set(scroll.y);
            self.follow_caret.set(false);
        }
        self.place(content);
    }

    /// Applies the last layout again after a change of the room it leaves for
    /// the text.
    pub(crate) fn lay_out_again(&self) {
        if let Some((rect, content)) = self.boxes.get() {
            self.layout(rect, content);
        }
    }

    /// Returns the part of the content box that a gutter leaves for the text.
    pub(crate) fn text_box(&self, content: Rect) -> Rect {
        let width = self.gutter.get().width().min(content.width().max(0.0));
        if self.editor.direction() == WritingDirection::RightToLeft {
            Rect::new(content.x0, content.y0, content.x1 - width, content.y1)
        } else {
            Rect::new(content.x0 + width, content.y0, content.x1, content.y1)
        }
    }

    /// Returns the part of `inside` beyond the gutter, which text that
    /// scrolls sideways shows in.
    pub(crate) fn beside_gutter(&self, inside: Rect) -> Rect {
        let gutter = self.gutter.get();
        if gutter.width() <= 0.0 {
            inside
        } else if self.editor.direction() == WritingDirection::RightToLeft {
            let end = gutter.x0.clamp(inside.x0, inside.x1.max(inside.x0));
            Rect::new(inside.x0, inside.y0, end, inside.y1)
        } else {
            let start = gutter.x1.clamp(inside.x0, inside.x1.max(inside.x0));
            Rect::new(start, inside.y0, inside.x1, inside.y1)
        }
    }

    /// Returns where the text begins in the content box of the widget.
    pub(crate) fn text_origin(&self) -> Point {
        let beside = match (self.laid_out.get(), self.boxes.get()) {
            (Some((text, _)), Some((_, content))) => text.x0 - content.x0,
            _ => 0.0,
        };
        Point {
            x: beside + self.align_x.get() - self.scroll_x.get(),
            y: self.align_y.get() - self.scroll_y.get(),
        }
    }

    /// Runs a handler of the app with the editor, and answers what it changed
    /// as a key of the person is answered.
    pub(crate) fn lend<R>(&self, run: impl FnOnce(&Editor) -> R) -> R {
        let before = self.editor.changes();
        let result = run(&self.editor);
        if self.editor.changes() != before {
            self.touched();
        }
        result
    }

    /// Scrolls the text so the caret stays inside `content`, reports where
    /// the caret node paints.
    ///
    /// Each axis is nudged only as far as the caret needs, and never past
    /// the ends of the text. Text that fits leaves the range empty, so the
    /// scroll stays at zero. After a wheel, the scroll is only kept within
    /// the text until the caret changes again. The report is written only
    /// when it changes, so an idle field asks for no frames.
    fn place(&self, content: Rect) {
        let rtl = self.editor.direction() == WritingDirection::RightToLeft;
        let width = self.caret_width.get().min(content.width() / 2.0).max(0.0);
        self.editor.set_caret_width(width);
        let caret = self.editor.field_caret(width);
        let follow = caret.filter(|_| self.follow_caret.get());
        let (horizontal, max_scroll_y) = self.scroll_limits(content);
        let mut scroll_x = self.scroll_x.get();
        if let Some((caret, line_left, _)) = follow {
            let right = if rtl { caret.x0 } else { caret.x1 };
            if right > scroll_x + content.width() {
                scroll_x = right - content.width();
            }
            if caret.x0 < scroll_x {
                scroll_x = caret.x0;
            }
            if rtl {
                scroll_x = scroll_x.max(line_left.min(0.0));
            }
        }
        let scroll_x = scroll_x.clamp(*horizontal.start(), *horizontal.end());
        self.scroll_x.set(scroll_x);

        let mut scroll_y = self.scroll_y.get();
        if let Some((caret, _, _)) = follow {
            if caret.y1 > scroll_y + content.height() {
                scroll_y = caret.y1 - content.height();
            }
            if caret.y0 < scroll_y {
                scroll_y = caret.y0;
            }
        }
        let scroll_y = scroll_y.clamp(0.0, max_scroll_y);
        self.scroll_y.set(scroll_y);
        let align = self.align_offset(content, self.editor.scroll_size());
        self.align_x.set(align.x);
        self.align_y.set(align.y);
        self.record_origin();

        let paint = caret.filter(|(_, _, show)| *show).map(|(caret, _, _)| {
            let x = caret_left(caret.x0 - scroll_x, width, rtl);
            Rect::new(
                content.x0 + x + align.x,
                content.y0 + caret.y0 - scroll_y + align.y,
                content.x0 + x + width + align.x,
                content.y0 + caret.y1 - scroll_y + align.y,
            )
        });
        let covered = |caret: &Rect| !caret.intersect(self.gutter.get()).is_empty();
        let paint = paint.filter(|caret| !covered(caret));
        if self.caret.read(|current| *current) != paint {
            self.caret.set(paint);
        }
        self.handles.place(self, content);
    }

    /// Returns the inset of the content box from the widget's rectangle.
    pub(crate) fn inset(&self) -> Point {
        self.laid_out
            .get()
            .map(|(_, inset)| inset)
            .unwrap_or_default()
    }

    /// Returns the content box relative to the widget's rectangle.
    pub(crate) fn inside(&self) -> Rect {
        let inset = self.inset();
        let content = self
            .laid_out
            .get()
            .map_or_else(Rect::default, |(content, _)| content);
        Rect::new(
            inset.x,
            inset.y,
            inset.x + content.width(),
            inset.y + content.height(),
        )
    }

    fn record_origin(&self) {
        self.editor.draw_at(self.text_origin());
    }

    /// Returns the physical horizontal scroll range and the maximum vertical
    /// offset. Text that fits cannot scroll, and single lines never scroll up.
    fn scroll_limits(&self, content: Rect) -> (RangeInclusive<f32>, f32) {
        let layout = self.editor.scroll_size();
        let overflow = layout.width - content.width();
        let horizontal = if self.editor.direction() == WritingDirection::RightToLeft {
            -overflow.max(0.0)..=0.0
        } else {
            0.0..=(layout.width + self.editor.caret_width() - content.width()).max(0.0)
        };
        let y = if self.scrolls_vertically {
            (layout.height - content.height()).max(0.0)
        } else {
            0.0
        };
        (horizontal, y)
    }

    /// Returns the paint offset that alignment adds inside `content`.
    ///
    /// A one-line input centers its line in the box's height, and its
    /// horizontal alignment places the line along the width it has to
    /// spare. A scrolling area keeps its lines at the top, so only the
    /// horizontal alignment applies there. A layout that overflows its box
    /// on an axis contributes no offset on that axis, so the scroll stays
    /// the only offset while the text overflows.
    ///
    /// `layout` is the size of the text to place, which is the editor's or
    /// the placeholder's. A right-to-left layout already ends at the box's
    /// right edge, so its offset is negative. The offset leaves room for the
    /// caret past the end of the line.
    fn align_offset(&self, content: Rect, layout: Size) -> Point {
        let factor = match self.align.get() {
            TextAlign::Start => 0.0,
            TextAlign::Center => 0.5,
            TextAlign::End => 1.0,
        };
        let slack_x = content.width() - layout.width;
        let x = (slack_x * factor)
            .min(slack_x - self.editor.caret_width())
            .max(0.0);
        let slack_y = if self.scrolls_vertically {
            0.0
        } else {
            (content.height() - layout.height).max(0.0)
        };
        Point {
            x: if self.editor.direction() == WritingDirection::RightToLeft {
                -x
            } else {
                x
            },
            y: slack_y / 2.0,
        }
    }

    /// Projects the editor's input method anchor into paint coordinates,
    /// keeping its horizontal edges inside the content box.
    pub(crate) fn ime_area(&self) -> Option<Rect> {
        let (content, _) = self.laid_out.get()?;
        let area = self.editor.ime_area();
        let x = content.x0 - self.scroll_x.get() + self.align_x.get();
        let y = content.y0 - self.scroll_y.get() + self.align_y.get();
        let visible_x = |edge: f32| (x + edge).clamp(content.x0, content.x1.max(content.x0));
        Some(Rect::new(
            visible_x(area.x0),
            y + area.y0,
            visible_x(area.x1),
            y + area.y1,
        ))
    }

    /// Has the next frame place the caret, which is due after a change that
    /// is no edit.
    pub(crate) fn place_in_frame(&self) {
        if self.laid_out.get().is_some() {
            self.edits.update(|edits| *edits += 1);
        }
    }

    /// Places the caret against the last laid-out content box after an edit.
    /// The first layout places it if the editor has no geometry yet.
    pub(crate) fn place_before_paint(&self) {
        if let Some((content, _)) = self.laid_out.get() {
            self.place(content);
        }
    }
}

/// A widget that paints the caret of a focused editing widget.
///
/// An edit or a layout round places the caret before either node paints.
/// A blink still repaints only this node and damages its rectangle alone.
pub(crate) struct Caret {
    /// The state the editing widget placed the caret in.
    chrome: Rc<InputChrome>,
    /// Whether the caret shows at all: focused inside a focused window, and
    /// in the visible half of a blink.
    shown: bool,
}

impl Widget for Caret {
    fn uses_parent_text_color(&self) -> bool {
        true
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        if self.shown
            && let Some(rect) = self.chrome.caret.read(|rect| *rect)
        {
            let color = cx
                .style
                .paint
                .background
                .or(cx.parent_text_color)
                .map_or_else(|| cx.text().color, |color| color.resolve(cx.theme));
            out.push(PaintOp::FillRect {
                rect,
                radius: Corners::ZERO,
                brush: color.into(),
            });
        }
    }

    fn animation_duration_changed(&mut self, duration: Option<Duration>) {
        self.chrome.blink_time.set(duration);
    }

    fn layout_style_changed(&mut self, layout: &LayoutProps) {
        let pixels = |length: Length| match length {
            Length::Px(width) => Some(width),
            _ => None,
        };
        let width = pixels(layout.width).unwrap_or(1.0);
        let width = width.min(pixels(layout.max_width).unwrap_or(f32::INFINITY));
        let width = width.max(pixels(layout.min_width).unwrap_or(0.0));
        if self.chrome.caret_width.replace(width) != width {
            self.chrome.place_in_frame();
        }
    }
}

/// A change in the caret rectangle repaints the caret.
fn apply_caret_paint(_caret: &mut Caret, _paint: Option<Rect>) -> Dirty {
    Dirty::Paint
}

/// Writes whether the caret shows into the caret node.
fn apply_caret_shown(caret: &mut Caret, shown: bool) -> Dirty {
    if caret.shown == shown {
        return Dirty::Clean;
    }
    caret.shown = shown;
    Dirty::Paint
}

/// The key of the caret's placed state binding.
struct CaretPaintKey;

/// The key of the caret's blink state binding.
struct CaretShownKey;

/// The key of the binding that follows the time of a blink.
struct CaretBlinkKey;

/// Builds the caret node of one editing widget.
///
/// The node measures nothing and lies along the widget's bottom edge from its
/// left side to its right. A line has no inside, so the node stays out of
/// the hit test. It reads geometry placed by layout or edits, so moving the
/// caret by itself never runs the layout engine.
pub(crate) fn caret_node(chrome: &Rc<InputChrome>) -> Element<Caret> {
    let paint_chrome = Rc::clone(chrome);
    let shown_chrome = Rc::clone(chrome);
    let blink_chrome = Rc::clone(chrome);
    Element::new(Caret {
        chrome: Rc::clone(chrome),
        shown: false,
    })
    .style_name("text-caret")
    .absolute()
    .inset(Edges {
        left: px(0.0),
        right: px(0.0),
        bottom: px(0.0),
        ..Edges::all(Length::auto())
    })
    .bind(
        CaretPaintKey,
        move || paint_chrome.caret.get(),
        apply_caret_paint,
    )
    .bind(
        CaretShownKey,
        move || {
            shown_chrome.caret_on.get()
                && shown_chrome.focused.get()
                && window::focused()
                && !shown_chrome.holds_press()
        },
        apply_caret_shown,
    )
    .bind(
        CaretBlinkKey,
        move || blink_chrome.track_blink(),
        |_, ()| Dirty::Clean,
    )
}

/// Edits the pointer press makes: place the caret, or select a word on a
/// double click, and start a drag.
///
/// A press a hold claims goes to the holder instead: the input keeps where
/// the press began and places nothing, until the hold ends as a click and
/// [`click_at`] runs for it.
pub(crate) fn handle_press(chrome: &InputChrome, position: Point) {
    let hold = chrome.hold.read(|hold| hold.clone());
    if let Some(hold) = hold.filter(|hold| hold.holds_press()) {
        hold.held.set(Some((event_time(), position)));
        return;
    }
    if chrome.handles.take_press(position) {
        return;
    }
    click_at(chrome, position, event_time());
}

/// Places the caret at `position`, or selects a word on a second click on
/// the same spot soon after, and starts a selection drag.
///
/// `pressed_at` is when the click's press happened, which a hold keeps from
/// the press itself, so a click that waited for its hold still sits in the
/// same double-click time.
pub(crate) fn click_at(chrome: &InputChrome, position: Point, pressed_at: Instant) {
    let double_click = chrome
        .last_click
        .get()
        .is_some_and(|(last_at, last_at_point)| {
            pressed_at.duration_since(last_at) <= DOUBLE_CLICK_TIME
                && distance_squared(position, last_at_point)
                    <= DOUBLE_CLICK_DISTANCE * DOUBLE_CLICK_DISTANCE
        });
    chrome.last_click.set(Some((pressed_at, position)));
    chrome.dragging.set(true);

    let (x, y) = layout_position(chrome, position);
    if double_click {
        chrome.editor.select_word_at_point(x, y);
    } else {
        chrome.editor.move_to_point(x, y);
    }
    chrome.touched();
}

/// Extends the selection while the pointer is held down and moves.
pub(crate) fn handle_move(chrome: &InputChrome, position: Point) {
    if !chrome.dragging.get() {
        return;
    }
    // A press that turned into a drag is not the first half of a double
    // click, while the jitter of a steady click still is.
    if chrome.last_click.get().is_some_and(|(_, pressed_at)| {
        distance_squared(position, pressed_at) > DOUBLE_CLICK_DISTANCE * DOUBLE_CLICK_DISTANCE
    }) {
        chrome.last_click.set(None);
    }
    let (x, y) = layout_position(chrome, position);
    chrome.editor.extend_to_point(x, y);
    chrome.touched();
}

/// Ends the drag when the button comes up or the press is cancelled.
pub(crate) fn handle_release(chrome: &InputChrome) {
    chrome.dragging.set(false);
    chrome.handles.press.set(None);
}

/// Turns `position`, relative to the widget's rectangle, into the editor's
/// own coordinates.
pub(crate) fn layout_position(chrome: &InputChrome, position: Point) -> (f32, f32) {
    let origin = chrome.inset();
    (
        position.x - origin.x + chrome.scroll_x.get() - chrome.align_x.get(),
        position.y - origin.y + chrome.scroll_y.get() - chrome.align_y.get(),
    )
}

/// Scrolls the text by a wheel's `delta`, in logical pixels, leaving the
/// caret where it is, and returns whether the text moved.
///
/// The scroll stays within the text, and the caret scrolls out of view with
/// the text it sits in until the next caret change brings it back. A wheel
/// that cannot move the text, because it fits or already sits at its limit
/// in the wheel's direction, is not handled, so it reaches the ancestors.
pub(crate) fn handle_wheel(chrome: &InputChrome, delta: Point) -> Handled {
    let Some((content, _)) = chrome.laid_out.get() else {
        return Handled::No;
    };
    let (horizontal, max_y) = chrome.scroll_limits(content);
    let (old_x, old_y) = (chrome.scroll_x.get(), chrome.scroll_y.get());
    let step = |delta: f32| if delta.is_finite() { delta } else { 0.0 };
    let x = (old_x + step(delta.x)).clamp(*horizontal.start(), *horizontal.end());
    let y = (old_y + step(delta.y)).clamp(0.0, max_y);
    if x == old_x && y == old_y {
        return Handled::No;
    }
    chrome.follow_caret.set(false);
    chrome.scroll_x.set(x);
    chrome.scroll_y.set(y);
    chrome.record_origin();
    chrome.edits.update(|edits| *edits += 1);
    Handled::Yes
}

/// Returns how far the text can scroll from where it is, as the rectangle of
/// the steps it can take. Less than a pixel, which is left where a field as
/// high as its text is rounded, is no room.
pub(crate) fn scroll_room(chrome: &InputChrome) -> Rect {
    let Some((content, _)) = chrome.laid_out.get() else {
        return Rect::default();
    };
    let (horizontal, max_y) = chrome.scroll_limits(content);
    let (x, y) = (chrome.scroll_x.get(), chrome.scroll_y.get());
    let room = |side: f32| if side.abs() < 1.0 { 0.0 } else { side };
    Rect::new(
        room(horizontal.start() - x),
        room(-y),
        room(horizontal.end() - x),
        room(max_y - y),
    )
}

/// Records the keyboard focus moving into or out of the widget.
///
/// Gaining the focus scrolls the text back to the caret, even when the wheel
/// scrolled it away. The caret, its blink and the selection follow through
/// [`InputChrome::track_active`].
pub(crate) fn handle_focus(chrome: &InputChrome, focused: bool) {
    if focused {
        chrome.follow_caret.set(true);
    } else {
        // The platform drops its input context when the field loses the
        // focus, so the composition dies with it instead of outliving it.
        chrome.editor.end_composition();
    }
    chrome.focused.set(focused);
    chrome.edits.update(|edits| *edits += 1);
}

/// Repaints an editing widget whose caret and selection were shown or
/// hidden, for the widget's activity binding.
pub(crate) fn apply_active<W>(_widget: &mut W, _active: bool) -> Dirty {
    Dirty::Paint
}

/// Inserts the text an input method committed.
///
/// A commit can arrive with no key event, so this is the only path some
/// input methods ever take. It can also arrive while the preedit is still
/// showing, and then it takes the preedit's place. An empty commit inserts
/// nothing and only clears the preedit.
pub(crate) fn handle_commit(chrome: &InputChrome, text: &str) {
    if text.is_empty() {
        handle_preedit(chrome, text, None);
        return;
    }
    if chrome.holds_press() {
        return;
    }
    chrome.editor.commit(text);
    chrome.touched();
}

/// Shows, updates or clears the text an input method is composing.
///
/// The preedit is drawn but never written to the bound signal, so a
/// canceled composition leaves the value as it was. An empty text is the
/// cancel, and it arrives when the composition is canceled, committed by a
/// route that sent its own commit, or dropped with the focus.
pub(crate) fn handle_preedit(chrome: &InputChrome, text: &str, cursor: Option<(usize, usize)>) {
    // A hold that claims the press owns the text, so a composition update
    // waits for it to end. A clear still runs, because it only cleans up.
    if !text.is_empty() && chrome.holds_press() {
        return;
    }
    // An empty preedit with nothing being composed is the platform clearing
    // a composition that never started, as it does when the window loses
    // the focus. It changes nothing, so it must not scroll a view the wheel
    // moved back to the caret.
    if text.is_empty() && !chrome.editor.is_composing() {
        return;
    }
    chrome.editor.compose(text, cursor);
    chrome.touched();
}

/// Returns whether `modifiers` hold the platform's command key as a
/// shortcut, which excludes AltGr typing a character.
pub(crate) fn is_shortcut(modifiers: Modifiers) -> bool {
    modifiers.command() && !types_text(modifiers)
}

/// Returns whether a character key pressed with `modifiers` types its
/// character rather than running a shortcut.
///
/// Option types characters on macOS, and AltGr, which arrives as Control
/// and Alt together, types them elsewhere. Any other Control, Alt or Meta
/// combination is a shortcut and bubbles to the ancestors.
pub(crate) fn types_text(modifiers: Modifiers) -> bool {
    #[cfg(target_os = "macos")]
    {
        !modifiers.meta && !modifiers.control
    }
    #[cfg(not(target_os = "macos"))]
    {
        let alt_gr = modifiers.control && modifiers.alt;
        !modifiers.meta && (alt_gr || (!modifiers.control && !modifiers.alt))
    }
}

/// The two directions a caret can move in.
#[derive(Copy, Clone)]
pub(crate) enum Direction {
    /// Towards the start of the line.
    Left,
    /// Towards the end of the line.
    Right,
}

/// Moves or extends for one arrow key press.
pub(crate) fn apply_move(chrome: &InputChrome, extend: bool, by_word: bool, direction: Direction) {
    let editor = &chrome.editor;
    match (extend, by_word, direction) {
        (false, false, Direction::Left) => editor.move_left(),
        (false, false, Direction::Right) => editor.move_right(),
        (false, true, Direction::Left) => editor.move_word_left(),
        (false, true, Direction::Right) => editor.move_word_right(),
        (true, false, Direction::Left) => editor.extend_left(),
        (true, false, Direction::Right) => editor.extend_right(),
        (true, true, Direction::Left) => editor.extend_word_left(),
        (true, true, Direction::Right) => editor.extend_word_right(),
    }
    chrome.touched();
}

/// Applies a clipboard action to the editor, leaving failed cuts untouched.
pub(crate) fn handle_clipboard(chrome: &Rc<InputChrome>, action: ClipboardAction) -> Handled {
    if chrome.holds_press() || !chrome.focused.read(|focused| *focused) {
        return Handled::No;
    }
    match action {
        ClipboardAction::Copy => {
            if chrome.editor.selection().is_empty() {
                return Handled::No;
            }
            if let Some(text) = chrome.editor.selected_text()
                && clipboard::with(|slot| {
                    if chrome.password.get() {
                        slot.try_set_sensitive(text)
                    } else {
                        slot.try_set(text)
                    }
                }) == Some(true)
            {
                copied(true);
            }
        }
        ClipboardAction::Cut => {
            if let Some(text) = chrome.editor.selected_text()
                && clipboard::with(|slot| {
                    if chrome.password.get() {
                        slot.try_set_sensitive_for_cut(text)
                    } else {
                        slot.try_set_for_cut(text)
                    }
                }) == Some(true)
            {
                chrome.editor.delete_selection();
                chrome.touched();
            }
        }
        ClipboardAction::Paste => {
            clipboard::read(paste(chrome));
        }
    }
    Handled::Yes
}

/// Queues a paste, and returns what takes its text.
fn paste(chrome: &Rc<InputChrome>) -> impl FnOnce(Option<String>) + 'static {
    let paste = Rc::new(Waiting::default());
    chrome.pastes.borrow_mut().push_back(Rc::clone(&paste));
    let chrome = Rc::downgrade(chrome);
    move |text| {
        paste.text.replace(Some(text));
        if let Some(chrome) = chrome.upgrade() {
            put_in(&chrome);
        }
    }
}

/// Pastes what was selected last where a middle click hits the text, on a system
/// that keeps the selection.
pub(crate) fn handle_button(chrome: &Rc<InputChrome>, event: ButtonEvent) -> Handled {
    let keeps = || clipboard::with(|slot| slot.selection().is_some()) == Some(true);
    if event.button != PointerButton::Middle || chrome.holds_press() || !keeps() {
        return Handled::No;
    }
    let (x, y) = layout_position(chrome, event.position);
    chrome.editor.move_to_point(x, y);
    chrome.touched();
    chrome.wants_focus.set(true);
    clipboard::read_selection(paste(chrome));
    Handled::Yes
}

/// Puts a text that was dropped on the field where it fell, as one step for undo.
pub(crate) fn handle_drop(chrome: &InputChrome, dropped: &DroppedText, position: Point) {
    if dropped.text().is_empty() || chrome.holds_press() {
        return;
    }
    let (x, y) = layout_position(chrome, position);
    chrome.editor.move_to_point(x, y);
    chrome.editor.paste(dropped.text());
    chrome.touched();
    chrome.wants_focus.set(true);
}

/// Gives `field` the focus after a [middle click](handle_button) or a
/// [drop](handle_drop).
pub(crate) fn focus_by_click<W: Widget>(field: Element<W>, chrome: &InputChrome) -> Element<W> {
    let (wants, asked) = (chrome.wants_focus.clone(), chrome.wants_focus.clone());
    field.focus_on_request(
        move || wants.get(),
        move || {
            let stands = asked.get() && asked.written_since_focus_move();
            asked.set(false);
            stands
        },
    )
}

/// Runs `handle` for a key, and hands the selection to the system once the key
/// that changed it comes up. A key that something inside the field had, such as
/// a popup it opened, is not for the text.
pub(crate) fn follow_selection(
    chrome: &InputChrome,
    event: &KeyEvent,
    handle: fn(&InputChrome, &KeyEvent) -> Handled,
) -> Handled {
    if !chrome.focused.read(|focused| *focused) {
        return Handled::No;
    }
    let before = chrome.editor.selection();
    let handled = handle(chrome, event);
    if event.pressed {
        let changed = chrome.editor.selection() != before;
        chrome.selects.set(changed || chrome.selects.get());
    } else if chrome.selects.take() {
        offer_selection(chrome);
    }
    handled
}

/// Hands the selected text to the system for a middle click, except that of a
/// password.
pub(crate) fn offer_selection(chrome: &InputChrome) {
    if !chrome.password.get() {
        offer(|| chrome.editor.selected_text());
    }
}

/// Hands `text` to the system for a middle click, if the system keeps such a text
/// and there is one.
pub(crate) fn offer(text: impl FnOnce() -> Option<String>) {
    clipboard::with(|slot| {
        if let Some(selection) = slot.selection()
            && let Some(text) = text().filter(|text| !text.is_empty())
        {
            selection.set(text);
        }
    });
}

/// Pastes the texts that came, up to the first one that is still on its way.
fn put_in(chrome: &InputChrome) {
    loop {
        let text = {
            let mut pastes = chrome.pastes.borrow_mut();
            let Some(text) = pastes.front().and_then(|paste| paste.text.take()) else {
                return;
            };
            pastes.pop_front();
            text
        };
        if let Some(text) = text {
            chrome.editor.paste(&text);
            chrome.touched();
            copied(false);
        }
    }
}

/// Applies an outside write to the bound signal of an editing widget.
///
/// The editor compares the text first, so the write that an edit itself
/// made lands as nothing and only a real replacement moves the caret.
pub(crate) fn apply_outside_write(chrome: &InputChrome, value: &str) -> Dirty {
    if chrome.editor.has_text(value) {
        return Dirty::Clean;
    }
    chrome.editor.set_text(value);
    chrome.handles.hide();
    chrome.follow_caret.set(true);
    Dirty::Paint
}

/// Reads the bound signal for an editing widget's binding, tracking it, and
/// returns its text only when it differs from the editor's.
///
/// An edit writes the signal too, and the comparison lets that write land
/// without copying the text: only an outside write hands a copy to
/// [`apply_outside_write`].
pub(crate) fn outside_write(chrome: &InputChrome, value: &RwSignal<String>) -> Option<String> {
    value.with(|text| (!chrome.editor.has_text(text)).then(|| text.clone()))
}

/// Returns the squared distance between two points.
pub(crate) fn distance_squared(a: Point, b: Point) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    dx * dx + dy * dy
}

/// Appends the selection of the editor's text for the lines that meet
/// `visible`, in text coordinates, using the selection background at `origin`.
///
/// Only a widget that holds the focus inside a focused window shows its
/// selection, so of several fields only the one being edited shows one, and
/// none does while the window is in the background. The editor keeps the
/// selection meanwhile, and it shows again when the focus or the window
/// comes back, which repaints the widget through its activity binding.
///
/// The rectangles go through the chrome's kept buffer, so a steady paint
/// allocates nothing.
pub(crate) fn paint_selection(
    chrome: &InputChrome,
    origin: Point,
    visible: (f32, f32),
    cx: &PaintCx<'_>,
    out: &mut Vec<PaintOp>,
) {
    if !chrome.active.get() {
        return;
    }
    let mut rects = chrome.selection.borrow_mut();
    chrome.editor.selection_rects(visible, &mut rects);
    if rects.is_empty() {
        return;
    }
    let color = crate::selection::selection_color(cx);
    out.extend(rects.iter().map(|area| PaintOp::FillRect {
        rect: Rect::new(
            origin.x + area.x0,
            origin.y + area.y0,
            origin.x + area.x1,
            origin.y + area.y1,
        ),
        radius: Corners::ZERO,
        brush: color.into(),
    }));
}

/// The glyph runs of the editor's text, with what they were built from.
pub(crate) struct ParagraphCache {
    /// One entry per painted paragraph, in the order the last paint
    /// yielded them.
    paragraphs: Vec<PaintedParagraph>,
    /// The buffer the paint before last filled, which the next paint
    /// swaps in and fills again, so a steady frame allocates nothing.
    scratch: Vec<PaintedParagraph>,
    /// The highlights of the paragraph being painted.
    highlights: Vec<(Range<usize>, Color)>,
}

/// The glyph runs of one paragraph of the editor.
struct PaintedParagraph {
    /// Resolved highlight ranges relative to this paragraph's text.
    highlights: Vec<(Range<usize>, Color)>,
    /// The paragraph's place in the text, which an edit above changes without
    /// laying this paragraph out again.
    offset: Point,
    /// The editor's build count when the paragraph's layout was built,
    /// which changes when the paragraph is laid out again.
    stamp: u64,
    /// The runs with the color of their highlight, if they have one, shared by
    /// the cache entries that reuse them and by the paint operations that show
    /// them.
    runs: Rc<Vec<(Arc<GlyphRun>, Option<Color>)>>,
}

/// Appends the glyph runs of the editor's text for the paragraphs whose
/// vertical range meets `visible`, in text coordinates, rebuilding only
/// what changed.
///
/// Paragraphs entirely outside the range paint nothing and cache nothing,
/// so a tall document paints its viewport alone. A paragraph's runs are
/// reused while its layout was not built again and its paragraph-relative
/// highlight ranges and their resolved colors match. `highlight` adds these to
/// an empty buffer for each paragraph.
pub(crate) fn paint_paragraphs(
    cache: &mut Option<ParagraphCache>,
    editor: &Editor,
    origin: Point,
    color: Color,
    visible: (f32, f32),
    mut highlight: impl FnMut(&EditorParagraph<'_>, &mut Vec<(Range<usize>, Color)>),
    out: &mut Vec<PaintOp>,
) {
    let cache = cache.get_or_insert_with(|| ParagraphCache {
        paragraphs: Vec::new(),
        scratch: Vec::new(),
        highlights: Vec::new(),
    });
    std::mem::swap(&mut cache.paragraphs, &mut cache.scratch);
    cache.paragraphs.clear();
    let previous = &mut cache.scratch;
    let painted = &mut cache.paragraphs;
    let highlights = &mut cache.highlights;
    editor.visible_paragraphs(visible, |paragraph| {
        let offset = paragraph.offset();
        let stamp = paragraph.stamp();
        highlights.clear();
        highlight(&paragraph, highlights);
        let cached = previous
            .iter_mut()
            .find(|entry| entry.stamp == stamp && entry.highlights == *highlights);
        let (runs, highlights) = match cached {
            Some(entry) => (
                Rc::clone(&entry.runs),
                std::mem::take(&mut entry.highlights),
            ),
            None => (
                Rc::new(paragraph.highlighted_paint_runs(highlights)),
                highlights.clone(),
            ),
        };
        painted.push(PaintedParagraph {
            highlights,
            offset,
            stamp,
            runs,
        });
    });
    for paragraph in &cache.paragraphs {
        let origin = Point {
            x: origin.x + paragraph.offset.x,
            y: origin.y + paragraph.offset.y,
        };
        out.extend(paragraph.runs.iter().map(|(run, own)| PaintOp::Glyphs {
            origin,
            brush: own.unwrap_or(color).into(),
            run: Arc::clone(run),
        }));
    }
}

/// The text a field shows while it holds none.
pub(crate) struct Placeholder {
    /// The text itself.
    text: String,
    /// The layout of the text, or `None` before it is needed and after
    /// every change that invalidates it.
    layout: Option<TextLayout>,
    /// The glyph runs, shared by the paint operations that show them, with the
    /// width that their lines are aligned in.
    runs: Option<(Option<f32>, Vec<Arc<GlyphRun>>)>,
}

impl Placeholder {
    /// Creates an empty placeholder.
    pub(crate) fn new() -> Placeholder {
        Placeholder {
            text: String::new(),
            layout: None,
            runs: None,
        }
    }

    /// Returns the text shown while the field is empty.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Replaces the text and drops what was built from the old one.
    pub(crate) fn set_text(&mut self, text: String) {
        if self.text == text {
            return;
        }
        self.text = text;
        self.layout = None;
        self.runs = None;
    }

    /// Whether a search looks for a font that the text lacks.
    pub(crate) fn waits(&self) -> bool {
        self.layout.as_ref().is_some_and(|layout| layout.waits)
    }

    /// Drops everything that depends on the text style.
    pub(crate) fn invalidate_style(&mut self) {
        self.layout = None;
        self.runs = None;
    }

    /// Appends the placeholder's glyph runs, laid out once. The field's
    /// alignment applies to the placeholder's own size.
    pub(crate) fn paint(
        &mut self,
        style: &TextStyle,
        chrome: &InputChrome,
        cx: &PaintCx<'_>,
        out: &mut Vec<PaintOp>,
    ) {
        let content = chrome.text_box(cx.content);
        let direction = chrome.editor.direction();
        let color = cx
            .part(Part::Placeholder)
            .text
            .color
            .map_or(cx.text().color, |value| value.resolve(cx.theme));
        let alignment =
            (direction == WritingDirection::RightToLeft).then_some(content.width().max(0.0));
        let layout = self
            .layout
            .get_or_insert_with(|| TextLayout::new_directed(&self.text, style, None, direction));
        self.runs.take_if(|(aligned, _)| *aligned != alignment);
        if self.runs.is_none()
            && let Some(width) = alignment
        {
            break_rtl(&mut layout.layout, None, width);
        }
        let align = chrome.align_offset(content, layout.size());
        let origin = Point {
            x: content.x0 - chrome.scroll_x.get() + align.x,
            y: content.y0 - chrome.scroll_y.get() + align.y,
        };
        let (_, runs) = self.runs.get_or_insert_with(|| {
            let runs = layout.paint_runs().into_iter().map(Arc::new);
            (alignment, runs.collect())
        });
        out.extend(runs.iter().map(|run| PaintOp::Glyphs {
            origin,
            brush: color.into(),
            run: Arc::clone(run),
        }));
    }
}
