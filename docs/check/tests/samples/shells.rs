//! Mirrors docs/guide/shells.md: its Rust samples, held as functions.
#![allow(dead_code)]
#![allow(unused_variables)]

use std::collections::HashMap;
use std::time::Duration;

use smudge::commands::{self, ExclusiveZone, LayerAttributes, OutputId, WindowHandle};
use smudge::core::style::Edges;
use smudge::core::timer;
use smudge::prelude::*;
use smudge::window::{RunUntil, WindowOptions, run_with};

fn main() -> Result<(), PlatformError> {
    let options = WindowOptions {
        window: WindowAttributes::new().layer(LayerAttributes::new()).visible(false),
        run_until: RunUntil::Quit,
        ..WindowOptions::default()
    };
    run_with(options, strips, |_| {})
}

fn strips() -> Element<Panel> {
    let mut strips: HashMap<OutputId, WindowHandle> = HashMap::new();
    let (retries, mut tried) = (RwSignal::new(0), 0);
    RenderEffect::new(move || {
        let retry = retries.get() != tried;
        tried = retries.get();
        let outputs: Vec<OutputId> = commands::outputs().iter().map(|one| one.id).collect();
        strips.retain(|output, strip| {
            let stays = outputs.contains(output) && !(retry && strip.state().is_over());
            if !stays {
                strip.close();
            }
            stays
        });
        for output in outputs {
            strips.entry(output).or_insert_with(|| open_strip(output));
        }
        if strips.values().any(|strip| strip.state().is_over()) {
            let retries = retries.clone();
            timer::after(Duration::from_secs(1), move || retries.set(tried + 1));
        }
    });
    panel()
}

fn open_strip(output: OutputId) -> WindowHandle {
    let layer = LayerAttributes::new()
        .anchor(Edges { bottom: false, ..Edges::all(true) })
        .exclusive_zone(ExclusiveZone::Auto)
        .namespace("my-strip");
    let attributes = WindowAttributes::new()
        .size(Size::new(0.0, 40.0))
        .output(output)
        .layer(layer);
    commands::open(attributes, || {
        row()
            .width(pct(100.0))
            .child(label("Hello"))
            .child(spacer())
            .child(button("Quit").on_press(commands::quit))
    })
}

fn open_round_bar(attributes: WindowAttributes) -> WindowHandle {
    let attributes = attributes.clear_color(Color::TRANSPARENT);
    commands::open(attributes, || {
        row()
            .width(pct(100.0))
            .height(pct(100.0))
            .background(Color::rgba(20, 22, 28, 220))
            .corner_radius(12.0)
            .child(label("Hello"))
    })
}

fn slides(hidden: RwSignal<bool>) -> Element<Panel> {
    RenderEffect::new(move || {
        let (top, zone) = if hidden.get() {
            (-40.0, ExclusiveZone::None)
        } else {
            (0.0, ExclusiveZone::Auto)
        };
        commands::update_layer(|layer| {
            let margin = Edges { top, ..layer.margin };
            layer.margin(margin).exclusive_zone(zone)
        });
    });
    row().width(pct(100.0)).child(label("Hello"))
}

use smudge::commands::{KeyboardInteractivity, ShellLayer};
use smudge::core::input::{Handled, Key};

fn open_launcher() -> WindowHandle {
    let layer = LayerAttributes::new()
        .layer(ShellLayer::Overlay)
        .keyboard(KeyboardInteractivity::Exclusive)
        .namespace("my-launcher");
    let attributes = WindowAttributes::new()
        .size(Size::new(480.0, 56.0))
        .layer(layer);
    commands::open(attributes, || {
        let search = RwSignal::new(String::new());
        panel()
            .width(pct(100.0))
            .on_key(|event| {
                if event.pressed && event.key == Key::Escape {
                    commands::close();
                    return Handled::Yes;
                }
                Handled::No
            })
            .child(text_input(search).autofocus())
    })
}

use smudge::widgets::{menu, menu_item, submenu};

fn session_menu() -> impl IntoElement {
    menu("Session", || {
        vec![
            menu_item("Lock", || {}),
            submenu("Power", || {
                vec![menu_item("Restart", || {}), menu_item("Shut down", || {})]
            }),
        ]
    })
}

use smudge::core::window::{PopupPlace, SurfaceRole};

