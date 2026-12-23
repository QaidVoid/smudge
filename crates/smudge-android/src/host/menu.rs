//! The system's menu over the focused field, which cuts, copies, pastes and
//! selects everything. Over a selection outside of a field it only copies and
//! selects everything.
//!
//! The field or the selection says when the person wants it. Every answer to Java tells where
//! it stands and what it holds, and Java shows it. An item that the person
//! chose comes back as the module [`services`](super::services) lists it.

use smudge_core::app::App;
use smudge_core::editor::{EditorEdit, FocusedEditor};
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{ClipboardAction, InputEvent, TextTouch};
use smudge_core::semantics::{Role, TextAffinity, TextOffset};
use smudge_platform::backend::{DriverHandle, ExternalEvent};

use super::keyboard::{focused, gives, low_high};
use crate::wire;

/// How far the handles of a selection hang below its text, in logical pixels,
/// which the menu keeps free.
const HANDLES: f32 = 20.0;

/// The items of the menu, the edges of the text that it stands beside, and
/// where the text of the field starts.
pub(super) type Report = [i32; wire::COUNT - wire::MENU];

/// Returns the menu that the focused text wants, or zeros for none, as while
/// its selection lies outside `room`. That is the part of the surface that
/// nothing covers, in logical pixels.
pub(super) fn report(app: &App, has_text: bool, room: Rect, scale: f32) -> Report {
    if app.text_touch() != TextTouch::Menu {
        return Report::default();
    }
    let Some(view) = focused(app) else {
        return over_texts(app, room, scale);
    };
    let span = view.span();
    let (low, high) = low_high(&span);
    let selected = |action| low < high && gives(&view, action);
    let items = [
        (selected(ClipboardAction::Cut), wire::MENU_CUT),
        (selected(ClipboardAction::Copy), wire::MENU_COPY),
        (has_text, wire::MENU_PASTE),
        (
            high - low < span.len() && !hides(app, &view),
            wire::MENU_ALL,
        ),
    ];
    let items = items
        .iter()
        .map(|(shown, item)| i32::from(*shown) * item)
        .sum();
    let start = view
        .caret_rect(TextOffset {
            byte: 0,
            affinity: TextAffinity::Downstream,
        })
        .map(|caret| view.to_surface().map_rect(caret).origin())
        .unwrap_or_default();
    match place(&view, (low, high), room) {
        Some(place) if items != 0 => numbers(items, place, start, scale),
        _ => Report::default(),
    }
}

/// Returns the menu over a selection that goes over many texts.
fn over_texts(app: &App, room: Rect, scale: f32) -> Report {
    let Some(selection) = app.touch_selection() else {
        return Report::default();
    };
    let Some((shown, first, start)) = app.touch_selection_place() else {
        return Report::default();
    };
    let mut place = shown.intersect(room);
    if place.is_empty() {
        return Report::default();
    }
    place.y1 = (place.y1 + HANDLES).min(room.y1);
    let mut items = wire::MENU_COPY;
    if !selection.is_whole() {
        items |= wire::MENU_ALL;
    }
    let mut report = numbers(items, place, start, scale);
    let x = &mut report[wire::MENU_TEXT_X - wire::MENU];
    *x = x.wrapping_add(first.as_u64() as i32);
    report
}

fn numbers(items: i32, place: Rect, start: Point, scale: f32) -> Report {
    let mut report = Report::default();
    for (at, number) in [
        (wire::MENU, items),
        (wire::MENU_LEFT, (place.x0 * scale).floor() as i32),
        (wire::MENU_TOP, (place.y0 * scale).floor() as i32),
        (wire::MENU_RIGHT, (place.x1 * scale).ceil() as i32),
        (wire::MENU_BOTTOM, (place.y1 * scale).ceil() as i32),
        (wire::MENU_TEXT_X, (start.x * scale) as i32),
        (wire::MENU_TEXT_Y, (start.y * scale) as i32),
    ] {
        report[at - wire::MENU] = number;
    }
    report
}

/// Returns whether the field shows something else in place of its text. Only
/// one that keeps its text to itself does.
fn hides(app: &App, view: &FocusedEditor<'_>) -> bool {
    view.is_sensitive()
        && app
            .semantics_node(view.key().node)
            .is_some_and(|node| node.role == Role::PasswordInput)
}

/// Returns the part of the surface that the text from `low` to `high` and the
/// handle under its end cover and that the person sees. Several lines cover the
/// whole width of the field.
fn place(view: &FocusedEditor<'_>, (low, high): (usize, usize), room: Rect) -> Option<Rect> {
    let caret = |byte, affinity| view.caret_rect(TextOffset { byte, affinity });
    let (first, last) = if low == high {
        let caret = view.caret_rect(view.caret())?;
        (caret, caret)
    } else {
        (
            caret(low, TextAffinity::Downstream)?,
            caret(high, TextAffinity::Upstream)?,
        )
    };
    let shift = view.to_surface();
    let field = view.visible();
    let seen = shift.map_rect(field).intersect(room);
    let shown = |rect| {
        let text = shift.map_rect(rect);
        let part = Rect::new(
            text.x0.max(seen.x0),
            text.y0.max(seen.y0),
            text.x1.min(seen.x1),
            text.y1.min(seen.y1),
        );
        (part.x0 <= part.x1 && part.y0 < part.y1).then_some(part)
    };
    let mut place = if low == high {
        shown(first)
    } else if last.y0 < (first.y0 + first.y1) * 0.5 {
        let mut stretches = Vec::new();
        view.range_rects(low..high, &mut stretches);
        let parts = stretches.iter().filter_map(|stretch| shown(stretch.rect));
        parts.reduce(|all, part| all.union(part))
    } else {
        shown(Rect::new(field.x0, first.y0, field.x1, last.y1))
    }?;
    let end = shift.map_rect(last);
    if (end.y0 + end.y1) * 0.5 <= seen.y1 {
        place.y1 = (end.y1 + HANDLES).min(room.y1);
    }
    Some(place)
}

/// Selects everything, and leaves the menu open.
pub(super) fn select_all(app: &mut DriverHandle) {
    if let Some(selection) = app.app().touch_selection() {
        selection.select_all();
        return app.app().apply_updates();
    }
    select(app, |edit, len| edit.selection = (0, len));
}

/// Puts the caret at the end of the selection, or selects nothing outside of a
/// field.
pub(super) fn end_selection(app: &mut DriverHandle) {
    if let Some(selection) = app.app().touch_selection() {
        selection.end(true);
        return app.app().apply_updates();
    }
    select(app, |edit, _| {
        let end = edit.selection.0.max(edit.selection.1);
        edit.selection = (end, end);
    });
}

fn select(app: &mut DriverHandle, change: impl FnOnce(&mut EditorEdit, usize)) {
    let Some(view) = focused(app.app()) else {
        return;
    };
    let (key, span) = (view.key(), view.span());
    let mut edit = span.edit();
    change(&mut edit, span.len());
    if edit != span.edit() {
        app.event(ExternalEvent::Input(vec![InputEvent::ImeEdit {
            key,
            edit,
        }]));
        app.app().apply_updates();
    }
}
