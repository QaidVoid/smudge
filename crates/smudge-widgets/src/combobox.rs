//! The combobox, a text field that filters the list it picks from, and the
//! autocomplete field, which takes any text and suggests some.

use std::cell::RefCell;
use std::rc::Rc;

use smudge_core::element::{Element, Placement, Value};
use smudge_core::input::{Handled, Key, KeyEvent};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::semantics::{Role, TextOffset, TextSelection};
use smudge_core::style::{EdgeValues, Length, WritingDirection, px};
use smudge_core::tree::Dirty;
use smudge_core::widget::{PaintCx, Panel, Widget};
use smudge_core::widget_text::WidgetText;
use smudge_core::window::Cursor;
use smudge_text::{TextInput, TextInputExt, text_input};

use crate::choices::{Choice, Choices, Id, Picked, Row, first, rank};
use crate::fuzzy;
use crate::marks::{Shape, mark};
use crate::virtual_list_keyed::ViewMemo;

/// What [`ComboboxExt::empty_text`] sets.
#[derive(Clone)]
struct EmptyText(Rc<Value<String>>);

/// Returns what a combobox shows and says when nothing matches, as a tracked
/// read of what the app set.
fn empty_text(set: Option<&EmptyText>) -> String {
    match set.map(|text| &*text.0) {
        None => WidgetText::NO_MATCHES.get(),
        Some(Value::Static(text)) => text.clone(),
        Some(Value::Dynamic(read)) => read(),
    }
}

/// The height a row counts with before it was laid out.
const ROW: f32 = 26.5;

/// Creates a field that shows the option `selected` picks out of the list
/// `options` returns, and that filters the list below it while the person
/// types.
///
/// A press, Down or Up opens the whole list on the picked option and selects
/// the text, so typing replaces it. Typing opens the list with the options
/// that match, as [`fuzzy`](crate::fuzzy) ranks them, the best highlighted and
/// the matched letters set off. Up and Down move the highlight around the
/// list, Page Up and Page Down by what shows, and the pointer moves it too.
/// Enter or a press picks an option, which writes its index to `selected` and
/// closes the list. Escape and a press outside close it unchanged. The
/// keyboard focus stays in the field all the while.
///
/// When the focus leaves after typing, text that spells an option picks it,
/// without regard to case. An empty field writes `None`, and any other text
/// goes back to the option picked before. For a field that keeps any text, use
/// [`autocomplete`].
///
/// `options` runs again when a signal it reads changes, also while the list
/// is open, so it can come from a [`resource`](smudge_core::task::resource)
/// that loads later. The field follows an index past the list with no text.
/// Only the rows that show are mounted, so a list of thousands costs no more
/// than a short one until someone types.
///
/// The element is a [`text_input`], so
/// [`placeholder`](TextInputExt::placeholder),
/// [`accessible_label`](Element::accessible_label), sizes and
/// [`field`](crate::field) work on it.
/// [`on_key_first`](TextInputExt::on_key_first) is taken.
///
/// It matches both `text-input` and `combobox`, and `:expanded` while the
/// list is open. A `combobox-toggle` with a `mark` lies at its end, and
/// `.mirrored` tells that this is the left side. The popup is a
/// `listbox.filtered` as wide as the field, with one `option` per row,
/// `.active` on the highlighted one and `:selected` on the picked one, which
/// shows its `mark`. An `option-title` holds the text and an `option-match`,
/// whose background, border and corners set off each stretch of matched
/// letters. Without a match, the list shows an `option-empty` with the text
/// that [`empty_text`](ComboboxExt::empty_text) sets.
///
/// Screen readers hear an editable combo box with a list box of options, and
/// the highlighted option as the keys move over it.
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_text::TextInputExt;
/// use smudge_widgets::combobox;
///
/// let city = RwSignal::new(None);
/// let field = combobox(
///     || ["Kathmandu", "Lisbon", "Osaka"].map(String::from).to_vec(),
///     city,
/// )
/// .placeholder("City")
/// .accessible_label("City");
/// ```
#[track_caller]
pub fn combobox(
    options: impl Fn() -> Vec<String> + 'static,
    selected: RwSignal<Option<usize>>,
) -> Element<TextInput> {
    let text = crate::signal(String::new());
    let combo = Combo::new(options, text.clone(), Some(selected));
    let (press, toggle) = (combo.clone(), combo.clone());
    let field = combo.field(text).on_press(move || {
        if !press.open.read(|open| *open) {
            press.show();
        }
    });
    with_toggle(field, Shape::Down, move || {
        if toggle.open.read(|open| *open) {
            toggle.close();
        } else {
            toggle.show();
        }
    })
}

