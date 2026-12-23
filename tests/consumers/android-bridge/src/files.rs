//! The words of `check/Exports.java`, which has the app save, share and open.

use smudge::android::bridge::Bridge;
use smudge::files::{self, Export};

use super::say;

/// Does what `name` says, and returns whether it is one of the words here.
pub(crate) fn obey(echo: &Bridge, name: &str, rest: &str) -> bool {
    let (first, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    let told = echo.clone();
    match name {
        "save" => files::save(table(first, rest), move |result| {
            say(&told, &format!("{result:?}"));
        }),
        "save_file" => files::save(Export::file(rest, "text/csv", first), move |result| {
            say(&told, &format!("{result:?}"));
        }),
        "share" => files::share(table(first, rest), move |error| {
            say(&told, &format!("{error:?}"));
        }),
        "share_text" => files::share_text(rest, move |error| {
            say(&told, &format!("{error:?}"));
        }),
        "open" => {
            let most = first.parse().unwrap_or(0);
            files::open(&["text/csv", "text/plain"], rest, most, move |result| {
                say(&told, &format!("{result:?}"));
            });
        }
        _ => return false,
    }
    true
}

/// A file of `length` bytes, each of which is a letter that its place gives.
fn table(length: &str, name: &str) -> Export {
    let length = length.parse().unwrap_or(0);
    let bytes: Vec<u8> = (b'a'..=b'w').cycle().take(length).collect();
    Export::bytes(name, "text/csv", bytes)
}
