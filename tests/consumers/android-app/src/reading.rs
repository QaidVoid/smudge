//! Text to read for `check/Menus.java`, in a list that scrolls.

use std::rc::Rc;

use smudge::prelude::*;
use smudge::widgets::virtual_list_keyed;

const ROWS: usize = 200;
const LINK: &str = "guide";
const AFTER: &str = " to read";

/// A list of rows of 60 logical pixels that starts 100 below the top. The first
/// row counts how often the link in the second one was opened.
pub(crate) fn view() -> impl IntoElement + 'static {
    let opened = RwSignal::new(0);
    let rows: Rc<[usize]> = (0..ROWS).collect();
    let (keys, count) = (Rc::clone(&rows), opened.clone());
    let text = move |row: &usize| match row {
        0 => format!("opened {}", count.get()),
        1 => format!("{LINK}{AFTER}"),
        row => format!("line{row} of the page"),
    };
    let shown = text.clone();
    let list = move || {
        let (rows, opened, shown) = (Rc::clone(&rows), opened.clone(), shown.clone());
        virtual_list_keyed(
            move || Rc::clone(&rows),
            |row| *row,
            60.0,
            move |row| {
                let row = *row;
                let (opened, shown) = (opened.clone(), shown.clone());
                let text = if row == 1 {
                    let open = move || opened.update(|opened| *opened += 1);
                    let link = Span::link(LINK, open);
                    let after = Span::new(AFTER, SpanStyle::default());
                    rich_text(Rc::from([link, after]))
                        .selectable(row)
                        .into_any()
                } else {
                    label(move || shown(&row)).selectable(row).into_any()
                };
                panel().height(px(60.0)).padding(px(20.0)).child(text)
            },
        )
        .height(px(480.0))
    };
    panel()
        .column()
        .width(pct(100.0))
        .child(panel().height(px(100.0)))
        .child(selection_scope(move || Rc::clone(&keys), text, list))
}
