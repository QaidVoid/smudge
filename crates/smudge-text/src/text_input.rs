//! The text input: one line of editable text bound to a signal.
//!
//! A [`TextInput`] drives an [`Editor`](crate::Editor), paints the selection, the text and
//! a placeholder, and keeps a caret node that blinks on its own. The caret
//! is a separate node so that a blink, which changes two pixels' worth of
//! caret, damages the caret's rectangle alone instead of the whole input.
//!
//! Create one with [`text_input`] and shape it with the [`TextInputExt`]
//! builder methods. Editing is by grapheme, and with control or alt by word;
//! a mouse press places the caret, a drag selects and a double click selects
//! a word. Every edit writes the bound signal, and an outside write to the
//! signal replaces the text and moves the caret to its end. The input holds
//! one line: a line break in an outside write, a paste or an input method's
//! commit becomes a space, and the signal is written with the line the
//! input kept. Undo and redo
//! walk back and forth through the edits, a typed word at a time. While an
//! input method composes, the preedit is drawn underlined and reaches the
//! value only when it is committed, and the platform's command modifier
//! with C, X and V copies, cuts and pastes.
//!
//! For text that spans several lines, use [`TextArea`](crate::TextArea)
//! instead.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use smudge_core::editor::{EditorEdit, EditorState};
use smudge_core::element::{Element, Value};
use smudge_core::geometry::{Corners, Point, Rect, Size};
use smudge_core::input::{Handled, ImePurpose, Key, KeyEvent, TextTouch};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::{Role, Semantics, TextSelection};
use smudge_core::style::{ComputedText, WritingDirection, px};
use smudge_core::tree::Dirty;
use smudge_core::widget::{AvailableSpace, MeasureInput, PaintCx, Panel, Widget, panel};
use smudge_core::window::Cursor;

use crate::chrome::{
    Direction, HoldSlot, InputChrome, KeyFirst, ParagraphCache, Placeholder, apply_active,
    apply_move, apply_outside_write, caret_node, click_at, focus_by_click, follow_selection,
    handle_clipboard, handle_commit, handle_focus, handle_move, handle_preedit, handle_press,
    is_shortcut, outside_write, paint_paragraphs, paint_selection, types_text,
};
use crate::handles::{by_touch, handle_cancel, handle_lift};
use crate::input::{CaretRange, Editor};
use crate::style::TextStyle;
use crate::system::TextSystem;

/// One line of editable text.
///
/// Build one with [`text_input`]. The input keeps the editor and the glyph
/// runs of its current text, and rebuilds the runs only when the editor laid
/// its text out again, the node moved or the resolved text color changed.
pub struct TextInput {
    /// The state shared with the handlers and the caret node.
    chrome: Rc<InputChrome>,
    /// The text shown while the editor is empty.
    placeholder: RefCell<Placeholder>,
    /// The font and color computed for the input.
    style: TextStyle,
    /// The glyph runs of the editor's text, with everything they were built
    /// from.
    runs: RefCell<Option<ParagraphCache>>,
    /// The font generation the shaped text was laid out under.
    font_generation: u64,
    /// What the text is for, while the field shows it.
    purpose: ImePurpose,
    /// Whether [`TextInputExt::password`] made this a password field, which
    /// nothing but another field undoes.
    is_password: bool,
    /// Whether a touch selects the whole text, whatever its purpose.
    whole: bool,
    /// Shows an outside write with the caret where it was, if it can.
    rewrite: Option<fn(&Editor, &str) -> bool>,
}

impl TextInput {
    fn invalidate_layout(&mut self) {
        self.chrome.set_style(&self.style);
        self.placeholder.get_mut().invalidate_style();
        *self.runs.get_mut() = None;
    }

