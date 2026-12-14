//! Native file discovery and stylesheet replacement without a window.
#![cfg(not(target_family = "wasm"))]

#[path = "../src/desktop_theme/files.rs"]
mod files;

use std::fs;
use std::path::{Path, PathBuf};

use files::Locations;
use smudge_core::style::px;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::widget::panel;
use smudge_test::Harness;

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 128, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255; 4];

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(base).expect("test storage");
        let dir = fs::canonicalize(base)
            .expect("test storage location")
            .join(format!("theme-{name}-{}", std::process::id()));
        fs::create_dir(&dir).expect("fresh test directory");
        Self(dir)
    }

    fn file(&self, name: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().expect("fixture parent")).expect("fixture directory");
        fs::write(&path, text).expect("fixture contents");
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn explicit(path: &Path) -> Locations {
    Locations::from_env(|key| (key == "SMUDGE_THEME").then(|| path.as_os_str().to_owned()))
}

fn window() -> Harness {
    Harness::new(40.0, 24.0, 1.0, || {
        panel()
            .row()
            .child(panel().style_name("tile").width(px(20.0)).height(px(20.0)))
    })
}

fn pixel(h: &mut Harness, expected: [u8; 4]) {
    h.frame();
    assert_eq!(h.pixel(12, 12), Some(expected));
    h.assert_matches_full_repaint();
}

#[cfg(unix)]
fn xdg(f: &Fixture) -> Locations {
    Locations::discover("linux", |key| match key {
        "XDG_CONFIG_DIRS" => {
            Some(std::env::join_paths([f.0.join("a"), f.0.join("b")]).expect("two root paths"))
        }
        "XDG_CONFIG_HOME" => Some(f.0.join("home").into_os_string()),
        _ => None,
    })
}

#[cfg(unix)]
#[test]
fn user_theme_beats_first_system_directory_then_deletion_restores_lower_priorities() {
    let f = Fixture::new("priority");
    let b = f.file("b/smudge/theme.css", "tile { background: red }");
    let a = f.file("a/smudge/theme.css", "tile { background: green }");
    let home = f.file("home/smudge/theme.css", "tile { background: blue }");
    let locations = xdg(&f);
    let mut h = window();
    for (remove, expected) in [
        (None, BLUE),
        (Some(home), GREEN),
        (Some(a), RED),
        (Some(b), WHITE),
    ] {
        if let Some(path) = remove {
            fs::remove_file(path).expect("remove one source");
        }
        let mut watched = Vec::new();
        locations.apply(h.app(), |path| watched.push(path.to_owned()));
        assert_eq!(watched.len(), 3);
        pixel(&mut h, expected);
    }
}

