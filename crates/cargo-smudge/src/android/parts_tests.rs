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
            "<application><meta-data android:name=\"x\"/></application>",
            "<meta-data>",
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
    };
    let mut entries =
        Entries::collect("<manifest/>", "com.example.app", &[listed]).expect("a permission");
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
