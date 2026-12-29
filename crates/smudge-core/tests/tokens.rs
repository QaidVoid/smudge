//! Scoped stylesheet token behavior through app frames.

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::geometry::{Color, Size};
use smudge_core::reactive::{RwSignal, prelude::*};
use smudge_core::style::px;
use smudge_core::stylesheet::Stylesheet;
use smudge_core::theme::{ColorScheme, ColorToken, RadiusToken, SpaceToken, Theme};
use smudge_core::widget::{Panel, panel};
use smudge_core::{element::Element, window};
use smudge_test::Harness;

fn tile() -> Element<Panel> {
    panel().style_name("tile").width(px(20.0)).height(px(20.0))
}

fn sheet(css: &str) -> Stylesheet {
    let sheet = Stylesheet::parse("tokens.css", css);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    sheet
}

fn clear_app_with(build: impl FnOnce() -> Element<Panel>) -> App {
    App::new(
        AppConfig {
            viewport: Size {
                width: 20.0,
                height: 20.0,
            },
            scale: 1.0,
            clear_color: ColorToken::WINDOW.into(),
            repaint: RepaintMode::Damage,
        },
        build,
    )
}

fn clear_app() -> App {
    clear_app_with(panel)
}

#[test]
fn child_inherits_a_computed_alias_until_it_declares_its_own() {
    let root_changed = RwSignal::new(false);
    let read = root_changed.clone();
    let mut h = Harness::new(80.0, 20.0, 1.0, || {
        panel().row().child(tile().class("alias")).child(
            panel()
                .class("sidebar")
                .row()
                .child(tile().background(ColorToken::ACCENT))
                .child(tile().class("alias"))
                .child(tile().class("alias").class("restates")),
        )
    });
    h.app().bind_stylesheet(move || {
        sheet(if read.get() {
            ":root { --accent: blue; --alias: var(--accent); }"
        } else {
            ":root { --accent: red; --alias: var(--accent); }"
        })
    });
    h.app().add_stylesheet(sheet(
        ".sidebar { --accent: green; } .alias { background: var(--alias); }
         .restates { --alias: var(--accent); }",
    ));
    for (changed, root) in [(false, [255, 0, 0, 255]), (true, [0, 0, 255, 255])] {
        root_changed.set(changed);
        h.frame();
        assert_eq!(h.pixel(10, 10), Some(root));
        assert_eq!(h.pixel(30, 10), Some([0, 128, 0, 255]));
        assert_eq!(h.pixel(50, 10), Some(root));
        assert_eq!(h.pixel(70, 10), Some([0, 128, 0, 255]));
    }
}

#[test]
fn scoped_tokens_change_only_consulting_paint_and_affected_layout() {
    let changed = RwSignal::new(false);
    let class = changed.clone();
    let mut h = Harness::new(100.0, 40.0, 1.0, move || {
        panel()
            .row()
            .child(tile().background(ColorToken::ACCENT))
            .child(
                panel()
                    .class("scope")
                    .class_if("changed", move || class.get())
                    .row()
                    .gap(SpaceToken::SMALL)
                    .child(
                        tile()
                            .background(ColorToken::ACCENT)
                            .corner_radius(RadiusToken::MEDIUM),
                    )
                    .child(tile().background(Color::BLACK)),
            )
    });
    h.app().add_stylesheet(sheet(
        ".scope { --accent: red; --radius-medium: 0px; --space-small: 4px; }
         .scope.changed { --accent: blue; --radius-medium: 10px; }",
    ));
    h.frame();
    assert_eq!(h.pixel(21, 1), Some([255, 0, 0, 255]));
    assert_eq!(h.pixel(44, 5), Some([0, 0, 0, 255]));
    changed.set(true);
    let frame = h.frame();
    assert_eq!(frame.nodes_painted, 1);
    assert_eq!(h.pixel(21, 1), Some([255, 255, 255, 255]));
    assert_eq!(h.pixel(30, 10), Some([0, 0, 255, 255]));
    h.app()
        .add_stylesheet(sheet(".scope { --space-small: 12px; }"));
    h.frame();
    assert_eq!(h.pixel(44, 5), Some([255, 255, 255, 255]));
    assert_eq!(h.pixel(53, 5), Some([0, 0, 0, 255]));
}

#[test]
fn variables_check_fallback_and_reset_invalid_winning_declarations() {
    let mut h = Harness::new(60.0, 20.0, 1.0, || {
        panel()
            .row()
            .child(tile().class("cycle"))
            .child(tile().class("missing"))
            .child(tile().class("empty"))
    });
    h.app().add_stylesheet(sheet(
        ":root { --a: var(--b, blue); --b: var(--a, red); --empty: ; }
         .cycle { background: var(--a, green); }
         .missing { background: red; background: var(--missing); }
         .empty { background: var(--empty, blue); }",
    ));
    h.frame();
    assert_eq!(h.pixel(10, 10), Some([0, 128, 0, 255]));
    assert_eq!(h.pixel(30, 10), Some([255, 255, 255, 255]));
    assert_eq!(h.pixel(50, 10), Some([255, 255, 255, 255]));
}

