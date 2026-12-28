use super::{Build, NIGHTLY, arguments, missing, parse};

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
        assert!(given.ends_with(&args(target)), "{given:?}");
    }
}

#[test]
fn a_build_without_a_known_profile_is_refused() {
    for (text, part) in [
        ("build", "needs --profile minimal"),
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
