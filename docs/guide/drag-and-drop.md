# Drag and drop

## File drops

Use `on_file_hover` to highlight a drop zone and `on_file_drop` to receive `DroppedFile` values. Each file has a display name and a length when known. Desktop drops also have their original filesystem paths; a browser drop never exposes a path. Call `read(limit, done)` from an app handler on either platform. The callback runs on the UI thread, and a file over the limit is rejected rather than truncated.

A hover report passes `Some(files)`. On Wayland it can start with an empty list, then fill in without a pointer movement when the source's file list arrives. If no mounted element handles file hover, Wayland requests the list only after release. This does not block the window, and hover time does not spend the one-second wait after release. Browsers withhold the file list until the drop, so browser hover stays empty.

The deepest enabled element under the reported position with the corresponding handler receives the event. Leaving, cancellation, or dropping anywhere in the canvas ends the hover; its old handler receives `None` before any drop handler runs. A drop handler receives the files and the position in logical pixels relative to the element's top left.

```rust
use smudge::core::theme::ColorValue;
use smudge::prelude::*;

let hovering = RwSignal::new(false);
let highlight = hovering.clone();
let status = RwSignal::new(String::from("Drop files here"));
let shown = status.clone();

let zone = panel()
    .size(Size::new(280.0, 96.0))
    .padding(px(16.0))
    .border(2.0)
    .border_color(move || {
        if highlight.get() {
            ColorValue::from(ColorToken::ACCENT)
        } else {
            ColorValue::from(ColorToken::BORDER)
        }
    })
    .on_file_hover(move |files| hovering.set(files.is_some()))
    .on_file_drop(move |files, _at| {
        let Some(file) = files.first() else {
            return;
        };
        let name = file.name().to_owned();
        let result = status.clone();
        file.read(64 * 1024, move |bytes| {
            result.set(match bytes {
                Ok(bytes) => format!("{name}: {} bytes", bytes.len()),
                Err(error) => format!("{name}: {error}"),
            });
        });
    })
    .child(label(move || shown.get()));
```

## Text and links from other programs

A text field takes text that another program drops on it. The text goes to the place under the pointer, the field gets the focus, and one undo takes the whole drop back. A disabled field takes nothing, and a password field takes a drop like a paste.

An element of your own takes it with `on_text_drop`. The handler receives a `DroppedText` and the position relative to the element's top left. `text()` is all of it, and `links()` has the links if the other program dragged those. `on_text_hover` hears `true` while such a drag is over the element and `false` when it ends.

```rust
use smudge::core::theme::ColorValue;
use smudge::prelude::*;

let over = RwSignal::new(false);
let highlight = over.clone();
let notes = RwSignal::new(Vec::<String>::new());

let zone = panel()
    .size(Size::new(280.0, 96.0))
    .background(move || {
        if highlight.get() {
            ColorValue::from(ColorToken::SURFACE_HOVER)
        } else {
            ColorValue::from(ColorToken::SURFACE)
        }
    })
    .on_text_hover(move |hovers| over.set(hovers))
    .on_text_drop(move |dropped, _at| match dropped.links() {
        [] => notes.update(|notes| notes.push(dropped.text().to_owned())),
        links => notes.update(|notes| notes.extend_from_slice(links)),
    });
```

- **Files win.** A drag that has files and text drops only the files, on the elements with `on_file_drop`. Links win over the text beside them.
- **On Windows a link is plain text.** `text()` has its address and `links()` is empty there, so look at the text too if your app wants links.
- **A dropped link comes from a stranger.** Smudge never opens it, so check it before your app does. `links()` leaves out what does not have the form of a link and every `file:` address.
- **A drop has the limits of a paste.** A text over 64 MiB, or one that does not come in time, drops nothing.
- **An app that takes no text refuses the drag.** The other program then shows that nothing can fall there.

This works on Wayland, on X11 and on the web. On Windows and macOS only files drop into an app.

## Drags within an app

`drag_source` builds a typed payload when a held primary press moves four logical pixels. `drop_target` accepts payloads of the same type when its predicate returns `true`. The deepest accepting target under the pointer shows its `drop_style`. A release there delivers the payload and a position relative to the target's content box.

