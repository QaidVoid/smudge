//! The window system of desktop and web targets.

use std::num::NonZeroU32;
use std::sync::Arc;
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use smudge_core::app::{App, AppConfig, FrameOutput};
#[cfg(not(target_arch = "wasm32"))]
use smudge_core::clipboard::MemoryClipboard;
use smudge_core::element::IntoElement;
use smudge_core::geometry::Point;
use smudge_core::input::InputEvent;
use smudge_core::theme::ColorValue;
use smudge_core::window::{Cursor, WindowState as Geometry};
use softbuffer::{Context, Surface};
use web_time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, Ime, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle, WindowHandle,
};
#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
use winit::window::WindowAttributes;
use winit::window::{CursorIcon, ResizeDirection, Window, WindowId};

use super::{PlatformEvent, UserEvent};
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use crate::a11y_delivery::A11yDelivery;
#[cfg(not(target_family = "wasm"))]
use crate::desktop_theme::{Locations, watch::DesktopTheme};
#[cfg(all(feature = "hot-reload", target_os = "linux"))]
use crate::driver::Remount;
use crate::driver::{DEFAULT_PERIOD, FrameScript, Pacing, WindowState, logical_size, observe_size};
#[cfg(all(
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
use crate::driver::{FIRST_FRAME_HOLD, apply_appearance};
use crate::error::PlatformError;
use crate::events::EventTranslator;
use crate::present::{CpuFrames, PresentStats, PresentedFrame, Presenter};
use crate::renderer::RendererChoice;
#[cfg(all(
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
use crate::wayland_data_device::WaylandDataDevice;
#[cfg(target_arch = "wasm32")]
use crate::web_appearance;
use crate::window::WindowOptions;

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
#[derive(Clone)]
struct A11yHandler {
    window_id: WindowId,
    generation: Arc<AtomicUsize>,
    proxy: winit::event_loop::EventLoopProxy<UserEvent>,
}

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
impl A11yHandler {
    fn send(&self, generation: usize, window_event: accesskit_winit::WindowEvent) {
        let event = accesskit_winit::Event {
            window_id: self.window_id,
            window_event,
        };
        let _ = self
            .proxy
            .send_event(PlatformEvent::A11y(generation, event));
    }
}

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
impl accesskit::ActivationHandler for A11yHandler {
    fn request_initial_tree(&mut self) -> Option<accesskit::TreeUpdate> {
        let next = self
            .generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        self.send(next, accesskit_winit::WindowEvent::InitialTreeRequested);
        None
    }
}

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
impl accesskit::ActionHandler for A11yHandler {
    fn do_action(&mut self, request: accesskit::ActionRequest) {
        self.send(
            self.generation.load(Ordering::Acquire),
            accesskit_winit::WindowEvent::ActionRequested(request),
        );
    }
}

#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
impl accesskit::DeactivationHandler for A11yHandler {
    fn deactivate_accessibility(&mut self) {
        self.send(
            self.generation.load(Ordering::Acquire),
            accesskit_winit::WindowEvent::AccessibilityDeactivated,
        );
    }
}

/// Checks the options, then creates the event loop and the state it drives.
pub(crate) fn prepare<E, B>(
    options: WindowOptions,
    build: B,
    configure: Configure,
) -> Result<(EventLoop<UserEvent>, Platform<E, B>), PlatformError>
where
    E: IntoElement + 'static,
    B: FnOnce() -> E + 'static,
{
    if matches!(options.clear_color, ColorValue::Literal(color) if !color.is_opaque()) {
        return Err(PlatformError::ClearColor);
    }
    let renderer = options.renderer.with_env_override()?;
    #[cfg(not(target_family = "wasm"))]
    let desktop_theme = Locations::from_env(|key| std::env::var_os(key));
    #[cfg(target_arch = "wasm32")]
    let canvas = options.web_canvas.as_deref().map(web_canvas).transpose()?;

    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .map_err(PlatformError::EventLoop)?;
    let proxy = event_loop.create_proxy();
    let platform = Platform {
        renderer,
        #[cfg(not(target_family = "wasm"))]
        desktop_theme: Some(desktop_theme),
        options,
        build: Some(build),
        configure: Some(configure),
        script: None,
        #[cfg(all(feature = "hot-reload", target_os = "linux"))]
        remount: None,
        state: None,
        error: None,
        proxy,
        #[cfg(target_arch = "wasm32")]
        canvas,
    };
    Ok((event_loop, platform))
}

/// Finds the page's `<canvas>` element with the id `id`.
#[cfg(target_arch = "wasm32")]
pub(crate) fn web_canvas(id: &str) -> Result<web_sys::HtmlCanvasElement, PlatformError> {
    use wasm_bindgen::JsCast;

    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.get_element_by_id(id))
        .and_then(|element| element.dyn_into().ok())
        .ok_or_else(|| PlatformError::WebCanvas(id.to_owned()))
}

