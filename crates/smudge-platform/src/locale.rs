//! The languages and the formats the person chose, read from the environment
//! of the process, from Windows or macOS, or from the browser.

use smudge_core::window::Locale;

/// Reads them from the browser.
#[cfg(target_arch = "wasm32")]
pub(crate) fn system() -> Locale {
    let listed = web_sys::window().map(|window| window.navigator().languages());
    let languages = listed.iter().flat_map(|languages| languages.iter());
    preferring(languages.filter_map(|tag| tag.as_string()).collect())
}

/// Reads the languages of the display on Windows and the preferred ones on
/// macOS, which has a list for one app too.
#[cfg(any(target_os = "windows", target_os = "macos"))]
pub(crate) fn system() -> Locale {
    preferring(sys_locale::get_locales().collect())
}

/// A person who gave these languages and nothing for formats.
#[cfg(any(target_arch = "wasm32", target_os = "windows", target_os = "macos"))]
fn preferring(languages: Vec<String>) -> Locale {
    let mut locale = Locale::default();
    locale.formats = languages.first().cloned();
    locale.languages = languages;
    locale
}

/// Reads them from the environment, which stays as it was when the process
/// started.
#[cfg(not(any(target_arch = "wasm32", target_os = "windows", target_os = "macos")))]
pub(crate) fn system() -> Locale {
    from_environment(|name| std::env::var(name).ok())
}

/// Reads the variables of POSIX, and `LANGUAGE`, in which a person lists
/// several languages. An empty variable counts as one that is not set. `C` and
/// `POSIX` in that list stand for the texts that the app was written with, so
/// nothing after them counts, and they alone leave the person without a
/// language.
#[cfg(not(any(target_arch = "wasm32", target_os = "windows", target_os = "macos")))]
fn from_environment(variable: impl Fn(&str) -> Option<String>) -> Locale {
    let set = |name: &str| variable(name).filter(|value| !value.is_empty());
    let category = |name: &str| {
        let value = set("LC_ALL").or_else(|| set(name)).or_else(|| set("LANG"));
        value.as_deref().and_then(tag)
    };
    let mut locale = Locale::default();
    locale.formats = category("LC_TIME");
    if let Some(language) = category("LC_MESSAGES") {
        let list = set("LANGUAGE").unwrap_or_default();
        let ends = |name: &&str| matches!(*name, "C" | "POSIX");
        let names = list.split(':').take_while(|name| !ends(name));
        locale.languages = names.filter_map(tag).collect();
        if locale.languages.is_empty() && !list.split(':').any(|name| ends(&name)) {
            locale.languages.push(language);
        }
    }
    locale
}

/// Returns the BCP 47 tag for a name such as `sr_RS.UTF-8@latin`, or `None`
/// for one that names no language, as `C` and `POSIX` do.
#[cfg(not(any(target_arch = "wasm32", target_os = "windows", target_os = "macos")))]
fn tag(name: &str) -> Option<String> {
    let (name, modifier) = name.split_once('@').unwrap_or((name, ""));
    let name = name.split('.').next().unwrap_or_default();
    let (language, territory) = name.split_once('_').unwrap_or((name, ""));
    let letters = |part: &str| part.bytes().all(|byte| byte.is_ascii_alphabetic());
    if !(2..=3).contains(&language.len()) || !letters(language) {
        return None;
    }
    let mut tag = String::from(language);
    let script = match modifier {
        "latin" | "iqtelif" => "-Latn",
        "cyrillic" => "-Cyrl",
        "devanagari" => "-Deva",
        _ => "",
    };
    tag.push_str(script);
    if territory.len() == 2 && letters(territory) {
        tag.push('-');
        tag.push_str(territory);
    }
    if modifier == "valencia" {
        tag.push_str("-valencia");
    }
    Some(tag)
}

#[cfg(all(
    test,
    not(any(target_arch = "wasm32", target_os = "windows", target_os = "macos"))
))]
#[path = "locale_tests.rs"]
mod tests;
