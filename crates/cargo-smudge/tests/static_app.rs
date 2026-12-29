//! Opens the static builds of two apps on headless window systems, and
//! watches that they load no library for as long as they run.
//!
//! The window systems are those of `smudge-platform`, which skip the tests
//! where they are not installed, unless `SMUDGE_REQUIRE_SERVERS` is `1`.

#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
#![allow(clippy::print_stdout, reason = "a skipped test tells why")]

#[allow(dead_code, reason = "other tests need the rest")]
#[path = "../../smudge-platform/tests/support/bare.rs"]
mod bare;
#[allow(dead_code, reason = "other tests need the rest")]
mod budget;
mod dialog;
#[allow(dead_code, reason = "other tests need the rest")]
#[path = "../../smudge-platform/tests/support/server.rs"]
mod server;

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use bare::Bare;
use dialog::App;
use server::screen::Picture;
use server::{Client, Wayland, required, wait_for};
use x11rb::protocol::xproto::ConnectionExt as _;

/// The key that types an `a`, as Linux numbers it.
const A: u32 = 30;

/// Blue, green and red of the button `OK`.
const ACCENT: [u8; 3] = [204, 95, 0];

/// The apps, what each is started with to ask for a line of text, and the size
/// of its window then.
const APPS: [(App, &[&str], (u16, u16)); 2] = [
    (dialog::ENTRY, &[], (360, 140)),
    (dialog::TOOL, &["--entry", "--theme=light"], (320, 127)),
];

/// Runs `program` with `arguments` and writes every file that it opens, maps or
/// starts to `trace`, for as long as any part of it runs.
fn traced(program: &Path, arguments: &[impl AsRef<OsStr>], trace: &Path) -> Command {
    let mut strace = Command::new("strace");
    strace
        .args(["-f", "-y", "-s", "4096", "-e"])
        .arg("trace=execve,execveat,open,openat,openat2,mmap")
        .arg("-o")
        .args([trace, program])
        .args(arguments);
    strace
}

/// Returns what the program of `trace` loaded beside itself, or tried to.
///
/// # Panics
///
/// Panics when the trace does not go from its start to its end.
fn loaded(trace: &str) -> Vec<String> {
    let mut starts = 0;
    let mut loaded = Vec::new();
    for line in trace.lines() {
        let call = line.split_once(' ').map_or("", |(_, call)| call.trim());
        let name = call.split('(').next().unwrap_or_default();
        let path = call.split('"').nth(1).unwrap_or_default();
        let file = path.rsplit('/').next().unwrap_or_default();
        let is_library = file.ends_with(".so") || file.contains(".so.");
        let is_code = name == "mmap" && call.contains("PROT_EXEC") && call.contains('<');
        if name.starts_with("execve") {
            starts += 1;
            if starts > 1 {
                loaded.push(format!("starts {path}"));
            }
        } else if (name.starts_with("open") && is_library) || is_code {
            loaded.push(String::from(call));
        }
    }
    assert!(starts > 0, "the trace has no start: {trace}");
    let last = trace.lines().last().unwrap_or_default();
    assert!(last.ends_with("+++ exited with 0 +++"), "it ends: {last}");
    loaded
}

/// Returns the static build of `app`, unless this machine cannot build or watch
/// it.
fn built(app: App) -> Option<PathBuf> {
    let watches = Command::new("strace").arg("-V").output().is_ok();
    let built = dialog::build(app, &dialog::STATIC, &[]);
    let built = built.map(|(program, _)| program);
    let ready = built.and_then(|program| {
        let missing = || String::from("strace is not installed");
        watches.then_some(program).ok_or_else(missing)
    });
    or_skip(ready)
}

/// Returns what is `ready`, or tells why the test is skipped.
///
/// # Panics
///
/// Panics where no test may be skipped.
fn or_skip<T>(ready: Result<T, String>) -> Option<T> {
    match ready {
        Ok(ready) => Some(ready),
        Err(reason) if required() => panic!("{reason}"),
        Err(reason) => {
            println!("skipped, because {reason}");
            None
        }
    }
}