fn menu_button() -> impl IntoElement {
    let last = RwSignal::new(None::<WindowHandle>);
    button("Menu").on_press(move || {
        if let Some(menu) = last.get().filter(|menu| !menu.state().is_over()) {
            return menu.close();
        }
        let below = PopupPlace::new(Rect::new(8.0, 0.0, 72.0, 40.0)).grab(true);
        let attributes = WindowAttributes::new().role(SurfaceRole::Popup(below));
        last.set(Some(commands::open(attributes, || {
            column()
                .child(button("Lock").on_press(commands::close))
                .child(button("Quit").on_press(commands::quit))
        })));
    })
}

fn settings_button() -> impl IntoElement {
    let last = RwSignal::new(None::<WindowHandle>);
    button("Settings").on_press(move || {
        if let Some(window) = last.get().filter(|window| !window.state().is_over()) {
            return window.focus();
        }
        let attributes = WindowAttributes::new()
            .title("Settings")
            .app_id("org.example.shell")
            .size(Size::new(640.0, 480.0));
        last.set(Some(commands::open(attributes, || {
            column()
                .child(label("Settings"))
                .child(button("Close").on_press(commands::close))
        })));
    })
}

fn bar_with_a_gap() -> impl IntoElement {
    RenderEffect::new(|| {
        let Size { width, height } = commands::size();
        let ends = vec![
            Rect::new(0.0, 0.0, 300.0, height),
            Rect::new(width - 300.0, 0.0, width, height),
        ];
        commands::set_input_region(Some(ends));
    });
    row()
        .width(pct(100.0))
        .child(label("Workspaces").width(px(300.0)))
        .child(panel().grow(1.0))
        .child(label("12:30").width(px(300.0)))
}

use smudge::commands::{BlurRegion, Capability};
use smudge::core::geometry::Corners;

fn open_blurred_bar(attributes: WindowAttributes) -> WindowHandle {
    let attributes = attributes.clear_color(Color::TRANSPARENT);
    commands::open(attributes, || {
        commands::set_background_blur(Some(BlurRegion::Window(Corners::all(12.0))));
        let background = || {
            let blurs = commands::supports(Capability::BackgroundBlur);
            Color::rgba(20, 22, 28, if blurs { 140 } else { 235 }).into()
        };
        row()
            .width(pct(100.0))
            .height(pct(100.0))
            .background(background)
            .corner_radius(12.0)
            .child(label("Hello"))
    })
}

fn notes_button() -> impl IntoElement {
    let last = RwSignal::new(None::<WindowHandle>);
    let shows = RwSignal::new(true);
    button("Notes").on_press(move || {
        if let Some(window) = last.get().filter(|window| !window.state().is_over()) {
            shows.update(|shows| *shows = !*shows);
            return window.set_visible(shows.get());
        }
        shows.set(true);
        let attributes = WindowAttributes::new().title("Notes");
        last.set(Some(commands::open(attributes, || label("Milk, bread"))));
    })
}

#[cfg(not(target_arch = "wasm32"))]
mod menus {
    use smudge::core::input::{InputEvent, PointerButton};
    use smudge::core::window::{Capability, SurfaceId, WindowCommand};
    use smudge::embed::{Embedded, HostRequest, PixelFormat, PixelTarget};
    use smudge::prelude::*;

    /// Shows `view` in a strip of 80 by 40 of a host with popups.
    fn strip<E: IntoElement + 'static>(view: fn() -> E) -> (Embedded, SurfaceId) {
        let several = [
            Capability::SeveralWindows,
            Capability::Popup,
            Capability::Toplevel,
            Capability::Hide,
        ];
        let now = std::time::Instant::now;
        let mut app = Embedded::new(now, several, WindowAttributes::new(), view);
        let strip = app.surfaces().next().expect("an app starts with one surface");
        app.configure(strip, Size::new(80.0, 40.0), 1.0);
        (app, strip)
    }

    fn draw(app: &mut Embedded, strip: SurfaceId) {
        let mut pixels = vec![0; 80 * 40 * 4];
        let mut target = PixelTarget {
            pixels: &mut pixels,
            width: 80,
            height: 40,
            stride: 80 * 4,
            format: PixelFormat::Xrgb8888,
            age: 0,
        };
        app.render_cpu(strip, &mut target).expect("the target fits");
    }

    /// Clicks the button of a menu three times, which opens it, closes it and
    /// opens it again.
    fn click_through<E: IntoElement + 'static>(view: fn() -> E) {
        let (mut app, strip) = strip(view);
        draw(&mut app, strip);
        app.take_requests();
        let at = Point { x: 20.0, y: 12.0 };
        for opens in [true, false, true] {
            app.handle_event(strip, InputEvent::pointer_down(at, PointerButton::Primary));
            app.handle_event(strip, InputEvent::pointer_up(at, PointerButton::Primary));
            draw(&mut app, strip);
            let requests = app.take_requests();
            let opened = |one: &HostRequest| matches!(one, HostRequest::OpenSurface { .. });
            let closed = |one: &HostRequest| matches!(one, HostRequest::CloseSurface(_));
            assert_eq!(requests.iter().any(opened), opens);
            assert_eq!(requests.iter().any(closed), !opens);
        }
    }

    #[test]
    fn the_button_of_the_notes_hides_and_shows_them() {
        let (mut app, strip) = strip(super::notes_button);
        draw(&mut app, strip);
        app.take_requests();
        let at = Point { x: 20.0, y: 12.0 };
        for shows in [None, Some(false), Some(true)] {
            app.handle_event(strip, InputEvent::pointer_down(at, PointerButton::Primary));
            app.handle_event(strip, InputEvent::pointer_up(at, PointerButton::Primary));
            draw(&mut app, strip);
            let requests = app.take_requests();
            let asked = requests.iter().find_map(|one| match one {
                HostRequest::Window(_, WindowCommand::SetVisible(visible)) => Some(*visible),
                _ => None,
            });
            assert_eq!(asked, shows);
        }
    }

    #[test]
    fn the_button_of_a_menu_closes_it_again() {
        click_through(super::menu_button);
        click_through(super::session_menu);
    }
}

