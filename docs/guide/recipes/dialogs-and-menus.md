# Dialogs and menus

<p class="lead">A destructive action asks first, a list row answers a right press with the actions that row has, and a finished save says so without stealing the focus. This page wires the three together: a dialog that confirms, a context menu that acts on one row, and a toast that reports.</p>

## A confirmation dialog

The dialog is an element the [modal](/guide/widgets#dialogs-and-toasts) builder centers over the window while its signal reads true. Give the dialog itself a name, put the safe choice first with `autofocus`, and let the confirm press do the work before it closes:

```rust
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
```

Escape writes `false` to the signal, so it closes the dialog as Cancel does, and the focus goes back to the button that opened it. A press on the dimmed backdrop does not close it, since the dialog holds work in progress. While it shows, Tab stays inside it, and a screen reader reaches nothing behind it.

## A context menu on a list row

`context_menu` opens the items at the pointer on a right press, and at the focused row with the menu key or Shift+F10. The closure runs every time the menu opens, so each row builds items for itself, and a choice runs after the menus close:

```rust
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
```

Deleting updates the rows signal, and the row leaves the list on the next frame. An action that opens a dialog of its own sets the dialog's signal in its closure, as Rename does in a real app. The menus close before the choice runs, so the dialog opens on a clear screen.

## A toast after a save

Mount one [toast host](/guide/widgets#dialogs-and-toasts) anywhere in the tree, keep a clone of the handle where the save finishes, and show a toast when it does. Call it on the window's thread: a press handler is one, and so is the handler of a message a [worker](/guide/recipes/work-off-the-ui-thread) sent. The action is a button after the message. Pressing it undoes and closes, and a press elsewhere on the toast only closes:

```rust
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
```

A screen reader hears the message alone, politely, or at once for an error, so word each message for what it reports. At most four toasts show at once, and a new one closes the oldest.
