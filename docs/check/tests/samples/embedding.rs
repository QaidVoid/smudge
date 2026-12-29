//! Mirrors docs/guide/embedding.md: its Rust samples, held as modules.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs,
//! and names the page leaves undefined are stubbed next to their
//! block. The page is the source of truth: change it here and there
//! together. The allows hold what page text may carry without a
//! compiler's blessing, so page edits trip this check only for real
//! API drift.
#![cfg(not(target_arch = "wasm32"))]
#![allow(dead_code)]
#![allow(unused_imports)]


mod pixel_buffer {
    use std::time::Instant;

    use smudge::core::input::{InputEvent, Pointer, PointerButton};
    use smudge::core::window::SurfaceId;
    use smudge::embed::{EmbedError, Embedded, PixelFormat, PixelTarget, Presentation};
    use smudge::prelude::*;

    fn counter(count: RwSignal<i32>) -> impl IntoElement {
        let press = count.clone();
        column()
            .padding(px(24.0))
            .child(button("Count up").on_press(move || press.update(|count| *count += 1)))
            .child(label(move || format!("Clicked {} times", count.get())))
    }

    fn draw(app: &mut Embedded, surface: SurfaceId, pixels: &mut [u8]) -> Result<(), EmbedError> {
        let mut target = PixelTarget {
            pixels,
            width: 280,
            height: 140,
            stride: 280 * 4,
            format: PixelFormat::Xrgb8888,
            age: 0,
        };
        let token = app.render_cpu(surface, &mut target)?.token;
        app.presented(token, Presentation::Shown);
        Ok(())
    }

    fn press_once(count: RwSignal<i32>) -> Result<Vec<u8>, EmbedError> {
        let mut app = Embedded::new(Instant::now, [], WindowAttributes::new(), || counter(count));
        let surface = app.surfaces().next().expect("an app starts with one surface");
        app.configure(surface, Size::new(280.0, 140.0), 1.0);
        let mut pixels = vec![0; 280 * 140 * 4];
        draw(&mut app, surface, &mut pixels)?;

        let position = Point { x: 40.0, y: 36.0 };
        let (button, pointer) = (PointerButton::Primary, Pointer::MOUSE);
        app.handle_event(surface, InputEvent::PointerMoved { position, pointer });
        app.handle_event(surface, InputEvent::PointerDown { position, button, pointer });
        app.handle_event(surface, InputEvent::PointerUp { position, button, pointer });

        draw(&mut app, surface, &mut pixels)?;
        Ok(pixels)
    }

    #[test]
    fn the_press_counts_and_shows_in_the_pixels() {
        let count = RwSignal::new(0);
        let pressed = press_once(count.clone()).expect("the target fits");
        assert_eq!(count.get(), 1);
        let one = RwSignal::new(1);
        let mut app = Embedded::new(Instant::now, [], WindowAttributes::new(), || counter(one));
        let surface = app.surfaces().next().expect("an app starts with one surface");
        app.configure(surface, Size::new(280.0, 140.0), 1.0);
        let mut unpressed = vec![0; pressed.len()];
        draw(&mut app, surface, &mut unpressed).expect("the target fits");
        let label = 280 * 4 * 70..;
        assert_eq!(pressed[label.clone()], unpressed[label]);
    }
}

mod host_loop {
    use smudge::core::window::SurfaceId;
    use smudge::embed::{EmbedError, Embedded, HostRequest, PixelFormat, PixelTarget, Presentation};
    use smudge::prelude::*;

