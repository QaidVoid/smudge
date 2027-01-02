//! Dialogs for files, a folder and a place to save, a drop zone for files from
//! the file manager, and a list of the chosen and dropped paths, from which files
//! can be dragged into other apps.
//!
//! Run with `cargo run --example files -p smudge`. On Linux and the BSDs the
//! dialogs are those of the desktop portal, and the window goes on beside them.
//! Elsewhere rfd shows the dialog of the system over the window, which stands
//! still until the dialog closes.

use smudge::core::theme::ColorScheme;
use std::path::{Path, PathBuf};

use smudge::core::drag::{DragActions, DragPayload};
use smudge::core::semantics::Role;
use smudge::core::theme::ColorValue;
use smudge::files::{DialogResult, FileDialog, dialogs_supported};
use smudge::prelude::*;
use smudge::window::handle::with_window_handles;

/// The height of the drop zone, in logical pixels.
const ZONE_HEIGHT: f32 = 120.0;

/// The height of the list viewport, in logical pixels.
const LIST_HEIGHT: f32 = 260.0;

fn main() -> Result<(), PlatformError> {
    let paths = RwSignal::new(Vec::<PathBuf>::new());
    let told = RwSignal::new(String::new());

    run_with(
        WindowAttributes::new()
            .title("Smudge files")
            .size(Size::new(460.0, 600.0))
            .clear_color(Color::rgb(16, 17, 21)),
        move || {
            column()
                .padding(px(16.0))
                .gap(Size {
                    width: 0.0,
                    height: 12.0,
                })
                .width(pct(100.0))
                .child(buttons(&paths, &told))
                .child(label(move || told.get()))
                .child(drop_zone(paths.clone()))
                .child(chosen(paths))
        },
        |app| app.set_color_scheme(Some(ColorScheme::Dark)),
    )
}

fn buttons(paths: &RwSignal<Vec<PathBuf>>, told: &RwSignal<String>) -> impl IntoElement {
    let button = |text: &'static str, run: fn(RwSignal<Vec<PathBuf>>, RwSignal<String>)| {
        let (paths, told) = (paths.clone(), told.clone());
        button(text).on_press(move || {
            told.set(String::new());
            run(paths.clone(), told.clone());
        })
    };
    row()
        .gap(Size {
            width: 8.0,
            height: 0.0,
        })
        .child(button("Open files", open_files))
        .child(button("Open a folder", open_folder))
        .child(button("Save the list", save_list))
        .child(button("Clear", |paths, _| paths.set(Vec::new())))
}

fn open_files(paths: RwSignal<Vec<PathBuf>>, told: RwSignal<String>) {
    let done = move |answer: DialogResult<Vec<PathBuf>>| {
        if let Some(files) = taken(answer, &told) {
            add_paths(&paths, &files);
        }
    };
    if dialogs_supported() {
        FileDialog::new()
            .title("Open files")
            .filter("All files", &[])
            .filter("Pictures", &["png", "jpg", "jpeg", "svg"])
            .pick_files(done);
    } else {
        done(over_window(|dialog| dialog.pick_files()));
    }
}

fn open_folder(paths: RwSignal<Vec<PathBuf>>, told: RwSignal<String>) {
    let done = move |answer| {
        if let Some(folder) = taken(answer, &told) {
            add_paths(&paths, &[folder]);
        }
    };
    if dialogs_supported() {
        FileDialog::new().title("Open a folder").pick_folder(done);
    } else {
        done(over_window(|dialog| dialog.pick_folder()));
    }
}

fn save_list(paths: RwSignal<Vec<PathBuf>>, told: RwSignal<String>) {
    const NAME: &str = "files.txt";

    let done = move |answer| {
        let Some(place) = taken(answer, &told) else {
            return;
        };
        let lines: String = paths.with(|paths| {
            let lines = paths.iter().map(|path| format!("{}\n", path.display()));
            lines.collect()
        });
        told.set(match std::fs::write(place, lines) {
            Ok(()) => String::from("Saved"),
            Err(error) => error.to_string(),
        });
    };
    if dialogs_supported() {
        FileDialog::new()
            .title("Save the list")
            .file_name(NAME)
            .save_file(done);
    } else {
        done(over_window(|dialog| dialog.set_file_name(NAME).save_file()));
    }
}

/// Returns what was chosen, and tells of a dialog that failed.
fn taken<T>(answer: DialogResult<T>, told: &RwSignal<String>) -> Option<T> {
    match answer {
        DialogResult::Chosen(chosen) => Some(chosen),
        DialogResult::Failed(error) => {
            told.set(error.to_string());
            None
        }
        _ => None,
    }
}