#[test]
fn imports_follow_each_parent_and_only_desktop_important_overrides_app_styles() {
    let f = Fixture::new("nested");
    let root = f.file("theme.css", "@import 'parts/palette.css';");
    f.file(
        "parts/palette.css",
        "@import '../theme.css'; @import 'color.css';",
    );
    let imported = f.file("parts/color.css", "tile { background: red }");
    let mut h = window();
    let locations = explicit(&root);
    locations.apply(h.app(), |_| {});
    pixel(&mut h, RED);
    h.app()
        .add_stylesheet(Stylesheet::parse("app.css", "tile { background: blue }"));
    pixel(&mut h, BLUE);
    h.app().add_stylesheet(Stylesheet::parse(
        "app.css",
        "tile { background: green !important }",
    ));
    f.file("parts/color.css", "tile { background: red !important; width: 4px !important; height: var(--bad, 4px) !important; inset: 1px }
        @media (prefers-color-scheme: dark) { tile { max-width: 1px !important } }");
    let mut tracked = Vec::new();
    locations.apply(h.app(), |path| tracked.push(path.to_owned()));
    assert!(tracked.contains(&imported));
    pixel(&mut h, RED);
    #[cfg(feature = "_devtools")]
    {
        let status = h.app().desktop_theme_status();
        assert_eq!(
            status.paths,
            [root, f.0.join("parts/palette.css"), imported]
        );
        let diagnostics = status.diagnostics;
        assert_eq!(diagnostics.len(), 5, "{diagnostics:?}");
        assert!(diagnostics[0].message.contains("import cycle"));
        for (error, name) in diagnostics[1..]
            .iter()
            .zip(["width", "height", "inset", "max-width"])
        {
            assert!(error.source.ends_with("color.css"));
            assert!(error.message.contains(name), "{error}");
        }
    }
    h.app()
        .set_color_scheme(Some(smudge_core::theme::ColorScheme::Dark));
    pixel(&mut h, RED);
    let disabled = explicit(Path::new("none"));
    assert!(disabled.is_empty());
    disabled.apply(h.app(), |_| panic!("disabled theme accessed a path"));
    pixel(&mut h, GREEN);
    #[cfg(feature = "_devtools")]
    assert_eq!(h.app().desktop_theme_status(), Default::default());
}

#[test]
fn desktop_variables_keep_typed_app_lookups_safe_without_typing_css_values() {
    use smudge_core::geometry::Color;
    use smudge_core::theme::{ColorScheme, ColorToken, RadiusToken, SpaceToken};

    const CANVAS: ColorToken = ColorToken("canvas-bg");
    const LOCAL: ColorToken = ColorToken("local-ink");
    const CORNER: RadiusToken = RadiusToken("card-corner");
    const GAP: SpaceToken = SpaceToken("card-gap");
    let f = Fixture::new("typed");
    let root = f.file(
        "theme.css",
        ":root {
        --canvas-bg: 9px !important;
        --card-corner: red !important;
        --card-gap: var(--card-corner) !important;
    }
    .length { min-width: var(--canvas-bg); }",
    );
    let locations = explicit(&root);
    let mut clear = Harness::with_clear_color(10.0, 10.0, 1.0, CANVAS, panel);
    clear.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.color(CANVAS, Color::WHITE);
    }));
    locations.apply(clear.app(), |_| {});
    assert_eq!(clear.frame().clear_color, Color::WHITE);

    let blue = Color::rgb(0, 0, 255);
    let mut h = Harness::with_clear_color(60.0, 20.0, 1.0, CANVAS, move || {
        let tile = || panel().width(px(20.0)).height(px(20.0)).text_color(blue);
        panel()
            .row()
            .child(tile().background(CANVAS))
            .child(tile().class("css"))
            .child(
                panel()
                    .class("length")
                    .height(px(20.0))
                    .background(Color::rgb(0, 128, 0)),
            )
    });
    h.app().bind_stylesheet(|| {
        Stylesheet::new()
            .tokens(|t| {
                t.color(CANVAS, Color::WHITE)
                    .color(LOCAL, Color::WHITE)
                    .radius(CORNER, 3.0)
                    .space(GAP, 7.0);
            })
            .tokens_for(ColorScheme::Dark, |t| {
                t.color(CANVAS, Color::BLACK);
            })
    });
    locations.apply(h.app(), |_| {});
    assert_eq!(h.frame().clear_color, Color::WHITE);
    assert_eq!(h.pixel(10, 10), Some(WHITE));
    assert_eq!(h.pixel(45, 10), Some(GREEN));
    assert_eq!(h.pixel(55, 10), Some(WHITE));
    assert_eq!(h.app().root_theme().radius(CORNER), 3.0);
    assert_eq!(h.app().root_theme().space(GAP), 7.0);
    h.app().set_color_scheme(Some(ColorScheme::Dark));
    assert_eq!(h.frame().clear_color, Color::BLACK);
    #[cfg(feature = "_devtools")]
    {
        let errors = h.app().desktop_theme_status().diagnostics;
        assert_eq!(errors.len(), 3, "{errors:?}");
        assert!(errors.iter().all(|d| d.message.contains("typed app token")));
    }

    f.file(
        "theme.css",
        ":root { color: red; --canvas-bg: currentColor !important; }",
    );
    locations.apply(h.app(), |_| {});
    h.app().add_stylesheet(Stylesheet::parse(
        "app.css",
        ":root {
        --canvas-bg: green !important; --local-ink: 9px !important;
    } .css { background: var(--canvas-bg) }",
    ));
    assert_eq!(h.frame().clear_color, Color::rgb(255, 0, 0));
    assert_eq!(h.pixel(10, 10), Some(BLUE));
    assert_eq!(h.pixel(30, 10), Some(BLUE));
    h.assert_matches_full_repaint();
    #[cfg(feature = "_devtools")]
    assert!(h.app().desktop_theme_status().diagnostics.is_empty());
    let invalid_app_token = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        h.app().root_theme().color(LOCAL)
    }));
    if cfg!(debug_assertions) {
        let error = invalid_app_token.expect_err("an invalid app token is a programming error");
        assert!(
            error
                .downcast_ref::<String>()
                .is_some_and(|message| message.contains("local-ink"))
        );
    } else {
        assert_eq!(
            invalid_app_token.expect("release fallback"),
            Color::rgb(255, 0, 255)
        );
    }
}

