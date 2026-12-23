//! Three areas over each other that save, share and open a table when they are
//! pressed, for a person and for `check/killed.sh`. That reads what became of a
//! request from a file, and brings a larger table and a name for it.

use std::fs;

use smudge::files::{self, Export, FileError, OpenResult};
use smudge::prelude::*;

const FOLDER: &str = "/data/data/dev.smudge.consumer/cache";
const LARGEST: u64 = 1 << 20;

/// Shows the areas and what became of the last request.
pub(crate) fn view() -> impl IntoElement + 'static {
    let told = RwSignal::new(String::from("Nothing yet"));
    let (saved, shared, opened) = (told.clone(), told.clone(), told.clone());
    column()
        .width(pct(100.0))
        .height(pct(100.0))
        .child(area("Export", 40).on_press(move || {
            let told = saved.clone();
            files::save(table(), move |result| tell(&told, format!("{result:?}")));
        }))
        .child(area("Send", 80).on_press(move || {
            let told = shared.clone();
            files::share(table(), move |error: FileError| {
                tell(&told, error.to_string())
            });
        }))
        .child(
            area("Import", 120)
                .on_press(move || {
                    let told = opened.clone();
                    let into = format!("{FOLDER}/imported.csv");
                    files::open(&[], into, LARGEST, move |result| {
                        tell(&told, describe(&result));
                    });
                })
                .child(label(move || told.get())),
        )
}

fn area(name: &'static str, blue: u8) -> Element<Panel> {
    panel()
        .width(pct(100.0))
        .grow(1.0)
        .padding(px(48.0))
        .background(Color::rgb(24, 40, blue))
        .child(label(name))
}

/// The rows that the check brings, or a few.
fn table() -> Export {
    let name = fs::read_to_string(format!("{FOLDER}/name"));
    let name = name.as_deref().unwrap_or("smudge.csv").trim();
    let large = format!("{FOLDER}/large.csv");
    if fs::exists(&large).unwrap_or(false) {
        return Export::file(name, "text/csv", large);
    }
    let rows: String = (0..200).map(|night| format!("{night},7.5\n")).collect();
    Export::bytes(name, "text/csv", rows)
}

/// Says how many rows the opened file has, and deletes the copy.
fn describe(result: &OpenResult) -> String {
    let OpenResult::Opened { name } = result else {
        return format!("{result:?}");
    };
    let path = format!("{FOLDER}/imported.csv");
    let text = fs::read(&path).unwrap_or_default();
    let _ = fs::remove_file(&path);
    let rows = String::from_utf8_lossy(&text).lines().count();
    format!("{name}, {rows} rows")
}

fn tell(told: &RwSignal<String>, text: String) {
    let _ = fs::write(format!("{FOLDER}/told"), &text);
    told.set(text);
}