#[test]
fn media_reads_system_override_and_motion_and_clear_color_follows_root() {
    let mut app = clear_app();
    let sheet = Stylesheet::new()
        .tokens(|t| {
            t.color(ColorToken::WINDOW, Color::WHITE);
        })
        .tokens_for(ColorScheme::Dark, |t| {
            t.color(ColorToken::WINDOW, Color::BLACK);
        });
    app.add_stylesheet(sheet);
    app.add_stylesheet(self::sheet(
        "@media (prefers-color-scheme: dark) and (prefers-reduced-motion: reduce),
                (prefers-contrast: more) { :root { --window: red; } }",
    ));
    assert_eq!(window::color_scheme(), ColorScheme::Light);
    assert!(app.wants_system_reduced_motion());
    assert_eq!(app.frame().clear_color, Color::WHITE);
    app.set_system_color_scheme(Some(ColorScheme::Dark));
    assert!(app.needs_frame());
    let frame = app.frame();
    assert!(frame.full);
    assert_eq!(frame.clear_color, Color::BLACK);
    app.set_system_reduced_motion(true);
    assert_eq!(app.frame().clear_color, Color::rgb(255, 0, 0));
    app.set_color_scheme(Some(ColorScheme::Light));
    assert_eq!(app.frame().clear_color, Color::WHITE);
    app.set_system_color_scheme(None);
    app.set_color_scheme(None);
    assert_eq!(app.frame().clear_color, Color::WHITE);
    assert!(!app.needs_frame());
}

/// The relative luminance of an opaque sRGB color, as the Web Content
/// Accessibility Guidelines define it.
fn luminance(color: Color) -> f64 {
    let channel = |value: u8| {
        let value = f64::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
}

/// The contrast ratio of two opaque colors, never below 1.
fn contrast(first: Color, second: Color) -> f64 {
    let (first, second) = (luminance(first), luminance(second));
    let (lighter, darker) = (first.max(second), first.min(second));
    (lighter + 0.05) / (darker + 0.05)
}

const STATUS_COLORS: [(ColorToken, ColorToken); 4] = [
    (ColorToken::SUCCESS, ColorToken::SUCCESS_SURFACE),
    (ColorToken::INFO, ColorToken::INFO_SURFACE),
    (ColorToken::WARNING, ColorToken::WARNING_SURFACE),
    (ColorToken::ERROR, ColorToken::ERROR_SURFACE),
];

#[test]
fn the_kind_colors_keep_their_contrast_in_both_themes() {
    for theme in [Theme::light(), Theme::dark()] {
        let surface = theme.color(ColorToken::SURFACE);
        let text = theme.color(ColorToken::TEXT);
        for (border, background) in STATUS_COLORS {
            let (border, background) = (theme.color(border), theme.color(background));
            assert!(
                contrast(border, surface) >= 3.0,
                "the border {border:?} stands out from {surface:?}"
            );
            assert!(
                contrast(text, background) >= 4.5,
                "the text {text:?} reads on {background:?}"
            );
        }
    }
}

#[test]
fn the_system_accent_repaints_live_tokens_and_resets_to_the_effective_scheme() {
    let mut h = Harness::new(80.0, 20.0, 1.0, || {
        panel()
            .row()
            .child(tile().background(ColorToken::ACCENT))
            .child(tile().class("hover"))
            .child(tile().background(ColorToken::ACCENT_PRESSED))
            .child(tile().class("ink"))
    });
    h.app().add_stylesheet(sheet(
        ".hover { background: var(--accent-hover); } .ink { background: AccentColorText; }",
    ));
    h.frame();
    h.app().set_system_accent(Some(Color::rgba(34, 136, 0, 0)));
    assert!(h.app().needs_frame());
    assert!(!h.frame().layout_ran);
    for (x, rgb) in [
        (10, [34, 136, 0, 255]),
        (30, [68, 151, 52, 255]),
        (50, [96, 165, 83, 255]),
        (70, [0, 0, 0, 255]),
    ] {
        assert_eq!(h.pixel(x, 10), Some(rgb));
    }
    assert_eq!(
        h.app().root_theme().color(ColorToken::SELECTION),
        Color::rgba(34, 136, 0, 96)
    );
    h.assert_matches_full_repaint();
    h.app().set_system_accent(Some(Color::rgb(34, 136, 0)));
    assert!(!h.app().needs_frame());
    h.app().set_system_color_scheme(Some(ColorScheme::Dark));
    h.frame();
    assert_eq!(h.pixel(10, 10), Some([34, 136, 0, 255]));
    h.app().set_color_scheme(Some(ColorScheme::Light));
    h.app().set_system_accent(None);
    h.frame();
    assert_eq!(h.pixel(10, 10), Some([0, 95, 204, 255]));
    assert_eq!(h.pixel(70, 10), Some([255; 4]));
    h.app().set_color_scheme(None);
    h.frame();
    assert_eq!(h.pixel(10, 10), Some([77, 163, 255, 255]));
    assert_eq!(h.pixel(70, 10), Some([0, 0, 0, 255]));
    h.assert_matches_full_repaint();
}

#[test]
fn a_root_brand_derives_its_own_states_without_masking_system_colors() {
    let mut h = Harness::new(60.0, 20.0, 1.0, || {
        panel()
            .row()
            .child(tile().background(ColorToken::ACCENT))
            .child(tile().class("system"))
            .child(tile().background(ColorToken("system-ink")))
    });
    h.app().add_stylesheet(sheet(
        ":root { --accent: #228800; --system-ink: AccentColorText; }
         .system { background: AccentColor; }",
    ));
    for (accent, ink) in [(Color::BLACK, Color::WHITE), (Color::WHITE, Color::BLACK)] {
        h.app().set_system_accent(Some(accent));
        h.frame();
        assert_eq!(h.pixel(10, 10), Some([34, 136, 0, 255]));
        assert_eq!(h.pixel(30, 10), Some([accent.r, accent.g, accent.b, 255]));
        assert_eq!(h.pixel(50, 10), Some([ink.r, ink.g, ink.b, 255]));
        let theme = h.app().root_theme();
        assert_eq!(theme.color(ColorToken::ACCENT_TEXT), Color::BLACK);
        assert_eq!(
            theme.color(ColorToken::ACCENT_HOVER),
            Color::rgb(68, 151, 52)
        );
        assert_eq!(
            theme.color(ColorToken::ACCENT_PRESSED),
            Color::rgb(96, 165, 83)
        );
        assert_eq!(
            theme.color(ColorToken::SELECTION),
            Color::rgba(34, 136, 0, 96)
        );
        h.assert_matches_full_repaint();
    }
}

#[test]
fn changing_contrast_switches_media_in_both_directions_and_restores_the_palette() {
    let mut h = Harness::new(40.0, 20.0, 1.0, || {
        panel()
            .row()
            .child(tile())
            .child(tile().background(ColorToken::BORDER))
    });
    h.app().add_stylesheet(sheet(
        "@media (prefers-contrast: no-preference) { tile { background: blue; } }
         @media (prefers-contrast: more) { tile { background: red; } }
         @media (prefers-contrast: more) and (prefers-color-scheme: dark) {
             tile { background: lime; }
         }",
    ));
    h.frame();
    assert_eq!(h.pixel(10, 10), Some([0, 0, 255, 255]));
    h.app().set_system_contrast(true);
    assert!(h.app().needs_frame());
    assert!(!h.frame().layout_ran);
    assert_eq!(h.pixel(10, 10), Some([255, 0, 0, 255]));
    assert_ne!(h.pixel(30, 10), Some([204, 204, 204, 255]));
    h.app().set_system_contrast(true);
    assert!(!h.app().needs_frame());
    h.app().set_color_scheme(Some(ColorScheme::Dark));
    h.frame();
    assert_eq!(h.pixel(10, 10), Some([0, 255, 0, 255]));
    assert_ne!(h.pixel(30, 10), Some([68, 68, 68, 255]));
    h.app().set_system_contrast(false);
    h.frame();
    assert_eq!(h.pixel(10, 10), Some([0, 0, 255, 255]));
    assert_eq!(h.pixel(30, 10), Some([68, 68, 68, 255]));
    h.assert_matches_full_repaint();
}

fn assert_contrast(theme: &Theme, foreground: ColorToken, background: ColorToken, minimum: f64) {
    let fg = theme.color(foreground);
    let bg = theme.color(background);
    assert_eq!((fg.a, bg.a), (255, 255));
    let ratio = contrast(fg, bg);
    assert!(
        ratio >= minimum,
        "{foreground:?} {fg:?} on {background:?} {bg:?} gives {ratio:.4}, below {minimum}"
    );
}

#[test]
fn high_contrast_palettes_cover_all_text_controls_and_status_surfaces() {
    let mut app = clear_app();
    app.set_system_contrast(true);
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        app.set_color_scheme(Some(scheme));
        app.frame();
        let theme = app.root_theme();
        for surface in [
            ColorToken::SURFACE,
            ColorToken::SURFACE_HOVER,
            ColorToken::SURFACE_SELECTED,
        ] {
            for foreground in [
                ColorToken::TEXT,
                ColorToken::TEXT_MUTED,
                ColorToken::LINK,
                ColorToken::ERROR,
                ColorToken::SUCCESS,
                ColorToken::INFO,
                ColorToken::WARNING,
                ColorToken::CODE_KEYWORD,
                ColorToken::CODE_STRING,
                ColorToken::CODE_COMMENT,
                ColorToken::CODE_FUNCTION,
                ColorToken::CODE_TYPE,
                ColorToken::CODE_NUMBER,
            ] {
                assert_contrast(theme, foreground, surface, 7.0);
            }
            for foreground in [ColorToken::BORDER, ColorToken::FOCUS_RING] {
                assert_contrast(theme, foreground, surface, 4.5);
            }
        }
        for (foreground, surface) in STATUS_COLORS {
            assert_contrast(theme, foreground, surface, 7.0);
        }
    }
}

