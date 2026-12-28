//! Guards the size of the app that `cargo smudge android new` makes.
//!
//! The sizes of the last measurement and how far each may grow are in
//! `tests/consumers/size-budget.toml`. The check that builds the app needs
//! the Android SDK, the NDK and a JDK, so it runs only when asked for:
//!
//! ```sh
//! cargo test -p cargo-smudge --test android_size -- --ignored --nocapture
//! ```

use std::path::{Path, PathBuf};
use std::process::Command;

/// How many bytes the app gets that its size has to show.
const NOISE: usize = 300_000;

/// A size as it was measured last, and how far it may grow.
#[derive(Debug, PartialEq, Eq)]
struct Row {
    /// What was measured.
    name: String,
    /// The size in bytes.
    bytes: u64,
    /// How many percent larger it may get.
    growth_percent: u64,
}

impl Row {
    /// Reads every row of a budget file: a table for each, with a whole
    /// number behind each of its two keys.
    fn read_all(text: &str) -> Vec<Row> {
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
                    bytes: 0,
                    growth_percent: 0,
                });
                continue;
            }
            let (key, value) = line.split_once(" = ").expect("a line is `key = number`");
            let value = value.parse().expect("a value is a whole number");
            let row = rows.last_mut().expect("a key follows the name of a row");
            match key {
                "bytes" => row.bytes = value,
                "growth_percent" => row.growth_percent = value,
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
    fn check(&self, bytes: u64) -> Result<(), String> {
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
fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository's root could not be resolved")
}

/// The rows of the repository's budget file.
fn rows() -> Vec<Row> {
    let path = repository().join("tests/consumers/size-budget.toml");
    Row::read_all(&std::fs::read_to_string(path).expect("the budget file"))
}

/// Runs `command` and answers its output. Panics when it fails.
fn run(command: &mut Command) -> Vec<u8> {
    let output = command.output().expect("a command could not start");
    assert!(
        output.status.success(),
        "{command:?} failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

/// Makes `length` bytes that no compressor makes smaller.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 1u64;
    let next = |_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 32) as u8
    };
    (0..length).map(next).collect()
}

/// The only file below `dir` whose name ends in `end`.
fn only(dir: &Path, end: &str) -> PathBuf {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("a folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
            } else if path.to_string_lossy().ends_with(end) {
                found.push(path);
            }
        }
    }
    assert_eq!(found.len(), 1, "{end} in {}: {found:?}", dir.display());
    found.remove(0)
}

#[test]
fn a_row_that_grows_too_far_fails_with_its_name() {
    let row = Row {
        name: String::from("library"),
        bytes: 1000,
        growth_percent: 2,
    };
    for bytes in [0, 1000, 1020] {
        assert_eq!(row.check(bytes), Ok(()));
    }
    let error = row.check(1021).expect_err("one byte too many");
    for part in ["library", "1021", "1000", "1020"] {
        assert!(error.contains(part), "{part} is not in: {error}");
    }
}

#[test]
fn every_row_of_the_budget_file_has_a_size_and_a_limit() {
    let rows = rows();
    let names: Vec<_> = rows.iter().map(|row| &*row.name).collect();
    assert_eq!(names, ["android-library", "android-download"]);
    for row in &rows {
        assert!(row.bytes > 0 && row.growth_percent > 0, "{row:?}");
    }
}

#[test]
#[ignore = "builds an app with the Android SDK, the NDK and a JDK"]
fn a_new_android_app_stays_as_small_as_it_was_and_shows_what_is_added() {
    let scratch = std::env::temp_dir().join(format!("smudge-size-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("a scratch directory");
    let smudge = env!("CARGO_BIN_EXE_cargo-smudge");
    run(Command::new(smudge)
        .current_dir(&scratch)
        .env("CARGO_SMUDGE_SKIP_ADD", "1")
        .args(["android", "new", "my-app", "--vcs", "none"]));
    let app = scratch.join("my-app");
    std::fs::copy(repository().join("Cargo.lock"), app.join("Cargo.lock")).expect("the lockfile");
    let manifest = app.join("Cargo.toml");
    let text = std::fs::read_to_string(&manifest).expect("a manifest");
    let path = repository().join("crates/smudge").display().to_string();
    let patch = format!("\n[patch.crates-io]\nsmudge.path = {path:?}\n");
    std::fs::write(&manifest, text + &patch).expect("the manifest");
    let target = scratch.join("target");
    let build = || {
        run(Command::new(smudge)
            .current_dir(&app)
            .env("CARGO_TARGET_DIR", &target)
            .env("XDG_DATA_HOME", scratch.join("data"))
            .args(["android", "build", "--release", "--target", "arm64-v8a"]));
        let library = only(
            &target.join("android/build"),
            "stage/lib/arm64-v8a/libmy_app_lib.so",
        );
        let apk = only(&target.join("android/release"), ".apk");
        [
            std::fs::metadata(library).expect("the library").len(),
            run(Command::new("gzip").args(["-9", "-n", "-c"]).arg(apk)).len() as u64,
        ]
    };
    let sizes = build();
    std::fs::write(app.join("src/noise"), noise(NOISE)).expect("the noise");
    let source = app.join("src/lib.rs");
    let text = std::fs::read_to_string(&source).expect("the source");
    let start = "pub fn main() -> Result<(), PlatformError> {\n";
    assert!(text.contains(start), "the app starts in another way");
    let reads = format!("{start}    std::hint::black_box(include_bytes!(\"noise\"));\n");
    std::fs::write(&source, text.replace(start, &reads)).expect("the source");
    let grown = build();
    std::fs::remove_dir_all(&scratch).expect("the scratch directory");

    let mut errors = Vec::new();
    for ((row, bytes), grown) in rows().iter().zip(sizes).zip(grown) {
        let more = grown - bytes;
        eprintln!(
            "{}: {bytes} bytes, {} before, and {more} more with {NOISE} bytes of noise",
            row.name, row.bytes
        );
        errors.extend(row.check(bytes).err());
        if more < NOISE as u64 {
            errors.push(format!("{} misses a part of the noise", row.name));
        }
        if row.check(grown).is_ok() {
            errors.push(format!("{} lets the noise pass", row.name));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
