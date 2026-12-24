use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::super::parts::Part;
use super::{App, Built};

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
        "workspace_root": "/work",
    })
}

/// The table an app's author writes, inside `metadata`.
fn table(metadata: &mut Value) -> &mut Value {
    &mut metadata["packages"][0]["metadata"]["smudge"]["android"]
}

/// The manifest of `app` without any package's entries.
fn manifest(app: &App, release: bool) -> String {
    app.manifest(
        release,
        &app.entries(&[], false).expect("Smudge's own entries"),
    )
}

/// Why the app in `metadata` cannot be packed.
fn refusal(metadata: &Value) -> String {
    App::from_metadata(metadata, None).expect_err("the app was accepted")
}

#[test]
fn an_id_alone_names_the_app_after_its_package() {
    let app = App::from_metadata(&metadata(), Some("my-app")).expect("an app");
    let manifest = manifest(&app, true);
    for part in [
        r#"package="com.example.app""#,
        r#"android:versionCode="1""#,
        r#"android:versionName="\u0031.2.0""#,
        r#"android:label="\u006dy-app""#,
        r#"android:name="android.app.lib_name" android:value="\u006dy_app""#,
        r#"android:debuggable="false""#,
        r#"android:enableOnBackInvokedCallback="true""#,
        r#"android:supportsRtl="true""#,
        r#"android:windowSoftInputMode="stateHidden|adjustResize""#,
        r#"android:resizeableActivity="true""#,
        r#"android:minSdkVersion="29" android:targetSdkVersion="36""#,
    ] {
        assert!(manifest.contains(part), "{part} is not in\n{manifest}");
    }
    for part in ["allowBackup", "dataExtractionRules", "fullBackupContent"] {
        assert!(
            !manifest.contains(part),
            "{part} changes Android's own backup"
        );
    }
    assert!(app.backup_rules().is_empty());
    assert!(self::manifest(&app, false).contains(r#"android:debuggable="true""#));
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
    let app = App::from_metadata(&metadata, None).expect("an app");
    let manifest = manifest(&app, true);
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
        ("icon", json!("icon.png")),
        ("backup", json!("cloud-only")),
        ("icon", json!("@mipmap/a\" b")),
        ("notifications", json!("scheduled")),
        ("notifications", json!({"schedule": true})),
        ("notifications", json!({"icon": "heart.png"})),
        ("notifications", json!({"icon": "@string/app_name"})),
        ("icon", json!("@color/red")),
        ("background", json!("101418")),
        ("background", json!("#1014")),
        ("background", json!("#+01418")),
        ("background", json!({"light": "#ffffff"})),
        (
            "background",
            json!({"light": "#ffffff", "dark": "#101418", "dim": "#202428"}),
        ),
        ("background", json!({"light": "white", "dark": "#101418"})),
    ] {
        let mut metadata = metadata();
        table(&mut metadata)[field] = value.clone();
        assert!(
            refusal(&metadata).contains("version-code")
                || refusal(&metadata).contains("@mipmap/icon")
                || refusal(&metadata).contains("such as \"#101418\"")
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
fn takes_the_parts_only_of_what_was_built_for_android() {
    let mut metadata = metadata();
    let packages = metadata["packages"].as_array_mut().expect("packages");
    for name in ["smudge-android", "unused"] {
        packages.push(json!({
            "id": name,
            "name": name,
            "version": "2.0.0",
            "manifest_path": format!("/registry/{name}/Cargo.toml"),
            "metadata": { "smudge": { "android": { "permissions": ["a.B"] } } },
        }));
    }
    let app = App::from_metadata(&metadata, None).expect("an app");
    let artifact = |manifest: &str, name: &str, file: &str| {
        json!({
            "reason": "compiler-artifact",
            "manifest_path": manifest,
            "target": { "kind": ["lib"], "name": name },
            "filenames": [file],
        })
        .to_string()
    };
    let part = |name: &str, version: &str, permissions: &[&str]| Part {
        name: String::from(name),
        version: String::from(version),
        permissions: permissions.iter().map(ToString::to_string).collect(),
        java: None,
        resources: None,
        manifest: None,
        rules: None,
        libraries: None,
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
        Ok(Built {
            library: PathBuf::from("/build/phone/libmy_app.so"),
            parts: vec![
                part("my-app", "1.2.0", &[]),
                part("smudge-android", "2.0.0", &["a.B"])
            ],
        })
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

#[test]
fn the_package_lists_the_languages_the_app_names() {
    let mut metadata = metadata();
    let app = App::from_metadata(&metadata, None).expect("an app");
    assert_eq!(app.language_list(), None);
    assert!(!manifest(&app, true).contains("localeConfig"));

    table(&mut metadata)["languages"] = json!(["en", "ar", "zh-Hant", "es-419"]);
    let app = App::from_metadata(&metadata, None).expect("an app");
    let (name, list) = app.language_list().expect("a list");
    assert!(manifest(&app, true).contains(&format!("android:localeConfig=\"@xml/{name}\"")));
    let tags: Vec<&str> = list
        .split("android:name=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect();
    assert_eq!(tags, ["en", "ar", "zh-Hant", "es-419"]);

    for wrong in ["", "e", "en_US", "en-", "English language", "a\"b", "12"] {
        table(&mut metadata)["languages"] = json!(["en", wrong]);
        assert!(
            refusal(&metadata).contains(&format!("{wrong:?}")),
            "{wrong}"
        );
    }
}

/// The app that asks for `backup`.
fn with_backup(backup: &str) -> App {
    let mut metadata = metadata();
    table(&mut metadata)["backup"] = json!(backup);
    App::from_metadata(&metadata, None).expect("an app")
}

#[test]
fn device_only_stops_the_cloud_and_leaves_the_direct_copy() {
    let app = with_backup("device-only");
    let manifest = manifest(&app, true);
    assert!(!manifest.contains("allowBackup"), "{manifest}");
    let rules = app.backup_rules();
    for (name, _) in &rules {
        assert!(manifest.contains(&format!("\"@xml/{name}\"")), "{manifest}");
    }
    let [(_, new), (_, old)] = &rules[..] else {
        panic!("one form of the rules is missing: {rules:?}");
    };
    assert!(!new.contains("transfer"), "{new}");
    assert_eq!(new.matches("<exclude domain=").count(), 9, "{new}");
    assert!(!old.contains("exclude"), "{old}");
    assert_eq!(
        old.matches("path=\".\" requireFlags=\"deviceToDeviceTransfer\"")
            .count(),
        9,
        "{old}"
    );
}

#[test]
fn none_stops_the_cloud_and_the_direct_copy() {
    let app = with_backup("none");
    let manifest = manifest(&app, true);
    assert!(
        manifest.contains("android:allowBackup=\"false\""),
        "{manifest}"
    );
    let rules = app.backup_rules();
    let [(name, rules)] = &rules[..] else {
        panic!("{rules:?}");
    };
    assert!(manifest.contains(name), "{manifest}");
    for section in ["cloud-backup", "device-transfer"] {
        let (_, rest) = rules.split_once(&format!("<{section}>")).expect(section);
        let (rules, _) = rest.split_once(&format!("</{section}>")).expect(section);
        for domain in ["root", "file", "database", "sharedpref"] {
            for domain in [String::from(domain), format!("device_{domain}")] {
                assert!(
                    rules.contains(&format!("\"{domain}\"")),
                    "{section}: {domain}"
                );
            }
        }
        assert!(rules.contains("\"external\""), "{section}");
    }
}

/// The themes of an app whose table has this `background`, light and dark.
fn themes(background: &Value) -> [String; 2] {
    let mut metadata = metadata();
    if !background.is_null() {
        table(&mut metadata)["background"] = background.clone();
    }
    let app = App::from_metadata(&metadata, None).expect("an app");
    let [(light, day), (dark, night)] = app.themes();
    assert_eq!(
        (light, dark),
        ("values/smudge_window.xml", "values-night/smudge_window.xml")
    );
    let named = "android:theme=\"@style/SmudgeWindow\"";
    assert!(manifest(&app, true).contains(named));
    [day, night]
}

#[test]
fn the_window_begins_in_the_color_of_the_default_palette() {
    let css = Path::new(env!("CARGO_MANIFEST_DIR")).join("../smudge-core/src/default.css");
    let css = fs::read_to_string(css).expect("the default palette");
    let colors: Vec<&str> = css
        .lines()
        .filter_map(|line| line.trim().strip_prefix("--window: ")?.strip_suffix(';'))
        .collect();
    let themes = themes(&Value::Null);
    assert_eq!(colors.len(), themes.len());
    for (theme, color) in themes.iter().zip(colors) {
        assert_eq!(
            theme.matches(&format!(">{color}</item>")).count(),
            3,
            "{theme}"
        );
    }
}

/// The theme of a window in `color`.
fn theme(parent: &str, color: &str, dark_icons: bool) -> String {
    format!(
        r#"<resources>
    <style name="SmudgeWindow" parent="@android:style/{parent}">
        <item name="android:windowBackground">{color}</item>
        <item name="android:statusBarColor">{color}</item>
        <item name="android:navigationBarColor">{color}</item>
        <item name="android:windowLightStatusBar">{dark_icons}</item>
        <item name="android:windowLightNavigationBar">{dark_icons}</item>
    </style>
</resources>
"#
    )
}

#[test]
fn the_window_begins_in_the_color_that_the_app_names() {
    let (day, night) = (
        "Theme.Material.Light.NoActionBar",
        "Theme.Material.NoActionBar",
    );
    assert_eq!(
        themes(&json!("#FFD60A")),
        [theme(day, "#ffd60a", true), theme(night, "#ffd60a", true)]
    );
    assert_eq!(
        themes(&json!({"light": "#fafafa", "dark": "#101418"})),
        [theme(day, "#fafafa", true), theme(night, "#101418", false)]
    );
}

#[test]
fn a_wrong_background_is_quoted_with_its_place() {
    for (value, reason) in [
        (json!("white"), "the background \"white\" is no color"),
        (
            json!({"light": "#ffffff", "dark": "#10141"}),
            "the dark background \"#10141\" is no color",
        ),
    ] {
        let mut metadata = metadata();
        table(&mut metadata)["background"] = value;
        let refused = refusal(&metadata);
        assert!(refused.contains(reason), "{refused}");
    }
}

#[test]
fn an_app_without_notifications_gets_nothing_for_them() {
    let app = App::from_metadata(&metadata(), None).expect("an app");
    let manifest = manifest(&app, true);
    for part in ["uses-permission", "receiver", "notification"] {
        assert!(!manifest.contains(part), "{part} is in\n{manifest}");
    }
}

#[test]
fn an_app_gets_what_its_notifications_need() {
    let posts = "android.permission.POST_NOTIFICATIONS";
    let starts = "android.permission.RECEIVE_BOOT_COMPLETED";
    let icon = "android:resource=\"@drawable/heart\"";
    for (value, parts, others) in [
        (json!({}), &[posts][..], &[starts, "<receiver", icon][..]),
        (
            json!({"icon": "@drawable/heart"}),
            &[posts, icon],
            &[starts, "<receiver"],
        ),
        (
            json!({"scheduled": true}),
            &[posts, starts, "dev.smudge.Reminders", "TIMEZONE_CHANGED"],
            &[icon, "EXACT_ALARM"],
        ),
    ] {
        let mut metadata = metadata();
        table(&mut metadata)["notifications"] = value;
        let app = App::from_metadata(&metadata, None).expect("an app");
        let built = manifest(&app, true);
        for part in parts {
            assert_eq!(built.matches(part).count(), 1, "{part} in\n{built}");
        }
        for other in others {
            assert!(!built.contains(other), "{other} is in\n{built}");
        }
    }
}

#[test]
fn a_permission_that_the_app_names_too_is_there_once() {
    let posts = "android.permission.POST_NOTIFICATIONS";
    let mut metadata = metadata();
    table(&mut metadata)["permissions"] = json!([posts]);
    table(&mut metadata)["notifications"] = json!({});
    let app = App::from_metadata(&metadata, None).expect("an app");
    let entries = app
        .entries(std::slice::from_ref(&app.own), true)
        .expect("nobody disagrees");
    assert_eq!(app.manifest(true, &entries).matches(posts).count(), 1);
}
