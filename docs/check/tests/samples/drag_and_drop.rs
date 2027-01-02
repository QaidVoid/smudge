//! Mirrors the Rust samples in docs/guide/drag-and-drop.md.

#[test]
fn desktop_file_drop_zone() {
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

    drop(zone);
}

#[test]
fn typed_in_app_drag() {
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

    drop(view);
}

#[test]
fn notes_for_other_apps() {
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

    drop(list);
}

#[test]
fn reorderable_playlist() {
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

    let _: fn() -> Result<(), PlatformError> = main;
}

#[test]
fn a_dialog_for_pictures() {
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

    let _ = open_button;
}

#[test]
fn a_dialog_to_save() {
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

    let _: fn(String, RwSignal<String>) = save;
}

#[test]
fn the_parent_for_the_portal() {
    use smudge::window::handle::portal_parent;

    fn parent_window() -> String {
        portal_parent().unwrap_or_default()
    }

    assert_eq!(parent_window(), "");
}

#[test]
fn text_and_links_from_other_programs() {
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

    drop(zone);
}
