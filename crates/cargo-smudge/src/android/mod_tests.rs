use std::io::Write;

use super::libraries::Libraries;
use super::parts::Part;
use super::tools::Tools;
use super::{ABIS, Format, Options, Task, build_dex, make_dir, parse, write};
use crate::scratch::Scratch;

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
fn a_release_is_a_bundle_and_with_apk_an_apk() {
    let options = |abis| Options {
        package: None,
        release: true,
        abis,
    };
    assert_eq!(
        parse(&args("android release")),
        Some(Ok(Task::Release(options(vec![ABIS[0]]), Format::Bundle)))
    );
    assert_eq!(
        parse(&args("android release --apk --target x86_64")),
        Some(Ok(Task::Release(options(vec![ABIS[1]]), Format::Apk)))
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
        "android build --apk",
        "android release --release",
        "android release --device phone",
    ] {
        assert!(matches!(parse(&args(wrong)), Some(Err(_))), "{wrong}");
    }
    assert_eq!(parse(&args("dev")), None);
}

#[test]
fn a_web_page_still_finds_the_methods_that_a_handler_offers_it() {
    let tools = match Tools::find() {
        Ok(tools) => tools,
        Err(reason) => {
            let reason = reason.replace('\n', "");
            let _ = writeln!(std::io::stderr(), "skipped, because {reason}");
            return;
        }
    };
    let work = Scratch::new("web-page");
    let java = work.join("java");
    make_dir(&java).expect("a folder for the source");
    let source = "package app;
        public class Page {
            @android.webkit.JavascriptInterface
            public String offeredToThePage() { return \"\"; }
            public String usedByNobody() { return \"\"; }
        }";
    write(&java.join("Page.java"), source).expect("the source");
    let rules = work.join("page.pro");
    write(&rules, "-keep class app.Page { public <init>(); }").expect("the rules");
    let kept = work.join("manifest.pro");
    write(&kept, "").expect("the rules of the manifest");
    let part = Part {
        name: String::from("page"),
        version: String::from("1.0.0"),
        permissions: Vec::new(),
        java: Some(java),
        resources: None,
        manifest: None,
        rules: Some(rules),
        libraries: None,
    };
    let dex =
        build_dex(&[part], &Libraries::default(), &tools, &work, &kept, true).expect("a dex file");
    let dex = std::fs::read(dex.join("classes.dex")).expect("the dex file");
    let holds = |text: &str| dex.windows(text.len()).any(|part| part == text.as_bytes());
    assert!(holds("offeredToThePage"), "the shrinker removed the method");
    assert!(
        holds("Landroid/webkit/JavascriptInterface;"),
        "without its annotation a page cannot call the method"
    );
    assert!(!holds("usedByNobody"), "the shrinker removed nothing");
}