    /// Creates an input with an empty placeholder and the default style
    /// until its computed text arrives at mount.
    fn new(chrome: Rc<InputChrome>) -> TextInput {
        TextInput {
            chrome,
            placeholder: RefCell::new(Placeholder::new()),
            style: TextStyle::default(),
            runs: RefCell::new(None),
            font_generation: 0,
            purpose: ImePurpose::Normal,
            is_password: false,
            whole: false,
            rewrite: None,
        }
    }

    /// Lets a touch select the whole text of a field that holds one value.
    fn follow_purpose(&self) {
        let one = matches!(
            self.purpose,
            ImePurpose::Number | ImePurpose::Email | ImePurpose::Phone | ImePurpose::Url
        );
        self.chrome.handles.whole.set(self.whole || one);
    }

    /// Returns the role the field reports: a password field's while it
    /// masks its text.
    fn role_now(&self) -> Role {
        if self.chrome.editor.is_masked() {
            Role::PasswordInput
        } else {
            Role::TextInput
        }
    }
}

impl Widget for TextInput {
    fn text_changed(&mut self, text: &ComputedText) -> Dirty {
        if self.chrome.align.replace(text.align) != text.align {
            self.chrome.place_in_frame();
        }
        if !self.style.update(text) {
            return Dirty::Paint;
        }
        self.invalidate_layout();
        Dirty::Layout
    }

    fn laid_out(&mut self, rect: Rect, content: Rect) {
        self.chrome.layout(rect, content);
    }

    fn switched_off(&mut self) {
        self.chrome.pastes.borrow_mut().clear();
    }

    fn writing_direction_changed(&mut self, direction: WritingDirection) {
        if self.chrome.set_direction(direction) {
            self.placeholder.get_mut().invalidate_style();
        }
    }

    /// Reports the field's placeholder as the accessible name and its text
    /// as the accessible value, or, while it masks its text, the bullets as
    /// the value and the role of a password field.
    ///
    /// An input with no placeholder reports no name, which leaves the
    /// announcement to the field's surroundings.
    ///
    /// It also reports its text line by line as it shows it, with the caret
    /// and the selection in it, so a reader can follow the caret. While an
    /// input method composes, the lines hold the preedit the field shows, and
    /// the value holds the committed text alone, which is what the field
    /// holds once the composition is cancelled.
    fn semantics(&self) -> Option<Semantics> {
        let label = (!self.placeholder.borrow().text().is_empty())
            .then(|| self.placeholder.borrow().text().into());
        let scroll = Point {
            x: -self.chrome.scroll_x.get() + self.chrome.align_x.get(),
            y: -self.chrome.scroll_y.get() + self.chrome.align_y.get(),
        };
        let (text_runs, selection) = self.chrome.editor.accessible_text(scroll);
        Some(Semantics {
            placeholder: label.clone(),
            label,
            value: Some(self.chrome.editor.shown_text()),
            text_runs,
            text_selection: Some(selection),
            ..Semantics::new(self.role_now())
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
        Some(self.role_now())
    }

    /// Asks the input method for no suggestions and no learning while the
    /// field masks its text.
    fn ime_purpose(&self) -> ImePurpose {
        if self.chrome.editor.is_masked() {
            ImePurpose::Password
        } else {
            self.purpose
        }
    }

    /// Returns the size of one line of text.
    ///
    /// Offered space is filled on the x axis, which is what an input field
    /// conventionally does, and the intrinsic width is zero, so a field that
    /// is not stretched by its parent needs a width or a grow factor. The
    /// height is one line of the input's style. Neither depends on the text,
    /// so an edit repaints the input without laying it out again.
    ///
    /// That height also rides on a strut child of one line's height that
    /// the constructor adds, because the layout engine measures childless
    /// nodes only and the input always carries its caret child.
    fn measure(&mut self, input: MeasureInput) -> Option<Size> {
        let width = match input.available_width {
            AvailableSpace::Definite(width) => width.max(0.0),
            AvailableSpace::MinContent | AvailableSpace::MaxContent => 0.0,
        };
        Some(Size {
            width,
            height: self.style.size * self.style.line_height,
        })
    }

    /// Paints the field's background and border, the way a panel does.
    ///
    /// The text and the selection paint in [`Widget::paint_inside`], clipped
    /// to the border, so scrolled or overflowing text never covers it.
    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }

    /// Appends the selection, the underline under a composing preedit, the
    /// text or the placeholder, in that order.
    ///
    /// The caret is a child node of the input, so the display list keeps it
    /// after these ops. Layout and edits have already placed the caret and
    /// resolved the scrolling offset for this paint.
    ///
    /// # Panics
    ///
    /// Panics under the conditions of [`TextSystem::with`](crate::TextSystem::with),
    /// or when the glyph run cache is already borrowed on this thread,
    /// which the paint pass cannot do.
    fn paint_inside(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        let color = cx.text().color;
        let scroll_x = self.chrome.scroll_x.get();
        let scroll_y = self.chrome.scroll_y.get();
        let text_origin = Point {
            x: cx.content.x0 - scroll_x + self.chrome.align_x.get(),
            y: cx.content.y0 - scroll_y + self.chrome.align_y.get(),
        };

        paint_selection(
            &self.chrome,
            text_origin,
            (f32::NEG_INFINITY, f32::INFINITY),
            cx,
            out,
        );

        // The composing text is underlined so the user can tell it apart
        // from text that is in the field for good.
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
            paint_paragraphs(
                &mut self.runs.borrow_mut(),
                &self.chrome.editor,
                text_origin,
                color,
                (f32::NEG_INFINITY, f32::INFINITY),
                |_, _| {},
                out,
            );
        }
    }

