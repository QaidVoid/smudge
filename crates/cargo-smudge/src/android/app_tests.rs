use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::App;

/// The answer of `cargo metadata` for the package `my-app`.
fn metadata() -> Value {
    json!({
        "packages": [
            {
                "id": "app",
                "name": "my-app",
                "version": "1.2.0",
                "manifest_path": "/work/app/Cargo.toml",
                "targets": [
                    { "kind": ["lib"], "name": "my_app" },
                    { "kind": ["bin"], "name": "my-app" },
                ],
                "metadata": { "smudge": { "android": { "id": "com.example.app" } } },
            },
        ],
        "workspace_members": ["app"],
        "resolve": { "root": "app" },
        "target_directory": "/work/target",
    })
}

/// The table an app's author writes, inside `metadata`.
fn table(metadata: &mut Value) -> &mut Value {
    &mut metadata["packages"][0]["metadata"]["smudge"]["android"]
}

/// Why the app in `metadata` cannot be packed.
fn refusal(metadata: &Value) -> String {
    App::from_metadata(metadata, None).expect_err("the app was accepted")
}

#[test]
fn an_id_alone_names_the_app_after_its_package() {
    let app = App::from_metadata(&metadata(), Some("my-app")).expect("an app");
    let manifest = app.manifest(true);
    for part in [
        r#"package="com.example.app""#,
        r#"android:versionCode="1""#,
        r#"android:versionName="\u0031.2.0""#,
        r#"android:label="\u006dy-app""#,
        r#"android:name="android.app.lib_name" android:value="\u006dy_app""#,
        r#"android:debuggable="false""#,
        r#"android:enableOnBackInvokedCallback="true""#,
        r#"android:windowSoftInputMode="stateHidden|adjustResize""#,
        r#"android:minSdkVersion="29" android:targetSdkVersion="36""#,
    ] {
        assert!(manifest.contains(part), "{part} is not in\n{manifest}");
    }
    assert!(app.manifest(false).contains(r#"android:debuggable="true""#));
}

#[test]
fn the_label_and_version_reach_the_manifest_as_text() {
    let mut metadata = metadata();
    *table(&mut metadata) = json!({
        "id": "com.example.app",
        "label": r#"@string/a "b" <c> & 'd' \n"#,
        "version": "?1#2",
        "version-code": 7,
    });
    let manifest = App::from_metadata(&metadata, None)
        .expect("an app")
        .manifest(true);
    for part in [
        r#"android:label="\u0040string/a \&quot;b\&quot; &lt;c&gt; &amp; \&apos;d\&apos; \\n""#,
        r#"android:versionName="\u003f1#2""#,
        r#"android:versionCode="7""#,
    ] {
        assert!(manifest.contains(part), "{part} is not in\n{manifest}");
    }
}

#[test]
fn refuses_ids_android_would_not_install() {
    for id in [
        "",
        "app",
        "com..app",
        "com.example.",
        "com.1app",
        "com._app",
        "com.my-app",
        "com.exämple",
        "com.a b",
        "com.example.app\" x=\"",
        &format!("com.{}", "a".repeat(220)),
    ] {
        let mut metadata = metadata();
        table(&mut metadata)["id"] = json!(id);
        assert!(refusal(&metadata).contains("application id"), "{id}");
    }
}

#[test]
fn refuses_other_values_a_manifest_cannot_carry() {
    for (field, value) in [
        ("label", json!(" ")),
        ("label", json!("a\nb")),
        ("label", json!("a\u{ffff}")),
        ("version", json!("1\u{0}")),
        ("version-code", json!(0)),
        ("version-code", json!(2_100_000_001_u32)),
        ("version-code", json!("7")),
        ("lable", json!("a typing mistake")),
    ] {
        let mut metadata = metadata();
        table(&mut metadata)[field] = value.clone();
        assert!(
            refusal(&metadata).contains("version-code")
                || refusal(&metadata).contains("metadata.smudge.android"),
            "{field}"
        );
    }
}

#[test]
fn says_what_a_package_lacks() {
    let mut without = metadata();
    *table(&mut without) = Value::Null;
    assert!(refusal(&without).contains("[package.metadata.smudge.android]"));

    let mut without = metadata();
    without["packages"][0]["targets"] = json!([{ "kind": ["bin"], "name": "my-app" }]);
    let reason = refusal(&without);
    assert!(
        reason.contains("src/lib.rs") && reason.contains("my_app::main()"),
        "{reason}"
    );

    let mut wrong = metadata();
    wrong["target_directory"] = json!("/work/100%/target");
    assert!(refusal(&wrong).contains("CARGO_TARGET_DIR"));

    let mut without = metadata();
    without["resolve"]["root"] = Value::Null;
    assert!(refusal(&without).contains("-p NAME"));
}

#[test]
fn takes_the_java_sources_only_from_what_was_built_for_android() {
    let app = App::from_metadata(&metadata(), None).expect("an app");
    let artifact = |manifest: &str, name: &str, file: &str| {
        json!({
            "reason": "compiler-artifact",
            "manifest_path": manifest,
            "target": { "kind": ["lib"], "name": name },
            "filenames": [file],
        })
        .to_string()
    };
    let java = |file: &str| {
        artifact(
            "/registry/smudge-android/Cargo.toml",
            "smudge_android",
            file,
        )
    };
    let library = artifact(
        "/work/app/Cargo.toml",
        "my_app",
        "/build/phone/libmy_app.so",
    );
    let phone = Path::new("/build/phone");
    let messages = format!("{}\nnot json\n{library}\n", java("/build/phone/liba.rlib"));
    assert_eq!(
        app.built(messages.as_bytes(), phone),
        Ok((
            PathBuf::from("/build/phone/libmy_app.so"),
            PathBuf::from("/registry/smudge-android/java")
        ))
    );
    let messages = format!("{}\n{library}\n", java("/build/debug/liba.rlib"));
    let reason = app
        .built(messages.as_bytes(), phone)
        .expect_err("a build dependency was taken for the Android side");
    assert!(reason.contains("smudge-android"), "{reason}");
}

#[test]
fn packages_of_one_name_build_apart() {
    let one = App::from_metadata(&metadata(), None).expect("an app");
    let mut other = metadata();
    other["packages"][0]["manifest_path"] = json!("/elsewhere/app/Cargo.toml");
    let other = App::from_metadata(&other, None).expect("an app");
    assert_ne!(one.build_dir(), other.build_dir());
}
