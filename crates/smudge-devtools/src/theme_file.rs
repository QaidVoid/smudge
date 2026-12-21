//! Live stylesheet loading and effective root token export.

use std::cell::Cell;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use smudge_core::reactive::{Owner, RwSignal, prelude::*};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::Theme;
use smudge_core::timer::{self, TimerHandle};

const POLL: Duration = Duration::from_millis(250);

/// A stylesheet file the app polls.
#[derive(Clone, PartialEq)]
pub(crate) struct Watch {
    pub(crate) path: PathBuf,
    /// The diagnostics from the last successful read.
    pub(crate) skipped: Vec<String>,
    /// The leases that end this watch when they drop.
    timer: u64,
    owner: u64,
}

/// The running watches of one app, oldest first, found through its root owner.
///
/// The handles share an owner of their own, so a panel or a lease that outlives
/// the app still publishes and sees the last changes.
#[derive(Clone)]
pub(crate) struct Watches {
    list: RwSignal<Vec<Watch>>,
    _owner: Owner,
}

impl Watches {
    /// Returns the watches of the app `root` belongs to.
    pub(crate) fn of(root: &Owner) -> Watches {
        root.local_context().unwrap_or_else(|| {
            let owner = Owner::root();
            let watches = Watches {
                list: owner.with(|| RwSignal::new(Vec::new())),
                _owner: owner,
            };
            root.with(|| provide_context(watches.clone()));
            watches
        })
    }

    /// Returns the newest running watch and tracks changes to it.
    pub(crate) fn newest(&self) -> Option<Watch> {
        self.list.with(|watches| watches.last().cloned())
    }

    /// Adds a watch that `owner` ends when it is cleaned up, and returns the
    /// lease its timer holds. One lease serves every watch of an owner, so
    /// restarting a watch leaves nothing behind.
    fn add(&self, owner: &Owner, path: PathBuf) -> Lease {
        let timer = Lease::new(self);
        let owned = owner.local_context::<Rc<Lease>>().unwrap_or_else(|| {
            let lease = Rc::new(Lease::new(self));
            owner.with(|| provide_context(Rc::clone(&lease)));
            lease
        });
        self.list.update(|watches| {
            watches.push(Watch {
                path,
                skipped: Vec::new(),
                timer: timer.id,
                owner: owned.id,
            });
        });
        timer
    }
}

/// Removes the watches of one timer or one owner when it drops.
struct Lease {
    watches: Watches,
    id: u64,
}

impl Lease {
    fn new(watches: &Watches) -> Lease {
        thread_local! {
            static NEXT: Cell<u64> = const { Cell::new(0) };
        }
        Lease {
            watches: watches.clone(),
            id: NEXT.replace(NEXT.get() + 1),
        }
    }

    /// Replaces the diagnostics of this timer's watch.
    fn report(&self, skipped: Vec<String>) {
        let changed = |watch: &Watch| watch.timer == self.id && watch.skipped != skipped;
        if let Some(at) = self.watches.list.read(|list| list.iter().position(changed)) {
            self.watches.list.update(|list| list[at].skipped = skipped);
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let ended = |watch: &Watch| watch.timer == self.id || watch.owner == self.id;
        if self.watches.list.read(|list| list.iter().any(ended)) {
            self.watches
                .list
                .update(|list| list.retain(|watch| !ended(watch)));
        }
    }
}

/// Polls a stylesheet and writes each successful read to `sheet`.
///
/// Bind the same signal with [`App::bind_stylesheet`](smudge_core::App::bind_stylesheet)
/// to apply edits without restarting the app. Start the watcher from the app's
/// build or configuration. Dropping the returned handle stops polling.
/// Unreadable files leave the last sheet intact. Invalid CSS is reported, while
/// the declarations the parser accepted still take effect.
///
/// The Live tab shows the newest running watch of the app it inspects, with the
/// diagnostics of that file alone. When that watch stops, the tab returns to the
/// one started before it that still runs.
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
    let lease =
        Owner::app_scope().map(|(owner, root)| Watches::of(&root).add(&owner, path.clone()));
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
        if let Some(lease) = &lease {
            lease.report(next.diagnostics().iter().map(ToString::to_string).collect());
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

#[cfg(test)]
#[path = "theme_file_tests.rs"]
mod tests;