    fn run(app: &mut Embedded, host: &mut Host) -> Result<(), EmbedError> {
        loop {
            for (surface, event) in host.input() {
                app.handle_event(surface, event);
            }
            app.advance();
            for request in app.take_requests() {
                match request {
                    HostRequest::OpenSurface { surface, attributes, .. } => {
                        host.add(surface);
                        app.configure(surface, attributes.size, host.scale());
                    }
                    HostRequest::CloseSurface(surface) => host.remove(surface),
                    HostRequest::Cursor(surface, cursor) => host.set_cursor(surface, cursor),
                    _ => {}
                }
            }
            for surface in app.surfaces().collect::<Vec<_>>() {
                if !app.needs_render(surface) {
                    continue;
                }
                let Some((width, height)) = app.pixel_size(surface) else {
                    continue;
                };
                let buffer = host.buffer(surface, width, height);
                let mut target = PixelTarget {
                    stride: width * 4,
                    format: PixelFormat::Argb8888,
                    age: buffer.age,
                    pixels: &mut buffer.pixels,
                    width,
                    height,
                };
                let frame = match app.render_cpu(surface, &mut target) {
                    Ok(frame) => frame,
                    Err(EmbedError::NotConfigured) => continue,
                    Err(error) => return Err(error),
                };
                let token = frame.token;
                let outcome = if host.show(surface, frame.damage) {
                    Presentation::Shown
                } else {
                    Presentation::Discarded
                };
                app.presented(token, outcome);
            }
            let draws = app.surfaces().any(|surface| app.needs_render(surface));
            host.wait(app.wants_advance(), draws);
        }
    }

    struct Buffer {
        pixels: Vec<u8>,
        age: u8,
    }

    trait Shows {
        fn input(&mut self) -> Vec<(SurfaceId, smudge::core::input::InputEvent)>;
        fn add(&mut self, surface: SurfaceId);
        fn remove(&mut self, surface: SurfaceId);
        fn scale(&self) -> f32;
        fn set_cursor(&mut self, surface: SurfaceId, cursor: smudge::core::window::Cursor);
        fn buffer(&mut self, surface: SurfaceId, width: u32, height: u32) -> &mut Buffer;
        fn show(&mut self, surface: SurfaceId, damage: &[smudge::core::geometry::PixelRect]) -> bool;
        fn wait(&mut self, until: Option<std::time::Instant>, draws: bool);
    }

    type Host = dyn Shows;
}

fn open_a_title_bar(
    app: &mut smudge::embed::Embedded,
) -> Result<(), smudge::core::window::SurfaceError> {
    use smudge::prelude::*;

    let (bar, title) = app.open_surface(WindowAttributes::new(), || {
        let title = RwSignal::new("Terminal".to_owned());
        let shown = title.clone();
        (title, label(move || shown.get()))
    })?;
    app.configure(bar.id(), Size::new(640.0, 28.0), 1.0);

    title.set("Editor".to_owned());
    Ok(())
}

fn set_the_look(app: &mut smudge::embed::Embedded) {
    use smudge::core::stylesheet::Stylesheet;
    use smudge::core::theme::ColorScheme;

    app.with_app(|app| {
        app.add_stylesheet(Stylesheet::parse("host.css", "button { border-radius: 0; }"));
        app.set_color_scheme(Some(ColorScheme::Dark));
        app.set_reduced_motion(true);
    });
}

fn send_a_key(
    app: &mut smudge::embed::Embedded,
    surface: smudge::core::window::SurfaceId,
    keysym: u32,
    character: Option<&str>,
    control: bool,
) {
    use smudge::core::input::{InputEvent, KeyEvent, Modifiers};
    use smudge::embed::key_from_keysym;

    if let Some(key) = key_from_keysym(keysym, character) {
        app.handle_event(
            surface,
            InputEvent::Key(KeyEvent {
                key,
                pressed: true,
                repeat: false,
                modifiers: Modifiers { control, ..Modifiers::default() },
                text: character.filter(|_| !control).map(str::to_owned),
            }),
        );
    }
}

mod drags {
    use smudge::core::drag::DragActions;
    use smudge::embed::HostDragIcon;

