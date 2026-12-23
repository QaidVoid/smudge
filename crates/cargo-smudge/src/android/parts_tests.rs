use std::path::Path;

use super::{Entries, Part, Place};

/// Reads the manifests of the named packages, in order.
fn merge(manifests: &[(&str, &str)]) -> Result<Entries, String> {
    let mut entries = Entries::default();
    for (owner, body) in manifests {
        let text = format!(
            "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">{body}\
             </manifest>"
        );
        entries.read(owner, &text, "com.example.app")?;
    }
    Ok(entries)
}

/// A permission as an entry.
const CAMERA: &str = "<uses-permission android:name=\"android.permission.CAMERA\"/>";

#[test]
fn the_same_entry_of_two_crates_appears_once_with_both_owners() {
    let one = "<application><service android:name=\"a.B\" android:exported=\"false\">\
               <meta-data android:name=\"x\" android:value=\"1\"/></service></application>";
    let other = "<application>\n  <service android:exported='false' android:name='a.B'>\n\
                 <!-- a note --> <meta-data android:value='1' android:name='x' /></service>\n\
                 </application>";
    let entries = merge(&[
        ("one", &format!("{CAMERA}{one}")),
        ("two", &format!("{CAMERA}{other}")),
        ("two", CAMERA),
    ])
    .expect("equal entries");
    assert_eq!(entries.text(Place::Application).matches("a.B").count(), 1);
    assert_eq!(entries.text(Place::Top).lines().count(), 1);
    let permissions: Vec<_> = entries.permissions().collect();
    assert_eq!(
        permissions,
        [("android.permission.CAMERA", String::from("one, two"))]
    );
}

#[test]
fn two_crates_that_disagree_are_both_named() {
    for (one, other) in [
        (
            "<uses-feature android:name=\"f\" android:required=\"true\"/>",
            "<uses-feature android:name=\"f\" android:required=\"false\"/>",
        ),
        (
            "<application><provider android:name=\"a.P\"/></application>",
            "<application><provider android:name=\"a.P\"><meta-data/></provider></application>",
        ),
        (
            "<application><service android:name=\"${applicationId}.S\"/></application>",
            "<application><service android:name=\"com.example.app.S\" \
             android:exported=\"true\"/></application>",
        ),
        (
            CAMERA,
            "<uses-permission android:name=\"android.permission.CAMERA\" \
             android:maxSdkVersion=\"30\"/>",
        ),
    ] {
        let reason = merge(&[("first-crate", one), ("second-crate", other)])
            .expect_err("a conflict was accepted");
        assert!(
            reason.contains("first-crate and second-crate disagree"),
            "{reason}"
        );
    }
}

#[test]
fn queries_are_collected_and_a_repeated_one_appears_once() {
    let package = "<package android:name=\"com.other\"/>";
    let intent = |action: &str| {
        format!(
            "<intent><action android:name=\"{action}\"/><data android:scheme=\"https\"/></intent>"
        )
    };
    let entries = merge(&[
        (
            "one",
            &format!("<queries>{package}{}</queries>", intent("VIEW")),
        ),
        (
            "two",
            &format!("<queries>{package}{}</queries>", intent("SEND")),
        ),
    ])
    .expect("queries");
    let text = entries.text(Place::Queries);
    assert_eq!(text.lines().count(), 3, "{text}");
}

#[test]
fn values_keep_their_meaning_and_learn_the_id_of_the_app() {
    let entries = merge(&[(
        "one",
        "<application><provider android:name=\"a.P\" \
         android:authorities=\"${applicationId}.files\" \
         android:label=\"a &lt;b&gt; &amp; &quot;c&quot;\"/></application>",
    )])
    .expect("a provider");
    let text = entries.text(Place::Application);
    for part in [
        "android:authorities=\"com.example.app.files\"",
        "android:label=\"a &lt;b> &amp; &quot;c&quot;\"",
    ] {
        assert!(text.contains(part), "{part} is not in {text}");
    }
}

