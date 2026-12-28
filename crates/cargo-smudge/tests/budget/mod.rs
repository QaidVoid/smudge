//! The rows of `tests/consumers/size-budget.toml`, which hold what was
//! measured last and how far it may grow.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A size as it was measured last, how far it may grow, and which libraries
/// the program may reach.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Row {
    /// What was measured.
    pub(crate) name: String,
    /// The size in bytes.
    pub(crate) bytes: u64,
    /// How many percent larger it may get.
    pub(crate) growth_percent: u64,
    /// The compiler that built it, if the row names one.
    pub(crate) compiler: String,
    /// The libraries that the loader may map for it.
    pub(crate) needed: Vec<String>,
    /// The names of other libraries that may be in it.
    pub(crate) embedded: Vec<String>,
}

impl Row {
    /// Reads every row of a budget file: a table for each, with a number or a
    /// text behind each key. The names of libraries have a space between them.
    pub(crate) fn read_all(text: &str) -> Vec<Row> {
        let mut rows: Vec<Row> = Vec::new();
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(name) = line
                .strip_prefix('[')
                .and_then(|rest| rest.strip_suffix(']'))
            {
                rows.push(Row {
                    name: String::from(name),
                    ..Row::default()
                });
                continue;
            }
            let (key, value) = line.split_once(" = ").expect("a line is `key = value`");
            let row = rows.last_mut().expect("a key follows the name of a row");
            let number = || value.parse().expect("a size is a whole number");
            let text = value.trim_matches('"');
            let names = || text.split_whitespace().map(String::from).collect();
            match key {
                "bytes" => row.bytes = number(),
                "growth_percent" => row.growth_percent = number(),
                "compiler" => row.compiler = String::from(text),
                "needed" => row.needed = names(),
                "embedded" => row.embedded = names(),
                _ => panic!("{key} is no key of a row"),
            }
        }
        rows
    }

    /// Compares `bytes`, measured now, with this row.
    ///
    /// # Errors
    ///
    /// Returns a message that names the row when it has grown too far.
    pub(crate) fn check(&self, bytes: u64) -> Result<(), String> {
        let most = self.bytes + self.bytes * self.growth_percent / 100;
        if bytes <= most {
            return Ok(());
        }
        Err(format!(
            "{} has {bytes} bytes. It had {} when it was measured last and may have {most}",
            self.name, self.bytes
        ))
    }
}

/// The repository's root.
pub(crate) fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository's root could not be resolved")
}

/// The rows of the repository's budget file whose names start with `prefix`.
pub(crate) fn rows(prefix: &str) -> Vec<Row> {
    let path = repository().join("tests/consumers/size-budget.toml");
    let mut rows = Row::read_all(&std::fs::read_to_string(path).expect("the budget file"));
    rows.retain(|row| row.name.starts_with(prefix));
    assert!(
        rows.iter()
            .all(|row| row.bytes > 0 && row.growth_percent > 0),
        "every row has a size and a limit: {rows:?}"
    );
    rows
}

/// Runs `command` and answers its output. Panics when it fails.
pub(crate) fn run(command: &mut Command) -> Vec<u8> {
    let output = command.output().expect("a command could not start");
    assert!(
        output.status.success(),
        "{command:?} failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}