/// Runs `platform` on `event_loop` until the window closes.
pub(crate) fn launch<E, B>(
    event_loop: EventLoop<UserEvent>,
    // The web loop takes the state by value, so nothing mutates it here.
    #[cfg_attr(target_arch = "wasm32", allow(unused_mut))] mut platform: Platform<E, B>,
) -> Result<(), PlatformError>
where
    E: IntoElement + 'static,
    B: FnOnce() -> E + 'static,
{
    // The web loop runs on the browser's own event loop and never runs to
    // completion, so it is started and can no longer return an error. A
    // failure after it started only stops the run.
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        event_loop.spawn_app(web::WebPlatform::new(platform));
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        event_loop
            .run_app(&mut platform)
            .map_err(PlatformError::EventLoop)?;
        match platform.error.take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

/// The state the event loop drives.
pub(crate) struct Platform<E, B>
where
    E: IntoElement,
    B: FnOnce() -> E,
{
    /// The renderer the window presents with, after the environment override.
    pub(crate) renderer: RendererChoice,
    /// Theme locations resolved before the app can change its working directory.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) desktop_theme: Option<Locations>,
    /// The settings the window opens with.
    pub(crate) options: WindowOptions,
    /// The element to mount, until the window first appears.
    pub(crate) build: Option<B>,
    /// The caller's setup, run once the app exists.
    pub(crate) configure: Option<Configure>,
    /// A frame script waiting for the window to open.
    pub(crate) script: Option<FrameScript>,
    /// What rebuilds the root after a hot patch, when the app was started
    /// through [`run_view`].
    #[cfg(all(feature = "hot-reload", target_os = "linux"))]
    pub(crate) remount: Option<Remount>,
    /// The window, its app and its renderer, once the window exists.
    pub(crate) state: Option<WindowState>,
    /// The first error that stopped the run.
    pub(crate) error: Option<PlatformError>,
    /// The sender that messages from other threads and the accessibility
    /// adapter post their events through.
    pub(crate) proxy: winit::event_loop::EventLoopProxy<UserEvent>,
    /// The page's canvas the window draws into, when
    /// [`WindowOptions::web_canvas`] named one.
    #[cfg(target_arch = "wasm32")]
    pub(crate) canvas: Option<web_sys::HtmlCanvasElement>,
}

/// The setup a caller hands to [`run_with`], boxed so the platform state does
/// not become generic over it.
pub(crate) type Configure = Box<dyn FnOnce(&mut App)>;

impl<E, B> Platform<E, B>
where
    E: IntoElement + 'static,
    B: FnOnce() -> E + 'static,
{
    /// Creates the window, its app and its presentation path.
    pub(crate) fn create(
        &mut self,
        event_loop: &ActiveEventLoop,
    ) -> Result<WindowState, PlatformError> {
        let display = event_loop
            .display_handle()
            .ok()
            .map(|handle| handle.as_raw());
        let wayland = matches!(display, Some(RawDisplayHandle::Wayland(_)));
        let x11 = matches!(
            display,
            Some(RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_))
        );
        let position = if wayland || cfg!(target_arch = "wasm32") {
            None
        } else {
            self.options.position.and_then(|position| {
                restore_position(
                    position,
                    event_loop.available_monitors().map(|monitor| {
                        (monitor.position(), monitor.size(), monitor.scale_factor())
                    }),
                )
            })
        };
        let attributes = Window::default_attributes().with_title(self.options.title.clone());
        #[cfg(target_arch = "wasm32")]
        let page_canvas = self.canvas.take();
        #[cfg(target_arch = "wasm32")]
        let sized_by_page = page_canvas.is_some();
        #[cfg(not(target_arch = "wasm32"))]
        let sized_by_page = false;
        let attributes = if sized_by_page {
            attributes
        } else {
            attributes.with_inner_size(LogicalSize::new(
                f64::from(self.options.size.width),
                f64::from(self.options.size.height),
            ))
        };
        let attributes = attributes
            .with_decorations(self.options.decorations)
            .with_maximized(wayland && self.options.maximized)
            .with_window_icon(self.options.icon.as_ref().and_then(window_icon))
            // The accessibility adapter must be attached before the window is
            // shown, so the window starts hidden and is shown once the
            // adapter is attached, or on X11 once the hold on its first
            // frame ends.
            .with_visible(false);
        #[cfg(not(target_os = "macos"))]
        let attributes = match position {
            Some(position) => attributes.with_position(position),
            None => attributes,
        };
        let attributes = match self.options.min_size {
            Some(size) => attributes.with_min_inner_size(LogicalSize::new(
                f64::from(size.width),
                f64::from(size.height),
            )),
            None => attributes,
        };
        #[cfg(any(
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        ))]
        let attributes = match self.options.app_id.clone() {
            Some(app_id) => with_app_name(attributes, app_id),
            None => attributes,
        };
        // A web window draws into a canvas, which the page shows only once it
        // is part of the document.
        #[cfg(target_arch = "wasm32")]
        let attributes = {
            use winit::platform::web::WindowAttributesExtWebSys;
            match page_canvas {
                Some(canvas) => attributes.with_canvas(Some(canvas)),
                None => attributes.with_append(true),
            }
        };
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .map_err(PlatformError::Window)?,
        );
        crate::handle::opened(&window);
        #[cfg(all(
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        ))]
        let created = Instant::now();
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        let (adapter, reader_generation) = {
            let generation = Arc::new(AtomicUsize::new(0));
            let handler = A11yHandler {
                window_id: window.id(),
                generation: Arc::clone(&generation),
                proxy: self.proxy.clone(),
            };
            let adapter = accesskit_winit::Adapter::with_direct_handlers(
                event_loop,
                &window,
                handler.clone(),
                handler.clone(),
                handler,
            );
            (adapter, generation)
        };
        // On macOS the creation attribute positions the content, not the frame.
        #[cfg(target_os = "macos")]
        if let Some(point) = self.options.position.filter(|_| position.is_some()) {
            window.set_outer_position(winit::dpi::LogicalPosition::new(
                f64::from(point.x),
                f64::from(point.y),
            ));
        }
        let mut restore_size = self.options.size;
        if let Some(min) = self.options.min_size {
            restore_size.width = restore_size.width.max(min.width);
            restore_size.height = restore_size.height.max(min.height);
        }
        let mut geometry = observe_size(
            Geometry::default().with_size(restore_size),
            window.inner_size(),
            window.scale_factor() as f32,
            window.is_maximized(),
        );
        let maximize = self.options.maximized && !wayland && !cfg!(target_arch = "wasm32");
        // Attach accessibility before maximizing on Windows, where the
        // maximize call can itself show the window. X11 maximizes only a
        // mapped window, and shows the window once it is known whether its
        // first frame is held.
        if maximize && !x11 {
            window.set_maximized(true);
        }
        if !x11 {
            window.set_visible(true);
        }
        geometry.maximized = window.is_maximized();
        let scale = window.scale_factor() as f32;
        let physical = window.inner_size();
        geometry.position = window_position(&window, scale);
        let build = self
            .build
            .take()
            .expect("the window is created only once, so its element is still waiting");
        let mut app = App::new(
            AppConfig {
                viewport: logical_size(physical, scale),
                scale,
                clear_color: self.options.clear_color,
                repaint: self.options.repaint,
            },
            build,
        );
        #[cfg(not(target_family = "wasm"))]
        let desktop_theme = DesktopTheme::start(
            self.desktop_theme
                .take()
                .expect("the window takes its theme locations only once"),
            &mut app,
            #[cfg(target_os = "linux")]
            {
                let proxy = self.proxy.clone();
                move || {
                    let _ = proxy.send_event(PlatformEvent::DesktopThemeChanged);
                }
            },
        );
        app.set_window_state(geometry);
        #[cfg(all(
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        ))]
        let data_device = {
            let proxy = self.proxy.clone();
            WaylandDataDevice::open(&window, move || {
                let _ = proxy.send_event(PlatformEvent::WaylandDataDevice);
            })
        };
        #[cfg(not(target_arch = "wasm32"))]
        app.set_clipboard(
            crate::clipboard::open(|| {
                #[cfg(all(
                    unix,
                    not(any(
                        target_os = "redox",
                        target_family = "wasm",
                        target_os = "android",
                        target_os = "ios",
                        target_os = "macos"
                    ))
                ))]
                return data_device.as_ref().map(WaylandDataDevice::clipboard);
                #[cfg(not(all(
                    unix,
                    not(any(
                        target_os = "redox",
                        target_family = "wasm",
                        target_os = "android",
                        target_os = "ios",
                        target_os = "macos"
                    ))
                )))]
                None
            })
            .unwrap_or_else(|| Box::new(MemoryClipboard::default())),
        );
        #[cfg(target_arch = "wasm32")]
        let browser_clipboard = crate::web_clipboard::BrowserClipboard::default();
        #[cfg(target_arch = "wasm32")]
        app.set_clipboard(Box::new(browser_clipboard.clone()));
        if let Some(configure) = self.configure.take() {
            app.configure(configure);
        }

        #[cfg(all(
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        ))]
        let first_frame_hold = Some(created + FIRST_FRAME_HOLD);
        #[cfg(all(
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        ))]
        let show_after_hold = x11.then_some(maximize);

        #[cfg(all(
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        ))]
        {
            let proxy = self.proxy.clone();
            crate::color_scheme::start(move |report| {
                let _ = proxy.send_event(PlatformEvent::AppearanceChanged(report));
            });
        }

        let motion_watcher_started = app.wants_system_reduced_motion();
        if motion_watcher_started {
            watch_reduced_motion(&mut app, &self.proxy);
        }

        #[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
        app.set_system_color_scheme(window.theme().map(color_scheme));
        #[cfg(target_arch = "wasm32")]
        let appearance_listeners = web_appearance::watch(&mut app, &self.proxy);

        // A message from another thread posts a wake through the proxy, so a
        // sending thread never polls and the window never does either.
        let proxy = self.proxy.clone();
        app.set_remote_waker(move || {
            let _ = proxy.send_event(PlatformEvent::Wake);
        });

        let (width, height) = app.surface_size();
        let presenter = create_presenter(
            &window,
            self.renderer,
            width,
            height,
            self.options.show_damage,
        )?;
        #[cfg(feature = "gpu")]
        if let (Some(handle), Some(summary)) =
            (self.options.stats.as_ref(), presenter.adapter_summary())
        {
            handle.set_adapter(summary);
        }

        let weak = Arc::downgrade(&window);
        #[cfg(any(
            feature = "_devtools",
            all(feature = "a11y", not(target_arch = "wasm32"))
        ))]
        let app_woke = std::rc::Rc::new(std::cell::Cell::new(false));
        #[cfg(any(
            feature = "_devtools",
            all(feature = "a11y", not(target_arch = "wasm32"))
        ))]
        let woke = std::rc::Rc::clone(&app_woke);
        app.set_wake_callback(move || {
            #[cfg(any(
                feature = "_devtools",
                all(feature = "a11y", not(target_arch = "wasm32"))
            ))]
            woke.set(true);
            if let Some(window) = weak.upgrade() {
                window.request_redraw();
            }
        });
        #[cfg(all(
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        ))]
        if first_frame_hold.is_none() {
            window.request_redraw();
        }
        #[cfg(not(all(
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        )))]
        window.request_redraw();

        // Some backends send no focus event for a window that starts without
        // the input focus, so the state is seeded before the first frame.
        app.handle_event(InputEvent::WindowFocus(window.has_focus()));

        #[cfg(feature = "_devtools")]
        let mut presenter = presenter;
        #[cfg(feature = "_devtools")]
        let devtools = {
            let mut devtools =
                crate::devtools::Devtools::new(&mut app, logical_size(physical, scale), scale);
            devtools.start_repaint(self.options.repaint);
            let weak = Arc::downgrade(&window);
            devtools.set_wake(move || {
                if let Some(window) = weak.upgrade() {
                    window.request_redraw();
                }
            });
            presenter.set_overlay(devtools.is_open());
            // The devtools learn the window's focus as the app did above,
            // so a window that opens unfocused stays so on both sides.
            devtools.dispatch(&mut app, InputEvent::WindowFocus(window.has_focus()));
            devtools
        };

        let frame_period = frame_period(&window);
        Ok(WindowState {
            window,
            app,
            #[cfg(not(target_family = "wasm"))]
            desktop_theme,
            #[cfg(target_arch = "wasm32")]
            browser_clipboard,
            #[cfg(target_arch = "wasm32")]
            _appearance_listeners: appearance_listeners,
            geometry,
            translator: EventTranslator::new(),
            #[cfg(all(
                unix,
                not(any(
                    target_os = "redox",
                    target_family = "wasm",
                    target_os = "android",
                    target_os = "ios",
                    target_os = "macos"
                ))
            ))]
            data_device,
            presenter,
            stats: PresentStats::default(),
            stats_handle: self.options.stats.clone(),
            on_frame: self.options.on_frame.take(),
            on_event: self.options.on_event.take(),
            script: self.script.take(),
            rendered: false,
            #[cfg(all(
                unix,
                not(any(
                    target_os = "redox",
                    target_family = "wasm",
                    target_os = "android",
                    target_os = "ios",
                    target_os = "macos"
                ))
            ))]
            first_frame_hold,
            #[cfg(all(
                unix,
                not(any(
                    target_os = "redox",
                    target_family = "wasm",
                    target_os = "android",
                    target_os = "ios",
                    target_os = "macos"
                ))
            ))]
            show_after_hold,
            motion_watcher_started,
            pacing: Pacing {
                drawable: physical.width > 0 && physical.height > 0,
                frame_limit: self.options.frame_limit,
                frames_presented: 0,
                frame_period,
                next_frame: None,
                covered: false,
                owed: false,
                misses: 0,
            },
            scale,
            physical: (physical.width, physical.height),
            ime_area: None,
            ime_scale: scale,
            ime_purpose: smudge_core::input::ImePurpose::Normal,
            ime_off_for_passwords: ime_off_for_passwords(event_loop),
            ime_allowed: false,
            ime_held: false,
            cursor: CursorIcon::Default,
            cursor_visible: true,
            pointer_locked: false,
            #[cfg(feature = "_devtools")]
            devtools,
            #[cfg(feature = "_devtools")]
            toggled: false,
            #[cfg(any(
                feature = "_devtools",
                all(feature = "a11y", not(target_arch = "wasm32"))
            ))]
            app_woke,
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            adapter,
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            reader_generation,
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            a11y: smudge_a11y::Projection::new(self.options.title.clone()),
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            delivery: A11yDelivery::default(),
        })
    }
}