#[test]
fn desktop_shadow_of_plain_css_falls_back_only_for_incompatible_rust_lookups() {
    use smudge_core::geometry::Color;
    use smudge_core::theme::{ColorToken, RadiusToken, SpaceToken};

    const CANVAS: ColorToken = ColorToken("canvas-bg");
    let f = Fixture::new("plain");
    let root = f.file(
        "theme.css",
        ":root { --canvas-bg: 9px !important; --gutter: red !important; }",
    );
    let locations = explicit(&root);
    let mut clear = Harness::with_clear_color(10.0, 10.0, 1.0, CANVAS, panel);
    clear.app().add_stylesheet(Stylesheet::parse(
        "app.css",
        ":root { --canvas-bg: #fff; --gutter: 3px; }",
    ));
    assert_eq!(clear.frame().clear_color, Color::WHITE);
    locations.apply(clear.app(), |_| {});
    assert_eq!(clear.frame().clear_color, Color::WHITE);
    assert_eq!(clear.app().root_theme().space(SpaceToken("canvas-bg")), 9.0);
    assert_eq!(clear.app().root_theme().space(SpaceToken("gutter")), 3.0);
    assert_eq!(clear.app().root_theme().radius(RadiusToken("gutter")), 3.0);
    assert_eq!(
        clear.app().root_theme().color(ColorToken("gutter")),
        Color::rgb(255, 0, 0)
    );

    let mut h = Harness::with_clear_color(40.0, 20.0, 1.0, CANVAS, || {
        let tile = || panel().height(px(20.0)).width(px(20.0)).background(CANVAS);
        panel()
            .row()
            .child(tile().text_color(Color::rgb(0, 0, 255)))
            .child(tile().class("other"))
    });
    h.app().add_stylesheet(Stylesheet::parse(
        "app.css",
        ":root { color: red; --ink: currentColor; --canvas-bg: var(--ink); }
         .other { --canvas-bg: green; }",
    ));
    locations.apply(h.app(), |_| {});
    assert_eq!(h.frame().clear_color, Color::rgb(255, 0, 0));
    assert_eq!(h.pixel(10, 10), Some(BLUE));
    assert_eq!(h.pixel(30, 10), Some(GREEN));
    h.assert_matches_full_repaint();
    f.file("theme.css", ":root { --canvas-bg: white !important; }");
    locations.apply(h.app(), |_| {});
    assert_eq!(h.frame().clear_color, Color::WHITE);
    assert_eq!(h.pixel(10, 10), Some(WHITE));
    assert_eq!(h.pixel(30, 10), Some(GREEN));
    h.assert_matches_full_repaint();
}

#[test]
fn dropping_structure_does_not_change_the_same_sheet_registered_by_the_app() {
    let shared = Stylesheet::parse("shared", "tile { width: 4px !important; background: red; }");
    let mut h = window();
    h.app().set_desktop_stylesheets(vec![shared.clone()]);
    pixel(&mut h, RED);
    h.app().add_stylesheet(shared);
    pixel(&mut h, WHITE);
}

