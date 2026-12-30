//! Two ways to open a file picker, a drop zone for files from the file
//! manager, and a list of the chosen and dropped paths, from which files can be
//! dragged into other apps.
//!
//! Run with `cargo run --example files -p smudge`. "Open a file" calls
//! rfd's synchronous picker on the window's thread, pausing the window
//! until the dialog closes. On Linux, rfd tries the XDG desktop portal first
//! and passes it a parent only if it can obtain a window identifier. If the
//! portal is unavailable, rfd can use Zenity if installed, without a parent.
//!
//! "Open a file, window running" calls the picker without a parent on a
//! thread of its own and sends the path back through a channel. The window
//! keeps running when the picker does not block its event loop. On macOS,
//! rfd runs the panel as a modal on the main thread, preventing normal
//! interaction with the window until the panel closes.

use smudge::core::theme::ColorScheme;
use std::path::{Path, PathBuf};

use rfd::FileDialog;
use smudge::core::channel::{UiSender, channel};
use smudge::core::drag::{DragActions, DragPayload};
use smudge::core::semantics::Role;
use smudge::core::theme::ColorValue;
use smudge::prelude::*;
use smudge::window::handle::with_window_handles;

/// The height of the drop zone, in logical pixels.
const ZONE_HEIGHT: f32 = 120.0;

/// The height of the list viewport, in logical pixels.
const LIST_HEIGHT: f32 = 260.0;

fn main() -> Result<(), PlatformError> {
    let paths = RwSignal::new(Vec::<PathBuf>::new());
    let (picked, clear, zone) = (paths.clone(), paths.clone(), paths.clone());

    run_with(
        WindowAttributes::new()
            .title("Smudge files")
            .size(Size::new(460.0, 560.0))
            .clear_color(Color::rgb(16, 17, 21)),
        move || {
            let delivered = paths.clone();
            let picker_busy = RwSignal::new(false);
            let (picker_disabled, picker_finished) = (picker_busy.clone(), picker_busy.clone());
            let picked_elsewhere = channel(move |path: Option<PathBuf>| {
                picker_finished.set(false);
                if let Some(path) = path {
                    add_paths(&delivered, std::slice::from_ref(&path));
                }
            });
            column()
                .padding(px(16.0))
                .gap(Size {
                    width: 0.0,
                    height: 12.0,
                })
                .width(pct(100.0))
                .child(
                    row()
                        .gap(Size {
                            width: 8.0,
                            height: 0.0,
                        })
                        .child(button("Open a file").on_press(move || {
                            if let Some(path) = pick_file() {
                                add_paths(&picked, std::slice::from_ref(&path));
                            }
                        }))
                        .child(
                            button("Open a file, window running")
                                .disabled(move || picker_disabled.get())
                                .disabled_style(|p| p.opacity(0.5))
                                .on_press(move || {
                                    if !picker_busy.get()
                                        && pick_file_unparented(picked_elsewhere.clone()).is_ok()
                                    {
                                        picker_busy.set(true);
                                    }
                                }),
                        )
                        .child(button("Clear").on_press(move || clear.set(Vec::new()))),
                )
                .child(drop_zone(zone))
                .child(chosen(paths))
        },
        |app| app.set_color_scheme(Some(ColorScheme::Dark)),
    )
}

/// Opens the file picker with the window supplied as its parent and returns
/// the chosen path. On Linux, rfd passes a parent to the portal only if it can
/// obtain a window identifier. The Zenity fallback does not use the parent.
/// A Wayland window has a handle only in a build with the feature `gpu`, and
/// without one the picker opens without a parent.
///
/// The call blocks until the dialog closes, so the press handler that calls it
/// holds the window's thread for the dialog's lifetime. The dialog remembers the
/// window, so only the path may leave the closure. An error from
/// `with_window_handles`, such as a run before the window opened, answers
/// `None` like a cancelled dialog.
fn pick_file() -> Option<PathBuf> {
    let dialog = FileDialog::new().set_title("Choose a file");
    with_window_handles(|handles| dialog.set_parent(handles).pick_file())
        .ok()
        .flatten()
}

/// Starts a picker on a thread of its own. The window keeps running when the
/// picker does not block its event loop. On macOS, rfd runs the panel as a modal
/// on the main thread, preventing normal interaction with the window until the
/// panel closes.
///
/// The window's handles are lent on the window's thread and only until the
/// closure returns, so this picker has no parent. There is no parent-relative
/// stacking, and whether the window takes input depends on the dialog's modality.
///
/// The worker sends the chosen path through `picked`, or `None` on cancellation.
/// On cancellation the handler leaves the list unchanged. Closing the window
/// does not cancel the picker, so an external picker can stay open. The channel
/// rejects sends after its owner is cleaned up. Results queued before cleanup
/// may be discarded during shutdown.
///
/// # Errors
///
/// Returns an error if the worker thread cannot start.
fn pick_file_unparented(picked: UiSender<Option<PathBuf>>) -> std::io::Result<()> {
    std::thread::Builder::new()
        .spawn(move || {
            let path = FileDialog::new().set_title("Choose a file").pick_file();
            let _ = picked.send(path);
        })
        .map(drop)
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

/// The list of the paths the picker chose and the drop zone received, which can be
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