fn start_hidden() {
    let options = WindowOptions {
        window: WindowAttributes::new().layer(LayerAttributes::new()).visible(false),
        run_until: RunUntil::Quit,
        ..WindowOptions::default()
    };
}

#[cfg(target_os = "linux")]
mod start_programs {
    use super::*;
    use std::process::Command;

    use smudge::window::wayland;

    fn editor_button() -> impl IntoElement {
        button("Editor").on_press(|| {
            wayland::request_token(Some("org.example.Editor"), |token| {
                let mut editor = Command::new("example-editor");
                wayland::pass_token(&mut editor, token.ok().as_deref());
                if let Err(error) = editor.spawn() {
                    eprintln!("the editor does not start: {error}");
                }
            });
            commands::close();
        })
    }
}

#[cfg(target_os = "linux")]
mod lock_screen {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    use smudge::core::channel::channel;
    use smudge::core::input::{Handled, Key};
    use smudge::window::wayland::lock::{self, LockError, LockState};

    fn lock_session() -> Result<(), LockError> {
        let password = RwSignal::new(String::new());
        let checks = RwSignal::new(false);
        let (typed, checking) = (password.clone(), checks.clone());
        let checked = channel(move |right: bool| {
            typed.set(String::new());
            checking.set(false);
            if right && lock::unlock().is_ok() {
                commands::quit();
            }
        });
        let check = move |password: String| {
            if lock::state() == LockState::Locked && !checks.get() {
                checks.set(true);
                let checked = checked.clone();
                std::thread::spawn(move || checked.send(is_right(&password)));
            }
        };
        lock::lock(move |_monitor| {
            commands::set_title("Lock screen");
            let (entered, check) = (password.clone(), check.clone());
            column()
                .width(pct(100.0))
                .height(pct(100.0))
                .align_items(Align::Center)
                .justify_content(Justify::Center)
                .child(
                    text_input(password.clone())
                        .password(|| true)
                        .accessible_label("Password")
                        .width(px(280.0))
                        .autofocus()
                        .on_key_first(move |event| {
                            if event.pressed && !event.repeat && event.key == Key::Enter {
                                check(entered.get());
                                return Handled::Yes;
                            }
                            Handled::No
                        }),
                )
        })
    }

    /// Asks a program of the system, which reads the password from its input.
    fn is_right(password: &str) -> bool {
        let helper = Command::new("example-password-check").stdin(Stdio::piped()).spawn();
        let Ok(mut helper) = helper else {
            return false;
        };
        let input = helper.stdin.take();
        let sent = input.is_some_and(|mut input| input.write_all(password.as_bytes()).is_ok());
        helper.wait().is_ok_and(|status| status.success()) && sent
    }
}

#[cfg(target_os = "linux")]
mod window_list {
    use std::cell::RefCell;
    use std::rc::Rc;