impl<E, B> ApplicationHandler<UserEvent> for Platform<E, B>
where
    E: IntoElement + 'static,
    B: FnOnce() -> E + 'static,
{
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        match self.create(event_loop) {
            Ok(state) => self.state = Some(state),
            Err(error) => self.fail(event_loop, error),
        }
    }

    fn user_event(
        &mut self,
        // Only a hot patch needs the loop, to tell whether it is exiting.
        #[cfg_attr(
            not(all(feature = "hot-reload", target_os = "linux")),
            allow(unused_variables)
        )]
        event_loop: &ActiveEventLoop,
        event: UserEvent,
    ) {
        match event {
            #[cfg(target_os = "linux")]
            PlatformEvent::DesktopThemeChanged => {
                if let Some(state) = self.state.as_mut()
                    && state.desktop_theme.reload(&mut state.app)
                {
                    state.window.request_redraw();
                }
            }
            PlatformEvent::Wake => {
                if let Some(state) = self.state.as_mut()
                    && state.app.needs_frame()
                {
                    state.window.request_redraw();
                }
            }
            #[cfg(all(
                unix,
                not(any(
                    target_os = "redox",
                    target_family = "wasm",
                    target_os = "android",
                    target_os = "ios",
                    target_os = "macos"
                ))
            ))]
            PlatformEvent::WaylandDataDevice => {}
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            PlatformEvent::A11y(generation, event) => self.handle_a11y_event(generation, event),
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            PlatformEvent::HotPatch(patch) => self.hot_patch(event_loop, patch),
            #[cfg(all(feature = "hot-reload", target_os = "linux"))]
            PlatformEvent::HotBuild(build) => self.hot_build(build),
            #[cfg(all(
                unix,
                not(any(
                    target_os = "redox",
                    target_family = "wasm",
                    target_os = "android",
                    target_os = "ios",
                    target_os = "macos"
                ))
            ))]
            PlatformEvent::AppearanceChanged(report) => {
                if let Some(state) = self.state.as_mut() {
                    apply_appearance(&mut state.app, report);
                    if state.first_frame_hold.is_some() {
                        state.end_first_frame_hold();
                    } else if state.needs_frame() {
                        state.window.request_redraw();
                    }
                }
            }
            #[cfg(target_arch = "wasm32")]
            PlatformEvent::RefreshAccent => {
                if let Some(state) = self.state.as_mut() {
                    state.app.set_system_accent(web_appearance::accent());
                    if state.needs_frame() {
                        state.window.request_redraw();
                    }
                }
            }
            #[cfg(target_arch = "wasm32")]
            PlatformEvent::ContrastChanged(more) => {
                if let Some(state) = self.state.as_mut() {
                    state.app.set_system_contrast(more);
                    if state.needs_frame() {
                        state.window.request_redraw();
                    }
                }
            }
            #[cfg(any(
                target_arch = "wasm32",
                all(
                    unix,
                    not(any(
                        target_os = "redox",
                        target_family = "wasm",
                        target_os = "android",
                        target_os = "ios",
                        target_os = "macos"
                    ))
                )
            ))]
            PlatformEvent::ReducedMotionChanged(reduced) => {
                if let Some(state) = self.state.as_mut() {
                    state.app.set_system_reduced_motion(reduced);
                    if state.needs_frame() {
                        state.window.request_redraw();
                    }
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        // The accessibility adapter sees every event before the app does,
        // because it reacts to moves, resizes and focus changes itself.
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        if let Some(state) = self.state.as_mut() {
            state.adapter.process_event(&state.window, &event);
        }
        #[cfg(not(target_family = "wasm"))]
        if let WindowEvent::Focused(true) = &event
            && let Some(state) = self.state.as_mut()
            && state.desktop_theme.focused(&mut state.app)
        {
            state.window.request_redraw();
        }
        #[cfg(feature = "gpu")]
        if let WindowEvent::Focused(true) = &event
            && let Some(state) = self.state.as_mut()
            && state.pacing.uncovered()
        {
            state.window.request_redraw();
        }
        // Windows and macOS announce no change of the reduced-motion setting
        // to the window, so a window that comes back to the front reads it
        // again, which is when a user who changed it returns.
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        if let WindowEvent::Focused(true) = &event
            && let Some(state) = self.state.as_mut()
            && state.motion_watcher_started
            && let Some(reduced) = crate::reduced_motion::reduced()
        {
            state.app.set_system_reduced_motion(reduced);
        }
        let result = match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
                Ok(())
            }
            WindowEvent::Resized(physical) => {
                let scale = self
                    .state
                    .as_ref()
                    .map_or(1.0, |state| state.window.scale_factor());
                self.resize(physical, scale)
            }
            WindowEvent::Moved(physical) => {
                if let Some(state) = self.state.as_mut() {
                    state.geometry.position =
                        desktop_position(physical, state.window.scale_factor() as f32);
                    state.app.set_window_state(state.geometry);
                }
                Ok(())
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(state) = self.state.as_mut() {
                    state.geometry.position = window_position(&state.window, scale_factor as f32);
                    let physical = state.window.inner_size();
                    self.resize(physical, scale_factor)
                } else {
                    Ok(())
                }
            }
            WindowEvent::RedrawRequested => {
                let result = self.redraw(event_loop.exiting());
                if result.is_ok() && self.state.as_ref().is_some_and(WindowState::finished) {
                    event_loop.exit();
                }
                result
            }
            #[cfg(feature = "gpu")]
            WindowEvent::Occluded(covered) => {
                if let Some(state) = self.state.as_mut()
                    && matches!(state.presenter, Presenter::Gpu(_))
                {
                    if covered {
                        state.pacing.cover();
                    } else if state.pacing.uncovered() {
                        state.window.request_redraw();
                    }
                }
                Ok(())
            }
            // The window system reports a theme change on the platforms whose
            // themes are real; the arm is kept off Linux, whose stub would
            // clobber a scheme the settings portal reported.
            #[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
            WindowEvent::ThemeChanged(theme) => {
                if let Some(state) = self.state.as_mut() {
                    state.app.set_system_color_scheme(Some(color_scheme(theme)));
                    #[cfg(target_arch = "wasm32")]
                    state.app.set_system_accent(web_appearance::accent());
                    if state.needs_frame() {
                        state.window.request_redraw();
                    }
                }
                Ok(())
            }
            // A composition event that arrives while the input method is off
            // belongs to a composition that was dropped, for example one in a
            // text field a remount replaced, and reaches no editor.
            WindowEvent::Ime(Ime::Preedit(..) | Ime::Commit(_))
                if self
                    .state
                    .as_ref()
                    .is_some_and(|state| state.ime_held || !state.ime_allowed) =>
            {
                Ok(())
            }
            other => {
                if let Some(state) = self.state.as_mut() {
                    for input in state.translator.window_event(&other, state.scale) {
                        state.dispatch(input);
                        if state.needs_frame() {
                            state.window.request_redraw();
                        }
                    }
                    state.update_ime(false);
                }
                Ok(())
            }
        };
        // The commands run while the event that queued them is still being
        // handled: the window system honors an interactive move or resize
        // only during the press that started it, and a close must end the
        // loop before the next event reaches the app.
        if let Some(state) = self.state.as_mut() {
            state.apply_window_commands(event_loop);
            state.update_cursor();
        }
        if let Err(error) = result {
            self.fail(event_loop, error);
        }
    }

    /// Hands the pointer's raw motion to the app while a node of it holds
    /// the pointer lock, in the device's units, which the platforms do not
    /// agree on, so it passes them on unscaled.
    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        let DeviceEvent::MouseMotion { delta: (x, y) } = event else {
            return;
        };
        if !state.pointer_locked {
            return;
        }
        state.dispatch(InputEvent::PointerMotion {
            delta: smudge_core::geometry::Point {
                x: x as f32,
                y: y as f32,
            },
        });
        if state.needs_frame() {
            state.window.request_redraw();
        }
        state.update_cursor();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(state) = self.state.as_mut() {
            // The end of an event batch is when a run of per-file events with
            // nothing between them is complete and reports.
            if let Some(input) = state.translator.flush_files() {
                state.dispatch(input);
                if state.needs_frame() {
                    state.window.request_redraw();
                }
            }
            #[cfg(all(
                unix,
                not(any(
                    target_os = "redox",
                    target_family = "wasm",
                    target_os = "android",
                    target_os = "ios",
                    target_os = "macos"
                ))
            ))]
            if let Some(data_device) = state.data_device.as_ref() {
                for input in data_device.poll(|| state.app.wants_file_hover()) {
                    state.dispatch(input);
                    if state.needs_frame() {
                        state.window.request_redraw();
                    }
                }
            }
        }
        self.wait_for_timers(event_loop);
        if let Some(state) = self.state.as_mut() {
            state.apply_window_commands(event_loop);
            state.update_cursor();
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            state.update_a11y(state.app_woke.get(), true);
        }
    }
}