#[test]
fn accent_text_stays_readable_in_all_states_across_hues_and_lightnesses() {
    let mut app = clear_app();
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        app.set_color_scheme(Some(scheme));
        let samples = (0..360).step_by(10).flat_map(|hue| {
            [0.1, 0.25, 0.4, 0.5, 0.6, 0.75, 0.9]
                .map(move |lightness| Some(Color::hsl(hue as f32, 1.0, lightness)))
        });
        for accent in [
            None,
            Some(Color::rgb(34, 136, 0)),
            Some(Color::BLACK),
            Some(Color::WHITE),
        ]
        .into_iter()
        .chain(samples)
        {
            app.set_system_accent(accent);
            let theme = app.root_theme();
            let fill = theme.color(ColorToken::ACCENT);
            if let Some(accent) = accent {
                assert_eq!(fill, accent);
            }
            let ink = if contrast(fill, Color::WHITE) >= contrast(fill, Color::BLACK) {
                Color::WHITE
            } else {
                Color::BLACK
            };
            assert_eq!(theme.color(ColorToken::ACCENT_TEXT), ink);
            for token in [
                ColorToken::ACCENT,
                ColorToken::ACCENT_HOVER,
                ColorToken::ACCENT_PRESSED,
            ] {
                assert_contrast(theme, ColorToken::ACCENT_TEXT, token, 4.5);
            }
        }
    }
}

