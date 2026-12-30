//! Mirrors docs/guide/testing.md: its Rust samples, held as functions.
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
#![allow(clippy::redundant_closure)] // samples stay as the page shows them


use smudge::core::app::{App, AppConfig, RepaintMode};
use smudge::core::input::{InputEvent, PointerButton};
use smudge::prelude::*;

#[test]
fn a_press_repaints_the_button_and_the_label_only() {
    TextSystem::bundled_only().install();

    let count = RwSignal::new(0_u32);
    let press = count.clone();
    let shown = count.clone();

    let mut app = App::new(
        AppConfig {
            viewport: Size::new(280.0, 140.0),
            scale: 1.0,
            clear_color: Color::rgb(16, 17, 21).into(),
            repaint: RepaintMode::Damage,
        },
        move || {
            column()
                .padding(px(24.0))
                .child(button("Count up").on_press(move || press.update(|n| *n += 1)))
                .child(label(move || format!("Clicked {} times", shown.get())))
        },
    );
    app.set_color_scheme(Some(ColorScheme::Dark));
    app.frame();

    let at = Point { x: 40.0, y: 36.0 };
    app.handle_event(InputEvent::pointer_down(at, PointerButton::Primary));
    app.frame();
    // The pressed color repaints the button alone, with no layout.
    assert!(!app.stats().layout_ran);
    assert_eq!(app.stats().nodes_painted, 1);

    app.handle_event(InputEvent::pointer_up(at, PointerButton::Primary));
    app.frame();
    // The release counts, and the new text lays out and repaints the label.
    assert_eq!(count.get(), 1);
    assert_eq!(app.stats().nodes_painted, 2);
}

mod space_toggles_the_focused_checkbox {
    use smudge::core::app::{App, AppConfig, RepaintMode};
    use smudge::core::input::{InputEvent, Key, KeyEvent, Modifiers};
    use smudge::core::semantics::{Checked, Role};
    use smudge::prelude::*;
    use smudge::widgets::checkbox;

    #[test]
    fn space_toggles_the_focused_checkbox() {
        TextSystem::bundled_only().install();

        let wrap = RwSignal::new(false);
        let toggled = wrap.clone();
        let mut app = App::new(
            AppConfig {
                viewport: Size::new(240.0, 80.0),
                scale: 1.0,
                clear_color: Color::WHITE.into(),
                repaint: RepaintMode::Damage,
            },
            move || column().padding(px(16.0)).child(checkbox("Wrap lines", toggled.clone())),
        );
        app.frame();

        let checkbox = |app: &mut App| {
            app.semantics_nodes()
                .into_iter()
                .find(|node| node.role == Role::CheckBox && node.label.as_deref() == Some("Wrap lines"))
                .expect("the checkbox is projected with its name")
        };
        assert_eq!(checkbox(&mut app).checked, Some(Checked::False));

        let press = |app: &mut App, key: Key| {
            for pressed in [true, false] {
                app.handle_event(InputEvent::Key(KeyEvent {
                    key: key.clone(),
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::default(),
                    text: None,
                }));
            }
        };
        press(&mut app, Key::Tab);
        press(&mut app, Key::Space);
        app.frame();

        assert!(wrap.get(), "Space toggled the bound signal");
        assert_eq!(
            checkbox(&mut app).checked,
            Some(Checked::True),
            "and the state a reader hears"
        );
    }
}