```rust
use smudge::prelude::*;

let received = RwSignal::new(String::new());
let shown = received.clone();
let source = panel()
    .padding(px(12.0))
    .background(ColorToken::SURFACE_HOVER)
    .child(label("report.pdf"))
    .drag_source(|| String::from("report.pdf"));
let folder = panel()
    .min_width(px(160.0))
    .padding(px(12.0))
    .border(2.0)
    .border_color(ColorToken::BORDER)
    .drop_style(|style| style.border_color(ColorToken::ACCENT))
    .drop_target(
        |name: &String| name.ends_with(".pdf"),
        move |name, _at| received.set(name),
    )
    .child(label(move || format!("Folder: {}", shown.get())));
let view = row().child(source).child(folder);
```

The default preview is a translucent copy of the source's surface. Use `.drag_preview(|| ...)` to show your own element at the pointer. Pressing Escape or releasing outside an accepting target cancels the drag. `on_drag_end` tells the source whether a target received the payload. When a drag starts inside a scroll view, holding it past an edge scrolls the view in that direction when it has room to scroll.

## Dragging out of the app

Add `drag_out` to a `drag_source` to let other apps take the drag too. It builds what they get, a `DragPayload` with text, links, files or bytes of a MIME type of your own, and names the actions that they may choose from. Targets inside of the app still receive the typed payload of `drag_source`.

```rust
use smudge::commands::{Capability, supports};
use smudge::core::drag::{DragAction, DragActions, DragPayload};
use smudge::prelude::*;

let notes = RwSignal::new(vec![String::from("Buy milk"), String::from("Call Ada")]);
let rows = notes.clone();
let can_leave = supports(Capability::DragOut);
let list = column()
    .child(for_each(
        move || rows.get(),
        |note| note.clone(),
        move |note| {
            let (inside, outside) = (note.clone(), note.clone());
            let (moved, all) = (note.clone(), notes.clone());
            panel()
                .padding(px(8.0))
                .child(label(note))
                .drag_source(move || inside.clone())
                .drag_out(
                    move || DragPayload::Text(outside.clone()),
                    DragActions::COPY | DragActions::MOVE,
                )
                .on_drag_action(move |action| {
                    if action == DragAction::Move {
                        all.update(|notes| notes.retain(|note| *note != moved));
                    }
                })
        },
    ))
    .child(show(move || can_leave, || label("Drag a note into another app.")));
```

When another app has taken the drop, `on_drag_action` tells what it did, and then `on_drag_end` receives `true`. Delete the original only at `DragAction::Move`. A drop that another app refuses or gives up halfway reports no action, and `on_drag_end` receives `false`.

Any app under the pointer can read the payload before the drop, so give away only what the drag is about. Files need absolute paths. The preview goes along with the pointer as a still picture.

