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

fn start_hidden() {
    let options = WindowOptions {
        window: WindowAttributes::new().layer(LayerAttributes::new()).visible(false),
        run_until: RunUntil::Quit,
        ..WindowOptions::default()
    };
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