#[test]
fn broken_builtin_tokens_keep_palette_and_report_one_warning_each() {
    const CHILD: &str = "SMUDGE_TOKENS_DIAGNOSTIC_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let mut app = clear_app();
        app.set_color_scheme(Some(ColorScheme::Dark));
        app.set_desktop_stylesheets(vec![sheet(
            ":root { --accent: nonsense; --radius-medium: var(--radius-medium); }",
        )]);
        app.frame();
        assert_eq!(
            app.root_theme().color(ColorToken::ACCENT),
            Theme::dark().color(ColorToken::ACCENT)
        );
        assert_eq!(
            app.root_theme().radius(RadiusToken::MEDIUM),
            Theme::dark().radius(RadiusToken::MEDIUM)
        );
        for color in ["#11223344", "#11223355", "#11223344"] {
            app.add_stylesheet(sheet(&format!(":root {{ --window: {color}; }}")));
            let frame = app.frame();
            assert_eq!(frame.clear_color, Color::rgb(17, 34, 51));
        }
        return;
    }
    let output =
        std::process::Command::new(std::env::current_exe().expect("fixture setup succeeds"))
            .args([
                "--exact",
                "broken_builtin_tokens_keep_palette_and_report_one_warning_each",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .expect("fixture setup succeeds");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(stderr.matches("tokens.css:").count(), 2, "{stderr}");
    assert_eq!(stderr.matches("drawing it opaque").count(), 2, "{stderr}");
}

#[test]
fn bundled_stylesheet_parses_without_diagnostics() {
    sheet(include_str!("../src/default.css"));
}

#[test]
fn hover_stays_pinned_when_token_spacing_shrinks_the_hit_rectangle() {
    use smudge_core::geometry::Point;
    use smudge_core::style::Align;

    for ancestor in [false, true] {
        let mut h = Harness::new(100.0, 60.0, 1.0, || {
            panel().align_items(Align::Start).child(
                panel().class("host").align_items(Align::Start).child(
                    panel()
                        .class("tile")
                        .align_items(Align::Start)
                        .padding(SpaceToken::SMALL)
                        .child(tile()),
                ),
            )
        });
        h.app().add_stylesheet(sheet(if ancestor {
            ".host { --space-small: 8px; } .tile { background: red; }
             .host:hover { --space-small: 0px; } .host:hover .tile { background: green; }"
        } else {
            ".tile { --space-small: 8px; background: red; }
             .tile:hover { --space-small: 0px; background: green; }"
        }));
        h.frame();
        let pointer = Point { x: 30.0, y: 10.0 };
        assert_eq!(h.pixel(30, 10), Some([255, 0, 0, 255]));
        h.move_to(pointer);
        h.frame();
        h.frame();
        assert_eq!(
            h.pixel(10, 10),
            Some([0, 128, 0, 255]),
            "ancestor={ancestor}"
        );
        assert_eq!(
            h.pixel(30, 10),
            Some([255, 255, 255, 255]),
            "ancestor={ancestor}"
        );
        h.move_to(Point { x: 90.0, y: 10.0 });
        h.frame();
        assert_eq!(h.pixel(30, 10), Some([255, 0, 0, 255]));
    }
}

#[test]
fn deferred_inherit_tracks_parent_inline_changes_without_a_scope_change() {
    let parent = RwSignal::new(Color::rgb(255, 0, 0));
    let read = parent.clone();
    let mut h = Harness::new(40.0, 30.0, 1.0, move || {
        panel().row().child(
            tile()
                .class("parent")
                .background(move || read.get().into())
                .child(tile().class("child")),
        )
    });
    h.app()
        .add_stylesheet(sheet(".child { background: var(--missing, inherit); }"));
    h.frame();
    let recorded = h.app().frame();
    let reds = recorded.list.items().iter().filter(|item| matches!(
        item,
        smudge_core::paint::DisplayItem::Op(smudge_core::paint::PaintOp::FillRect { brush: smudge_core::brush::Brush::Solid(color), .. })
            if *color == Color::rgb(255, 0, 0)
    )).count();
    assert_eq!(
        reds, 2,
        "both parent and child must paint their own red background"
    );
    parent.set(Color::rgb(0, 0, 255));
    h.frame();
    assert_eq!(h.pixel(10, 10), Some([0, 0, 255, 255]));
}

#[test]
fn explicit_inheritance_does_not_reinterpret_the_parents_token_in_the_child_scope() {
    let mut h = Harness::new(40.0, 20.0, 1.0, || {
        panel()
            .class("parent")
            .text_color(ColorToken::ACCENT)
            .child(tile().class("child"))
    });
    h.app().add_stylesheet(sheet(
        ".parent { --accent: red; }
         .child { --accent: blue; color: inherit; background: currentColor; }",
    ));
    h.frame();
    assert_eq!(h.pixel(10, 10), Some([255, 0, 0, 255]));
}

#[test]
fn css_override_of_a_custom_typed_token_reaches_widget_and_var_reads() {
    const BRAND: ColorToken = ColorToken("brand-ink");
    let mut h = Harness::new(60.0, 20.0, 1.0, || {
        panel().row().child(tile().background(BRAND)).child(
            panel()
                .row()
                .class("scope")
                .child(tile().background(BRAND))
                .child(tile().class("css-color")),
        )
    });
    h.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.color(BRAND, Color::rgb(0, 0, 255));
    }));
    h.app().add_stylesheet(sheet(
        ".scope { --brand-ink: red; } .scope .css-color { background: var(--brand-ink); }",
    ));
    h.frame();
    assert_eq!(h.pixel(10, 10), Some([0, 0, 255, 255]));
    assert_eq!(h.pixel(30, 10), Some([255, 0, 0, 255]));
    assert_eq!(h.pixel(50, 10), Some([255, 0, 0, 255]));
}