#[test]
fn anything_else_is_refused_by_name() {
    for (body, named) in [
        ("<uses-sdk android:minSdkVersion=\"21\"/>", "<uses-sdk>"),
        ("<uses-permission name=\"a.B\"/>", "android:name"),
        ("<uses-feature android:required=\"true\"/>", "android:name"),
        (
            "<uses-permission android:name=\"a.B\" maxSdkVersion=\"30\"/>",
            "android:maxSdkVersion",
        ),
        (
            "<application><v:service xmlns:v=\"urn:v\" android:name=\"a.B\"/></application>",
            "<service> of urn:v",
        ),
        ("<v:queries xmlns:v=\"urn:v\"/>", "<queries> of urn:v"),
        ("<application android:debuggable=\"true\"/>", "debuggable"),
        (
            "<application><activity-alias android:name=\"a.B\"/></application>",
            "<activity-alias>",
        ),
        (
            "<application><activity android:name=\".Main\"/></application>",
            ".Main",
        ),
        ("<application><activity/></application>", "full name"),
        (
            "<uses-permission xmlns:tools=\"http://schemas.android.com/tools\" \
             android:name=\"a.B\" tools:node=\"remove\"/>",
            "node",
        ),
        (
            "<uses-permission android:name=\"a.B\">text</uses-permission>",
            "text",
        ),
        ("<queries", "at 1:"),
    ] {
        let reason = merge(&[("one", body)]).expect_err(body);
        assert!(reason.contains(named), "{named} is not in: {reason}");
    }
}

#[test]
fn a_listed_permission_and_the_same_one_in_a_manifest_are_one() {
    let listed = Part {
        name: String::from("one"),
        version: String::from("1.0.0"),
        permissions: vec![String::from("android.permission.CAMERA")],
        java: None,
        resources: None,
        manifest: None,
        rules: None,
        libraries: None,
    };
    let mut entries =
        Entries::collect("<manifest/>", "com.example.app", None, &[listed]).expect("a permission");
    let text = format!(
        "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">{CAMERA}\
         </manifest>"
    );
    entries
        .read("two 2.0.0", &text, "com.example.app")
        .expect("the same permission");
    let owners: Vec<_> = entries.permissions().map(|(_, owners)| owners).collect();
    assert_eq!(owners, ["one 1.0.0, two 2.0.0"]);
}

#[test]
fn a_version_of_the_graphics_library_needs_no_name() {
    let entries = merge(&[("one", "<uses-feature android:glEsVersion=\"0x00030000\"/>")]);
    assert!(
        entries
            .expect("a feature")
            .text(Place::Top)
            .contains("0x00030000")
    );
}