fn app_for_pixels() -> App {
    App::new(
        AppConfig {
            viewport: Size { width: 280.0, height: 140.0 },
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        || panel(),
    )
}

#[test]
fn pixels() {
    let mut app = app_for_pixels();
    use smudge_cpu::CpuRenderer;
    
    let mut renderer = CpuRenderer::new(280, 140);
    let output = app.frame();
    renderer.render(&output);
    
    let pixels = renderer.pixels();      // premultiplied RGBA8, row-major
    let png = renderer.encode_png();     // for snapshot files
}

use smudge::commands::{self, WindowCommand};

#[test]
fn the_close_button_asks_to_close_the_window() {
    TextSystem::bundled_only().install();

    let mut app = App::new(
        AppConfig {
            viewport: Size::new(200.0, 100.0),
            scale: 1.0,
            clear_color: Color::rgb(16, 17, 21).into(),
            repaint: RepaintMode::Damage,
        },
        || column().padding(px(8.0)).child(button("Close").on_press(commands::close)),
    );
    app.frame();

    let at = Point { x: 20.0, y: 20.0 };
    app.handle_event(InputEvent::pointer_down(at, PointerButton::Primary));
    app.handle_event(InputEvent::pointer_up(at, PointerButton::Primary));
    let root = app.root_surface();
    assert_eq!(app.take_window_commands(), vec![(root, WindowCommand::Close)]);
}

mod selectors {
    use smudge::core::app::{App, AppConfig, RepaintMode};
    use smudge::core::selector::{Selector, SelectorError};
    use smudge::prelude::*;

    #[test]
    fn a_name_is_saved() -> Result<(), SelectorError> {
        TextSystem::bundled_only().install();

        let (name, saved) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
        let (typed, shown) = (name.clone(), saved.clone());
        let mut app = App::new(
            AppConfig {
                viewport: Size::new(240.0, 120.0),
                scale: 1.0,
                clear_color: Color::WHITE.into(),
                repaint: RepaintMode::Damage,
            },
            move || {
                column()
                    .child(text_input(typed).accessible_label("Name"))
                    .child(button("Save").on_press(move || saved.set(name.get())))
            },
        );
        app.frame();

        Selector::parse("role:text-input[Name]")?.type_text(&mut app, "Ada")?;
        app.frame();
        Selector::parse("role:button[Save]")?.press(&mut app)?;
        assert_eq!(shown.get(), "Ada");
        Ok(())
    }
}

mod scripts {
    use smudge::core::app::App;
    use smudge::core::selector::Script;

    fn rename(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
        let script = Script::parse(
            r#"
            # The dialog opens in the same window.
            press role:button[Rename]
            wait role:dialog[Rename]
            type "Valley" into role:text-input[Name]
            key ArrowLeft
            press role:dialog[Rename] >> role:button[Save]
            "#,
        )?;
        script.run(app, |app| {
            app.frame();
        })?;
        Ok(())
    }

    #[test]
    fn the_script_renames() {
        use smudge::core::app::{AppConfig, RepaintMode};
        use smudge::prelude::*;
        use smudge::widgets::modal;

        TextSystem::bundled_only().install();
        let (open, name) = (RwSignal::new(false), RwSignal::new(String::new()));
        let (show, typed) = (open.clone(), name.clone());
        let mut app = App::new(
            AppConfig {
                viewport: Size::new(300.0, 200.0),
                scale: 1.0,
                clear_color: Color::WHITE.into(),
                repaint: RepaintMode::Damage,
            },
            move || {
                let close = open.clone();
                column()
                    .child(button("Rename").on_press(move || show.set(true)))
                    .child(modal(open, move || {
                        let close = close.clone();
                        column()
                            .accessible_label("Rename")
                            .child(text_input(typed.clone()).accessible_label("Name"))
                            .child(button("Save").on_press(move || close.set(false)))
                    }))
            },
        );
        rename(&mut app).unwrap();
        assert_eq!(name.get(), "Valley");
    }
}

#[test]
fn text_work() {
    TextSystem::bundled_only().install();
    let shown = RwSignal::new(1);
    let count = shown.clone();
    let mut app = App::new(
        AppConfig {
            viewport: Size::new(200.0, 100.0),
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        },
        move || column().child(label("Total")).child(label(move || count.get().to_string())),
    );
    app.frame();
    shown.set(2);
    let (_, counts) = TextSystem::frame_counts(|| {
        app.frame();
    });
    assert_eq!(counts.shapes, 1, "only the changed label is shaped");
}
