//! Native theme discovery and one complete replacement of the desktop origin.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use smudge_core::App;
use smudge_core::stylesheet::{Diagnostic, Stylesheet};

const TEXT_LIMIT: usize = 1024 * 1024;

/// The stable root paths selected when the window starts.
pub(crate) struct Locations {
    /// Lowest priority first.
    pub(super) paths: Vec<PathBuf>,
    explicit: bool,
}

impl Locations {
    /// Selects files for this platform, resolving relative overrides once.
    pub(crate) fn from_env(get: impl Fn(&str) -> Option<OsString>) -> Self {
        Self::discover(std::env::consts::OS, get)
    }

    /// Keeps location discovery independent of the running window and OS.
    pub(super) fn discover(os: &str, get: impl Fn(&str) -> Option<OsString>) -> Self {
        let setting = |key| get(key).filter(|value| !value.is_empty());
        if let Some(path) = setting("SMUDGE_THEME") {
            let paths = if path == "none" {
                Vec::new()
            } else {
                vec![std::path::absolute(&path).unwrap_or_else(|_| PathBuf::from(path))]
            };
            return Self {
                paths,
                explicit: true,
            };
        }
        let home = || {
            setting("HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let mut roots = Vec::new();
        match os {
            "linux" | "freebsd" | "openbsd" | "netbsd" | "dragonfly" => {
                let dirs = setting("XDG_CONFIG_DIRS").unwrap_or_else(|| "/etc/xdg".into());
                roots.extend(std::env::split_paths(&dirs).filter(|path| path.is_absolute()));
                roots.reverse();
                roots.extend(
                    setting("XDG_CONFIG_HOME")
                        .map(PathBuf::from)
                        .filter(|path| path.is_absolute())
                        .or_else(|| home().map(|home| home.join(".config"))),
                );
            }
            "windows" => roots.extend(setting("APPDATA").map(PathBuf::from)),
            "macos" => roots.extend(home().map(|home| home.join("Library/Application Support"))),
            _ => {}
        }
        let paths = roots
            .into_iter()
            .map(|dir| dir.join("smudge/theme.css"))
            .collect();
        Self {
            paths,
            explicit: false,
        }
    }

    /// No desktop source needs watching.
    pub(crate) fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// Arms watches or records file stamps before reading, even for missing
    /// locations. Each root gets an independent import and text budget.
    pub(crate) fn apply(&self, app: &mut App, mut track: impl FnMut(&Path)) {
        let mut paths = Vec::new();
        let mut files = Vec::new();
        for path in &self.paths {
            let mut loader = Loader {
                track: &mut track,
                paths: &mut paths,
                active: Vec::new(),
                remaining: TEXT_LIMIT,
            };
            match loader.read(path) {
                Ok((source, text)) => {
                    files.push(Ok(Stylesheet::parse_with_imports(
                        &source,
                        &text,
                        &mut |from, import| {
                            loader
                                .import(from, import)
                                .map_err(|error| error.to_string())
                        },
                    )));
                }
                Err(error) if !self.explicit && error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => files.push(Err(Diagnostic {
                    source: source_name(path).into(),
                    line: 1,
                    column: 1,
                    message: format!("could not read desktop theme: {error}"),
                })),
            }
        }
        app.set_desktop_theme_files(paths, files);
    }
}

struct Loader<'a> {
    track: &'a mut dyn FnMut(&Path),
    paths: &'a mut Vec<PathBuf>,
    /// Follow the parser's import stack so a cycle can be diagnosed by
    /// canonical name without reading its bytes again. Keep native paths
    /// beside the names for imports below non-Unicode directories.
    active: Vec<(String, PathBuf)>,
    remaining: usize,
}

impl Loader<'_> {
    fn import(&mut self, from: &str, import: &str) -> io::Result<(String, String)> {
        let index = self
            .active
            .iter()
            .position(|(source, _)| source == from)
            .ok_or_else(|| io::Error::other("unknown importing file"))?;
        self.active.truncate(index + 1);
        let dir = self.active[index]
            .1
            .parent()
            .ok_or_else(|| io::Error::other("importing file has no parent directory"))?;
        self.read(&dir.join(import))
    }

    fn read(&mut self, path: &Path) -> io::Result<(String, String)> {
        (self.track)(path);
        let canonical = fs::canonicalize(path).inspect_err(|_| {
            if let Ok(target) = fs::read_link(path)
                && let Some(parent) = path.parent()
            {
                (self.track)(&parent.join(target));
            }
        })?;
        if canonical != path {
            (self.track)(&canonical);
        }
        let name = source_name(&canonical);
        if self.active.iter().any(|(source, _)| source == &name) {
            return Ok((name, String::new()));
        }
        let text = read_text(&canonical, self.remaining)?;
        self.remaining = self.remaining.saturating_sub(text.len());
        self.paths.push(path.to_owned());
        self.active.push((name.clone(), canonical));
        Ok((name, text))
    }
}

fn source_name(path: &Path) -> String {
    path.to_str()
        .map_or_else(|| format!("{path:?}"), str::to_owned)
}

/// Leave up to one extra Unicode scalar for the parser to detect truncation
/// itself. It keeps complete rules and reports the stop at a character boundary.
fn read_text(path: &Path, remaining: usize) -> io::Result<String> {
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::other("expected a regular file"));
    }
    let file = open_file(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("expected a regular file"));
    }
    let mut bytes = Vec::new();
    file.take((remaining + 4) as u64).read_to_end(&mut bytes)?;
    match String::from_utf8(bytes) {
        Ok(text) => Ok(text),
        Err(error) if error.utf8_error().valid_up_to() >= remaining => {
            Ok(String::from_utf8_lossy(error.as_bytes()).into_owned())
        }
        Err(error) => Err(io::Error::new(io::ErrorKind::InvalidData, error)),
    }
}

/// A named pipe swapped in between the path check and the open must not
/// stall the window waiting for a writer.
#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
fn open_file(path: &Path) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, open};

    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOCTTY;
    Ok(File::from(open(path, flags, Mode::empty())?))
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
)))]
fn open_file(path: &Path) -> io::Result<File> {
    File::open(path)
}