#[test]
fn a_bound_custom_clear_can_be_queued_before_the_first_frame() {
    const CANVAS: ColorToken = ColorToken("canvas-bg");
    let mut app = App::new(
        AppConfig {
            viewport: Size::new(20.0, 20.0),
            scale: 1.0,
            clear_color: CANVAS.into(),
            repaint: RepaintMode::Damage,
        },
        panel,
    );
    app.bind_stylesheet(|| {
        Stylesheet::new().tokens(|t| {
            t.color(CANVAS, Color::rgb(5, 6, 7));
        })
    });
    assert!(app.needs_frame());
    assert_eq!(app.frame().clear_color, Color::rgb(5, 6, 7));
}

#[test]
fn malformed_builtin_keeps_the_same_fallback_for_css_and_widgets() {
    let mut h = Harness::new(20.0, 20.0, 1.0, tile);
    h.app().set_desktop_stylesheets(vec![sheet(
        ":root { --accent: nonsense; } tile { background: var(--accent); }",
    )]);
    h.frame();
    let expected = Theme::light().color(ColorToken::ACCENT);
    assert_eq!(
        h.pixel(10, 10),
        Some([expected.r, expected.g, expected.b, 255])
    );
}

#[test]
fn shadows_read_the_owning_scope_without_recoloring_a_sibling() {
    use smudge_core::geometry::Point;
    use smudge_core::paint::{DisplayItem, PaintOp};
    use smudge_core::style::Shadow;
    use std::rc::Rc;

    let shadowed = || {
        tile().shadows(Rc::<[Shadow]>::from([Shadow {
            offset: Point { x: 3.0, y: 4.0 },
            blur: 1.0,
            spread: 2.0,
            color: ColorToken::ACCENT.into(),
        }]))
    };
    let mut h = Harness::new(60.0, 30.0, 1.0, move || {
        panel()
            .row()
            .child(shadowed())
            .child(shadowed().class("scope"))
    });
    h.app()
        .add_stylesheet(sheet(":root { --accent: blue; } .scope { --accent: red; }"));
    h.frame();
    let frame = h.app().frame();
    let shadows: Vec<_> = frame
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::Shadow { rect, color, .. }) => Some((rect.x0, *color)),
            _ => None,
        })
        .collect();
    assert_eq!(
        shadows,
        [(1.0, Color::rgb(0, 0, 255)), (21.0, Color::rgb(255, 0, 0))]
    );
}

#[test]
fn typed_calc_keeps_authored_operator_whitespace_significant() {
    let mut app = clear_app();
    app.add_stylesheet(sheet(
        ":root { --n: 2px; --space-small: calc(1px +var(--n)); }",
    ));
    assert_eq!(
        app.root_theme().space(SpaceToken::SMALL),
        Theme::light().space(SpaceToken::SMALL)
    );
    app.add_stylesheet(sheet(
        ":root { --n: 2px; --space-small: calc(1px + var(--n)); }",
    ));
    assert_eq!(app.root_theme().space(SpaceToken::SMALL), 3.0);
}

#[test]
fn a_contextual_builtin_samples_its_declaring_nodes_color() {
    let mut h = Harness::new(40.0, 20.0, 1.0, || {
        panel()
            .row()
            .child(tile().background(ColorToken::ACCENT))
            .child(tile().class("reader"))
    });
    h.app().add_stylesheet(sheet(
        ":root { color: red; --accent: currentColor; }
         .reader { color: blue; background: var(--accent); }",
    ));
    h.frame();
    assert_eq!(h.pixel(10, 10), Some([255, 0, 0, 255]));
    assert_eq!(h.pixel(30, 10), Some([255, 0, 0, 255]));
}

#[test]
fn a_harness_can_install_its_custom_clear_after_constructing() {
    const CANVAS: ColorToken = ColorToken("canvas-bg");
    let mut harness = Harness::with_clear_color(20.0, 20.0, 1.0, CANVAS, panel);
    harness.app().bind_stylesheet(|| {
        Stylesheet::new().tokens(|t| {
            t.color(CANVAS, Color::rgb(5, 6, 7));
        })
    });
    assert_eq!(harness.frame().clear_color, Color::rgb(5, 6, 7));
    assert_eq!(harness.pixel(10, 10), Some([5, 6, 7, 255]));
}

#[test]
fn contextual_color_functions_and_their_aliases_track_a_bound_color() {
    let color = RwSignal::new(Color::rgb(255, 0, 0));
    let read = color.clone();
    let mut h = Harness::new(40.0, 20.0, 1.0, move || {
        panel()
            .row()
            .text_color(move || read.get().into())
            .child(tile().background(ColorToken::ACCENT))
            .child(tile().class("reader"))
    });
    h.app().add_stylesheet(sheet(
        ":root { --accent: color-mix(in srgb, currentColor, blue);
                 --accent-hover: var(--accent); }
         .reader { color: white; background: var(--accent-hover); }",
    ));
    h.frame();
    for x in [10, 30] {
        assert_eq!(h.pixel(x, 10), Some([128, 0, 128, 255]));
    }
    color.set(Color::rgb(0, 255, 0));
    h.frame();
    for x in [10, 30] {
        assert_eq!(h.pixel(x, 10), Some([0, 128, 128, 255]));
    }
}