    use smudge::prelude::*;
    use smudge::window::wayland::{self, wayland_client};
    use wayland_client::globals::{GlobalListContents, registry_queue_init};
    use wayland_client::protocol::wl_registry::{self, WlRegistry};
    use wayland_client::protocol::wl_seat::WlSeat;
    use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop, event_created_child};
    use wayland_protocols_wlr::foreign_toplevel::v1::client::{
        zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1 as Handle},
        zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1 as Manager},
    };

    /// The windows of all apps with their titles, and the seat that activates them.
    struct Taskbar {
        windows: RwSignal<Vec<(Handle, String)>>,
        seat: WlSeat,
    }

    /// Follows the windows until the scope of the calling code ends. Returns `None`
    /// where the compositor does not tell them.
    fn follow_windows() -> Option<Taskbar> {
        let connection = wayland::connection()?;
        let (globals, queue) = registry_queue_init::<Windows>(&connection).ok()?;
        let manager: Manager = globals.bind(&queue.handle(), 1..=3, ()).ok()?;
        let seat: WlSeat = globals.bind(&queue.handle(), 5..=9, ()).ok()?;
        let windows = RwSignal::new(Vec::new());
        let taskbar = Taskbar {
            windows: windows.clone(),
            seat: seat.clone(),
        };
        let state = Rc::new(RefCell::new((queue, Windows::default())));
        let events = Rc::clone(&state);
        wayland::on_events(move || {
            let (queue, open) = &mut *events.borrow_mut();
            if queue.dispatch_pending(open).is_ok_and(|events| events > 0) {
                windows.set(open.told());
            }
        });
        Owner::on_cleanup(move || {
            let (queue, open) = &mut *state.borrow_mut();
            manager.stop();
            // Windows may still come until the compositor has heard of it.
            let _ = queue.roundtrip(open);
            for window in &open.0 {
                window.handle.destroy();
            }
            seat.release();
            let _ = queue.flush();
        });
        Some(taskbar)
    }

    /// A window, whose title counts once the compositor said that this was all.
    struct Window {
        handle: Handle,
        title: String,
        told: Option<String>,
    }

    #[derive(Default)]
    struct Windows(Vec<Window>);

    impl Windows {
        fn told(&self) -> Vec<(Handle, String)> {
            let each = self.0.iter();
            each.filter_map(|window| Some((window.handle.clone(), window.told.clone()?)))
                .collect()
        }
    }

    impl Dispatch<Manager, ()> for Windows {
        fn event(
            windows: &mut Self,
            _: &Manager,
            event: manager::Event,
            (): &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let manager::Event::Toplevel { toplevel } = event {
                windows.0.push(Window {
                    handle: toplevel,
                    title: String::new(),
                    told: None,
                });
            }
        }

        event_created_child!(Windows, Manager, [
            manager::EVT_TOPLEVEL_OPCODE => (Handle, ()),
        ]);
    }

    impl Dispatch<Handle, ()> for Windows {
        fn event(
            windows: &mut Self,
            handle: &Handle,
            event: handle::Event,
            (): &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            let mut each = windows.0.iter_mut();
            let Some(window) = each.find(|window| window.handle == *handle) else {
                return;
            };
            match event {
                handle::Event::Title { title } => window.title = title,
                handle::Event::Done => window.told = Some(window.title.clone()),
                handle::Event::Closed => {
                    windows.0.retain(|window| window.handle != *handle);
                    handle.destroy();
                }
                _ => {}
            }
        }
    }

    impl Dispatch<WlRegistry, GlobalListContents> for Windows {
        fn event(
            _: &mut Self,
            _: &WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    delegate_noop!(Windows: ignore WlSeat);

    fn taskbar() -> Element<Panel> {
        let Some(Taskbar { windows, seat }) = follow_windows() else {
            return row().child(label("This desktop does not list its windows"));
        };
        let list = for_each(
            move || windows.get(),
            |window| window.clone(),
            move |(handle, title)| {
                let seat = seat.clone();
                button(title).on_press(move || handle.activate(&seat))
            },
        );
        row().child(list.direction(Direction::Row))
    }
}

/// The app that shows on a bare display.
#[cfg(target_os = "linux")]
#[expect(dead_code, reason = "it takes the display of the machine")]
mod kiosk {
    use smudge::commands;
    use smudge::core::window::WindowAttributes;
    use smudge::kms::{self, KmsOptions, PlatformError};
    use smudge::prelude::*;

    fn main() -> Result<(), PlatformError> {
        let options = KmsOptions {
            window: WindowAttributes::new()
                .clear_color(Color::rgb(16, 17, 21))
                .into(),
            ..KmsOptions::default()
        };
        kms::run(options, || {
            column()
                .align_items(Align::Center)
                .justify_content(Justify::Center)
                .child(label("Welcome"))
                .child(button("End").on_press(commands::close))
        })
    }
}