/// Builds the presentation path the window opens with.
///
/// The GPU path asks the window system for an adapter when the choice can use
/// one. An automatic choice falls back on the CPU renderer whenever that
/// fails or finds only a software rasterizer; an explicit GPU request fails
/// the run instead.
pub(crate) fn create_presenter(
    window: &Arc<Window>,
    choice: RendererChoice,
    width: u32,
    height: u32,
    show_damage: bool,
) -> Result<Presenter, PlatformError> {
    #[cfg(not(feature = "gpu"))]
    {
        match choice {
            RendererChoice::Gpu => Err(PlatformError::Renderer(String::from(
                "the GPU renderer needs a build with the gpu feature",
            ))),
            _ => Ok(Presenter::Cpu(Box::new(CpuPresenter::new(
                window,
                width,
                height,
                show_damage,
            )?))),
        }
    }
    #[cfg(feature = "gpu")]
    match choice {
        RendererChoice::Cpu => Ok(Presenter::Cpu(Box::new(CpuPresenter::new(
            window,
            width,
            height,
            show_damage,
        )?))),
        // The overlay tints the window buffer of the CPU path, so an
        // automatic choice keeps the CPU renderer while it is on.
        RendererChoice::Auto if show_damage => Ok(Presenter::Cpu(Box::new(CpuPresenter::new(
            window,
            width,
            height,
            show_damage,
        )?))),
        RendererChoice::Gpu | RendererChoice::Auto => {
            let explicit = choice == RendererChoice::Gpu;
            if explicit && show_damage {
                return Err(PlatformError::Renderer(String::from(
                    "the damage overlay tints the window buffer of the CPU \
                     presentation path and cannot run on the GPU renderer",
                )));
            }
            match crate::gpu::GpuPath::new(window, width, height, explicit)? {
                Some(gpu) => Ok(Presenter::Gpu(Box::new(gpu))),
                None => Ok(Presenter::Cpu(Box::new(CpuPresenter::new(
                    window,
                    width,
                    height,
                    show_damage,
                )?))),
            }
        }
    }
}

