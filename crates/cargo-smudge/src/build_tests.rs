use std::path::Path;

use super::{
    Build, NIGHTLY, arguments, check_static, lacks_target, missing, parse, programs, static_flags,
};

/// The arguments of one invocation.
fn args(text: &str) -> Vec<String> {
    text.split_whitespace().map(String::from).collect()
}

/// The `build` invocation in `text`.
fn build(text: &str) -> Build {
    parse(&args(text)).expect("a build").expect("a good one")
}

#[test]
fn a_build_passes_everything_to_cargo_but_the_profile() {
    for text in [
        "build --profile minimal --bin app --features a,b",
        "build --bin app --profile=minimal --release --features a,b",
        "build -r --bin app --features a,b --profile minimal",
    ] {
        let given = arguments(&build(text), "x86_64-unknown-linux-gnu");
        assert!(
            given.ends_with(&args("--bin app --features a,b")),
            "{given:?}"
        );
        assert_eq!(given.iter().filter(|part| *part == "--release").count(), 1);
        assert!(!given.contains(&String::from("--profile")), "{given:?}");
    }
}

#[test]
fn a_build_is_for_this_machine_unless_it_names_a_target() {
    let host = "x86_64-unknown-linux-gnu";
    let given = arguments(&build("build --profile minimal"), host);
    assert!(
        given
            .join(" ")
            .contains("--target x86_64-unknown-linux-gnu")
    );
    for target in [
        "--target aarch64-linux-android",
        "--target=aarch64-linux-android",
    ] {
        let given = arguments(&build(&format!("build --profile minimal {target}")), host);
        assert!(!given.contains(&String::from(host)), "{given:?}");
        assert!(given.join(" ").contains("--target aarch64-linux-android"));
    }
}

#[test]
fn a_build_without_a_known_profile_is_refused() {
    for (text, part) in [
        ("build", "needs --profile minimal or --static"),
        ("build --static --profile tiny", "tiny is no profile"),
        ("build --profile", "needs a value"),
        ("build --profile tiny", "tiny is no profile"),
    ] {
        let reason = parse(&args(text)).expect("a build").expect_err("a bad one");
        assert!(reason.contains(part), "{reason}");
    }
    assert_eq!(parse(&args("dev --profile minimal")), None);
}

#[test]
fn what_the_minimal_profile_lacks_is_named_with_the_command_that_adds_it() {
    let toolchains =
        format!("stable-x86_64-unknown-linux-gnu\n{NIGHTLY}-x86_64-unknown-linux-gnu\n");
    let components = "cargo-x86_64-unknown-linux-gnu\nrust-src\n";
    assert_eq!(missing(&toolchains, components), None);
    let reason =
        missing("stable-x86_64-unknown-linux-gnu\nnightly-x86_64\n", "").expect("no toolchain");
    assert!(
        reason.contains(&format!("rustup toolchain install {NIGHTLY}")),
        "{reason}"
    );
    let reason = missing(&toolchains, "cargo\nrustc\n").expect("no source");
    assert!(reason.contains("rustup component add rust-src"), "{reason}");
}

#[test]
fn a_static_build_is_for_musl_on_the_processor_of_this_machine() {
    let host = "aarch64-unknown-linux-gnu";
    let given = arguments(&build("build --static --bin app"), host).join(" ");
    assert!(
        given.contains("--target aarch64-unknown-linux-musl"),
        "{given}"
    );
    assert!(given.ends_with("--bin app"), "{given}");
    assert!(!given.contains("-Z"), "{given}");
    let given = "build --static --profile minimal --target x86_64-unknown-linux-musl";
    let given = arguments(&build(given), host).join(" ");
    assert!(
        given.contains("--target x86_64-unknown-linux-musl"),
        "{given}"
    );
    assert!(!given.contains("aarch64"), "{given}");
    assert!(given.contains("-Zbuild-std"), "{given}");
}

#[test]
fn a_static_build_for_a_system_without_musl_is_refused() {
    for target in ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"] {
        let text = format!("build --static --target {target}");
        let reason = parse(&args(&text)).expect("a build").expect_err("no musl");
        assert!(reason.contains(target), "{reason}");
        assert!(reason.contains("x86_64-unknown-linux-musl"), "{reason}");
    }
}

#[test]
fn a_missing_target_is_named_with_the_command_that_adds_it() {
    let target = "aarch64-unknown-linux-musl";
    let reason = lacks_target(target, None);
    assert!(
        reason.ends_with("rustup target add aarch64-unknown-linux-musl"),
        "{reason}"
    );
    let reason = lacks_target(target, Some(NIGHTLY));
    assert!(
        reason.ends_with(&format!("{target} --toolchain {NIGHTLY}")),
        "{reason}"
    );
}

#[test]
fn the_flags_of_whoever_builds_win_over_those_of_a_static_build() {
    let flags = |encoded: Option<&str>, plain: Option<&str>| {
        let all = static_flags(
            Path::new("/a b"),
            encoded.map(Into::into),
            plain.map(Into::into),
        );
        let all = all.into_string().expect("text");
        all.split('\u{1f}').map(String::from).collect::<Vec<_>>()
    };
    let own = flags(None, None);
    assert!(own.contains(&String::from("-Clinker=rust-lld")), "{own:?}");
    assert!(own.contains(&String::from("-Lnative=/a b")), "{own:?}");
    assert_eq!(flags(Some(""), None), own);
    let with = |own: &[String], more: &[&str]| -> Vec<String> {
        let more = more.iter().map(|flag| String::from(*flag));
        own.iter().cloned().chain(more).collect()
    };
    let packed = "-Clink-arg=--pack-dyn-relocs=relr";
    assert_eq!(own.last().map(String::as_str), Some(packed));
    assert_eq!(
        flags(None, Some(" -g  -Cdebuginfo=1")),
        with(&own, &["-g", "-Cdebuginfo=1"])
    );
    let unpacked = &own[..own.len() - 1];
    assert_eq!(
        flags(Some("-Clinker=cc"), Some("-g")),
        with(unpacked, &["-Clinker=cc"]),
        "another linker may not know the flag"
    );
    assert_eq!(
        flags(None, Some("-C linker=cc")),
        with(unpacked, &["-C", "linker=cc"])
    );
}

#[test]
fn the_programs_of_a_build_are_those_cargo_names() {
    let messages = r#"{"reason":"compiler-artifact","executable":null}
warning: not a message
{"reason":"compiler-artifact","executable":"/target/app"}
{"reason":"build-finished","success":true}"#;
    assert_eq!(programs(messages), ["/target/app"]);
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn a_program_that_needs_a_library_is_no_static_one() {
    let path = std::env::current_exe().expect("the test is a file");
    let bytes = std::fs::read(path).expect("the test can be read");
    let reason = check_static("app", &bytes).expect_err("the test is dynamic");
    assert!(reason.contains("app is not static"), "{reason}");
    assert!(reason.contains("libc.so.6"), "{reason}");
}
