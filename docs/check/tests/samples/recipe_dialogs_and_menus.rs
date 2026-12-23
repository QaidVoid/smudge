//! Mirrors docs/guide/recipes/dialogs-and-menus.md: its Rust samples, held
//! as functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs.
//! The page is the source of truth: change it here and there together.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_mut)]
#![allow(unused_imports)]

use smudge::prelude::*;

#[test]
fn confirmation_dialog_sample() {
    use smudge::prelude::*;
    use smudge::widgets::modal;

    let deleted = RwSignal::new(None::<String>);
    let open = RwSignal::new(false);
    let ask = open.clone();
    let (cancel, confirm) = (open.clone(), open.clone());
    let confirmed = deleted.clone();

    let page = column()
        .child(button("Delete the map").on_press(move || ask.set(true)))
        .child(modal(open, move || {
            let (cancel, confirm) = (cancel.clone(), confirm.clone());
            let record = confirmed.clone();
            column()
                .padding(px(16.0))
                .gap(8.0)
                .background(ColorToken::SURFACE)
                .corner_radius(RadiusToken::MEDIUM)
                .accessible_label("Delete the selected map?")
                .child(label("Delete the selected map? This cannot be undone."))
                .child(
                    row()
                        .gap(8.0)
                        .justify_content(Justify::End)
                        .child(button("Cancel").autofocus().on_press(move || cancel.set(false)))
                        .child(button("Delete").primary().on_press(move || {
                            record.set(Some(String::from("island.map")));
                            confirm.set(false);
                        })),
                )
        }));
}

#[test]
fn context_menu_sample() {
    use std::rc::Rc;

    use smudge::prelude::*;
    use smudge::widgets::{ContextMenuExt, menu_item, menu_separator};

    fn rename(name: String) {}

    let files: RwSignal<Rc<[String]>> = RwSignal::new(Rc::from([
        String::from("island.map"),
        String::from("river.map"),
    ]));
    let listed = files.clone();
    let row_files = files.clone();
    let rows = for_each(
        move || listed.get().to_vec(),
        |name: &String| name.clone(),
        move |name: String| {
            let shared = row_files.clone();
            let row_name = name.clone();
            row()
                .focusable()
                .border(2.0)
                .border_color(Color::TRANSPARENT)
                .focused(|patch| patch.border_color(ColorToken::FOCUS_RING))
                .padding_xy(Size {
                    width: 8.0,
                    height: 6.0,
                })
                .context_menu(move || {
                    let target = row_name.clone();
                    let shared = shared.clone();
                    vec![
                        menu_item(format!("Rename {target}"), {
                            let target = target.clone();
                            move || rename(target.clone())
                        }),
                        menu_separator(),
                        menu_item(format!("Delete {target}"), move || {
                            shared.update(|all| {
                                let kept: Vec<String> = all
                                    .iter()
                                    .filter(|each| *each != &target)
                                    .cloned()
                                    .collect();
                                *all = Rc::from(kept);
                            });
                        }),
                    ]
                })
                .child(label(name))
        },
    )
    .direction(Direction::Column);
}

#[test]
fn a_toast_reports_a_save() {
    use smudge::prelude::*;
    use smudge::widgets::{Toast, ToastKind, toast_host};

    let toasts = Toasts::new();
    let restored = toasts.clone();
    let notify = toasts.clone();

    let page = column()
        .child(button("Save").on_press(move || {
            let restored = restored.clone();
            notify.show_toast(
                Toast::new("Workspace saved")
                    .kind(ToastKind::Success)
                    .action("Undo", move || restored.show("Restored the previous file")),
            );
        }))
        .child(toast_host(&toasts));
}