#[test]
fn import_depth_and_combined_text_limits_preserve_rules_before_the_stop() {
    let f = Fixture::new("limits");
    f.file("base.css", "tile { background: red }");
    f.file("0.css", "@import 'base.css'; @import '1.css';");
    for depth in 1..=8 {
        f.file(
            &format!("{depth}.css"),
            format!("@import '{}.css';", depth + 1),
        );
    }
    let mut h = window();
    let mut watched = Vec::new();
    let locations = explicit(&f.0.join("0.css"));
    locations.apply(h.app(), |path| watched.push(path.to_owned()));
    assert_eq!(watched.len(), 10);
    assert!(!watched.contains(&f.0.join("9.css")));
    pixel(&mut h, RED);
    #[cfg(feature = "_devtools")]
    assert!(
        h.app()
            .desktop_theme_status()
            .diagnostics
            .iter()
            .any(|d| d.message.contains("import nesting limit"))
    );
    let root = "@import 'wide.css';";
    f.file("0.css", root);
    let mut wide = "tile { background: blue }".to_owned();
    wide.push_str(&" ".repeat(1024 * 1024 - root.len() - wide.len() - 1));
    wide.push_str("🌊🌊 tile { background: red }");
    f.file("wide.css", wide);
    locations.apply(h.app(), |_| {});
    pixel(&mut h, BLUE);
    #[cfg(feature = "_devtools")]
    assert!(
        h.app()
            .desktop_theme_status()
            .diagnostics
            .iter()
            .any(|d| d.message.contains("1 MiB"))
    );
}

#[cfg(unix)]
#[test]
fn aliases_and_missing_imports_are_tracked_before_each_read() {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;

    let f = Fixture::new("alias");
    let dir = f.0.join(std::ffi::OsStr::from_bytes(b"non\xff"));
    fs::create_dir(&dir).expect("native path");
    let real = dir.join("real.css");
    let alias = f.0.join("theme.css");
    let child = dir.join("child.css");
    fs::write(&real, "@import 'child.css';").expect("root");
    symlink(&real, &alias).expect("theme link");
    let mut h = window();
    let mut watched = Vec::new();
    explicit(&alias).apply(h.app(), |path| {
        watched.push(path.to_owned());
        if path == child {
            fs::write(path, "tile { background: green }").expect("created before read");
        }
    });
    assert_eq!(watched, [alias, real, child]);
    pixel(&mut h, GREEN);
}

fn captured_sheet_warnings(test: &str) -> Option<String> {
    const CHILD: &str = "SMUDGE_SHEET_IDENTITY_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return None;
    }
    let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, "1")
        .output()
        .expect("run sheet identity fixture");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    Some(stderr.into_owned())
}

#[test]
fn registering_a_desktop_sheet_as_an_app_sheet_does_not_repeat_parse_warnings() {
    if let Some(stderr) = captured_sheet_warnings(
        "registering_a_desktop_sheet_as_an_app_sheet_does_not_repeat_parse_warnings",
    ) {
        assert_eq!(stderr.matches("shared.css:").count(), 1, "{stderr}");
        return;
    }
    let sheet = Stylesheet::parse("shared.css", "tile { typo: 1; }");
    let mut h = window();
    h.app().set_desktop_stylesheets(vec![sheet.clone()]);
    h.app().add_stylesheet(sheet);
}

