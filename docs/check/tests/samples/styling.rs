//! Mirrors docs/guide/styling.md: its Rust samples, held as functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs,
//! and names the page leaves undefined are stubbed next to their
//! block. The page is the source of truth: change it here and there
//! together. The allows hold what page text may carry without a
//! compiler's blessing, so page edits trip this check only for real
//! API drift.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_mut)]
#![allow(unused_imports)]

use smudge::prelude::*;


#[test]
fn card() {
    use smudge::prelude::*;
    
    let card = panel()
        .padding(px(16.0))
        .background(Color::rgb(28, 31, 37))
        .border(1.0)
        .border_color(Color::rgb(42, 46, 55))
        .corner_radius(10.0)
        .child(label("Synced 2 minutes ago").text_color(Color::rgb(236, 238, 243)));
}

#[test]
fn gradients() {
    use smudge::prelude::*;
    
    let sky = BoxGradient::linear(160.0)
        .with_color(ColorToken::ACCENT)
        .with_color_at(Color::rgb(120, 70, 220), pct(70.0))
        .with_color(Color::rgb(230, 90, 140));
    let hero = panel()
        .padding(px(24.0))
        .corner_radius(12.0)
        .background_gradient(sky.clone())
        .child(label("Good morning").text_color(Color::WHITE));
    let title = label("Pulse").font_size(32.0).text_gradient(sky);
}

#[test]
fn dashed_border() {
    use smudge::prelude::*;
    
    let drop_zone = panel()
        .padding(px(24.0))
        .border(2.0)
        .border_color(ColorToken::BORDER)
        .border_dash(Dash::new([6.0, 4.0]))
        .corner_radius(8.0)
        .child(label("Drop files here"));
}