    trait Drags {
        fn start(&mut self, types: Vec<(String, std::sync::Arc<[u8]>)>, actions: DragActions);
        fn cancel(&mut self);
        fn show_icon(&mut self, icon: HostDragIcon);
    }

    use smudge::core::geometry::Point;
    use smudge::core::window::SurfaceId;
    use smudge::embed::{Embedded, HostRequest};

    /// What is below the pointer during a drag.
    enum Below {
        App(SurfaceId, Point),
        Program,
        Nothing,
    }

    fn drag_moved(app: &mut Embedded, below: &Below) {
        app.drag_over(match *below {
            Below::App(surface, position) => Some((surface, position)),
            Below::Program | Below::Nothing => None,
        });
    }

    fn drag_dropped(app: &mut Embedded, below: &Below) {
        match *below {
            Below::App(surface, position) => app.drop_drag(surface, position),
            Below::Program => {}
            Below::Nothing => app.end_drag(None),
        }
    }

    fn answer(host: &mut impl Drags, request: HostRequest) {
        match request {
            HostRequest::Drag(_, Some(drag)) => host.start(drag.types(), drag.actions),
            HostRequest::Drag(_, None) => host.cancel(),
            HostRequest::DragIcon(_, icon) => host.show_icon(icon),
            _ => {}
        }
    }
}

fn draw_a_title_bar(
    app: &mut smudge::embed::Embedded,
) -> Result<(), smudge::commands::SurfaceError> {
    use smudge::commands::WindowState;
    use smudge::prelude::*;
    use smudge::widgets::title_bar;

    let (bar, ()) = app.open_surface(WindowAttributes::new(), || ((), title_bar()))?;
    app.configure(bar.id(), Size::new(640.0, 30.0), 1.0);
    app.set_title(bar.id(), "Terminal");
    app.set_window_state(bar.id(), WindowState::default().with_maximized(true));
    app.set_focus(Some(bar.id()));
    Ok(())
}

fn open_a_popup() {
    use smudge::prelude::*;

    use smudge::commands;
    use smudge::core::window::{PopupPlace, SurfaceRole};

    let button = Rect::new(8.0, 4.0, 48.0, 28.0);
    let place = PopupPlace::new(button).grab(true);
    commands::open(WindowAttributes::new().role(SurfaceRole::Popup(place)), || {
        column().child(label("Restore")).child(label("Close"))
    });
}

mod popups {
    use smudge::core::window::SurfaceId;
    use smudge::embed::Embedded;
    use smudge::prelude::*;

    fn place_popup(app: &mut Embedded, popup: SurfaceId, room: Rect) -> Option<Rect> {
        let output = Size::new(room.width(), room.height());
        let (place, size) = app.wanted_popup(popup, output)?;
        let area = place.place(size, room);
        app.configure(popup, Size::new(area.width(), area.height()), 1.0);
        app.set_popup_position(popup, area.origin());
        Some(area)
    }

    #[test]
    fn a_popup_gets_the_size_of_its_content_and_goes_above_at_the_bottom() {
        use smudge::core::window::{Capability, PopupPlace, SurfaceRole};

        let several = [Capability::SeveralWindows, Capability::Popup];
        let now = std::time::Instant::now;
        let mut app = Embedded::new(now, several, WindowAttributes::new(), || label("Host"));
        let items = || ((), panel().size(Size::new(90.0, 50.0)));
        let place = PopupPlace::new(Rect::new(8.0, 4.0, 48.0, 28.0));
        let attributes = WindowAttributes::new().role(SurfaceRole::Popup(place));
        let opened = app.open_surface(attributes, items);
        let (popup, ()) = opened.expect("the host shows several surfaces");
        let room = Rect::new(-20.0, -400.0, 300.0, 60.0);
        let area = place_popup(&mut app, popup.id(), room);
        assert_eq!(area, Some(Rect::new(8.0, -46.0, 98.0, 4.0)));
        assert_eq!(app.pixel_size(popup.id()), Some((90, 50)));
    }
}