/// The CPU renderer and the software surface it presents through.
pub(crate) struct CpuPresenter {
    /// The surface that holds the pixels the window shows.
    pub(crate) surface: Surface<SharedWindow, SharedWindow>,
    /// The window whose frames are presented, notified before every present.
    pub(crate) window: SharedWindow,
    /// The renderer and what it knows about the window buffers.
    pub(crate) frames: CpuFrames,
    /// The surface width in physical pixels.
    pub(crate) width: u32,
    /// The surface height in physical pixels.
    pub(crate) height: u32,
    /// Scratch for the damage rectangles the next present reports.
    pub(crate) reported: Vec<softbuffer::Rect>,
}

impl CpuPresenter {
    /// Creates the surface and the renderer for a window of `width` by
    /// `height` physical pixels.
    ///
    /// A window without pixels gets a renderer without pixels, and nothing
    /// presents until a resize gives the window an extent.
    pub(crate) fn new(
        window: &Arc<Window>,
        width: u32,
        height: u32,
        show_damage: bool,
    ) -> Result<CpuPresenter, PlatformError> {
        let shared = SharedWindow(Arc::clone(window));
        let context = Context::new(shared.clone()).map_err(PlatformError::Surface)?;
        let mut surface = Surface::new(&context, shared).map_err(PlatformError::Surface)?;
        drop(context);
        if let (Some(width), Some(height)) = (NonZeroU32::new(width), NonZeroU32::new(height)) {
            surface
                .resize(width, height)
                .map_err(PlatformError::Surface)?;
        }
        Ok(CpuPresenter {
            surface,
            window: SharedWindow(Arc::clone(window)),
            frames: CpuFrames::new(width, height, show_damage),
            width,
            height,
            reported: Vec::new(),
        })
    }