/// Waits until `picture` shows the button, and returns the middle of the text
/// input above it and the middle of the button.
fn places(picture: impl Fn() -> Option<Picture>) -> [(u32, u32); 2] {
    let button = wait_for(|| picture()?.bounds(|pixel| pixel == ACCENT));
    let [left, top, right, bottom] = button.expect("the window shows the button in its color");
    let (width, height) = (right - left, bottom - top);
    assert!(width > 20 && height > 15, "{width} by {height}");
    let middle = left + width / 2;
    [(middle, top - 28), (middle, top + height / 2)]
}

/// Checks that `client` answers what somebody typed, ends, and has loaded nothing
/// by then, which its `trace` tells.
fn answers_alone(client: Client, trace: &Path) {
    let (before, answer) = client.until(|line| line == "a");
    assert!(answer.is_some(), "it answers {before:?}");
    assert!(client.finish(), "the app ended with an error");
    let trace = fs::read_to_string(trace).expect("strace writes it");
    assert_eq!(loaded(&trace), Vec::<String>::new());
}

#[test]
fn a_static_app_needs_a_font_beside_those_of_the_machine() {
    let fonts = [
        "--no-default-features",
        "--features",
        "a11y,grid,system-fonts",
    ];
    let built = dialog::build(dialog::ENTRY, &dialog::STATIC, &fonts).map(|_| "it builds");
    let refused = |reason: &str| reason.starts_with(dialog::NO_STATIC_FONT);
    if !built.as_ref().is_err_and(|reason| refused(reason)) {
        assert!(or_skip(built).is_none());
    }
}

#[test]
fn a_static_app_takes_input_on_wayland_and_loads_no_library() {
    let needs = [("zwlr_screencopy_manager_v1", 1)];
    for (app, arguments, _) in APPS {
        let Some(app) = built(app) else { return };
        let Some(session) = or_skip(Wayland::start("static", &needs)) else {
            return;
        };
        let trace = session.write("trace", b"");
        let client = Client::start(session.client(&traced(&app, arguments, &trace)));
        let [input, button] = places(|| session.pictures().into_iter().next());
        session.click(input.0, input.1);
        session.key(A, true);
        session.key(A, false);
        session.click(button.0, button.1);
        answers_alone(client, &trace);
    }
}

#[test]
fn a_static_app_takes_input_on_x11_and_loads_no_library() {
    for (app, arguments, size) in APPS {
        let Some(app) = built(app) else { return };
        for (name, options) in [
            ("static-x11", &[][..]),
            ("static-x11-bytes", &["-extension", "MIT-SHM"]),
        ] {
            let Some(bare) = or_skip(Bare::start_with(name, options)) else {
                return;
            };
            let shared = bare.connection.query_extension(b"MIT-SHM");
            let shared = shared.expect("the server listens").reply();
            let shared = shared.expect("the server answers").present;
            assert_eq!(shared, options.is_empty(), "shared memory");
            let trace = bare.session.write("trace", b"");
            let client = Client::start(bare.client(&traced(&app, arguments, &trace)));
            let window = || bare.windows().first().copied();
            let [input, button] = places(|| bare.picture(window()?, size));
            bare.focus(window().expect("the window shows"));
            bare.point(input.0 as i16, input.1 as i16);
            bare.click(1);
            bare.key(A);
            bare.point(button.0 as i16, button.1 as i16);
            bare.click(1);
            answers_alone(client, &trace);
        }
    }
}