mod input_methods {
    use smudge::core::window::SurfaceId;
    use smudge::embed::{Embedded, HostTextInput, InputMethodEdit};

    /// The field that the host's input method types into.
    #[derive(Default)]
    struct Typing {
        field: Option<HostTextInput>,
    }

    impl Typing {
        /// Answers `HostRequest::TextInput`.
        fn follow(&mut self, _surface: SurfaceId, field: Option<HostTextInput>) {
            self.field = field;
        }

        /// Takes what the input method sent in one go.
        fn write(&mut self, app: &mut Embedded, commit: String, preedit: String) {
            let Some(field) = &self.field else { return };
            let mut edit = InputMethodEdit::default();
            edit.preedit_cursor = Some((preedit.len(), preedit.len()));
            (edit.commit, edit.preedit) = (commit, preedit);
            app.compose(field.key, edit);
        }
    }

    #[test]
    fn an_answer_of_the_input_method_goes_into_the_field() {
        use smudge::core::window::Capability;
        use smudge::embed::HostRequest;
        use smudge::prelude::*;

        let name = RwSignal::new(String::new());
        let shown = name.clone();
        let can = [Capability::InputMethod];
        let build = || text_input(shown).autofocus();
        let now = std::time::Instant::now;
        let mut app = Embedded::new(now, can, WindowAttributes::new(), build);
        let window = app.surfaces().next().expect("the app has a surface");
        app.configure(window, Size::new(200.0, 40.0), 1.0);
        app.set_focus(Some(window));
        let mut pixels = vec![0; 200 * 40 * 4];
        let mut target = smudge::embed::PixelTarget {
            pixels: &mut pixels,
            width: 200,
            height: 40,
            stride: 200 * 4,
            format: smudge::embed::PixelFormat::Xrgb8888,
            age: 0,
        };
        app.render_cpu(window, &mut target).expect("the target fits");
        let mut typing = Typing::default();
        for request in app.take_requests() {
            if let HostRequest::TextInput(surface, field) = request {
                typing.follow(surface, field);
            }
        }
        typing.write(&mut app, "日本".to_owned(), "go".to_owned());
        assert_eq!(name.get(), "日本");
    }
}

mod textures {
    use smudge::core::window::SurfaceId;
    use smudge::embed::{EmbedError, Embedded, Presentation};
    use smudge::gpu::{GpuDevice, GpuError, wgpu};

    fn lend_the_device(
        app: &mut Embedded,
        adapter: &wgpu::Adapter,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<(), GpuError> {
        let shared = GpuDevice::new(adapter, device.clone(), queue.clone())?;
        app.set_gpu(Some(shared));
        Ok(())
    }

    fn draw_into(
        app: &mut Embedded,
        surface: SurfaceId,
        texture: &wgpu::Texture,
    ) -> Result<(), EmbedError> {
        let token = app.render_gpu(surface, texture)?.token;
        app.presented(token, Presentation::Shown);
        Ok(())
    }
}

mod panics {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use smudge::embed::Embedded;

    fn advance_or_end(slot: &mut Option<Embedded>) {
        let Some(app) = slot else { return };
        if catch_unwind(AssertUnwindSafe(|| app.advance())).is_err() {
            *slot = None;
        }
    }

    #[test]
    fn an_app_that_panics_is_gone_and_the_host_goes_on() {
        use smudge::prelude::*;

        let bad = RwSignal::new(false);
        let read = bad.clone();
        let build = move || {
            label(move || {
                assert!(!read.get(), "the app");
                String::new()
            })
        };
        let now = std::time::Instant::now;
        let mut slot = Some(Embedded::new(now, [], WindowAttributes::new(), build));
        advance_or_end(&mut slot);
        assert!(slot.is_some());
        bad.set(true);
        advance_or_end(&mut slot);
        assert!(slot.is_none());
    }
}