    /// Takes the window's new extent.
    pub(crate) fn resize(
        &mut self,
        width: NonZeroU32,
        height: NonZeroU32,
    ) -> Result<(), PlatformError> {
        self.surface
            .resize(width, height)
            .map_err(PlatformError::Surface)?;
        self.width = width.get();
        self.height = height.get();
        self.frames.resize(self.width, self.height);
        Ok(())
    }

    /// Renders the frame and presents it.
    ///
    /// [`CpuFrames::draw`] decides what the acquired buffer is missing and
    /// draws it, and the present reports that region as damage when it is
    /// known.
    ///
    /// Before every present, the window is told that a frame is about to
    /// show. That is the order winit needs on Wayland: it schedules a frame
    /// callback that paces the next redraw, and presenting without it lets
    /// frames outrun the compositor until a present waits forever for the
    /// buffer it cannot get.
    ///
    /// Returns the statistics of a presented frame, or `Ok(None)` when nothing
    /// was presented: a surface without pixels, or a frame with no damage
    /// while the app draws frames on its own, through a tick, an event hook
    /// or a moving spring. Such a frame changed nothing, so the window still
    /// shows the last present, no buffer is taken, and the frame limit does
    /// not count it. An empty frame otherwise is a redraw the window
    /// system asked for, such as an X11 window being shown again, and presents
    /// the whole surface to restore the window's contents.
    pub(crate) fn render_and_present(
        &mut self,
        frame: &FrameOutput<'_>,
        over: Option<&FrameOutput<'_>>,
        driven: bool,
    ) -> Result<Option<(PresentedFrame, Duration)>, PlatformError> {
        let (width, height) = (self.width, self.height);
        if width == 0 || height == 0 || self.frames.skips(frame, over, driven) {
            return Ok(None);
        }
        let acquire_start = Instant::now();
        let mut buffer = self.surface.buffer_mut().map_err(PlatformError::Surface)?;
        let acquire = acquire_start.elapsed();
        let age = buffer.age();
        let drawn = self.frames.draw(frame, over, age, &mut buffer);
        let present_start = Instant::now();
        self.window.0.pre_present_notify();
        if drawn.with_damage {
            self.reported.clear();
            self.reported
                .extend(self.frames.region().iter().filter_map(|rect| {
                    Some(softbuffer::Rect {
                        x: rect.x,
                        y: rect.y,
                        width: NonZeroU32::new(rect.width)?,
                        height: NonZeroU32::new(rect.height)?,
                    })
                }));
            buffer
                .present_with_damage(&self.reported)
                .map_err(PlatformError::Surface)?;
        } else {
            buffer.present().map_err(PlatformError::Surface)?;
        }
        self.frames.presented(frame);
        let stats = PresentStats {
            buffer_age: age,
            with_damage: drawn.with_damage,
            bytes_copied: drawn.bytes_copied,
            surface_width: width,
            surface_height: height,
            raster: drawn.raster,
            acquire,
            present: drawn.copy + present_start.elapsed(),
            renderer: "cpu",
        };
        Ok(Some((
            PresentedFrame {
                stats,
                coverage: drawn.coverage,
            },
            drawn.overlay,
        )))
    }
}

