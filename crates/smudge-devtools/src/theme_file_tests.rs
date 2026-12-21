use super::stylesheet_text;

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::geometry::{Color, Size};
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorScheme, ColorToken, RadiusToken, SpaceToken};
use smudge_core::widget::panel;

fn app() -> App {
    App::new(
        AppConfig {
            viewport: Size::new(30.0, 30.0),
            scale: 1.0,
            clear_color: ColorToken::WINDOW.into(),
            repaint: RepaintMode::Damage,
        },
        panel,
    )
}

#[test]
fn writing_the_inspected_root_scope_round_trips_the_effective_tokens() {
    let mut source = app();
    source.set_color_scheme(Some(ColorScheme::Dark));
    source.add_stylesheet(Stylesheet::new().tokens(|t| {
        t.color(ColorToken::ACCENT, Color::rgba(9, 8, 7, 111))
            .color(ColorToken("brand!ink"), Color::rgb(42, 81, 130))
            .radius(RadiusToken::MEDIUM, 5.25)
            .space(SpaceToken::LARGE, 17.25);
    }));
    source.add_stylesheet(Stylesheet::parse(
        "app.css",
        r#":root {
          --css-only: #102030;
          --quoted: var(--absent, "first; --accent: blue !important");
          --grouped: var(--absent, pack(red; green !important));
          --list: var(--absent, one, two);
          --escaped\!key: red\;blue\!important;
        }"#,
    ));
    let exported = stylesheet_text("export.css", source.root_theme())
        .expect("the valid stylesheet is exportable");
    let sheet = Stylesheet::parse("export.css", &exported);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    let mut destination = app();
    destination.add_stylesheet(sheet);
    let original = source.root_theme();
    let roundtrip = destination.root_theme();
    let raw: std::collections::BTreeMap<_, _> = roundtrip.custom_properties().collect();
    assert_eq!(raw["quoted"], r#""first; --accent: blue !important""#);
    assert_eq!(raw["grouped"], "pack(red; green !important)");
    assert_eq!(raw["list"], "one, two");
    assert_eq!(raw["escaped!key"], r"red\;blue\!important");
    for (name, color) in original.colors() {
        if name != "brand!ink" {
            assert_eq!(
                roundtrip
                    .colors()
                    .find(|(other, _)| *other == name)
                    .map(|(_, c)| c),
                Some(color),
                "{name}"
            );
        }
    }
    assert_eq!(
        roundtrip.color(ColorToken("brand!ink")),
        Color::rgb(42, 81, 130)
    );
    assert_eq!(
        roundtrip.color(ColorToken("css-only")),
        Color::rgb(16, 32, 48)
    );
    assert_eq!(roundtrip.radius(RadiusToken::MEDIUM), 5.25);
    assert_eq!(roundtrip.space(SpaceToken::LARGE), 17.25);
    assert_eq!(
        roundtrip.color(ColorToken::WINDOW),
        original.color(ColorToken::WINDOW)
    );
}

#[test]
fn restarted_and_remounted_watches_leave_nothing_behind() {
    use super::{Watches, watch_stylesheet};
    use smudge_core::reactive::{Owner, RwSignal, With};

    let mut app = app();
    let mut root = None;
    app.configure(|_| root = Owner::app_root());
    let watches = Watches::of(&root.expect("the app has a root"));
    let running = || watches.list.with(Vec::len);
    let sheet = RwSignal::new(Stylesheet::new());
    let watch = || watch_stylesheet("missing.css", sheet.clone());
    for _ in 0..64 {
        app.configure(|_| drop(watch()));
        app.remount(|| {
            drop(watch());
            watch().detach();
            panel()
        });
        app.frame();
        assert_eq!(running(), 1);
        assert!(app.next_deadline().is_some());
    }
    app.remount(panel);
    assert_eq!(running(), 0);
    assert_eq!(app.next_deadline(), None);
}

#[test]
fn an_expanded_theme_that_cannot_reload_leaves_the_last_stylesheet_intact() {
    use std::fmt::Write as _;

    let mut source = app();
    let dir = std::env::temp_dir().join(format!("smudge-export-{}", std::process::id()));
    std::fs::create_dir(&dir).expect("a fresh export directory is made");
    let path = dir.join("theme.css");
    let saved = super::write_stylesheet(&dir, source.root_theme());
    assert!(saved.starts_with("Wrote the stylesheet"), "{saved}");
    let original = std::fs::read(&path).expect("the export is readable");

    let mut css = String::from(":root { --accent: red; --v0: red;");
    for i in 0..16 {
        write!(css, " --v{}: var(--v{i}) var(--v{i});", i + 1)
            .expect("writing to a string succeeds");
    }
    css.push('}');
    let sheet = Stylesheet::parse("app.css", &css);
    assert!(sheet.diagnostics().is_empty());
    source.add_stylesheet(sheet);
    assert_eq!(
        source.root_theme().color(ColorToken::ACCENT),
        Color::rgb(255, 0, 0)
    );

    let status = super::write_stylesheet(&dir, source.root_theme());
    let after = std::fs::read(&path).expect("the saved file still exists");
    std::fs::remove_file(&path).expect("the test file is removed");
    std::fs::remove_dir(&dir).expect("the test directory is empty");
    assert!(status.contains("1 MiB text limit"), "{status}");
    assert_eq!(after, original);
}