#[test]
#[cfg(unix)]
fn files_outside_the_package_are_refused() {
    let root = std::env::temp_dir().join(format!("cargo-smudge-parts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = |path: &str| std::fs::create_dir_all(root.join(path)).expect("a directory");
    dir("other/res");
    dir("one/res/values");
    dir("one/links");
    let read = |resources: &str| {
        let table = serde_json::json!({ "resources": resources });
        let table = serde_json::from_value(table).expect("a table");
        Part::new("one", "1.0.0", &root.join("one"), table)
    };
    assert!(read("res").is_ok());
    std::os::unix::fs::symlink(root.join("other"), root.join("one/links/out")).expect("a link");
    std::os::unix::fs::symlink(Path::new("../res"), root.join("one/links/in")).expect("a link");
    for wrong in ["../other/res", "links", "links/out/res"] {
        let reason = read(wrong).expect_err(wrong);
        assert!(reason.contains("outside its own folder"), "{reason}");
    }
    assert!(read("links/in").is_ok());
    std::fs::remove_dir_all(&root).expect("the directory could not be removed");
}

/// A manifest of a library that holds `body`.
fn library(body: &str) -> String {
    format!(
        "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\" \
         xmlns:tools=\"http://schemas.android.com/tools\" package=\"org.lib\">{body}</manifest>"
    )
}

/// Adds the libraries `one`, `two` and so on to the entries of an app, whose
/// manifest holds `app`.
fn add(app: &str, libraries: &[&str]) -> Result<Entries, String> {
    let mut entries = merge(&[("app", app)])?;
    for (name, body) in ["one", "two", "three"].iter().zip(libraries) {
        let package = entries.add_library(name, &library(body), "com.example.app")?;
        assert_eq!(package, "org.lib");
    }
    Ok(entries)
}

/// The permission to hear that the phone has started, with more attributes.
fn boot(more: &str) -> String {
    format!("<uses-permission android:name=\"android.permission.RECEIVE_BOOT_COMPLETED\" {more}/>")
}

#[test]
fn two_libraries_can_each_say_a_part_of_a_component() {
    let provider = |attributes: &str, children: &str| {
        format!(
            "<application><provider android:name=\"a.Start\" {attributes} tools:node=\"merge\">\
             {children}</provider></application>"
        )
    };
    let data = |name: &str| format!("<meta-data android:name=\"{name}\" android:value=\"start\"/>");
    let (first, second) = (data("a.First"), data("a.Second"));
    let one = provider("android:exported=\"false\"", &first);
    let two = provider("android:authorities=\"${applicationId}.start\"", &second);
    let entries = add("", &[&one, &two, &one]).expect("they add up");
    let text = entries.text(Place::Application);
    assert_eq!(text.lines().count(), 1, "{text}");
    for part in [
        "a.First",
        "a.Second",
        "com.example.app.start",
        "exported=\"false\"",
    ] {
        assert_eq!(text.matches(part).count(), 1, "{part} in {text}");
    }
    assert!(!text.contains("tools"), "{text}");

    let other = provider("android:exported=\"true\"", "");
    let reason = add("", &[&one, &other]).expect_err("a contradiction");
    assert!(reason.contains("one and two disagree"), "{reason}");
    let app = "<application><provider android:name=\"a.Start\"/></application>";
    let reason = add(app, &[&one]).expect_err("a library changed what the app says");
    assert!(reason.contains("app and one disagree"), "{reason}");
}

#[test]
fn a_library_takes_a_permission_from_the_next_ones_and_never_from_the_app() {
    let (asks, removes) = (boot(""), boot("tools:node=\"remove\""));
    let entries = add("", &[&removes, &asks]).expect("a removal");
    assert_eq!(entries.permissions().count(), 0);
    let entries = add(&asks, &[&removes, &asks]).expect("a removal");
    let owners: Vec<_> = entries.permissions().map(|(_, owners)| owners).collect();
    assert_eq!(owners, ["app, two"]);
    let reason = add("", &[&asks, &removes]).expect_err("a removal that comes too late");
    assert!(
        reason.contains("which one asks for earlier in the list"),
        "{reason}"
    );
    assert!(reason.contains("Put two first"), "{reason}");
}

#[test]
fn what_libraries_open_want_and_define_is_said_in_a_line_each() {
    let app = "<application><service android:name=\"a.Own\" android:exported=\"true\"/>\
               </application>";
    let one = "<uses-feature android:name=\"a.camera\" android:required=\"false\"/>\
               <uses-feature android:name=\"a.radio\"/>\
               <permission android:name=\"${applicationId}.OWN\"/>\
               <application><receiver android:name=\"a.Open\" android:exported=\"true\"/>\
               <service android:name=\"a.Guarded\" android:exported=\"true\" \
               android:permission=\"a.JOB\"/>\
               <activity android:name=\"a.Closed\" android:exported=\"false\"/></application>";
    let entries = add(app, &[one]).expect("a library");
    let lines: Vec<_> = entries.additions().collect();
    let wanted = [
        "the app uses a.camera where a phone has it, needed by one",
        "the app runs only on phones with a.radio, needed by one",
        "the app defines the permission com.example.app.OWN, needed by one",
        "other apps can use the receiver a.Open, needed by one",
        "other apps that have a.JOB can use the service a.Guarded, needed by one",
    ];
    assert_eq!(lines, wanted);
}

#[test]
fn a_value_that_android_would_misread_is_refused_from_anyone() {
    let data = |more: &str| {
        format!("<application><meta-data android:name=\"a.data\" {more}/></application>")
    };
    for (body, named) in [
        (data("android:value=\"${key}\""), "${key}"),
        (data("android:value=\"${adsAppId}\""), "${adsAppId}"),
        (
            data("android:value=\"a\" android:resource=\"@xml/a\""),
            "a value and a resource",
        ),
        (
            String::from(
                "<application><activity android:name=\"a.B\" \
                 android:parentActivityName=\".P\"/></application>",
            ),
            "\".P\"",
        ),
        (
            String::from("<application><service android:name=\"a..B\"/></application>"),
            "a..B",
        ),
        (
            String::from(
                "<application><service android:name=\"a.B\"><meta-data android:name=\"b\" \
                 android:value=\"${inner}\"/></service></application>",
            ),
            "${inner}",
        ),
    ] {
        for reason in [merge(&[("app", &body)]), add("", &[&body])] {
            let reason = reason.expect_err(named);
            assert!(reason.contains(named), "{named} is not in: {reason}");
        }
    }
    let (value, resource) = (
        data("android:value=\"a\""),
        data("android:resource=\"@xml/a\""),
    );
    let reason = add("", &[&value, &resource]).expect_err("both together");
    assert!(reason.contains("one and two disagree"), "{reason}");
}

#[test]
fn a_note_about_the_ads_id_changes_nothing_in_an_app_without_ads() {
    merge(&[("app", "<!-- ${adsAppId} -->")]).expect("a comment");
}

#[test]
fn the_app_learns_what_a_library_says_about_all_of_it() {
    let entries = add(
        "",
        &["<uses-sdk android:minSdkVersion=\"29\" tools:overrideLibrary=\"a.b\"/>\
           <permission android:name=\"${applicationId}.OWN\" android:protectionLevel=\"signature\"/>\
           <application android:appComponentFactory=\"a.Factory\">\
           <activity android:name=\"a.B\" tools:ignore=\"MissingClass\"/>\
           <meta-data android:name=\"a.version\" android:value=\"1\"/></application>"],
    )
    .expect("a library");
    assert_eq!(entries.factory(), Some("a.Factory"));
    assert!(
        entries
            .text(Place::Top)
            .contains("<permission android:name=\"com.example.app.OWN\"")
    );
    let classes: Vec<_> = entries.classes().collect();
    let asked = |class, owner| (class, String::from(owner));
    assert_eq!(classes, [asked("a.B", "one"), asked("a.Factory", "one")]);
}

#[test]
fn what_a_library_may_not_do_is_refused_by_name() {
    let factory = |class: &str| format!("<application android:appComponentFactory=\"{class}\"/>");
    for (bodies, named) in [
        (
            vec![String::from("<uses-sdk android:minSdkVersion=\"30\"/>")],
            "level 30",
        ),
        (
            vec![String::from("<uses-sdk android:minSdkVersion=\"S\"/>")],
            "level S",
        ),
        (
            vec![boot("tools:node=\"replace\"")],
            "tools:node=\"replace\"",
        ),
        (vec![boot("tools:selector=\"a\"")], "tools:selector"),
        (
            vec![String::from(
                "<application><service android:name=\"a.B\" tools:node=\"remove\"/></application>",
            )],
            "tools:node=\"remove\"",
        ),
        (
            vec![String::from(
                "<permission android:name=\"com.example.apple.OWN\"/>",
            )],
            "com.example.apple.OWN",
        ),
        (
            vec![String::from("<application android:allowBackup=\"false\"/>")],
            "allowBackup",
        ),
        (vec![factory("a.A"), factory("a.B")], "one sets another"),
        (vec![factory(".A")], "\".A\" is no full name"),
        (vec![factory("a.A&quot; b=&quot;")], "is no full name"),
        (
            vec![String::from("<instrumentation/>")],
            "<instrumentation>",
        ),
    ] {
        let bodies: Vec<&str> = bodies.iter().map(String::as_str).collect();
        let reason = add("", &bodies).expect_err(named);
        assert!(reason.contains(named), "{named} is not in: {reason}");
    }
}