/// Gives `field` the look of a combobox, with a button with the mark `shape` at
/// its end that runs `toggle`.
pub(crate) fn with_toggle(
    field: Element<TextInput>,
    shape: Shape,
    toggle: impl Fn() + 'static,
) -> Element<TextInput> {
    let mirrored = crate::signal(false);
    let side = mirrored.clone();
    field
        .default_stylesheet(crate::default_stylesheet())
        .default_stylesheet(crate::choices::stylesheet())
        .style_slot("combobox")
        .class_if("mirrored", move || side.get())
        .focus_on_descendant_press()
        .child(
            Element::new(Toggle(mirrored))
                .style_name("combobox-toggle")
                .cursor(Cursor::Default)
                .absolute()
                .inset(EdgeValues::Logical {
                    top: px(0.0),
                    bottom: px(0.0),
                    start: Length::Auto,
                    end: px(0.0),
                })
                .on_press(toggle)
                .child(mark(shape)),
        )
}

/// Creates a text field for any text that suggests some of the texts
/// `suggestions` returns while the person types.
///
/// The list opens under the field as soon as a suggestion matches `text`, and
/// closes when none does. Nothing is highlighted until Up, Down or the pointer
/// moves to a suggestion, so Enter keeps the text as it was typed and reaches
/// the handlers around the field. With a highlight, Enter writes the
/// suggestion to `text`, as a press on one does. Down also opens the whole
/// list. Escape closes it and keeps the text.
///
/// `suggestions` runs again when a signal it reads changes. When it reads
/// `text`, or a [`resource`](smudge_core::task::resource) that does, the
/// suggestions can come from a server.
///
/// The field looks like any other [`text_input`]. Its list has the names and
/// the behavior that [`combobox`] describes.
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_widgets::autocomplete;
///
/// let tag = RwSignal::new(String::new());
/// let field = autocomplete(|| vec![String::from("draft"), String::from("done")], tag)
///     .accessible_label("Tag");
/// ```
#[track_caller]
pub fn autocomplete(
    suggestions: impl Fn() -> Vec<String> + 'static,
    text: RwSignal<String>,
) -> Element<TextInput> {
    Combo::new(suggestions, text.clone(), None).field(text)
}

/// Configures a [`combobox`].
pub trait ComboboxExt: Sized {
    /// Sets the text of the list while no option matches, which a screen
    /// reader hears too. It is `No matches` by default.
    ///
    /// ```
    /// use smudge_core::reactive::RwSignal;
    /// use smudge_widgets::{ComboboxExt, combobox};
    ///
    /// let city = RwSignal::new(None);
    /// let field = combobox(|| vec![String::from("Lisbon")], city).empty_text("No such city");
    /// ```
    fn empty_text(self, text: impl Into<Value<String>>) -> Self;
}

impl ComboboxExt for Element<TextInput> {
    fn empty_text(self, text: impl Into<Value<String>>) -> Self {
        struct EmptyTextKey;
        let text = EmptyText(Rc::new(text.into()));
        self.bind(
            EmptyTextKey,
            move || {
                if let Some(owner) = Owner::widget_binding() {
                    owner.with(|| provide_context(text.clone()));
                }
            },
            |_, ()| Dirty::Clean,
        )
    }
}

/// The button at the end of a combobox, which tells whether it lies on the
/// left.
struct Toggle(RwSignal<bool>);

impl Widget for Toggle {
    fn writing_direction_changed(&mut self, direction: WritingDirection) {
        self.0.set(direction == WritingDirection::RightToLeft);
    }

    fn paint(&self, cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
        Panel.paint(cx, out);
    }
}

/// The options of a field, which are the same only while nothing built them
/// again.
struct Options(Rc<[Rc<Choice>]>);