/// Starts reporting the system's reduced-motion setting to `app`, now and
/// whenever it changes.
///
/// On Linux and the other free desktops the settings portal holds it, and
/// on the web the `prefers-reduced-motion` media query, which report
/// through `proxy`. Windows and macOS answer it on demand, so the app gets
/// it here, and again whenever the window regains the focus. Elsewhere
/// nothing reports it, and the app keeps what it set itself.
pub(crate) fn watch_reduced_motion(
    app: &mut App,
    proxy: &winit::event_loop::EventLoopProxy<UserEvent>,
) {
    #[cfg(all(
        unix,
        not(any(
            target_os = "redox",
            target_family = "wasm",
            target_os = "android",
            target_os = "ios",
            target_os = "macos"
        ))
    ))]
    {
        let proxy = proxy.clone();
        crate::color_scheme::start_reduced_motion(move |reduced| {
            let _ = proxy.send_event(PlatformEvent::ReducedMotionChanged(reduced));
        });
    }
    #[cfg(target_arch = "wasm32")]
    watch_motion_query(proxy.clone());
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    if let Some(reduced) = crate::reduced_motion::reduced() {
        app.set_system_reduced_motion(reduced);
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let _ = &app;
    #[cfg(not(any(
        target_arch = "wasm32",
        all(
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        )
    )))]
    let _ = proxy;
}

/// Reports the page's `prefers-reduced-motion` media query through `proxy`,
/// now and on every change.
#[cfg(target_arch = "wasm32")]
pub(crate) fn watch_motion_query(proxy: winit::event_loop::EventLoopProxy<UserEvent>) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;

    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(Some(query)) = window.match_media("(prefers-reduced-motion: reduce)") else {
        return;
    };
    let _ = proxy.send_event(PlatformEvent::ReducedMotionChanged(query.matches()));
    let listener = Closure::<dyn Fn(web_sys::MediaQueryListEvent)>::new(
        move |event: web_sys::MediaQueryListEvent| {
            let _ = proxy.send_event(PlatformEvent::ReducedMotionChanged(event.matches()));
        },
    );
    let _ = query.add_event_listener_with_callback("change", listener.as_ref().unchecked_ref());
    // The listener lives as long as the page, which the window does too.
    listener.forget();
}

/// The app's color scheme for the theme the window system reports.
#[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
pub(crate) fn color_scheme(theme: winit::window::Theme) -> smudge_core::theme::ColorScheme {
    match theme {
        winit::window::Theme::Light => smudge_core::theme::ColorScheme::Light,
        winit::window::Theme::Dark => smudge_core::theme::ColorScheme::Dark,
    }
}

/// Converts a physical desktop position to logical pixels. Canvas positions
/// are relative to the browser viewport and do not enter desktop geometry.
pub(crate) fn desktop_position(physical: PhysicalPosition<i32>, scale: f32) -> Option<Point> {
    if cfg!(target_arch = "wasm32") || !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let logical = physical.to_logical::<f32>(f64::from(scale));
    Some(Point {
        x: logical.x,
        y: logical.y,
    })
}

/// Reads the outer position when the window system exposes it. Wayland does
/// not report desktop positions, and the web exposes only a canvas position.
pub(crate) fn window_position(window: &Window, scale: f32) -> Option<Point> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    desktop_position(window.outer_position().ok()?, scale)
}

/// Uses the destination monitor's scale, not the scale the window starts on.
pub(crate) fn restore_position(
    point: Point,
    monitors: impl IntoIterator<Item = (PhysicalPosition<i32>, PhysicalSize<u32>, f64)>,
) -> Option<PhysicalPosition<i32>> {
    let mut found = None;
    for (origin, size, scale) in monitors {
        let x = (f64::from(point.x) * scale).round();
        let y = (f64::from(point.y) * scale).round();
        let left = f64::from(origin.x);
        let top = f64::from(origin.y);
        if scale.is_finite()
            && scale > 0.0
            && x >= left
            && x < left + f64::from(size.width)
            && y >= top
            && y < top + f64::from(size.height)
            && x <= f64::from(i32::MAX)
            && y <= f64::from(i32::MAX)
        {
            let position = PhysicalPosition::new(x as i32, y as i32);
            if found.is_some_and(|other| other != position) {
                return None;
            }
            found = Some(position);
        }
    }
    found
}

