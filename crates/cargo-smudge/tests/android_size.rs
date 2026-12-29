//! Guards the size of the app that `cargo smudge android new` makes.
//!
//! The sizes of the last measurement and how far each may grow are in
//! `tests/consumers/size-budget.toml`. The check that builds the app needs
//! the Android SDK, the NDK and a JDK, so it runs only when asked for:
//!
//! ```sh
//! cargo test -p cargo-smudge --test android_size -- --ignored --nocapture
//! ```

mod budget;

use std::path::{Path, PathBuf};
use std::process::Command;

use budget::{Row, repository, run};

/// How many bytes the app gets that its size has to show.
const NOISE: usize = 300_000;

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
        ..Row::default()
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
fn the_budget_file_has_a_row_for_each_size() {
    let rows = budget::rows("android-");
    let names: Vec<_> = rows.iter().map(|row| &*row.name).collect();
    assert_eq!(names, ["android-library", "android-download"]);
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
    for ((row, bytes), grown) in budget::rows("android-").iter().zip(sizes).zip(grown) {
        let more = grown - bytes;
        eprintln!(
            "{}: {bytes} bytes, {} before, and {more} more with {NOISE} bytes of noise",
            row.name, row.bytes
        );
        errors.extend(row.check(bytes).err());
        // The rest of the package may compress a few bytes better beside it.
        if more < NOISE as u64 * 99 / 100 {
            errors.push(format!("{} misses a part of the noise", row.name));
        }
        if row.check(grown).is_ok() {
            errors.push(format!("{} lets the noise pass", row.name));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