impl PartialEq for Options {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The state of a combobox or an autocomplete field. Clones share it.
#[derive(Clone)]
struct Combo {
    options: Rc<ViewMemo<Options>>,
    choices: Choices,
    text: RwSignal<String>,
    /// The text that the field last knew, which tells the text of a person
    /// from its own.
    known: Rc<RefCell<String>>,
    /// Whether the text filters the list.
    edited: RwSignal<bool>,
    open: RwSignal<bool>,
    /// Counts the times the whole text is to be selected.
    select_all: RwSignal<u32>,
    /// The picked option, or `None` for a field that keeps any text.
    selected: Option<RwSignal<Option<usize>>>,
}

impl Combo {
    #[track_caller]
    fn new(
        options: impl Fn() -> Vec<String> + 'static,
        text: RwSignal<String>,
        selected: Option<RwSignal<Option<usize>>>,
    ) -> Combo {
        let options = smudge_core::hot::wrap(options);
        let options = ViewMemo::new(move || {
            let choices = options().into_iter().enumerate();
            Options(
                choices
                    .map(|(at, option)| {
                        Rc::new(Choice {
                            id: Id::Index(at),
                            title: option.into(),
                            detail: "".into(),
                            shortcut: "".into(),
                            disabled: false,
                            icon: None,
                        })
                    })
                    .collect(),
            )
        });
        let edited = crate::signal(false);
        let rows = {
            let (options, text, edited) = (Rc::clone(&options), text.clone(), edited.clone());
            let picks = selected.is_some();
            move || {
                let query = if edited.get() {
                    text.get()
                } else {
                    String::new()
                };
                options.with(|Options(options)| {
                    let found = rank(&query, options.len(), |at, _| (&*options[at].title, false));
                    if found.is_empty() && picks {
                        return Rc::from([Row::Empty]);
                    }
                    let rows = found.into_iter();
                    rows.map(|at| Row::Choice(Rc::clone(&options[at])))
                        .collect()
                })
            }
        };
        let start = {
            let (selected, edited) = (selected.clone(), edited.clone());
            move |rows: &[Row]| {
                let selected = selected.as_ref()?;
                let picked = selected.get().filter(|_| !edited.get());
                // The rows of a list that nothing filters have the places of
                // their options.
                picked.filter(|at| *at < rows.len()).or_else(|| first(rows))
            }
        };
        let known = Rc::new(RefCell::new(text.read(Clone::clone)));
        Combo {
            options,
            choices: Choices::new(rows, start),
            text,
            known,
            edited,
            open: crate::signal(false),
            select_all: crate::signal(0),
            selected,
        }
    }

    /// Opens the whole list by hand.
    fn show(&self) {
        self.edited.set(false);
        self.choices.restart();
        self.open.set(true);
        if self.selected.is_some() {
            self.select_all.update(|count| *count += 1);
        }
    }

    /// Closes the list, and puts back the text of the picked option.
    fn close(&self) {
        self.edited.set(false);
        self.open.set(false);
    }

    /// Takes `choice`.
    fn pick(&self, choice: &Choice) {
        match (&self.selected, &choice.id) {
            (Some(selected), Id::Index(at)) => selected.set(Some(*at)),
            _ => self.write(&choice.title),
        }
        self.close();
    }

    /// Puts `text` into the field.
    fn write(&self, text: &str) {
        if self.text.read(|now| now != text) {
            *self.known.borrow_mut() = text.to_owned();
            self.text.set(text.to_owned());
        }
    }

    /// Takes the text as the person leaves the field.
    fn leave(&self) {
        if let Some(selected) = &self.selected
            && self.edited.read(|edited| *edited)
        {
            let text = self.text.read(|text| text.trim().to_lowercase());
            let spelled = self.options.read(|Options(options)| {
                options
                    .iter()
                    .position(|option| option.title.to_lowercase() == text)
            });
            if spelled.is_some() || text.is_empty() {
                selected.set(spelled);
            }
        }
        self.close();
    }

    /// Answers a key before the field does.
    fn key(&self, event: &KeyEvent) -> Handled {
        if !event.pressed {
            return Handled::No;
        }
        let open = self.open.read(|open| *open) && !self.choices.has_no_rows();
        let handled = match event.key {
            Key::ArrowDown | Key::ArrowUp if !open => {
                let held = event.modifiers;
                let opens = !held.shift && !held.control && !held.meta;
                if opens {
                    self.show();
                }
                opens
            }
            Key::Enter if open => match self.choices.active() {
                Some(choice) if !event.repeat => {
                    self.pick(&choice);
                    true
                }
                None if self.selected.is_none() => {
                    self.close();
                    false
                }
                _ => true,
            },
            Key::Escape if open => {
                self.close();
                true
            }
            _ => open && self.choices.step(event),
        };
        if handled { Handled::Yes } else { Handled::No }
    }

