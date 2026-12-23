use super::{ABIS, Options, Task, parse};

/// The arguments of one invocation.
fn args(text: &str) -> Vec<String> {
    text.split_whitespace().map(String::from).collect()
}

#[test]
fn builds_for_phones_by_default() {
    assert_eq!(
        parse(&args("android build")),
        Some(Ok(Task::Build(Options {
            package: None,
            release: false,
            abis: vec![ABIS[0]],
        })))
    );
}

#[test]
fn run_leaves_the_target_to_the_device() {
    let options = |release| Options {
        package: None,
        release,
        abis: Vec::new(),
    };
    assert_eq!(
        parse(&args("android run")),
        Some(Ok(Task::Run(options(false), None)))
    );
    assert_eq!(
        parse(&args("android run --device=Pixel_8 --release")),
        Some(Ok(Task::Run(options(true), Some(String::from("Pixel_8")))))
    );
}

#[test]
fn takes_every_option_and_each_target_once() {
    assert_eq!(
        parse(&args(
            "android build --target x86_64 -p app --release --target=arm64-v8a --target x86_64"
        )),
        Some(Ok(Task::Build(Options {
            package: Some(String::from("app")),
            release: true,
            abis: vec![ABIS[1], ABIS[0]],
        })))
    );
}

#[test]
fn refuses_what_it_does_not_know() {
    for wrong in [
        "android",
        "android install",
        "android new",
        "android run --target x86_64",
        "android build --device phone",
        "android build --bin app",
        "android build app",
        "android build --target armeabi-v7a",
        "android build --target",
    ] {
        assert!(matches!(parse(&args(wrong)), Some(Err(_))), "{wrong}");
    }
    assert_eq!(parse(&args("dev")), None);
}
