//! Mirrors docs/guide/rendering.md: its Rust samples, held as functions.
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


use smudge::prelude::*;

fn main() -> Result<(), PlatformError> {
    run_with(
        WindowAttributes::new()
            .title("Notes")
            .size(Size::new(640.0, 480.0))
            .clear_color(Color::rgb(16, 17, 21)),
        || label("Hello"),
        |app| app.set_color_scheme(Some(ColorScheme::Dark)),
    )
}

fn override_color_scheme() -> Result<(), PlatformError> {
    let options = WindowOptions::default();
    let build = || label("Hello");
    run_with(options, build, |app| {
        app.set_color_scheme(Some(ColorScheme::Dark));
    })?;
    Ok(())
}

fn both_kinds_of_settings() {
    let options = WindowOptions {
        window: WindowAttributes::new().title("Notes"),
        frame_limit: Some(60),
        ..WindowOptions::default()
    };
}

#[test]
fn a_window_as_large_as_its_content() {
    use smudge::commands::FitContent;

    let question = WindowAttributes::new()
        .title("Delete the backups?")
        .size(Size::new(480.0, 600.0))
        .min_size(Size::new(240.0, 100.0))
        .resizable(false)
        .fit_content(FitContent::AtStart);
}

use smudge::commands::{self, WindowHandle};

fn open_player() -> WindowHandle {
    let dark = Color::rgb(24, 26, 32);
    let attributes = WindowAttributes::new()
        .title("Player")
        .size(Size::new(320.0, 96.0))
        .decorations(false)
        .transparent(true)
        .clear_color(dark);
    commands::open(attributes, move || {
        row()
            .width(pct(100.0))
            .height(pct(100.0))
            .corner_radius(16.0)
            .background(dark)
            .child(label("Nothing plays"))
    })
}

fn open_a_tool_window() {
    use smudge::commands;

    let note = RwSignal::new("Buy milk".to_owned());
    let shown = note.clone();

    let tools = button("Tools").on_press(move || {
        let note = note.clone();
        let attributes = WindowAttributes::new()
            .title("Tools")
            .size(Size::new(240.0, 120.0));
        commands::open(attributes, move || {
            button("Clear the note").on_press(move || note.set(String::new()))
        });
    });
    let page = column().child(label(move || shown.get())).child(tools);
}

fn open_a_modal_dialog() {
    use smudge::commands;
    use smudge::core::window::{SurfaceRole, ToplevelKind};

    let sure = RwSignal::new(false);
    let ask = button("Delete").on_press(move || {
        let sure = sure.clone();
        let attributes = WindowAttributes::new()
            .title("Delete the note?")
            .size(Size::new(280.0, 120.0))
            .role(SurfaceRole::Toplevel(ToplevelKind::Dialog { modal: true }));
        commands::open(attributes, move || {
            row()
                .child(button("Delete").on_press(move || {
                    sure.set(true);
                    commands::close();
                }))
                .child(button("Keep it").on_press(commands::close))
        });
    });
}

fn run_until_the_last_window_closes() {
    let options = WindowOptions {
        window: WindowAttributes::new().title("Notes"),
        run_until: RunUntil::LastWindowCloses,
        ..WindowOptions::default()
    };
}

fn cover_the_screen() {
    use smudge::commands;

    let full = button("Full screen").on_press(|| commands::set_fullscreen(!commands::fullscreen()));
}

mod hiding {
    use std::time::Duration;

    use smudge::commands;
    use smudge::core::timer;
    use smudge::core::window::Capability;

    fn remind_later() {
        if !commands::supports(Capability::Hide) {
            return commands::minimize();
        }
        commands::set_visible(false);
        timer::after(Duration::from_secs(600), || commands::set_visible(true));
    }
}

fn start_move() {
    use smudge::commands::start_move;
    
    let header = panel()
        .height(px(40.0))
        .on_pointer_down(|_| start_move());
}

fn ask_for_the_gpu() {
    let options = WindowOptions {
        renderer: RendererChoice::Auto,
        ..WindowOptions::default()
    };
}