/// Converts an image into a window icon, whose pixels the window system
/// takes as straight RGBA, or `None` when it refuses the size.
pub(crate) fn window_icon(image: &smudge_core::image::Image) -> Option<winit::window::Icon> {
    let rgba = straight_rgba(image.pixels());
    winit::window::Icon::from_rgba(rgba, image.width(), image.height()).ok()
}

/// Converts premultiplied RGBA8 pixels to straight ones.
pub(crate) fn straight_rgba(premultiplied: &[u8]) -> Vec<u8> {
    let mut rgba = premultiplied.to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        if alpha == 0 {
            continue;
        }
        for channel in &mut pixel[..3] {
            let straight = (u16::from(*channel) * 255 + alpha / 2) / alpha;
            *channel = u8::try_from(straight.min(255)).unwrap_or(u8::MAX);
        }
    }
    rgba
}

/// Maps the app's cursor onto the window system's icon.
///
/// The resize directions map onto the icons the window system shows while it
/// resizes that edge or corner itself, so a handle shows the same look both
/// ways.
pub(crate) fn cursor_icon(cursor: Cursor) -> CursorIcon {
    match cursor {
        Cursor::Default => CursorIcon::Default,
        Cursor::Pointer => CursorIcon::Pointer,
        Cursor::Text => CursorIcon::Text,
        Cursor::Resize(edge) => CursorIcon::from(resize_direction(edge)),
        Cursor::ColumnResize => CursorIcon::ColResize,
        Cursor::RowResize => CursorIcon::RowResize,
        // A cursor added after this layer shows the default.
        _ => CursorIcon::Default,
    }
}

/// Maps the app's resize edge onto the window system's resize direction.
pub(crate) fn resize_direction(edge: smudge_core::window::ResizeEdge) -> ResizeDirection {
    use smudge_core::window::ResizeEdge;
    match edge {
        ResizeEdge::North => ResizeDirection::North,
        ResizeEdge::South => ResizeDirection::South,
        ResizeEdge::East => ResizeDirection::East,
        ResizeEdge::West => ResizeDirection::West,
        ResizeEdge::NorthEast => ResizeDirection::NorthEast,
        ResizeEdge::NorthWest => ResizeDirection::NorthWest,
        ResizeEdge::SouthEast => ResizeDirection::SouthEast,
        ResizeEdge::SouthWest => ResizeDirection::SouthWest,
    }
}

/// Sets the application name the window system reports for the window.
///
/// Both windowing protocols carry the name through an extension trait whose
/// method is called `with_name`, so each call sits in a block where only one
/// trait is in scope. On Wayland the first name is the `xdg_toplevel` app id
/// and the second is ignored; on X11 they are the class and the instance of
/// the WM_CLASS.
#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
pub(crate) fn with_app_name(attributes: WindowAttributes, app_id: String) -> WindowAttributes {
    let attributes = {
        use winit::platform::wayland::WindowAttributesExtWayland as _;
        attributes.with_name(app_id.clone(), app_id.clone())
    };
    {
        use winit::platform::x11::WindowAttributesExtX11 as _;
        attributes.with_name(app_id.clone(), app_id)
    }
}

/// Returns whether a password field turns the input method off: always on
/// Windows, which ignores the purpose of the text and still combines dead
/// keys without the input method.
#[cfg(target_os = "windows")]
pub(crate) fn ime_off_for_passwords(_event_loop: &ActiveEventLoop) -> bool {
    true
}

/// Returns whether a password field turns the input method off: under X11,
/// which ignores the purpose of the text and still combines dead keys
/// without the input method, and not under Wayland, which takes the purpose.
#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
pub(crate) fn ime_off_for_passwords(event_loop: &ActiveEventLoop) -> bool {
    use winit::platform::x11::ActiveEventLoopExtX11 as _;
    event_loop.is_x11()
}

/// Returns whether a password field turns the input method off: never on
/// the other platforms, such as macOS, which combines dead keys only
/// through the input method, or the web, which has none.
#[cfg(not(any(
    target_os = "windows",
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
)))]
pub(crate) fn ime_off_for_passwords(_event_loop: &ActiveEventLoop) -> bool {
    false
}

/// Returns how far apart to start the frames of an app that keeps itself
/// awake in `window`, or `None` when the window system paces redraws itself.
///
/// The period is the refresh period of the window's monitor, or of a 60 Hz
/// display when the monitor does not report its rate.
pub(crate) fn frame_period(window: &Window) -> Option<Duration> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    {
        use winit::platform::wayland::WindowExtWayland;
        if window.xdg_toplevel().is_some() {
            return None;
        }
    }
    Some(
        window
            .current_monitor()
            .and_then(|monitor| monitor.refresh_rate_millihertz())
            .filter(|millihertz| *millihertz > 0)
            .map_or(DEFAULT_PERIOD, |millihertz| {
                Duration::from_secs_f64(1_000.0 / f64::from(millihertz))
            }),
    )
}

/// Shows the window on X11 and maximizes it right after when `maximize` is
/// set, since X11 maximizes only a mapped window.
#[cfg(all(
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
pub(crate) fn show_x11(window: &Window, maximize: bool) {
    window.set_visible(true);
    if maximize {
        window.set_maximized(true);
    }
}

/// A window handle that the presentation surfaces can own.
///
/// The surfaces store the window they present to and the platform state keeps
/// the window too, so both hold the same allocation. The `Arc` makes the
/// handle sendable, which the wgpu surface target requires.
#[derive(Clone)]
pub(crate) struct SharedWindow(pub(crate) Arc<Window>);

impl HasWindowHandle for SharedWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.0.window_handle()
    }
}

impl HasDisplayHandle for SharedWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.0.display_handle()
    }
}