The window system runs such a drag from its first moment on Wayland and X11, and from the first frame with the preview on Windows and macOS. On the web, on Android and for a drag with a finger, the drag stays in its window like one without `drag_out`. A drag with a pen begins in the window too, and leaves it on Wayland once the compositor takes it, which not every compositor does. On Windows and macOS only text, links and files leave the app, and [Known limits](/reference/limits#platforms) has a few more rules of theirs. `supports(Capability::DragOut)` tells which one it is. X11 also has links to the original. The other systems have none here, so a source that allows only `DragActions::LINK` stays in the app there. `supports(Capability::DragLink)` tells whether the window system has them. In the `files` example, drag a path from the list into a file manager.

## Dragging between windows

A drag with `drag_out` also goes from one window of the app to another where `Capability::DragOut` is there. A `drop_target` in any window receives the original value of `drag_source`, not a copy that went through the system, and shows its `drop_style` while the drag is over it. `on_drag_end` runs once in the window where the drag began, wherever it ends. `on_drag_action` does not run for a drop inside of the app. `on_drag_miss` runs only for a drop in the window of the source, because its position is in that window.

## Reorderable lists

`reorderable_list(items, key, estimate, row)` takes a `RwSignal<Vec<T>>` and writes the new order back to it. Give each item a unique, stable key and supply the estimated row height in logical pixels. The example below uses IDs as keys so a track keeps its identity when it moves.

```rust
use smudge::prelude::*;
use smudge::widgets::reorderable_list;

fn main() -> Result<(), PlatformError> {
    let tracks = RwSignal::new(vec![(1, "Intro"), (2, "Main theme"), (3, "Outro")]);

    run(WindowOptions::default(), move || {
        column().padding(px(16.0)).child(
            reorderable_list(tracks.clone(), |track| track.0, 40.0, |track| {
                panel()
                    .height(px(40.0))
                    .padding(px(8.0))
                    .child(label(track.1))
            })
            .height(px(160.0)),
        )
    })
}
```

Drag a row over the top or bottom half of another row to move it before or after that row. The accent line marks the insertion point. Focus a row with Tab or a click. Alt+Up and Alt+Down move it one place, and Alt+Home and Alt+End move it to the start and end. The list keeps the moved row focused after a keyboard move, scrolls it into view as needed, and announces each move to a screen reader, for example “Moved to position 3 of 12.”

## Opening a file picker

`smudge::files::FileDialog` opens the dialog of the desktop over the window that asks, on Linux, the BSDs, Windows and macOS. On Linux it needs no library, so a static program has it too. The app gets paths, and its windows go on while the dialog is open:

```rust
use std::path::PathBuf;

use smudge::files::{DialogResult, FileDialog};
use smudge::prelude::*;

fn open_button(pictures: RwSignal<Vec<PathBuf>>, problem: RwSignal<String>) -> impl IntoElement {
    button("Add pictures").on_press(move || {
        let (pictures, problem) = (pictures.clone(), problem.clone());
        FileDialog::new()
            .title("Add pictures")
            .filter("Pictures", &["png", "jpg"])
            .filter("All files", &[])
            .pick_files(move |answer| match answer {
                DialogResult::Chosen(paths) => pictures.set(paths),
                DialogResult::Failed(error) => problem.set(error.to_string()),
                _ => {}
            });
    })
}
```

`pick_files` lets the person choose one or several files, `pick_file` one and `pick_folder` a folder. `save_file` asks for a place and writes nothing:

```rust
use smudge::files::{DialogResult, FileDialog};
use smudge::prelude::*;

fn save(text: String, problem: RwSignal<String>) {
    FileDialog::new()
        .title("Save the notes")
        .file_name("notes.txt")
        .save_file(move |answer| {
            if let DialogResult::Chosen(path) = answer
                && let Err(error) = std::fs::write(path, text)
            {
                problem.set(error.to_string());
            }
        });
}
```

- **The start of the dialog.** `start_in` names the folder that it shows first, and `file_name` proposes a name to save under. The name is kept free of path separators and control characters.
- **Types of files.** Each `filter` is an entry in the list of the dialog, and the first one is set at the start. The extensions are without the dot, and match in upper and lower case alike. An empty list shows every file. Check the file all the same, because many dialogs let the person pick another one.
- **The answer belongs to the app.** It comes once, and also when the view that asked is gone, as a menu is after the click. So write it into signals that live as long as the app, such as those that `main` creates. When the window that asked closes, its dialog closes too and the answer is `DialogResult::Cancelled`. A popup does not count as that window.
- **The list of types differs.** macOS has none, and lets the person choose whatever one of the entries shows. On Windows a saved file whose name has no extension gets the first one of the first entry that has any.
- **When there is no dialog.** `DialogResult::Failed` has the reason. `DialogError::Unavailable` is a Linux desktop without a session bus, without the desktop portal or without a dialog program for it. `DialogError::Ended` is a portal that went away while its dialog was open. `DialogError::NoPath` is a choice that has no path on this machine. Offer a text field for the path then.
- **A dialog that is closed without a button** can answer like one that could not open. Smudge tells the two apart by the time that passed, so a dialog program that fails slowly reads as a cancel. Windows and macOS do not say that a dialog failed, which reads as a cancel too.
- **Several dialogs** can be open at once. Disable the button yourself if one is enough.

On the web and Android `files::dialogs_supported()` is `false`, and the answer is `DialogError::Unsupported`. So the code needs no `cfg`. Android has [functions of its own](/guide/android#saving-sharing-and-opening-files), which hand over the content of a file and not its path.

The example opens files and folders, saves a list and takes drops:

```sh
cargo run -p smudge --example files
```

### Dialogs of another library

For any other native dialog, give `smudge::window::handle::with_window_handles` a closure in a press handler, and pass the handles that it gets to the dialog as its parent.

Wait for the answer inside of the closure, and return the answer and never the dialog. The library copies the raw pointers, and would use freed memory once the window is gone. The windows of the app stand still until the dialog closes. See [Windows](/guide/windows#window-commands-and-cursors) for when the handles are there. A dialog on a thread of its own gets no parent, because the handles are lent on the thread of the window.

### Asking the portal yourself

Another request to the desktop portal of Linux, such as one for a screenshot, takes the window as the text `parent_window`. `portal_parent` returns it, on X11 and on Wayland:

```rust
use smudge::window::handle::portal_parent;

fn parent_window() -> String {
    portal_parent().unwrap_or_default()
}
```

An empty text means that the dialog has no parent, which the portal allows. That is the answer in a hidden window, on a compositor without the protocol `xdg-foreign`, and on other systems. Ask for the text anew before each request.