    /// Shows the text of the picked option while the person types nothing.
    fn follow_selected(&self) {
        let Some(selected) = &self.selected else {
            return;
        };
        let at = selected.get();
        let title = self.options.with(|Options(options)| {
            let picked = at.and_then(|at| options.get(at));
            picked.map(|option| Rc::clone(&option.title))
        });
        if !self.edited.get() {
            self.write(title.as_deref().unwrap_or(""));
        }
    }

    /// Filters by what the person typed.
    fn follow_text(&self) {
        let text = self.text.get();
        if *self.known.borrow() == text {
            return;
        }
        let shows = self.selected.is_some() || !text.is_empty();
        *self.known.borrow_mut() = text;
        if self.choices.typing.read(|typing| *typing) {
            self.edited.set(true);
            self.choices.restart();
            self.open.set(shows);
        }
    }

    /// Builds the field with its list.
    #[track_caller]
    fn field(&self, text: RwSignal<String>) -> Element<TextInput> {
        struct Selected;
        struct Typed;
        struct SelectAll;
        let width = crate::signal(0.0);
        let measured = width.clone();
        let (first, typed, focus) = (self.clone(), self.clone(), self.clone());
        let (keys, list, all) = (self.clone(), self.clone(), self.select_all.clone());
        let is_open = {
            let combo = self.clone();
            move || combo.open.get() && !combo.choices.has_no_rows()
        };
        let field = text_input(text)
            .default_stylesheet(crate::default_stylesheet())
            .default_stylesheet(crate::choices::stylesheet())
            .role(Role::ComboBox)
            .accessible_expanded(is_open.clone())
            .bind(
                Selected,
                move || first.follow_selected(),
                |_, ()| Dirty::Clean,
            )
            .bind(Typed, move || typed.follow_text(), |_, ()| Dirty::Clean)
            .bind(SelectAll, move || all.get(), select_all)
            .on_key_first(move |event| keys.key(event))
            .on_focus_within(move |inside| {
                focus.choices.typing.set(inside);
                if !inside {
                    focus.leave();
                }
            })
            .on_layout(move |rect| {
                if measured.read(|width| *width != rect.width()) {
                    measured.set(rect.width());
                }
            })
            .overlay(self.open.clone(), Placement::Below, move || {
                let set = use_context::<EmptyText>();
                let (query, edited) = (list.text.clone(), list.edited.clone());
                let picked = list.selected.clone().map(|selected| {
                    let picked: Picked = Rc::new(move |choice| {
                        selected.with(|at| at.map(Id::Index).as_ref() == Some(&choice.id))
                    });
                    picked
                });
                let (pick, width, rows) = (list.clone(), width.clone(), list.choices.clone());
                list.choices
                    .list(
                        ROW,
                        move |title| {
                            let letters = edited.get().then(|| fuzzy::matches(&query.get(), title));
                            letters.flatten().unwrap_or_default()
                        },
                        picked,
                        move |choice| pick.pick(choice),
                        Rc::new(move || empty_text(set.as_ref())),
                    )
                    .width(move || px(width.get()))
                    .hidden(move || rows.has_no_rows())
            });
        let empty = || {
            let set = Owner::widget_binding().and_then(|owner| owner.local_context());
            empty_text(set.as_ref())
        };
        self.choices.announce(field, is_open, Rc::new(empty))
    }
}

/// Selects the whole text of `input`, unless nothing asked for it yet.
fn select_all(input: &mut TextInput, count: u32) -> Dirty {
    if count == 0 {
        return Dirty::Clean;
    }
    let end = |byte| TextOffset {
        byte,
        affinity: Default::default(),
    };
    let length = input
        .semantics()
        .and_then(|field| field.value)
        .map_or(0, |text| text.len());
    input.set_text_selection(TextSelection {
        anchor: end(0),
        focus: end(length),
    });
    Dirty::Paint
}