#[test]
fn color_depending_on_a_current_color_token_uses_the_inherited_color() {
    let color = RwSignal::new(Color::rgb(255, 0, 0));
    let read = color.clone();
    let mut h = Harness::new(40.0, 20.0, 1.0, move || {
        panel().text_color(move || read.get().into()).child(
            panel()
                .class("scope")
                .row()
                .child(tile().background(ColorToken::ACCENT))
                .child(tile().class("reader")),
        )
    });
    h.app().add_stylesheet(sheet(
        ".scope { --accent: currentColor; --ink: var(--accent);
                  color: var(--ink); }
         .reader { background: var(--ink); }",
    ));
    h.frame();
    for x in [10, 30] {
        assert_eq!(h.pixel(x, 10), Some([255, 0, 0, 255]));
    }
    color.set(Color::rgb(0, 255, 0));
    h.frame();
    for x in [10, 30] {
        assert_eq!(h.pixel(x, 10), Some([0, 255, 0, 255]));
    }
}

#[test]
fn an_inline_color_depending_on_a_raw_token_tracks_parent_updates() {
    let color = RwSignal::new(Color::rgb(255, 0, 0));
    let read = color.clone();
    let mut h = Harness::new(40.0, 20.0, 1.0, move || {
        panel().text_color(move || read.get().into()).child(
            panel()
                .class("scope")
                .text_color(ColorToken::ACCENT)
                .row()
                .child(tile().background(ColorToken::ACCENT))
                .child(tile().class("reader")),
        )
    });
    h.frame();
    h.app().add_stylesheet(sheet(
        ".scope { --accent: currentColor; --ink: var(--accent); }
         .reader { background: var(--ink); }",
    ));
    h.frame();
    for x in [10, 30] {
        assert_eq!(h.pixel(x, 10), Some([255, 0, 0, 255]));
    }
    color.set(Color::rgb(0, 255, 0));
    h.frame();
    for x in [10, 30] {
        assert_eq!(h.pixel(x, 10), Some([0, 255, 0, 255]));
    }
    h.assert_matches_full_repaint();
}

#[test]
fn an_inline_contextual_color_is_mixed_once_for_the_node_and_its_readers() {
    assert_single_color_mix(true);
}

#[test]
fn a_deferred_contextual_color_is_mixed_once_through_aliases_and_fallbacks() {
    assert_single_color_mix(false);
}

fn assert_single_color_mix(inline: bool) {
    let mut h = Harness::new(80.0, 20.0, 1.0, move || {
        let scope = panel().class("scope").row();
        let scope = if inline {
            scope.text_color(ColorToken::ACCENT)
        } else {
            scope
        };
        panel().text_color(Color::rgb(255, 0, 0)).child(
            scope
                .child(tile())
                .child(tile().class("reader"))
                .child(tile().background(ColorToken::ACCENT))
                .child(tile().class("sibling")),
        )
    });
    h.app().add_stylesheet(sheet(
        ".scope { --accent: color-mix(in srgb, currentColor, blue);
                  --alias: var(--accent); --accent-hover: currentColor;
                  background: currentColor; }
         .reader { color: inherit; background: currentColor; }
         .sibling { background: var(--accent-hover); }",
    ));
    if !inline {
        h.app()
            .add_stylesheet(sheet(".scope { color: var(--missing, var(--alias)); }"));
    }
    h.frame();
    for x in [10, 30, 50, 70] {
        assert_eq!(h.pixel(x, 10), Some([128, 0, 128, 255]), "x={x}");
    }
}

#[test]
fn an_unselected_color_fallback_does_not_freeze_the_declaring_color() {
    let mut h = Harness::new(20.0, 20.0, 1.0, || {
        panel()
            .text_color(Color::rgb(255, 0, 0))
            .child(tile().background(ColorToken::ACCENT))
    });
    h.app().add_stylesheet(sheet(
        "tile { --accent: currentColor; --ink: blue;
                --invalid: var(--missing) var(--accent);
                color: var(--invalid, var(--ink, var(--accent))); }",
    ));
    h.frame();
    assert_eq!(h.pixel(10, 10), Some([0, 0, 255, 255]));
}

const BRAND: ColorToken = ColorToken("brand-color");
const ROUND: RadiusToken = RadiusToken("brand-radius");
const INK: Color = Color::rgb(7, 17, 97);

fn with_queued_tokens(build: impl FnOnce() -> Element<Panel>, rule: &str) -> Harness {
    let mut h = Harness::new(40.0, 20.0, 1.0, build);
    h.app().bind_stylesheet(|| {
        Stylesheet::new().tokens(|t| {
            t.color(BRAND, INK).radius(ROUND, 10.0);
        })
    });
    h.app().add_stylesheet(sheet(rule));
    h.frame();
    h
}

#[test]
fn a_color_inherited_before_the_first_flush_uses_the_queued_parent_token() {
    use smudge_core::paint::{DisplayItem, PaintOp};

    let mut h = with_queued_tokens(
        || panel().background(BRAND).child(tile()),
        "tile { --brand-color: red; background: inherit; }",
    );
    let frame = h.app().frame();
    let fills: Vec<_> = frame
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::FillRect {
                brush: smudge_core::brush::Brush::Solid(color),
                ..
            }) => Some(*color),
            _ => None,
        })
        .collect();
    assert_eq!(fills, [INK, INK]);
}

#[test]
fn a_radius_inherited_before_the_first_flush_uses_the_queued_parent_token() {
    let h = with_queued_tokens(
        || {
            panel()
                .corner_radius(ROUND)
                .child(tile().background(Color::BLACK))
        },
        "tile { --brand-radius: 0px; border-radius: inherit; }",
    );
    assert_eq!(h.pixel(1, 1), Some([255, 255, 255, 255]));
    assert_eq!(h.pixel(10, 10), Some([0, 0, 0, 255]));
}

