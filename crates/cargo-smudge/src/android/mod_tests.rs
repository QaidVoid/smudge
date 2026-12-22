use super::{ABIS, Options, parse};

/// The arguments of one invocation.
fn args(text: &str) -> Vec<String> {
    text.split_whitespace().map(String::from).collect()
}

#[test]
fn builds_for_phones_by_default() {
    assert_eq!(
        parse(&args("android build")),
        Some(Ok(Options {
            package: None,
            release: false,
            abis: vec![ABIS[0]],
        }))
    );
}

#[test]
fn takes_every_option_and_each_target_once() {
    assert_eq!(
        parse(&args(
            "android build --target x86_64 -p app --release --target=arm64-v8a --target x86_64"
        )),
        Some(Ok(Options {
            package: Some(String::from("app")),
            release: true,
            abis: vec![ABIS[1], ABIS[0]],
        }))
    );
}

#[test]
fn refuses_what_it_does_not_know() {
    for wrong in [
        "android",
        "android run",
        "android build --bin app",
        "android build app",
        "android build --target armeabi-v7a",
        "android build --target",
    ] {
        assert!(matches!(parse(&args(wrong)), Some(Err(_))), "{wrong}");
    }
    assert_eq!(parse(&args("dev")), None);
}