fn gpu_view_sample() {
    use smudge::gpu::{GpuViewExt, gpu_view};

    let camera = RwSignal::new(0.0_f32);
    let shown = camera.clone();
    let view = gpu_view(move |frame| {
        let mut encoder = frame.device.create_command_encoder(&Default::default());
        // Record the scene's passes into `frame.target` here.
        frame.queue.submit([encoder.finish()]);
    })
    .redraw_when(move || shown.get())
    .width(px(640.0))
    .height(px(480.0));
}

fn open_docs() {}

mod frame_keys {
    use super::*;
    use smudge::core::app::{App, AppConfig, FrameOutput, RepaintMode};

    fn keys_follow_each_other() {
        let width = RwSignal::new(10.0);
        let grown = width.clone();
        let config = AppConfig {
            viewport: Size::new(200.0, 100.0),
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Damage,
        };
        let mut app = App::new(config, move || {
            let bar = panel().background(Color::BLACK).height(px(10.0));
            panel().child(bar.width(move || px(grown.get())))
        });

        let first = app.frame().key().expect("the app made this frame");
        width.set(20.0);
        let frame = app.frame();
        let second = frame.key().expect("the app made this frame");
        assert!(second.follows(first));

        let recolored = FrameOutput {
            clear_color: Color::BLACK,
            ..frame
        };
        assert_eq!(recolored.key(), None);
    }

    #[test]
    fn the_second_key_follows_the_first() {
        keys_follow_each_other();
    }
}

#[test]
fn an_icon_from_svg() {
    use smudge::commands::set_icon;
    use smudge::core::reactive::RenderEffect;
    use smudge::image::load_svg_bytes;

    fn icon_from_svg(bytes: &'static [u8]) {
        let source = load_svg_bytes(bytes, 64.0);
        RenderEffect::new(move || {
            if let Some(image) = source.image() {
                set_icon(Some(image));
            }
        });
    }
}
fn a_window_on_another_monitor() {
    use smudge::commands;

    fn present() {
        let here = commands::output().map(|output| output.id);
        let other = commands::outputs()
            .into_iter()
            .find(|output| Some(output.id) != here);
        if let Some(other) = other {
            let attributes = WindowAttributes::new()
                .title("Slides")
                .output(other.id)
                .fullscreen(true);
            commands::open(attributes, || label("The first slide"));
        }
    }
}

#[test]
fn a_window_on_every_monitor() {
    use std::collections::HashMap;

    use smudge::commands;
    use smudge::core::reactive::RenderEffect;

    fn a_window_on_each_monitor() {
        let mut windows = HashMap::new();
        RenderEffect::new(move || {
            let mut before = std::mem::take(&mut windows);
            for output in commands::outputs() {
                let window = before.remove(&output.id).unwrap_or_else(|| {
                    let attributes = WindowAttributes::new().output(output.id);
                    commands::open(attributes, || label("Hello"))
                });
                windows.insert(output.id, window);
            }
            for (_, gone) in before {
                gone.close();
            }
        });
    }
}

#[test]
fn pointer_cursor() {
    let link = label("Open the docs")
        .cursor(Cursor::Pointer)
        .on_press(open_docs);
}

#[test]
fn present_stats() {
    let stats = PresentStatsHandle::new();
    let reader = stats.clone();
    // Pass `stats: Some(stats)` in WindowOptions, then from anywhere on the main thread:
    let latest = reader.get();
    println!("copied {} bytes, damage only: {}", latest.bytes_copied, latest.with_damage);
}

mod dock_layout_state {
    use serde::{Deserialize, Serialize};
    use smudge::widgets::dock::{Branch, DockLayout};

    const STATE_VERSION: u32 = 1;

    #[derive(Serialize, Deserialize)]
    struct AppState {
        version: u32,
        dock: DockLayout,
    }

    fn save_layout(dock: DockLayout) -> serde_json::Result<String> {
        serde_json::to_string(&AppState { version: STATE_VERSION, dock })
    }

