//! Live stylesheet loading and effective root token export.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::Theme;
use smudge_core::timer::{self, TimerHandle};

const POLL: Duration = Duration::from_millis(250);

thread_local! {
    static WATCHED: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static REPORT: RefCell<Option<RwSignal<Vec<String>>>> = const { RefCell::new(None) };
}

/// Polls a stylesheet and writes each successful read to `sheet`.
///
/// Bind the same signal with [`App::bind_stylesheet`](smudge_core::App::bind_stylesheet)
/// to apply edits without restarting the app. Start the watcher from the app's
/// build or configuration. Dropping the returned handle stops polling.
/// Unreadable files leave the last sheet intact. Invalid CSS is reported, while
/// the declarations the parser accepted still take effect.
///
/// ```no_run
/// use smudge_core::reactive::RwSignal;
/// use smudge_core::stylesheet::Stylesheet;
///
/// let sheet = RwSignal::new(Stylesheet::new());
/// let _watch = smudge_devtools::watch_stylesheet("theme.css", sheet);
/// ```
pub fn watch_stylesheet(path: impl Into<PathBuf>, sheet: RwSignal<Stylesheet>) -> TimerHandle {
    let path = path.into();
    WATCHED.with(|watched| *watched.borrow_mut() = Some(path.clone()));
    let mut seen: Option<(SystemTime, u64)> = None;
    timer::every(POLL, move || {
        let key = std::fs::metadata(&path)
            .and_then(|meta| Ok((meta.modified()?, meta.len())))
            .ok();
        if key.is_none() || key == seen {
            return;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            return;
        };
        seen = key;
        let next = Stylesheet::parse(&path.to_string_lossy(), &text);
        if let Some(report) = REPORT.with(|report| report.borrow().clone()) {
            report.set(next.diagnostics().iter().map(ToString::to_string).collect());
        }
        sheet.set(next);
    })
}

/// Saves the root scope and returns the status shown in the live panel.
pub(crate) fn write_stylesheet(dir: &std::path::Path, theme: &Theme) -> String {
    let path = dir.join("theme.css");
    let text = match stylesheet_text(&path.to_string_lossy(), theme) {
        Ok(text) => text,
        Err(issue) => return format!("Could not write the stylesheet: {issue}"),
    };
    let written = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, text));
    match written {
        Ok(()) => format!("Wrote the stylesheet to {}", path.display()),
        Err(error) => format!("Could not write the stylesheet: {error}"),
    }
}

fn stylesheet_text(source: &str, theme: &Theme) -> Result<String, String> {
    let mut text = String::from(":root {\n");
    let mut values: std::collections::BTreeMap<_, _> = theme
        .custom_properties()
        .map(|(name, value)| (name, value.to_owned()))
        .collect();
    for (name, color) in theme.colors() {
        values.insert(
            name,
            format!(
                "#{:02x}{:02x}{:02x}{:02x}",
                color.r, color.g, color.b, color.a
            ),
        );
    }
    for (name, value) in theme.radii().chain(theme.spaces()) {
        values.insert(name, format!("{value}px"));
    }
    for (name, value) in &values {
        let name = css_name(name);
        if Stylesheet::exported_custom_value_is_css_wide(value) {
            return Err(format!(
                "--{name} would act as a CSS-wide keyword on reload."
            ));
        }
        let _ = writeln!(text, "  --{name}: {value};");
    }
    text.push_str("}\n");
    let parsed = Stylesheet::parse(source, &text);
    if let Some(issue) = parsed.diagnostics().last() {
        return Err(issue.to_string());
    }
    if !parsed
        .matches_root_custom_properties(values.iter().map(|(&name, value)| (name, value.as_str())))
    {
        return Err("the computed values would change the root declarations on reload.".into());
    }
    Ok(text)
}

fn css_name(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') {
            out.push(ch);
        } else {
            let _ = write!(out, "\\{:x} ", u32::from(ch));
        }
    }
    out
}

pub(crate) fn watched() -> Option<PathBuf> {
    WATCHED.with(|watched| watched.borrow().clone())
}

pub(crate) fn report_to(report: RwSignal<Vec<String>>) {
    REPORT.with(|slot| *slot.borrow_mut() = Some(report));
}

#[cfg(test)]
#[path = "theme_file_tests.rs"]
mod tests;