#[test]
fn a_shadow_inherited_before_the_first_flush_uses_the_queued_parent_token() {
    use smudge_core::geometry::Point;
    use smudge_core::paint::{DisplayItem, PaintOp};
    use smudge_core::style::Shadow;
    use std::rc::Rc;

    let mut h = with_queued_tokens(
        || {
            panel()
                .shadows(Rc::<[Shadow]>::from([Shadow::new(
                    Point { x: 2.0, y: 4.0 },
                    1.0,
                    BRAND,
                )]))
                .child(tile())
        },
        "tile { --brand-color: red; box-shadow: inherit; }",
    );
    let frame = h.app().frame();
    let shadows: Vec<_> = frame
        .list
        .items()
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Op(PaintOp::Shadow { color, .. }) => Some(*color),
            _ => None,
        })
        .collect();
    assert_eq!(shadows, [INK, INK]);
}

#[test]
fn a_scheme_change_keeps_a_temporarily_missing_clear_pending_until_the_binding_runs() {
    let mut h = Harness::with_clear_color(20.0, 20.0, 1.0, BRAND, panel);
    h.app().bind_stylesheet(|| {
        let scheme = window::color_scheme();
        Stylesheet::new().tokens_for(scheme, |tokens| {
            let clear = if scheme == ColorScheme::Light {
                Color::rgb(255, 0, 255)
            } else {
                INK
            };
            tokens.color(BRAND, clear);
        })
    });
    assert_eq!(h.frame().clear_color, Color::rgb(255, 0, 255));
    h.app().set_system_color_scheme(Some(ColorScheme::Dark));
    assert!(h.app().needs_frame());
    assert_eq!(h.frame().clear_color, INK);
    assert!(!h.app().needs_frame());
}

#[test]
fn css_only_rust_color_tokens_use_the_same_node_color_as_var() {
    const CUSTOM: ColorToken = ColorToken("custom");
    let color = RwSignal::new(Color::rgb(0, 0, 255));
    let read = color.clone();
    let mut h = Harness::new(60.0, 20.0, 1.0, move || {
        panel()
            .row()
            .child(
                tile()
                    .text_color(move || read.get().into())
                    .background(CUSTOM),
            )
            .child(tile().class("css"))
            .child(tile().class("other").background(CUSTOM))
    });
    h.app().add_stylesheet(sheet(
        ":root { color: red; --custom: currentColor; }
         .css { color: blue; background: var(--custom); }
         .other { color: green; }",
    ));
    h.frame();
    assert_eq!(h.app().root_theme().color(CUSTOM), Color::rgb(255, 0, 0));
    assert_eq!(h.pixel(10, 10), Some([0, 0, 255, 255]));
    assert_eq!(h.pixel(30, 10), Some([0, 0, 255, 255]));
    assert_eq!(h.pixel(50, 10), Some([0, 128, 0, 255]));
    color.set(Color::rgb(0, 255, 0));
    h.frame();
    assert_eq!(h.pixel(10, 10), Some([0, 255, 0, 255]));
    h.assert_matches_full_repaint();
}

#[test]
fn css_only_system_color_tokens_are_independent_of_palette_overrides() {
    const SYSTEM: ColorToken = ColorToken("system");
    let mut h = Harness::new(40.0, 20.0, 1.0, || {
        panel()
            .row()
            .child(tile().background(SYSTEM))
            .child(tile().class("css"))
    });
    h.app().add_stylesheet(sheet(
        ":root { --accent: red; --system: AccentColor; }
         .css { background: var(--system); }",
    ));
    for (report, theme) in [
        (None, Theme::light()),
        (Some(ColorScheme::Dark), Theme::dark()),
    ] {
        h.app().set_system_color_scheme(report);
        h.frame();
        let system = theme.color(ColorToken::ACCENT);
        assert_eq!(h.app().root_theme().color(SYSTEM), system);
        for x in [10, 30] {
            assert_eq!(h.pixel(x, 10), Some([system.r, system.g, system.b, 255]));
        }
    }
}

#[test]
fn another_apps_pending_binding_does_not_wake_a_resolved_clear() {
    let mut idle = clear_app();
    let mut active = clear_app();
    let color = RwSignal::new(Color::WHITE);
    let read = color.clone();
    active.bind_stylesheet(move || {
        Stylesheet::new().tokens(|tokens| {
            tokens.color(ColorToken::WINDOW, read.get());
        })
    });
    idle.frame();
    active.frame();
    color.set(INK);
    assert!(!idle.needs_frame());
    assert_eq!(active.frame().clear_color, INK);
}

fn assert_recovered_color(declarations: &str) {
    let mut h = Harness::new(40.0, 20.0, 1.0, || {
        panel().row().child(tile().class("scope")).child(
            tile()
                .class("scope")
                .text_color(ColorToken::ACCENT)
                .background(ColorToken::ACCENT_HOVER),
        )
    });
    h.app().add_stylesheet(sheet(&format!(
        ":root {{ color: red; --accent: blue; }}
         .scope {{ {declarations} --accent-hover: currentColor;
                   color: var(--accent, var(--accent-hover)); background: var(--accent-hover); }}"
    )));
    h.frame();
    assert_eq!(
        [h.pixel(10, 10), h.pixel(30, 10)],
        [Some([0, 0, 255, 255]); 2]
    );
}