    fn restore_layout(
        saved: Option<&str>,
        default: DockLayout,
        open_keys: &[&str],
        fallback: &[Branch],
    ) -> DockLayout {
        let mut dock = saved
            .and_then(|text| serde_json::from_str::<AppState>(text).ok())
            .filter(|state| state.version == STATE_VERSION)
            .map_or(default, |state| state.dock);
        dock.reconcile(open_keys, fallback);
        dock
    }

    #[test]
    fn saved_dock_survives_changes_to_the_panel_catalog() -> Result<(), Box<dyn std::error::Error>> {
        use smudge::widgets::dock::DockNode;

        let mut saved = DockLayout::default();
        saved.add("editor", &[])?;
        saved.add("retired", &[])?;
        saved.activate("editor")?;
        let json = save_layout(saved)?;

        let mut default = DockLayout::default();
        default.add("outline", &[])?;
        default.add("editor", &[])?;
        let restored = restore_layout(Some(&json), default, &["editor", "outline"], &[]);
        let expected = DockLayout::new(DockNode::Group {
            panels: vec!["editor".into(), "outline".into()],
            active: "editor".into(),
        })?;
        assert_eq!(restored, expected);
        Ok(())
    }

    #[test]
    fn unsupported_or_unreadable_state_restores_the_default() -> Result<(), Box<dyn std::error::Error>> {
        let mut default = DockLayout::default();
        default.add("outline", &[])?;
        default.add("editor", &[])?;
        let incompatible = serde_json::to_string(&AppState {
            version: STATE_VERSION + 1,
            dock: DockLayout::default(),
        })?;
        for saved in [None, Some("not JSON"), Some(incompatible.as_str())] {
            assert_eq!(restore_layout(saved, default.clone(), &["editor", "outline"], &[]), default);
        }
        Ok(())
    }
}

mod app_state {
    use std::rc::Rc;

    use serde::{Deserialize, Serialize};
    use smudge::commands;
    use smudge::prelude::*;

    const STATE_VERSION: u32 = 1;
    const MIN_WIDTHS: [f32; 2] = [80.0, 60.0];

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct AppState {
        version: u32,
        window: Option<WindowGeometry>,
        workspace_name: String,
        split_ratio: f32,
        column_widths: [f32; 2],
    }

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct WindowGeometry {
        size: [f32; 2],
        position: Option<[f32; 2]>,
        maximized: bool,
    }

    impl Default for AppState {
        fn default() -> Self {
            Self {
                version: STATE_VERSION,
                window: None,
                workspace_name: "My workspace".into(),
                split_ratio: 0.3,
                column_widths: [220.0, 90.0],
            }
        }
    }