/// Crates that load a library while they run link the library `dl`, which the
/// toolchain has no file for.
#[test]
fn a_dependency_that_would_load_a_library_builds_and_is_named() {
    const MAIN: &str = r#"
#[link(name = "dl")]
unsafe extern "C" {}

fn main() {
    println!("{:?}", std::hint::black_box(c"libplugin.so.1"));
}
"#;
    let app = Path::new(env!("CARGO_TARGET_TMPDIR")).join("loads");
    fs::create_dir_all(app.join("src")).expect("a directory for the app");
    let manifest = "[package]\nname = \"loads\"\nedition = \"2024\"\n\n[workspace]\n";
    for (file, text) in [("Cargo.toml", manifest), ("src/main.rs", MAIN)] {
        fs::write(app.join(file), text).expect("a file of the app");
    }
    let mut build = Command::new(env!("CARGO_BIN_EXE_cargo-smudge"));
    let build = build
        .args(["smudge", "build", "--static"])
        .current_dir(&app)
        .env("CARGO_TARGET_DIR", app.join("target"))
        .env("CARGO_ENCODED_RUSTFLAGS", "");
    let built = build.output().expect("the command starts");
    let said = String::from_utf8_lossy(&built.stderr);
    if said.contains("a static build needs") {
        let _: Option<()> = or_skip(Err(said.trim().to_owned()));
        return;
    }
    assert!(built.status.success(), "{said}");
    assert!(said.contains("is one static file of"), "{said}");
    assert!(said.contains("it names libplugin.so.1, which"), "{said}");
}

#[test]
fn a_program_with_a_loader_does_not_pass_for_a_static_one() {
    if Command::new("strace").arg("-V").output().is_err() {
        let _: Option<()> = or_skip(Err(String::from("strace is not installed")));
        return;
    }
    let trace = Path::new(env!("CARGO_TARGET_TMPDIR")).join("dynamic-trace");
    let program = Path::new(env!("CARGO_BIN_EXE_cargo-smudge"));
    let mut dynamic = traced(program, &[Path::new("inspect"), program], &trace);
    let report = dynamic.output().expect("strace starts");
    let report = String::from_utf8_lossy(&report.stdout);
    let needed = report.lines().find_map(|line| line.strip_prefix("needed:"));
    let trace = fs::read_to_string(&trace).expect("strace writes it");
    let loaded = loaded(&trace);
    let needed = needed.expect("a report").trim().split(", ");
    for library in needed.filter(|name| !name.starts_with("ld-")) {
        for call in ["open", "mmap"] {
            let has = |one: &String| one.starts_with(call) && one.contains(library);
            assert!(
                loaded.iter().any(has),
                "no {call} of {library}: {loaded:#?}"
            );
        }
    }
}

#[test]
fn a_library_that_is_missing_and_a_second_program_count_as_loaded() {
    let trace = "7 execve(\"/app\", [\"/app\"], 0x7 /* 9 vars */) = 0\n\
                 7 openat(AT_FDCWD</a.so>, \"/etc/hosts\", O_RDONLY) = 3</etc/hosts>\n\
                 7 mmap(NULL, 9, PROT_READ, MAP_PRIVATE, 3</etc/hosts>, 0) = 0x7\n\
                 7 mmap(NULL, 9, PROT_READ|PROT_EXEC, MAP_ANONYMOUS, -1, 0) = 0x7\n";
    let end = "7 +++ exited with 0 +++\n";
    assert_eq!(loaded(&format!("{trace}{end}")), Vec::<String>::new());
    for more in [
        "8 openat(AT_FDCWD</>, \"/usr/lib/libEGL.so.1\", O_RDONLY) = -1 ENOENT",
        "8 openat(AT_FDCWD</>, \"/opt/plugin.so\", O_RDONLY <unfinished ...>",
        "8 mmap(NULL, 9, PROT_READ|PROT_EXEC, MAP_PRIVATE, 3</opt/code>, 0) = 0x7",
        "8 execve(\"/bin/sh\", [\"sh\"], 0x7 /* 9 vars */) = 0",
    ] {
        assert_eq!(loaded(&format!("{trace}{more}\n{end}")).len(), 1, "{more}");
    }
}