    /// Reports the area the input method anchors to while the input holds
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

/// Creates an input that edits `value`.
///
/// The input writes every edit to `value`, and a write to `value` from
/// outside replaces the text and moves the caret to the end, so the two
/// always agree:
///
/// ```
/// use smudge_core::reactive::{RwSignal, prelude::*};
/// use smudge_text::text_input;
///
/// let name = RwSignal::new(String::from("Ada"));
/// let field = text_input(name.clone());
///
/// // An outside write replaces the text.
/// name.set(String::from("Grace"));
/// ```
///
/// The input is one line tall by its content and fills the width it is
/// offered, so give it a height through the style builders when the layout
/// needs one.
///
/// Only the field that holds the focus shows its selection. A field that
/// loses the focus keeps the selection and shows it again when the focus
/// returns. While the window is in the background, the focused field keeps
/// the focus but hides its caret and its selection and stops blinking, and
/// both show again when the window comes back.
///
/// The style name is `text-input`. The field paints `::selection` and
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
pub fn text_input(value: RwSignal<String>) -> Element<TextInput> {
    let chrome = Rc::new(InputChrome::new(value.clone(), false));

    let key_chrome = Rc::clone(&chrome);
    let clipboard_chrome = Rc::clone(&chrome);
    let press_chrome = Rc::clone(&chrome);
    let move_chrome = Rc::clone(&chrome);
    let up_chrome = Rc::clone(&chrome);
    let cancel_chrome = Rc::clone(&chrome);
    let focus_chrome = Rc::clone(&chrome);
    let active_chrome = Rc::clone(&chrome);
    let commit_chrome = Rc::clone(&chrome);
    let preedit_chrome = Rc::clone(&chrome);
    let edits_chrome = Rc::clone(&chrome);
    let caret_chrome = Rc::clone(&chrome);
    let value_chrome = Rc::clone(&chrome);
    let place_value = value.clone();
    let line_height = chrome.line_height.clone();

    let field = Element::new(TextInput::new(Rc::clone(&chrome)))
        .style_name("text-input")
        .default_stylesheet(crate::default_stylesheet())
        .clip(true)
        .cursor(Cursor::Text)
        .bind(
            FontGenerationKey,
            TextSystem::font_generation,
            apply_font_generation,
        )
        .bind(
            ValueKey,
            move || outside_write(&value_chrome, &value),
            apply_value,
        )
        .bind_late(
            PlaceKey,
            move || {
                place_value.with(|_| ());
                edits_chrome.edits.get();
            },
            |input: &mut TextInput, ()| {
                input.chrome.place_before_paint();
                Dirty::Paint
            },
        )
        .bind(
            ActiveKey,
            move || active_chrome.track_active(),
            apply_active,
        )
        .on_key(move |event| follow_selection(&key_chrome, event, handle_key))
        .on_clipboard(move |action| handle_clipboard(&clipboard_chrome, action))
        .on_pointer_down(move |position| handle_press(&press_chrome, position))
        .keep_pointer_drag()
        .on_pointer_move(move |position| handle_move(&move_chrome, position))
        .on_pointer_up(move |_| handle_lift(&up_chrome))
        .on_pointer_cancel(move || handle_cancel(&cancel_chrome))
        .on_focus(move |focused| handle_focus(&focus_chrome, focused))
        .on_ime_commit(move |text| handle_commit(&commit_chrome, text))
        .on_ime_preedit(move |text, cursor| handle_preedit(&preedit_chrome, text, cursor))
        // An empty strut one line tall holds the content box's height, so a
        // padded or bordered field grows around its line rather than over
        // it.
        .child(
            panel()
                .width(px(0.0))
                .height(move || px(line_height.get()))
                .shrink(0.0),
        )
        .child(caret_node(&caret_chrome));
    by_touch(focus_by_click(field, &chrome), &chrome)
}

/// Builder methods on a [`text_input`] element.
///
/// Import the trait to use them:
///
/// ```
/// use smudge_text::TextInputExt;
/// use smudge_text::text_input;
/// use smudge_core::reactive::RwSignal;
///
/// let field = text_input(RwSignal::new(String::new())).placeholder("Name");
/// ```
pub trait TextInputExt: Sized {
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
    /// Send on pressed Enter without Shift. Returning [`Handled::No`] for
    /// Shift+Enter preserves normal single-line handling: it bubbles rather
    /// than inserting a line break. Use [`text_area`](crate::text_area) with
    /// the same recipe when Shift+Enter should break the line:
    ///
    /// ```
    /// use smudge_core::input::{Handled, Key};
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_text::{TextInputExt, text_input};
    ///
    /// let draft = RwSignal::new(String::new());
    /// let submitted = RwSignal::new(String::new());
    /// let current = draft.clone();
    /// let field = text_input(draft).on_key_first(move |event| {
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
    /// use smudge_text::{TextInputExt, text_input};
    ///
    /// // Escape empties the field, which undo takes back.
    /// let field = text_input(RwSignal::new(String::new())).on_editor_key(|editor, event| {
    ///     if event.pressed && event.key == Key::Escape && !editor.is_empty() {
    ///         editor.select_all();
    ///         editor.insert("");
    ///         return Handled::Yes;
    ///     }
    ///     Handled::No
    /// });
    /// ```
    fn on_editor_key(self, handler: impl FnMut(&Editor, &KeyEvent) -> Handled + 'static) -> Self;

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
    /// use smudge_text::TextInputExt;
    /// use smudge_text::text_input;
    ///
    /// let field = text_input(RwSignal::new(String::new())).max_length(30);
    /// ```
    fn max_length(self, characters: impl Into<Value<usize>>) -> Self;

    /// Sets the text shown while the input is empty.
    ///
    /// The `::placeholder` part sets its color, which defaults to the
    /// theme's muted text color.
    fn placeholder(self, text: impl Into<Value<String>>) -> Self;

    /// Masks the field while `masked` reads `true`, showing one bullet per
    /// character typed in place of the text, as a password field does.
    ///
    /// The bound signal holds the text, and nothing else sees it: the drawn
    /// text, an input method's composing text included, shows bullets, a
    /// screen reader hears a password field and the bullets, and a copy or
    /// a cut does nothing. A paste and undo still work. A word step goes to
    /// the start or the end, word deletion takes everything before or after
    /// the caret, a double click selects the whole text, and a backspace
    /// takes a whole character, accent and all. On Wayland the input method
    /// is told the text is a password, so it suggests and learns nothing.
    /// On Windows and X11 the field turns the input method off and takes
    /// plain keys, as native password fields do. On macOS it stays on, and
    /// one there may show what it composes in a window of its own. Bind
    /// it to a "show password" toggle to show the text again, which keeps
    /// the caret and the selection where they were. The field stays a password
    /// field then, so a copy or a cut of the shown text is
    /// [marked as a secret](smudge_core::clipboard::Clipboard::try_set_sensitive).
    ///
    /// ```
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_text::{TextInputExt, text_input};
    ///
    /// let shown = RwSignal::new(false);
    /// let password = text_input(RwSignal::new(String::new()))
    ///     .password(move || !shown.get())
    ///     .placeholder("Password");
    /// ```
    fn password(self, masked: impl Into<Value<bool>>) -> Self;

    /// Keeps the field's text from the input method when `sensitive`, for a
    /// text that is no password but nobody else's business, such as a card
    /// number.
    ///
    /// The input method still learns how long the text is and where the
    /// caret is, and edits it by position. The field shows its text as
    /// usual. A field with [`TextInputExt::password`] is always sensitive,
    /// also while it shows the password. One with
    /// [`purpose(ImePurpose::Password)`](TextInputExt::purpose) is sensitive
    /// until a later `sensitive(false)`.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_text::{TextInputExt, text_input};
    ///
    /// let card = text_input(RwSignal::new(String::new())).sensitive(true);
    /// ```
    fn sensitive(self, sensitive: bool) -> Self;

    /// Says what the text is for, so an on-screen keyboard shows the keys that
    /// suit it, such as digits for a number.
    ///
    /// The field checks nothing and still takes any text, also from this
    /// keyboard, so check the value where you use it.
    ///
    /// [`ImePurpose::Password`] also makes the text a secret, whether or not
    /// the field masks it, as a password field that shows its password is one.
    /// The input method cannot read it, a copy is marked as sensitive on the
    /// clipboard, Android's menu and keyboard do not copy or cut it, and a
    /// restore key does not save it. Call
    /// [`sensitive(false)`](TextInputExt::sensitive) after `purpose` for a text
    /// that is no secret. The other purposes change the keyboard only.
    ///
    /// While [`TextInputExt::password`] masks the text, the keyboard is the one
    /// for passwords. [`ImePurpose`] says which platforms follow it.
    ///
    /// ```
    /// use smudge_core::input::ImePurpose;
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_text::{TextInputExt, text_input};
    ///
    /// let address = text_input(RwSignal::new(String::new())).purpose(ImePurpose::Email);
    /// ```
    fn purpose(self, purpose: ImePurpose) -> Self;

    /// Keeps the text, the selection and the scrolling of the field under `key`
    /// when the system ends the app in the background, as Android does to
    /// apps that nobody sees. They are there again when the person comes
    /// back, before the first frame, and the text is in the bound signal.
    ///
    /// A key names the thing that is edited and not the field, so use
    /// `format!("note-{id}")` for a note, or the text of one note opens in
    /// another. Of two elements in a window with the same key, only the first
    /// is kept. A field that keeps its text secret keeps nothing, also while a
    /// password shows.
    ///
    /// Elsewhere than on Android this does nothing.
    ///
    /// ```
    /// use smudge_core::reactive::{RwSignal, prelude::*};
    /// use smudge_text::{TextInputExt, text_input};
    ///
    /// let id = 7;
    /// let name = text_input(RwSignal::new(String::new())).restore_key(format!("name-{id}"));
    /// ```
    fn restore_key(self, key: impl Into<String>) -> Self;

    /// Hands the input's presses to `hold` while it is claimed.
    ///
    /// A claimed press neither moves the caret nor starts a selection, and
    /// the caret hides until the hold ends. The widget that claimed it ends
    /// it with [`PressHold::click`] to place the caret where the press
    /// began, or with [`PressHold::release`] to leave the caret where it
    /// was, as a number field that drags its value does. One hold serves
    /// one input.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_text::{PressHold, TextInputExt, text_input};
    ///
    /// let hold = PressHold::new();
    /// let field = text_input(RwSignal::new(String::new())).press_hold(hold);
    /// ```
    fn press_hold(self, hold: PressHold) -> Self;
}

/// The key of the field's first key handler.
struct KeyFirstKey;

/// The key of the input's value binding.
struct ValueKey;

/// The key of the binding that places the caret after an edit.
struct PlaceKey;

/// The key of the input's binding that shows and hides its caret and selection.
struct ActiveKey;

/// The key of the input's binding for its longest text.
struct MaxLengthKey;

/// The key of the input's placeholder binding.
struct PlaceholderKey;

impl TextInputExt for Element<TextInput> {
    fn on_key_first(self, handler: impl FnMut(&KeyEvent) -> Handled + 'static) -> Self {
        let mut handler = smudge_core::hot::wrap1_ref_mut(handler);
        let handler: KeyFirst = Box::new(move |_, event| handler(event));
        self.bind(KeyFirstKey, Value::Static(handler), |field, handler| {
            *field.chrome.key_first.borrow_mut() = Some(handler);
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
        self.bind(MaxLengthKey, characters, |input, characters| {
            input.chrome.editor.set_max_length(characters);
            Dirty::Clean
        })
    }

    fn placeholder(self, text: impl Into<Value<String>>) -> Self {
        self.bind(PlaceholderKey, text, set_placeholder)
    }

    fn password(self, masked: impl Into<Value<bool>>) -> Self {
        self.bind(PasswordKey, masked, set_masked).bind(
            PasswordFieldKey,
            Value::Static(()),
            |input, ()| {
                input.is_password = true;
                input.chrome.editor.set_sensitive(true);
                Dirty::Clean
            },
        )
    }

    fn sensitive(self, sensitive: bool) -> Self {
        self.bind(
            SensitiveKey,
            Value::Static(sensitive),
            |input, sensitive| {
                if sensitive {
                    input.chrome.editor.set_sensitive(true);
                } else if !input.is_password {
                    input.chrome.editor.set_sensitive(false);
                    input.chrome.password.set(false);
                }
                Dirty::Clean
            },
        )
    }

    fn purpose(self, purpose: ImePurpose) -> Self {
        self.bind(PurposeKey, Value::Static(purpose), |input, purpose| {
            input.purpose = purpose;
            if purpose == ImePurpose::Password {
                input.chrome.editor.set_sensitive(true);
                input.chrome.password.set(true);
            }
            input.follow_purpose();
            Dirty::Clean
        })
    }

    fn restore_key(self, key: impl Into<String>) -> Self {
        self.bind(RestoreKey, Value::Static(key.into()), |input, key| {
            crate::restore::keep(&input.chrome, key);
            Dirty::Clean
        })
    }

    fn press_hold(self, hold: PressHold) -> Self {
        self.bind(HoldKey, Value::Static(hold), set_hold)
    }
}

/// Lets a long press or a double tap in `input` select all of its text, as a
/// field that holds one value does.
#[doc(hidden)]
pub fn select_all_by_touch(input: Element<TextInput>) -> Element<TextInput> {
    input.bind(WholeKey, Value::Static(true), |input, whole| {
        input.whole = whole;
        input.follow_purpose();
        Dirty::Clean
    })
}

/// Keeps the caret and the selection of `input` at the same digits when an
/// outside write has as many of them, as one does that only parts a number in
/// another way.
#[doc(hidden)]
// Inline, so that only a program that calls it has code for it.
#[inline]
pub fn rewrite_by_digits(input: Element<TextInput>) -> Element<TextInput> {
    input.bind(RewriteKey, Value::Static(()), |input, ()| {
        input.rewrite = Some(rewrite_digits);
        Dirty::Clean
    })
}

/// The key of [`rewrite_by_digits`].
struct RewriteKey;

/// Shows `new` for [`rewrite_by_digits`] with the caret at the same digit, or
/// returns `false` and does nothing if the number of digits changes.
#[inline]
fn rewrite_digits(editor: &Editor, new: &str) -> bool {
    let (old, range) = (editor.raw_text(), editor.caret_range());
    let count = |text: &str| text.chars().filter(|letter| letter.is_numeric()).count();
    if count(&old) != count(new) {
        return false;
    }
    editor.set_text(new);
    let place = |offset: usize| {
        let before = &old[..offset];
        let at = match count(before) {
            _ if offset == old.len() => return new.len(),
            0 => 0,
            digits => {
                let mut places = new.char_indices().filter(|(_, letter)| letter.is_numeric());
                places
                    .nth(digits - 1)
                    .map_or(0, |(at, letter)| at + letter.len_utf8())
            }
        };
        let mark = |letter: &char| !letter.is_numeric();
        let after_mark = before.chars().next_back().filter(mark);
        let next = after_mark.and(new[at..].chars().next().filter(mark));
        at + next.map_or(0, char::len_utf8)
    };
    let (anchor, caret) = (place(range.anchor), place(range.caret));
    editor.set_caret_range(CaretRange::new(anchor, caret));
    true
}

/// The key of [`select_all_by_touch`].
struct WholeKey;

/// The key under which the input is kept.
struct RestoreKey;

/// The key of the input's mask binding.
struct PasswordKey;

/// The key of the binding that marks a password field as sensitive.
struct PasswordFieldKey;

/// The key of the input's sensitivity binding.
struct SensitiveKey;

/// The key of the input's purpose binding.
struct PurposeKey;

/// The key of the input's press hold binding.
struct HoldKey;

/// Hands the input's presses to `hold`.
fn set_hold(input: &mut TextInput, hold: PressHold) -> Dirty {
    let chrome = Rc::downgrade(&input.chrome);
    debug_assert!(
        hold.slot
            .owner
            .borrow()
            .upgrade()
            .is_none_or(|live| Rc::ptr_eq(&live, &input.chrome)),
        "one hold serves one input"
    );
    *hold.slot.owner.borrow_mut() = chrome.clone();
    *hold.slot.answer.borrow_mut() = Some(Box::new(move |held| {
        let Some(chrome) = chrome.upgrade() else {
            return;
        };
        match held {
            Some((pressed_at, at)) => {
                click_at(&chrome, at, pressed_at);
                // The hold ended with the button up, so the click it
                // placed starts no selection drag of its own.
                chrome.dragging.set(false);
            }
            None => {
                chrome.last_click.take();
            }
        }
    }));
    input.chrome.hold.set(Some(hold.slot));
    Dirty::Clean
}

/// A press an input holds back while another widget decides what the press
/// became.
///
/// A widget that answers presses before the input edits them claims the
/// hold when the press begins and ends it when the press does.
/// [`PressHold::click`] ends it as a click: the input places its caret
/// where the press began, as it would have for a press it answered itself.
/// [`PressHold::release`] ends it as a drag: the input keeps its caret
/// where it was. While a hold is claimed, the input hides its caret and
/// answers no press of its own.
///
/// One hold serves one input, which
/// [`TextInputExt::press_hold`](TextInputExt::press_hold) hands it to.
#[derive(Clone)]
pub struct PressHold {
    /// The state the input and the holder share.
    slot: Rc<HoldSlot>,
}

impl PressHold {
    /// Creates a hold no input knows yet.
    pub fn new() -> PressHold {
        PressHold {
            slot: Rc::new(HoldSlot {
                claimed: RwSignal::new(false),
                held: Cell::new(None),
                owner: RefCell::new(Weak::new()),
                answer: RefCell::new(None),
            }),
        }
    }

    /// Returns whether the hold is claimed, so an input is holding its
    /// caret and its click back.
    pub fn is_claimed(&self) -> bool {
        self.slot.holds_press()
    }

    /// Claims the press: the input hides its caret and holds its click
    /// back until the hold ends.
    pub fn claim(&self) {
        self.slot.claimed.set(true);
    }

    /// Ends the hold as a click: the input places its caret where the
    /// press began, or, when the input never heard the press and kept no
    /// point, forgets the press as a click, so a drag that took its place
    /// makes no double click of the next one. A hold nothing claimed does
    /// nothing.
    pub fn click(&self) {
        if !self.is_claimed() {
            return;
        }
        let held = self.slot.held.take();
        self.slot.claimed.set(false);
        if let Some(answer) = self.slot.answer.borrow_mut().as_mut() {
            answer(held);
        }
    }

    /// Ends the hold as a drag: the input keeps its caret where it was.
    pub fn release(&self) {
        self.slot.let_go();
    }
}

impl Default for PressHold {
    fn default() -> PressHold {
        PressHold::new()
    }
}

/// Masks the input's text or shows it again.
fn set_masked(input: &mut TextInput, masked: bool) -> Dirty {
    input.chrome.password.set(true);
    if input.chrome.editor.is_masked() == masked {
        return Dirty::Clean;
    }
    input.chrome.editor.set_masked(masked);
    *input.runs.borrow_mut() = None;
    Dirty::Layout
}

/// Applies an outside write to the bound signal, which arrives as `None`
/// when the write was the editor's own.
fn apply_value(input: &mut TextInput, value: Option<String>) -> Dirty {
    match value {
        Some(value) => match input.rewrite {
            Some(rewrite) if rewrite(&input.chrome.editor, &value) => {
                input.chrome.follow_caret.set(true);
                Dirty::Paint
            }
            _ => apply_outside_write(&input.chrome, &value),
        },
        None => Dirty::Clean,
    }
}

/// Writes the placeholder into the input.
fn set_placeholder(input: &mut TextInput, text: String) -> Dirty {
    let mut placeholder = input.placeholder.borrow_mut();
    if placeholder.text() == text {
        return Dirty::Clean;
    }
    placeholder.set_text(text);
    Dirty::Paint
}

/// Edits the keyboard makes while the input holds the focus.
///
/// Printable text inserts; Backspace and Delete remove by grapheme, or by
/// word with control or alt held; Left and Right move by grapheme, or by
/// word; Home and End jump to the ends; Shift extends instead of moving; and
/// the platform's command modifier with A selects everything, with Z undoes,
/// with Shift and Z redoes, as Control and Y also does off macOS, and with
/// C, X and V copies, cuts and pastes. Keys the input does not take, among
/// them Enter and Tab, bubble to the ancestors.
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
        Key::Home => {
            if modifiers.shift {
                chrome.editor.extend_to_start();
            } else {
                chrome.editor.move_to_start();
            }
            chrome.touched();
            Handled::Yes
        }
        Key::End => {
            if modifiers.shift {
                chrome.editor.extend_to_end();
            } else {
                chrome.editor.move_to_end();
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
fn apply_font_generation(input: &mut TextInput, generation: u64) -> Dirty {
    if input.font_generation == generation {
        return Dirty::Clean;
    }
    let since = std::mem::replace(&mut input.font_generation, generation);
    if !TextSystem::changed_for_all(since)
        && !(input.chrome.editor.waits() || input.placeholder.borrow().waits())
    {
        return Dirty::Clean;
    }
    input.invalidate_layout();
    Dirty::Layout
}

#[cfg(test)]
#[path = "text_input_tests.rs"]
mod tests;