#[test]
fn computed_css_wide_keywords_cannot_replace_a_reloadable_stylesheet() {
    let dir = std::env::temp_dir().join(format!("smudge-keywords-{}", std::process::id()));
    std::fs::create_dir(&dir).expect("a fresh export directory is made");
    let path = dir.join("theme.css");
    let mut original = app();
    original.add_stylesheet(Stylesheet::parse(
        "app.css",
        r#":root { --fill: red; --quoted: "initial"; --pair: inherit unset; --word: \69 nitially; }"#,
    ));
    let saved = super::write_stylesheet(&dir, original.root_theme());
    assert!(saved.starts_with("Wrote the stylesheet"), "{saved}");
    let previous = std::fs::read_to_string(&path).expect("the stylesheet is readable");
    let mut restored = app();
    restored.add_stylesheet(Stylesheet::parse("theme.css", &previous));
    let tokens: std::collections::BTreeMap<_, _> =
        restored.root_theme().custom_properties().collect();
    assert_eq!(tokens["fill"], "red");
    assert_eq!(tokens["quoted"], r#""initial""#);
    assert_eq!(tokens["pair"], "inherit unset");
    assert_eq!(tokens["word"], r"\69 nitially");

    for keyword in [
        "initial",
        "Inherit",
        "UNSET",
        r"\69 nitial",
        r"\69 nherit",
        r"\75 nset",
    ] {
        let mut source = app();
        let css = format!(":root {{ --fill: var(--absent, {keyword}); }}");
        let sheet = Stylesheet::parse("app.css", &css);
        assert!(sheet.diagnostics().is_empty());
        source.add_stylesheet(sheet);
        assert!(
            source
                .root_theme()
                .custom_properties()
                .any(|(name, value)| name == "fill" && value == keyword)
        );
        let status = super::write_stylesheet(&dir, source.root_theme());
        assert!(
            status.contains("--fill") && status.contains("CSS-wide"),
            "{keyword}: {status}"
        );
        assert_eq!(
            std::fs::read_to_string(&path).expect("the last stylesheet is readable"),
            previous
        );
    }
    std::fs::remove_file(&path).expect("the test file is removed");
    std::fs::remove_dir(&dir).expect("the test directory is empty");
}

fn assert_refuses_changed_declarations(label: &str, value: &str) {
    let mut source = app();
    let css = format!(":root {{ --accent: red; --z: var(--absent, {value}); }}");
    let sheet = Stylesheet::parse("app.css", &css);
    assert!(sheet.diagnostics().is_empty());
    source.add_stylesheet(sheet);
    assert_eq!(
        source.root_theme().color(ColorToken::ACCENT),
        Color::rgb(255, 0, 0)
    );
    assert!(
        source
            .root_theme()
            .custom_properties()
            .any(|(name, raw)| name == "z" && raw == value)
    );

    let dir = std::env::temp_dir().join(format!("smudge-export-{label}-{}", std::process::id()));
    std::fs::create_dir(&dir).expect("a fresh export directory is made");
    let path = dir.join("theme.css");
    let previous = ":root { --accent: green; }";
    std::fs::write(&path, previous).expect("the existing stylesheet is written");
    let status = super::write_stylesheet(&dir, source.root_theme());
    let saved = std::fs::read_to_string(&path).expect("the previous stylesheet is readable");
    std::fs::remove_file(&path).expect("the test file is removed");
    std::fs::remove_dir(&dir).expect("the test directory is empty");
    assert!(status.contains("change the root declarations"), "{status}");
    assert_eq!(saved, previous);
}

#[test]
fn a_computed_value_cannot_export_an_extra_accent_declaration() {
    assert_refuses_changed_declarations("accent", "red; --accent: blue");
}

#[test]
fn a_computed_value_cannot_gain_priority_on_export() {
    assert_refuses_changed_declarations("priority", "red !important");
}

#[test]
fn a_computed_value_cannot_lose_a_trailing_semicolon_on_export() {
    assert_refuses_changed_declarations("semicolon", "red;");
}
