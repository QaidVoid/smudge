//! The tooltip builder, re-exported from `smudge-text`, and the dropdown,
//! a field that picks one choice from a list.

use std::rc::Rc;

use smudge_core::element::{Element, Placement, RevealOrder};
use smudge_core::geometry::Rect;
use smudge_core::input::{Handled, Key};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::semantics::Role;
use smudge_core::style::{Direction, Edges, Length, pct, px};
use smudge_core::widget::{Panel, panel};
use smudge_text::label;

use crate::containers::{column, row};
use crate::marks::{Shape, mark};
use crate::scroll::{ScrollView, scroll};

pub use smudge_text::TooltipExt;

/// The key of the binding that closes a dropdown's list when its choices
/// change.
struct Watch;

/// Creates a field that shows the choice `selected` picks out of the list
/// `choices` returns, and opens the list below it to pick another.
///
/// A press, Enter, Space or Down opens the list, with the picked choice
/// focused and in the middle of the list where it can be. Up, Down, Page Up,
/// Page Down, Home and End walk the list, a letter goes to the next choice
/// that starts with it, Enter or a press picks one, which writes its index
/// to `selected` and closes the list, and Escape or a press outside closes
/// it unchanged. `choices` runs whenever the field shows, so the list
/// follows the app's state, and a list that changes while open closes. An
/// index past the list shows nothing, and an empty list does not open.
///
/// The list takes the side of the field with more room and scrolls when it
/// does not fit there. It covers the field in a window where neither side has
/// room for some rows.
///
/// The `dropdown` field contains a `label` and a `mark`. It matches
/// `:expanded` while the popup is open. The popup is a `listbox` with
/// one `option` per choice, and a scroll view as [`scroll`](crate::scroll())
/// describes. The picked option matches `:selected` and shows its `mark`.
///
/// Screen readers hear a combo box whose value is the picked choice, and a
/// list box of options, the picked one selected. Give the field a name with
/// [`accessible_label`](Element::accessible_label).
///
/// ```
/// use smudge_core::reactive::RwSignal;
/// use smudge_widgets::dropdown;
///
/// let size = RwSignal::new(1_usize);
/// let field = dropdown(|| vec![String::from("Small"), String::from("Medium")], size)
///     .accessible_label("Brush size");
/// ```
#[track_caller]
pub fn dropdown(
    choices: impl Fn() -> Vec<String> + 'static,
    selected: RwSignal<usize>,
) -> Element<Panel> {
    let choices: Rc<dyn Fn() -> Vec<String>> = Rc::new(choices);
    let open = crate::signal(false);
    let current = {
        let (choices, selected) = (Rc::clone(&choices), selected.clone());
        move || {
            choices()
                .into_iter()
                .nth(selected.get())
                .unwrap_or_default()
        }
    };
    let (press, key, expanded) = (open.clone(), open.clone(), open.clone());
    // An empty list opens nothing, and a list that changes while open
    // closes, since what it shows is no longer what a pick would write.
    let (pressed_choices, key_choices) = (Rc::clone(&choices), Rc::clone(&choices));
    let watched = {
        let (choices, open) = (Rc::clone(&choices), open.clone());
        let last: std::cell::RefCell<Option<Vec<String>>> = std::cell::RefCell::new(None);
        move || {
            let now = choices();
            let mut last = last.borrow_mut();
            if last.as_ref().is_some_and(|last| *last != now) && open.read(|open| *open) {
                open.set(false);
            }
            *last = Some(now);
        }
    };
    let shown_value = current.clone();
    let list = {
        let (choices, selected, open) = (Rc::clone(&choices), selected.clone(), open.clone());
        move || {
            let (picked, pick, open) = (selected.clone(), selected.clone(), open.clone());
            options(
                choices(),
                selected.get(),
                move |index| picked.get() == index,
                move |index| {
                    open.set(false);
                    pick.set(index);
                },
            )
        }
    };
    row()
        .style_name("dropdown")
        .default_stylesheet(crate::default_stylesheet())
        .role(Role::ComboBox)
        .accessible_value(shown_value)
        .focusable()
        .accessible_expanded(move || expanded.get())
        .bind(Watch, watched, |_, ()| smudge_core::tree::Dirty::Clean)
        .on_press(move || {
            if press.get() || !pressed_choices().is_empty() {
                press.update(|open| *open = !*open);
            }
        })
        .on_key(move |event| {
            // Keys from inside the open list bubble here too, and belong to
            // the list.
            let opens = matches!(event.key, Key::Enter | Key::Space | Key::ArrowDown);
            if event.pressed && !event.repeat && opens && !key.get() && !key_choices().is_empty() {
                key.set(true);
                return Handled::Yes;
            }
            Handled::No
        })
        .child(label(current).grow(1.0))
        .child(mark(Shape::Down))
        .overlay(open, Placement::Below, list)
}

/// Builds the open list of `choices`, the one at `start` focused and in the
/// middle of the list. `is_picked` tells which has the check mark, as a tracked
/// read, and `pick` runs for the one the person takes.
pub(crate) fn options(
    choices: Vec<String>,
    start: usize,
    is_picked: impl Fn(usize) -> bool + 'static,
    pick: impl Fn(usize) + 'static,
) -> Element<ScrollView> {
    // The first choice takes the focus when the index names none.
    let (is_picked, pick) = (Rc::new(is_picked), Rc::new(pick));
    let count = choices.len();
    let picked = Some(start).filter(|picked| *picked < count).unwrap_or(0);
    let list = choices
        .into_iter()
        .enumerate()
        .fold(column(), |list, (index, choice)| {
            let (pick, is_picked) = (Rc::clone(&pick), Rc::clone(&is_picked));
            let mut option = row()
                .style_name("option")
                .role(Role::ListBoxOption)
                .accessible_label(choice.clone())
                .accessible_selected(move || is_picked(index))
                .accessible_position(index)
                .focusable()
                .activate_on_keys()
                .on_press(move || pick(index))
                .child(label(choice).grow(1.0))
                .child(mark(Shape::Check));
            if index == picked {
                option = centered(option.autofocus());
            }
            list.child(option)
        });
    scroll(list)
        .style_name("listbox")
        .sheet_when_narrow()
        .role(Role::ListBox)
        .accessible_set_size(count)
        .trap_focus()
        .navigate_with_arrows(Direction::Column)
}

/// Scrolls `option` to the middle of its list when it takes the focus for the
/// first time.
fn centered(option: Element<Panel>) -> Element<Panel> {
    let shown = RwSignal::new(None::<RevealOrder>);
    let focused = shown.clone();
    let middle = panel()
        .absolute()
        .inset(Edges {
            top: pct(50.0),
            left: px(0.0),
            ..Edges::all(Length::Auto)
        })
        .reveal_measured(move || {
            let order = shown.get()?;
            Some((order, |_: &Panel, view: f32| {
                view.is_finite()
                    .then(|| Rect::new(0.0, -view * 0.5, 1.0, view * 0.5))
            }))
        });
    option
        .on_focus(move |inside| {
            if inside && focused.read(Option::is_none) {
                focused.set(Some(RevealOrder::now()));
            }
        })
        .child(middle)
}