#[test]
fn shadows() {
    use std::rc::Rc;
    use smudge::prelude::*;
    
    let card = panel()
        .padding(px(16.0))
        .background(ColorToken::SURFACE)
        .corner_radius(10.0)
        .shadows(Rc::<[Shadow]>::from([
            Shadow::new(Point { x: 0.0, y: 10.0 }, 24.0, ColorToken::BACKDROP)
                .with_spread(2.0),
            Shadow::new(Point { x: 0.0, y: 2.0 }, 4.0, Color::rgba(0, 0, 0, 48))
                .with_spread(-1.0),
        ]))
        .child(label("Saved"));

    let well = panel()
        .padding(px(12.0))
        .background(ColorToken::SURFACE)
        .corner_radius(8.0)
        .inner_shadows(Rc::<[Shadow]>::from([Shadow::new(
            Point { x: 0.0, y: 2.0 },
            6.0,
            ColorToken::BACKDROP,
        )]));

    let sheet = smudge::core::stylesheet::Stylesheet::parse(
        "pressed.css",
        "button:active { box-shadow: inset 0 2px 5px rgb(0 0 0 / 35%); }",
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
}

#[test]
fn tokens() {
    let surface = panel()
        .background(ColorToken::SURFACE)
        .border(1.0)
        .border_color(ColorToken::BORDER)
        .corner_radius(RadiusToken::MEDIUM)
        .child(label("Theme-aware").text_color(ColorToken::TEXT));
}

#[test]
fn spacing_tokens() {
    use smudge::core::stylesheet::Stylesheet;

    let form = column()
        .padding(SpaceToken::LARGE)
        .gap(SpaceToken::MEDIUM)
        .margin(SpaceToken::SMALL)
        .child(button("Save").padding_xy(Spacing::xy(SpaceToken::LARGE, px(6.0))));

    let compact = Stylesheet::new().tokens(|t| {
        t.space(SpaceToken::LARGE, 8.0).space(SpaceToken::MEDIUM, 4.0);
    });
}

fn theme_switch() -> Result<(), PlatformError> {
    let dark = RwSignal::new(true);
    let toggle = dark.clone();
    run_with(
        WindowOptions::default(),
        move || {
            column()
                .background(ColorToken::SURFACE)
                .child(button("Toggle theme").on_press(move || toggle.update(|d| *d = !*d)))
        },
        move |app| {
            app.bind_color_scheme(move || Some(if dark.get() {
                ColorScheme::Dark
            } else {
                ColorScheme::Light
            }));
        },
    )?;
    Ok(())
}

fn follow_preference(app: &mut smudge::core::app::App) {
    use smudge::core::stylesheet::Stylesheet;

    let palette = Stylesheet::new()
        .tokens(|t| {
            t.color(ColorToken::ACCENT, Color::hsl(155.0, 0.63, 0.38));
        })
        .tokens_for(ColorScheme::Dark, |t| {
            t.color(ColorToken::ACCENT, Color::hsl(155.0, 0.63, 0.52))
                .color(ColorToken::WINDOW, Color::rgb(20, 22, 26));
        });
    app.add_stylesheet(palette);
}

#[test]
fn brand_accent_keeps_its_contrasting_text_when_the_system_accent_changes() {
    use smudge::core::app::{App, AppConfig, RepaintMode};

    let mut app = App::new(
        AppConfig {
            viewport: Size { width: 32.0, height: 32.0 },
            scale: 1.0,
            clear_color: ColorToken::ACCENT.into(),
            repaint: RepaintMode::Damage,
        },
        panel,
    );

    use smudge::core::stylesheet::Stylesheet;

    app.add_stylesheet(Stylesheet::parse("brand.css", ":root { --accent: #228800; }"));

    for accent in [None, Some(Color::BLACK)] {
        app.set_system_accent(accent);
        assert_eq!(app.frame().clear_color, Color::rgb(34, 136, 0));
        assert_eq!(app.root_theme().color(ColorToken::ACCENT_TEXT), Color::BLACK);
    }
}

#[test]
fn states() {
    let row_item = panel()
        .padding(px(8.0))
        .corner_radius(6.0)
        .background(Color::TRANSPARENT)
        .hover(|p| p.background(ColorToken::SURFACE_HOVER))
        .pressed(|p| p.background(ColorToken::SURFACE_PRESSED))
        .on_press(|| println!("opened"));
}

#[test]
fn opacity() {
    let ghost = panel()
        .padding(px(8.0))
        .background(ColorToken::SURFACE)
        .opacity(0.5)
        .child(label("Archived"));
}

#[test]
fn transforms() {
    let stamp = panel()
        .padding(px(8.0))
        .border(2.0)
        .transform(Transform::new().rotate(-8.0).scale(1.2))
        .transform_origin((0.0, 100.0))
        .child(label("Paid"));
}

#[test]
fn filters() {
    let locked = panel()
        .padding(px(12.0))
        .filter(Filter::new().blur(4.0).grayscale(1.0))
        .child(label("Members only"));
}

#[test]
fn a_glass_panel() {
    let glass = panel()
        .padding(px(16.0))
        .corner_radius(12.0)
        .background(Color::rgba(255, 255, 255, 150))
        .backdrop_filter(Filter::new().blur(12.0).saturate(1.4))
        .child(label("Now playing"));
}

#[test]
fn the_stylesheet_with_filters_has_no_mistake() {
    use smudge::core::stylesheet::Stylesheet;
    let guide = include_str!("../../../guide/styling.md");
    let sheet = guide
        .split("```css\n")
        .find(|block| block.starts_with(".photo"))
        .and_then(|block| block.split("```").next())
        .expect("the guide shows the stylesheet");
    let sheet = Stylesheet::parse("filters.css", sheet);
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
}

#[test]
fn a_transform_that_moves() {
    let open = RwSignal::new(false);
    let turned = open.clone();
    let arrow = label("\u{203a}")
        .transform(move || Transform::new().rotate(if turned.get() { 90.0 } else { 0.0 }))
        .transition(Spring::SNAPPY);
}

#[test]
fn transitions() {
    let row_item = panel()
        .padding(px(8.0))
        .corner_radius(6.0)
        .background(Color::TRANSPARENT)
        .hover(|p| p.background(ColorToken::SURFACE_HOVER))
        .transition(Spring::SNAPPY);
}

#[test]
fn tags() {
    let tags = row()
        .gap(6.0)
        .style_children(|_, patch| {
            patch
                .padding(SpaceToken::SMALL)
                .background(ColorToken::SURFACE_HOVER)
        })
        .children(["rust", "gui", "cpu"].map(label));
}

#[test]
fn default_style() {
    let summary = column()
        .font_size(16.0)
        .line_height(1.4)
        .text_color(ColorToken::TEXT_MUTED)
        .hover(|p| p.text_color(ColorToken::TEXT))
        .child(label("Account").font_size(em(1.25)).font_weight(700))
        .child(label("Last updated yesterday"));
}

#[test]
fn stylesheets() {
    use smudge::core::app::App;
    use smudge::core::stylesheet::Stylesheet;
    use smudge::prelude::*;

    fn setup(app: &mut App) {
        app.add_stylesheet(Stylesheet::parse(
            "alerts.css",
            ".warning { background: #713825; } .warning:hover { background: #89472e; }",
        ));
    }

    let warning = panel().class("warning").width(px(90.0)).height(px(28.0));
    let _ = warning;
    let _ = setup;
}

#[test]
fn scoped_scrollbar() {
    use smudge::core::stylesheet::Stylesheet;
    use smudge::prelude::*;

    let names = ["notes.md", "outline.md", "tasks.md"];
    let files = scroll(column().children(names.map(label)))
        .class("files")
        .height(px(36.0));
    let sheet = Stylesheet::parse(
        "files.css",
        "scroll-view.files > scrollbar.vertical > scrollbar-thumb { background-color: #1764b0; }",
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
}

#[test]
fn parts() {
    use smudge::core::stylesheet::Stylesheet;
    use smudge::prelude::*;

    let sheet = Stylesheet::parse(
        "search.css",
        ".search::placeholder { color: var(--accent); }
         .search::selection { background-color: var(--surface-selected); }
         .hint::link { color: var(--accent); }
         .hint::code { background-color: var(--surface-hover); }",
    );

    let search = text_input(RwSignal::new(String::new()))
        .class("search")
        .accessible_label("Filter files")
        .placeholder("Filter by name");
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
}

fn window_frames() -> Result<(), smudge::window::PlatformError> {
    use smudge::widgets::window_frame;

    let attributes = WindowAttributes::new()
        .title("Notes")
        .decorations(false);
    let notes = RwSignal::new(String::new());
    run(attributes, move || {
        window_frame(text_area(notes.clone()).grow(1.0))
    })?;
    Ok(())
}

fn arrange_a_title_bar(
    unsaved: RwSignal<bool>,
    asking: RwSignal<bool>,
    search: impl Fn() + 'static,
    content: AnyElement,
) {
    use smudge::commands;
    use smudge::widgets::{
        WindowButton, title_area, window_button, window_button_with_icon, window_frame,
    };

    let close = window_button(WindowButton::Close).on_press(move || {
        if unsaved.get() {
            asking.set(true);
        } else {
            commands::close();
        }
    });
    let icon = label(|| String::from(if commands::maximized() { "-" } else { "+" }));
    let bar = title_area()
        .child(close)
        .child(window_button_with_icon(WindowButton::Maximize, icon))
        .child(label(commands::title))
        .child(button("Search").on_press(search));
    let framed = window_frame(content).title_bar(bar);
}

#[test]
fn restyle_the_frame() {
    use smudge::core::stylesheet::Stylesheet;

    let sheet = Stylesheet::parse(
        "frame.css",
        "window-frame {
             --frame-border-width: 2px;
             --frame-border-color: var(--accent);
             --frame-padding: 0;
         }
         title-bar { height: 24px; background: #102030; color: #ffffff; }",
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
}

#[test]
fn restyle_the_shadow_of_the_frame() {
    use smudge::core::stylesheet::Stylesheet;

    let sheet = Stylesheet::parse(
        "shadow.css",
        "window-frame {
             --frame-radius: 8px;
             --frame-shadow: 0 2px 12px 1px rgb(0 0 0 / 30%);
         }",
    );
    let plain = Stylesheet::parse(
        "plain.css",
        "window-frame { --frame-radius: 0; --frame-shadow: none; }",
    );
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
    assert!(plain.diagnostics().is_empty(), "{:?}", plain.diagnostics());
}

#[test]
fn follow_the_size_of_a_container() {
    use smudge::core::app::App;
    use smudge::core::element::ContainerAxis;
    use smudge::core::stylesheet::Stylesheet;
    use smudge::prelude::*;

    fn setup(app: &mut App) {
        app.add_stylesheet(Stylesheet::parse(
            "cards.css",
            ".card { flex-direction: column; gap: 4px; }
             @container cards (min-width: 320px) {
                 .card { flex-direction: row; gap: 16px; }
             }",
        ));
    }

    let cards = panel()
        .container("cards", ContainerAxis::Inline)
        .grow(1.0)
        .child(
            panel()
                .class("card")
                .child(label("Rain"))
                .child(label("Until the evening")),
        );
}