#[test]
fn a_recovered_missing_reference_does_not_borrow_a_rejected_color_dependency() {
    assert_recovered_color("--accent: var(--missing) var(--accent-hover);");
}

#[test]
fn a_recovered_invalid_color_does_not_borrow_a_rejected_color_dependency() {
    assert_recovered_color("--accent: var(--accent-hover) 10px;");
}

#[test]
fn a_recovered_cycle_does_not_borrow_a_rejected_color_dependency() {
    assert_recovered_color("--accent: var(--alias) var(--accent-hover); --alias: var(--accent);");
}

#[test]
fn a_losing_builder_does_not_type_the_winning_css_property() {
    for builder in [false, true] {
        let mut h = Harness::new(40.0, 20.0, 1.0, || {
            panel()
                .row()
                .child(tile().background(BRAND))
                .child(tile().class("css"))
        });
        h.app().add_stylesheet(if builder {
            Stylesheet::new().tokens(|t| {
                t.color(BRAND, Color::BLACK);
            })
        } else {
            sheet(":root { --brand-color: black; }")
        });
        h.app().add_stylesheet(sheet(
            ":root { color: red; --brand-color: currentColor; }
             tile { color: blue; } .css { background: var(--brand-color); }",
        ));
        h.frame();
        assert_eq!(h.app().root_theme().color(BRAND), Color::rgb(255, 0, 0));
        assert_eq!(
            [h.pixel(10, 10), h.pixel(30, 10)],
            [Some([0, 0, 255, 255]); 2],
            "builder={builder}"
        );
        assert!(
            h.app()
                .root_theme()
                .custom_properties()
                .any(|(name, value)| name == BRAND.0 && value == "currentColor")
        );
    }
}

#[test]
fn an_inherited_builder_does_not_constrain_a_local_css_property_to_its_type() {
    let mut h = Harness::new(80.0, 40.0, 1.0, || {
        panel()
            .row()
            .child(
                panel()
                    .class("scope")
                    .class("css")
                    .child(tile().background(Color::BLACK)),
            )
            .child(
                panel()
                    .class("scope")
                    .padding(SpaceToken(BRAND.0))
                    .child(tile().background(Color::BLACK)),
            )
    });
    h.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.color(BRAND, INK);
    }));
    h.app().add_stylesheet(sheet(
        ".scope { --brand-color: 8px; width: 40px; }
         .css { padding: var(--brand-color); }",
    ));
    h.frame();
    assert_eq!(h.app().root_theme().color(BRAND), INK);
    for x in [0, 40] {
        assert_eq!(h.pixel(x + 4, 10), Some([255, 255, 255, 255]));
        assert_eq!(h.pixel(x + 9, 10), Some([0, 0, 0, 255]));
    }
}

#[test]
fn an_invalid_custom_variable_shadows_an_inherited_builder_for_rust_and_css() {
    const GAP: SpaceToken = SpaceToken("custom-gap");
    let mut h = Harness::new(80.0, 40.0, 1.0, || {
        panel()
            .row()
            .child(
                panel()
                    .class("initial")
                    .padding(GAP)
                    .child(tile().background(Color::BLACK)),
            )
            .child(
                panel()
                    .class("invalid")
                    .padding(GAP)
                    .child(tile().background(Color::BLACK)),
            )
            .child(panel().class("css").child(tile().background(Color::BLACK)))
            .child(
                panel()
                    .class("inherited")
                    .padding(GAP)
                    .child(tile().background(Color::BLACK)),
            )
    });
    h.app().add_stylesheet(Stylesheet::new().tokens(|t| {
        t.space(GAP, 8.0);
    }));
    h.app().add_stylesheet(sheet(
        ".initial, .invalid, .css, .inherited { width: 20px; }
         .initial { --custom-gap: initial; }
         .invalid, .css { --custom-gap: var(--missing); }
         .css { padding: var(--custom-gap, 0px); }
         .inherited { --custom-gap: unset; }",
    ));
    h.frame();
    assert_eq!(
        [h.pixel(2, 10), h.pixel(22, 10), h.pixel(42, 10)],
        [Some([0, 0, 0, 255]); 3]
    );
    assert_eq!(h.pixel(62, 10), Some([255, 255, 255, 255]));
    assert_eq!(h.pixel(69, 10), Some([0, 0, 0, 255]));
}

#[test]
fn customizing_a_core_sheet_creates_an_ordinary_sheet_and_preserves_the_defaults() {
    let shared = smudge_core::default_stylesheet();
    let branded = shared.clone().tokens(|tokens| {
        tokens.color(ColorToken::WINDOW, Color::rgb(12, 34, 56));
    });
    let mut app = clear_app();
    let original = app.frame().clear_color;
    app.add_stylesheet(branded.clone());
    assert_eq!(app.frame().clear_color, Color::rgb(12, 34, 56));
    let mut other = clear_app_with(|| panel().default_stylesheet(branded));
    assert_eq!(other.frame().clear_color, original);
    other.add_stylesheet(shared);
    assert_eq!(other.frame().clear_color, original);
}

#[cfg(feature = "devtools")]
#[test]
fn stylesheet_inventory_reads_type_names_across_ancestors_and_media() {
    let sheet = sheet(
        r"Page > .a, tool .b { &&.c { color: blue; } }
          @media (prefers-color-scheme: dark) {
              Card l\61 bel::selection, label:hover, .row { color: green; }
          }",
    );
    assert_eq!(
        sheet.style_names().collect::<Vec<_>>(),
        ["Card", "Page", "label", "tool"]
    );
}