#[cfg(feature = "_devtools")]
#[test]
fn reused_parse_errors_stay_in_status_without_spending_reload_warning_slots() {
    if let Some(stderr) = captured_sheet_warnings(
        "reused_parse_errors_stay_in_status_without_spending_reload_warning_slots",
    ) {
        assert_eq!(stderr.matches("shared.css:").count(), 3, "{stderr}");
        assert_eq!(
            stderr.matches("structural property 'width'").count(),
            2,
            "{stderr}"
        );
        assert_eq!(stderr.matches("other.css:").count(), 19, "{stderr}");
        assert_eq!(
            stderr.matches("1 more desktop theme diagnostics").count(),
            1,
            "{stderr}"
        );
        assert_eq!(stderr.matches("reload.css:").count(), 2, "{stderr}");
        return;
    }
    let mut h = window();
    let shared = Stylesheet::parse("shared.css", "tile { typo: 1; width: 4px; }");
    h.app().set_desktop_stylesheets(vec![shared.clone()]);
    let first = h.app().desktop_theme_status().diagnostics;
    assert_eq!(first.len(), 2);
    let other = Stylesheet::parse("other.css", &"tile { bogus: 1; }".repeat(20));
    h.app().set_desktop_stylesheets(vec![shared, other]);
    let next = h.app().desktop_theme_status().diagnostics;
    assert_eq!(next.len(), 22);
    assert_eq!(next[..2], first);
    let f = Fixture::new("reload");
    let locations = explicit(&f.file("reload.css", "tile { typo: 1; }"));
    for _ in 0..2 {
        locations.apply(h.app(), |_| {});
        assert_eq!(h.app().desktop_theme_status().diagnostics.len(), 1);
    }
}

#[cfg(all(feature = "_devtools", unix))]
#[test]
fn read_parse_structure_and_resolution_share_one_warning_budget_per_load() {
    const CHILD: &str = "SMUDGE_THEME_DIAGNOSTIC_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "read_parse_structure_and_resolution_share_one_warning_budget_per_load",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .expect("run diagnostic fixture");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert_eq!(stderr.lines().count(), 24, "{stderr}");
        assert!(
            stderr
                .lines()
                .next()
                .is_some_and(|line| line.contains("missing.css"))
        );
        assert!(
            stderr.contains("5 more desktop theme diagnostics"),
            "{stderr}"
        );
        assert!(stderr.contains("app.css:"), "{stderr}");
        return;
    }
    let f = Fixture::new("warnings");
    let mut h = window();
    explicit(&f.0.join("missing.css")).apply(h.app(), |_| {});
    let first = h.app().desktop_theme_status();
    assert_eq!(first.diagnostics.len(), 1);
    assert!(first.paths.is_empty());
    explicit(&f.0).apply(h.app(), |_| {});
    assert!(
        h.app().desktop_theme_status().diagnostics[0]
            .message
            .contains("regular file")
    );
    f.file("b/smudge/theme.css", [0xff]);
    let css = format!(
        "@import '\\a missing.css'; :root {{ --accent: nonsense; }} tile {{ {} width: 2px; height: 2px; inset: 1px; background: var(--missing); }}",
        "bogus: 1; ".repeat(18)
    );
    let valid = f.file("home/smudge/theme.css", css);
    xdg(&f).apply(h.app(), |_| {});
    h.frame();
    let status = h.app().desktop_theme_status();
    assert_eq!(status.paths, [valid]);
    assert_eq!(status.diagnostics.len(), 25, "{:?}", status.diagnostics);
    assert!(status.diagnostics[0].message.contains("could not read"));
    assert!(status.diagnostics[1].message.contains("could not import"));
    h.app()
        .add_stylesheet(Stylesheet::parse("app.css", "tile { typo: 1; }"));
    assert_eq!(h.app().desktop_theme_status(), status);
}

#[cfg(feature = "_devtools")]
#[test]
fn late_state_diagnostics_are_deduplicated_and_replaced_with_their_sheet() {
    use smudge_core::geometry::Point;

    let mut h = window();
    let css = "tile:hover { background: var(--absent); }";
    let shared = Stylesheet::parse("same.css", css);
    h.app().add_stylesheet(shared.clone());
    h.app().set_desktop_stylesheets(vec![shared.clone()]);
    h.frame();
    assert!(h.app().desktop_theme_status().diagnostics.is_empty());
    for x in [12.0, 30.0, 12.0] {
        h.move_to(Point { x, y: 12.0 });
        h.frame();
        assert_eq!(h.app().desktop_theme_status().diagnostics.len(), 1);
    }
    h.app().set_desktop_stylesheets(Vec::new());
    assert!(h.app().desktop_theme_status().diagnostics.is_empty());
    h.app().set_desktop_stylesheets(vec![shared]);
    assert_eq!(h.app().desktop_theme_status().diagnostics.len(), 1);
}