    fn load_state(saved: Option<&[u8]>) -> AppState {
        saved
            .and_then(|bytes| serde_json::from_slice::<AppState>(bytes).ok())
            .filter(|state| state.version == STATE_VERSION)
            .filter(|state| (0.0..=1.0).contains(&state.split_ratio))
            .filter(|state| state.column_widths.into_iter().zip(MIN_WIDTHS)
                .all(|(width, min)| width.is_finite() && width >= min))
            .unwrap_or_default()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn window_attributes(state: &AppState) -> WindowAttributes {
        let mut options = WindowAttributes::new().title("Workspace");
        if let Some(window) = &state.window {
            let [width, height] = window.size;
            if window.size.iter().all(|&side| side.is_finite() && side > 0.0) {
                options.size = Size::new(width, height);
            }
            options.position = window.position.map(|[x, y]| Point { x, y });
            options.maximized = window.maximized;
        }
        options
    }

    fn workspace(state: AppState, mut remember: impl FnMut(AppState) + 'static) -> impl IntoElement {
        let name = RwSignal::new(state.workspace_name);
        let ratio = RwSignal::new(state.split_ratio);
        let rows: Rc<[&str]> = Rc::from(["notes.txt", "todo.txt"]);
        let view = table(
            [
                Column::new("Name", state.column_widths[0], MIN_WIDTHS[0], Align::Start, false),
                Column::new("Status", state.column_widths[1], MIN_WIDTHS[1], Align::Start, false),
            ],
            move || Rc::clone(&rows),
            |name| *name,
            |name, index| label(if index == 0 { *name } else { "Ready" }),
        );

        let field = text_input(name.clone()).accessible_label("Workspace name");
        let widths = view.widths();
        let split_ratio = ratio.clone();
        RenderEffect::new(move || {
            let window = if cfg!(target_arch = "wasm32") {
                None
            } else {
                let Size { width, height } = commands::size();
                (width > 0.0 && height > 0.0).then(|| WindowGeometry {
                    size: [width, height],
                    position: commands::position().map(|Point { x, y }| [x, y]),
                    maximized: commands::maximized(),
                })
            };
            if let [first, second] = widths.get().as_slice() {
                remember(AppState {
                    version: STATE_VERSION,
                    window,
                    workspace_name: name.get(),
                    split_ratio: split_ratio.get(),
                    column_widths: [*first, *second],
                });
            }
        });

        split(Direction::Row, column().child(label("Workspace name")).child(field), view)
            .ratio(ratio)
            .min_first(120.0)
            .min_second(160.0)
    }

    #[cfg(not(target_arch = "wasm32"))]
    mod desktop {
        use super::*;

        fn main() -> Result<(), Box<dyn std::error::Error>> {
            use std::cell::RefCell;
            use std::fs;
            use std::io::{Error, ErrorKind};
            use std::path::PathBuf;

            let config_dir = std::env::args_os().nth(1).map(PathBuf::from)
                .ok_or_else(|| Error::other("pass the app's configuration directory"))?;
            let path = config_dir.join("workspace.json");
            let saved = match fs::read(&path) {
                Ok(bytes) => Some(bytes),
                Err(error) if error.kind() == ErrorKind::NotFound => None,
                Err(error) => return Err(error.into()),
            };
            let state = load_state(saved.as_deref());
            let window = window_attributes(&state);

            let latest = Rc::new(RefCell::new(None));
            let observed = Rc::clone(&latest);
            run_with(window, move || workspace(state, move |snapshot| {
                *observed.borrow_mut() = Some(snapshot);
            }), |_| {})?;

            if let Some(state) = latest.take() {
                fs::create_dir_all(config_dir)?;
                fs::write(path, serde_json::to_vec_pretty(&state)?)?;
            }
            Ok(())
        }
    }

    #[cfg(target_arch = "wasm32")]
    mod web {
        use super::*;

        fn main() -> Result<(), PlatformError> {
            const KEY: &str = "my-workspace.state";
            let storage = web_sys::window().and_then(|window| window.local_storage().ok().flatten());
            let saved = storage.as_ref().and_then(|store| store.get_item(KEY).ok().flatten());
            let mut state = load_state(saved.as_deref().map(str::as_bytes));
            state.window = None;
            let mut previous = state.clone();

            run_with(WindowOptions::default(), move || workspace(state, move |snapshot| {
                if snapshot == previous {
                    return;
                }
                previous = snapshot;
                if let Some(store) = &storage
                    && let Ok(json) = serde_json::to_string(&previous)
                {
                    let _ = store.set_item(KEY, &json);
                }
            }), |_| {})
        }
    }

    #[test]
    fn workspace_state_rejects_unusable_saves() -> serde_json::Result<()> {
        let defaults = AppState::default();
        let custom = AppState { workspace_name: "Editing".into(), ..defaults.clone() };
        let future = AppState { version: STATE_VERSION + 1, ..custom.clone() };
        let bad_ratio = AppState { split_ratio: -1.0, ..custom.clone() };
        let too_narrow = AppState { column_widths: [10.0, 90.0], ..custom };
        for state in [future, bad_ratio, too_narrow] {
            let json = serde_json::to_vec(&state)?;
            assert_eq!(load_state(Some(&json)), defaults);
        }
        let too_wide = br#"{"version":1,"window":null,"workspace_name":"Editing","split_ratio":0.4,"column_widths":[1e39,90]}"#;
        assert_eq!(load_state(Some(too_wide)), defaults);
        assert_eq!(load_state(Some(b"not JSON")), defaults);
        assert_eq!(load_state(None), defaults);
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn invalid_saved_size_uses_the_default_startup_size() {
        for width in [0.0, f32::INFINITY] {
            let state = AppState {
                window: Some(WindowGeometry { size: [width, 440.0], position: None, maximized: true }),
                ..AppState::default()
            };
            let window = window_attributes(&state);
            assert_eq!(window.size, WindowAttributes::default().size);
            assert!(window.maximized, "an invalid size need not discard maximization");
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn workspace_snapshots_loaded_settings_and_updated_geometry() -> serde_json::Result<()> {
        use std::cell::RefCell;

        use smudge::core::app::{App, AppConfig, RepaintMode};
        use smudge::core::window::WindowState;

        let saved = AppState {
            version: STATE_VERSION,
            window: Some(WindowGeometry { size: [760.0, 440.0], position: Some([40.0, 80.0]), maximized: true }),
            workspace_name: "Editing".into(),
            split_ratio: 0.4,
            column_widths: [180.0, 74.0],
        };
        let json = serde_json::to_vec(&saved)?;
        let loaded = load_state(Some(&json));
        let window = window_attributes(&loaded);
        assert_eq!(window.size, Size { width: 760.0, height: 440.0 });
        assert_eq!(window.position, Some(Point { x: 40.0, y: 80.0 }));
        assert!(window.maximized);

        TextSystem::bundled_only().install();
        let snapshot = Rc::new(RefCell::new(None));
        let observed = Rc::clone(&snapshot);
        let mut app = App::new(
            AppConfig { viewport: window.size, scale: 1.0, clear_color: Color::WHITE.into(), repaint: RepaintMode::Damage },
            move || workspace(loaded, move |value| *observed.borrow_mut() = Some(value)),
        );
        let reported = WindowState::default().with_size(window.size).with_position(window.position).with_maximized(true);
        app.set_window_state(reported);
        app.frame();
        assert_eq!(snapshot.borrow().as_ref(), Some(&saved));

        app.set_window_state(reported.with_position(None).with_maximized(false));
        app.frame();
        drop(app);

        let expected = AppState {
            window: Some(WindowGeometry { size: [760.0, 440.0], position: None, maximized: false }),
            ..saved
        };
        assert_eq!(snapshot.take(), Some(expected));
        Ok(())
    }

}

#[cfg(not(target_arch = "wasm32"))]
mod one_instance {
    use smudge::commands::{self, LayerAttributes, WindowHandle};
    use smudge::core::app::on_activate;
    use smudge::prelude::*;
    use smudge::window::{Instance, RunUntil, WindowOptions, run_with, single_instance};

    fn main() -> Result<(), Box<dyn std::error::Error>> {
        let args = std::env::args_os().skip(1);
        let Instance::Primary(_guard) = single_instance("org.example.Launcher", args)? else {
            return Ok(());
        };
        let options = WindowOptions {
            window: WindowAttributes::new().layer(LayerAttributes::new()).visible(false),
            run_until: RunUntil::Quit,
            ..WindowOptions::default()
        };
        run_with(options, launcher, |_| {})?;
        Ok(())
    }

    fn launcher() -> Element<Panel> {
        let last = RwSignal::new(None::<WindowHandle>);
        on_activate(move |start| {
            if start.args.iter().any(|arg| arg == "--background") {
                return;
            }
            match last.get().filter(|window| !window.state().is_over()) {
                Some(window) => window.close(),
                None => last.set(Some(commands::open(search_attributes(), search))),
            }
        });
        panel()
    }

    fn search_attributes() -> WindowAttributes {
        WindowAttributes::new()
    }

    fn search() -> impl IntoElement {
        label("Search")
    }

    fn open_file(directory: Option<&std::path::Path>, file: &std::ffi::OsStr) {}

    fn notes() -> impl IntoElement {
        let own = commands::current_handle();
        on_activate(move |start| {
            for file in &start.args {
                open_file(start.cwd.as_deref(), file);
            }
            if let Some(own) = &own {
                own.focus();
            }
        });
        label("Notes")
    }
}