/// Shows the dialog of rfd over the window, and waits for its answer.
///
/// The dialog remembers the window, so only the answer leaves the closure.
fn over_window<T>(pick: impl FnOnce(rfd::FileDialog) -> Option<T>) -> DialogResult<T> {
    with_window_handles(|handles| pick(rfd::FileDialog::new().set_parent(handles)))
        .ok()
        .flatten()
        .map_or(DialogResult::Cancelled, DialogResult::Chosen)
}

/// Adds the paths to the list, skipping one the list already holds, so a
/// file that arrives twice keeps one row: `for_each` keys the row on the
/// path, and its keys must be unique.
fn add_paths(paths: &RwSignal<Vec<PathBuf>>, fresh: &[PathBuf]) {
    paths.update(|paths| {
        for path in fresh {
            if !paths.contains(path) {
                paths.push(path.clone());
            }
        }
    });
}

/// The zone that highlights while files or text of another program hover over
/// it. It adds the paths of the files to the list when they land, and shows the text.
fn drop_zone(paths: RwSignal<Vec<PathBuf>>) -> impl IntoElement {
    let hovering = RwSignal::new(false);
    let (accent, enter) = (hovering.clone(), hovering.clone());
    let (shown, land) = (hovering.clone(), paths.clone());
    let hover_names = RwSignal::new(String::new());
    let names = hover_names.clone();
    let last_read = RwSignal::new(String::new());
    let read_status = last_read.clone();
    let (text_enter, text_status) = (hovering.clone(), last_read.clone());
    panel()
        .width(pct(100.0))
        .height(px(ZONE_HEIGHT))
        .padding(px(16.0))
        .corner_radius(8.0)
        .background(ColorToken::SURFACE_HOVER)
        .border(2.0)
        .border_color(move || {
            if accent.get() {
                ColorValue::from(ColorToken::ACCENT)
            } else {
                ColorValue::from(ColorToken::BORDER)
            }
        })
        .align_items(Align::Center)
        .justify_content(Justify::Center)
        .role(Role::Group)
        .accessible_label("Drop files here")
        .on_file_hover(move |files| {
            enter.set(files.is_some());
            let files = files.unwrap_or_default();
            let mut preview = files
                .iter()
                .take(3)
                .map(DroppedFile::name)
                .collect::<Vec<_>>()
                .join(", ");
            if files.len() > 3 {
                preview.push_str(&format!(" (+{} more)", files.len() - 3));
            }
            names.set(preview);
        })
        .on_file_drop(move |files, _at| {
            let native: Vec<_> = files
                .iter()
                .filter_map(DroppedFile::path)
                .map(Path::to_owned)
                .collect();
            add_paths(&land, &native);
            if let Some(file) = files.first() {
                let name = file.name().to_owned();
                let status = read_status.clone();
                file.read(256 * 1024, move |result| {
                    status.set(match result {
                        Ok(bytes) => format!("{name}: {} bytes read", bytes.len()),
                        Err(error) => format!("{name}: {error}"),
                    });
                });
            }
        })
        .on_text_hover(move |over| text_enter.set(over))
        .on_text_drop(move |dropped, _at| {
            text_status.set(match dropped.links() {
                [] => format!("Text: {}", dropped.text()),
                links => format!("Links: {}", links.join(", ")),
            });
        })
        .child(label(move || {
            if shown.get() {
                hover_names.with(|names| {
                    if names.is_empty() {
                        String::from("Release to drop here")
                    } else {
                        format!("Release to add: {names}")
                    }
                })
            } else {
                last_read.with(|status| {
                    if status.is_empty() {
                        String::from("Drop files, text or links here")
                    } else {
                        status.clone()
                    }
                })
            }
        }))
}

/// The list of the paths the dialogs gave and the drop zone received, which can be
/// dragged into another app.
fn chosen(paths: RwSignal<Vec<PathBuf>>) -> impl IntoElement {
    let (counted, empty, rows) = (paths.clone(), paths.clone(), paths.clone());
    column()
        .gap(Size {
            width: 0.0,
            height: 8.0,
        })
        .child(label(move || {
            counted.with(|paths| format!("{} file(s) in the list", paths.len()))
        }))
        .child(show(
            move || empty.get().is_empty(),
            || {
                label("Nothing chosen yet. Open a file or drop one here.")
                    .text_color(ColorToken::TEXT_MUTED)
            },
        ))
        .child(
            scroll(
                for_each(
                    move || rows.get(),
                    |path| path.clone(),
                    |path| {
                        let (inside, outside) = (path.clone(), path.clone());
                        panel()
                            .width(pct(100.0))
                            .padding(px(4.0))
                            .child(label(path.display().to_string()))
                            .drag_source(move || inside.clone())
                            .drag_out(
                                move || DragPayload::Files(vec![outside.clone()]),
                                DragActions::COPY,
                            )
                    },
                )
                .column()
                .gap(Size {
                    width: 0.0,
                    height: 2.0,
                }),
            )
            .height(px(LIST_HEIGHT))
            .border(1.0)
            .border_color(ColorToken::BORDER),
        )
}
