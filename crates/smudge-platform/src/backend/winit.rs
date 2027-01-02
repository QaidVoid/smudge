//! The window system of desktop and web targets.

#[cfg(not(target_arch = "wasm32"))]
use std::cell::Cell;
use std::cell::RefCell;
use std::num::NonZeroU32;
use std::ops::Deref;
use std::rc::Rc;
#[cfg(target_os = "macos")]
use std::sync::MutexGuard;
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use dpi::LogicalSize;
use smudge_core::app::{App, FrameOutput};
use smudge_core::clipboard::Clipboard;
#[cfg(not(target_arch = "wasm32"))]
use smudge_core::clipboard::MemoryClipboard;
#[cfg(not(target_arch = "wasm32"))]
use smudge_core::geometry::Size;
use smudge_core::geometry::{Point, Rect};
use smudge_core::input::{ImePurpose, InputEvent};
#[cfg(not(target_arch = "wasm32"))]
use smudge_core::window::{Capability, OutputId, SurfaceError, SurfaceId, WindowLevel};
use smudge_core::window::{Cursor, WindowAttributes, WindowCommand, WindowState as Geometry};
use softbuffer::{Context, SoftBufferError, Surface};
use web_time::Instant;
use winit::application::ApplicationHandler;
use winit::cursor::CursorIcon;
#[cfg(not(target_arch = "wasm32"))]
use winit::data_transfer::{DataTransferId, TransferType, TypeHint};
use winit::error::EventLoopError;
#[cfg(not(target_arch = "wasm32"))]
use winit::error::NotSupportedError;
#[cfg(not(target_arch = "wasm32"))]
use winit::event::{ButtonSource, MouseButton};
use winit::event::{DeviceEvent, DeviceId, Ime, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::icon::{Icon, RgbaIcon};
use winit::monitor::Fullscreen;
#[cfg(not(target_arch = "wasm32"))]
use winit::monitor::MonitorHandle;
use winit::raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawDisplayHandle, WindowHandle,
};
#[cfg(not(target_arch = "wasm32"))]
use winit::window::UserAttentionType;
use winit::window::WindowAttributes as WinitAttributes;
use winit::window::{
    CursorGrabMode, ImeCapabilities, ImeEnableRequest, ImeHint, ImeRequest, ImeRequestData,
    ResizeDirection, WindowId,
};

#[cfg(not(target_arch = "wasm32"))]
use super::monitors::{Monitor, Monitors};
use super::{
    Backend, BackendEvent, PlatformEvent, SurfaceInfo, SurfaceRequest, Waker, desktop_position,
};
#[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
use crate::a11y_delivery::ReaderLink;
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
use crate::driver::FIRST_FRAME_HOLD;
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
use crate::driver::fit::Fit;
#[cfg(not(target_arch = "wasm32"))]
use crate::driver::logical_size;
#[cfg(not(target_arch = "wasm32"))]
use crate::driver::opens_so;
use crate::driver::{DEFAULT_PERIOD, Driver, Setup, observe_size, opening_size, require_ordinary};
use crate::error::{BackendError, PlatformError};
use crate::events::EventTranslator;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use crate::image_clipboard;
#[cfg(target_os = "macos")]
use crate::layer_present::LayerSurface;
use crate::present::{CpuFrames, FrameCause, PresentStats, PresentedFrame, Presenter};
use crate::renderer::RendererChoice;
#[cfg(all(
    feature = "wayland",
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

#[cfg(not(target_arch = "wasm32"))]
mod drag;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod popup;
#[cfg(any(target_os = "macos", target_os = "windows"))]
#[allow(unsafe_code)]
mod popup_parent;
#[cfg(all(
    feature = "a11y",
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
mod reader;
#[cfg(all(feature = "a11y", target_os = "macos"))]
#[allow(unsafe_code)]
mod reader_view;
#[cfg(all(feature = "a11y", target_os = "windows"))]
mod reader_window;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(all(
    feature = "a11y",
    unix,
    not(any(
        target_os = "redox",
        target_family = "wasm",
        target_os = "android",
        target_os = "ios",
        target_os = "macos"
    ))
))]
use reader::Adapter;
#[cfg(all(feature = "a11y", target_os = "macos"))]
use reader_view::Adapter;
#[cfg(all(feature = "a11y", target_os = "windows"))]
use reader_window::Adapter;

/// The events that wait for the loop, which any thread may post.
type Posted = Arc<Mutex<Vec<PlatformEvent>>>;

/// An app and the event loop it is about to run on.
pub(crate) struct Prepared {
    /// What the app runs with.
    pub(crate) setup: Setup,
    /// The loop that drives it.
    event_loop: EventLoop,
    /// What the services posted and the loop has yet to handle.
    posted: Posted,
    /// Posts to the loop.
    waker: Waker,
    /// The page's canvas the window draws into, when
    /// [`WindowOptions::web_canvas`](crate::WindowOptions::web_canvas) named
    /// one.
    #[cfg(target_arch = "wasm32")]
    canvas: Option<web_sys::HtmlCanvasElement>,
}

/// Creates the event loop that runs `setup`.
pub(crate) fn prepare(setup: Setup) -> Result<Prepared, PlatformError> {
    require_ordinary(&setup.options.window, !cfg!(target_arch = "wasm32"))?;
    #[cfg(target_arch = "wasm32")]
    let canvas = setup
        .options
        .web_canvas
        .as_deref()
        .map(web_canvas)
        .transpose()?;

    let mut builder = EventLoop::builder();
    #[cfg(all(
        not(feature = "x11"),
        any(
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        )
    ))]
    winit::platform::wayland::EventLoopBuilderExtWayland::with_wayland(&mut builder);
    #[cfg(all(
        not(feature = "wayland"),
        any(
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        )
    ))]
    winit::platform::x11::EventLoopBuilderExtX11::with_x11(&mut builder);
    let event_loop = builder
        .build()
        .map_err(|error| BackendError::new(why_not_started(&error), error))?;
    let proxy = event_loop.create_proxy();
    let posted = Posted::default();
    let queue = Arc::clone(&posted);
    Ok(Prepared {
        setup,
        event_loop,
        posted,
        waker: Waker::new(move |event| {
            queue
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(event);
            proxy.wake_up();
        }),
        #[cfg(target_arch = "wasm32")]
        canvas,
    })
}

impl Prepared {
    /// Returns what posts to the event loop.
    #[cfg(all(feature = "hot-reload", feature = "_window", target_os = "linux"))]
    pub(crate) fn waker(&self) -> Waker {
        self.waker.clone()
    }

    /// Runs the app until its window closes.
    pub(crate) fn run(self) -> Result<(), PlatformError> {
        // No adapter there offers the GPU renderer a surface with the colors
        // multiplied by the alpha.
        #[cfg(not(target_arch = "wasm32"))]
        let lets_through = cfg!(any(target_os = "windows", target_os = "macos"))
            && self.setup.renderer != RendererChoice::Gpu;
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        let images = image_clipboard::Images::new(self.waker.clone(), image_clipboard::mark);
        // The web loop takes the state by value, so nothing mutates it here.
        #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
        let mut platform = Platform {
            setup: Some(self.setup),
            driver: None,
            #[cfg(not(target_arch = "wasm32"))]
            lets_through,
            #[cfg(not(target_arch = "wasm32"))]
            monitors: Rc::default(),
            #[cfg(not(target_arch = "wasm32"))]
            drag: Rc::default(),
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            images,
            #[cfg(not(target_arch = "wasm32"))]
            monitors_may_change: false,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            focus: None,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            lost_focus: false,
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
            hold: None,
            error: None,
            posted: self.posted,
            waker: self.waker,
            #[cfg(all(
                feature = "wayland",
                unix,
                not(any(
                    target_os = "redox",
                    target_family = "wasm",
                    target_os = "android",
                    target_os = "ios",
                    target_os = "macos"
                ))
            ))]
            data_device: None,
            #[cfg(target_arch = "wasm32")]
            canvas: self.canvas,
        };
        // The web loop runs on the browser's own event loop and never runs to
        // completion, so it is started and can no longer return an error. A
        // failure after it started only stops the run.
        #[cfg(target_arch = "wasm32")]
        {
            let app = Box::new(web::WebPlatform::new(platform));
            self.event_loop
                .run_app(app)
                .map_err(|error| BackendError::new("the event loop failed", error).into())
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            // The loop outlives the app, whose cleanup can ask a window for a redraw.
            let mut event_loop = self.event_loop;
            let ended = match event_loop.run_on_demand_ext() {
                Some(event_loop) => event_loop.run_app_on_demand(&mut platform),
                None => Err(NotSupportedError::new("the loop cannot return").into()),
            };
            let lost = ended.err().map(ended_by);
            match platform.driver {
                Some(mut driver) => {
                    if let Some(error) = lost {
                        let root = driver.root();
                        driver.event(root, BackendEvent::ConnectionLost(error));
                    }
                    driver.finish()
                }
                None => lost.or(platform.error).map_or(Ok(()), Err),
            }
        }
    }
}

/// Says what failed when the event loop could not be created because of `error`. A
/// build for one window system cannot run where only the other one answers.
fn why_not_started(error: &EventLoopError) -> &'static str {
    let is_here = cfg!(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ));
    if !is_here || !matches!(error, EventLoopError::Os(_)) {
        "the event loop could not be created"
    } else if cfg!(not(feature = "x11")) {
        "this build runs on Wayland only and found no compositor"
    } else if cfg!(not(feature = "wayland")) {
        "this build runs on X11 only and found no X server"
    } else {
        "the event loop could not be created"
    }
}

/// Says why the event loop ended with `error`. It ends itself with a failure
/// only when the window system's connection breaks.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn ended_by(error: EventLoopError) -> PlatformError {
    match error {
        EventLoopError::ExitFailure(_) => PlatformError::Disconnected,
        error => BackendError::new("the event loop failed", error).into(),
    }
}

/// Finds the page's `<canvas>` element with the id `id`.
#[cfg(target_arch = "wasm32")]
fn web_canvas(id: &str) -> Result<web_sys::HtmlCanvasElement, PlatformError> {
    use wasm_bindgen::JsCast;

    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.get_element_by_id(id))
        .and_then(|element| element.dyn_into().ok())
        .ok_or_else(|| PlatformError::WebCanvas(id.to_owned()))
}

/// The state the event loop drives.
struct Platform {
    /// What the app runs with, until the window first appears.
    setup: Option<Setup>,
    /// The app's run loop, once the window exists.
    driver: Option<Driver>,
    /// Whether a window can show what is behind it.
    #[cfg(not(target_arch = "wasm32"))]
    lets_through: bool,
    /// The monitors that the windows can be on.
    #[cfg(not(target_arch = "wasm32"))]
    monitors: SharedMonitors,
    /// The drag that left a window.
    #[cfg(not(target_arch = "wasm32"))]
    drag: drag::SharedDrag,
    /// The images on their way to and from the clipboard.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    images: image_clipboard::SharedImages,
    /// Whether an event since the loop last slept can have changed the
    /// monitors or the one a window is on.
    #[cfg(not(target_arch = "wasm32"))]
    monitors_may_change: bool,
    /// The window with the keyboard, and the one that hears of the keys.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    focus: popup::Focus,
    /// Whether a window lost the focus since the loop last slept.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    lost_focus: bool,
    /// Until when a first frame waits for the desktop's first appearance report,
    /// as long as that has not come.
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
    hold: Option<Instant>,
    /// Why the window could not be opened.
    error: Option<PlatformError>,
    /// What was posted to the event loop.
    posted: Posted,
    /// Posts to the event loop.
    waker: Waker,
    /// The Wayland data device, which the clipboard reads.
    #[cfg(all(
        feature = "wayland",
        unix,
        not(any(
            target_os = "redox",
            target_family = "wasm",
            target_os = "android",
            target_os = "ios",
            target_os = "macos"
        ))
    ))]
    data_device: Option<WaylandDataDevice>,
    /// The page's canvas the window draws into, until it opens.
    #[cfg(target_arch = "wasm32")]
    canvas: Option<web_sys::HtmlCanvasElement>,
}

impl Platform {
    /// Opens the first window, and creates the app and its presentation path.
    fn open(
        &mut self,
        event_loop: &dyn ActiveEventLoop,
        #[cfg_attr(
            target_arch = "wasm32",
            expect(unused_mut, reason = "a page sizes its canvas")
        )]
        mut setup: Setup,
    ) -> Result<Driver, PlatformError> {
        // The size of the content is known only once the app is there, so the window
        // shows after that.
        #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
        if setup.options.window.visible && Fit::new(&setup.options.window).is_some() {
            setup.options.window.visible = false;
            let configure = setup.configure;
            setup.configure = Box::new(|app| {
                smudge_core::window::set_visible(true);
                configure(app);
            });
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
        {
            self.hold = Some(Instant::now() + FIRST_FRAME_HOLD);
        }
        #[cfg_attr(
            target_arch = "wasm32",
            expect(unused_mut, reason = "no drag leaves a page")
        )]
        let (mut window, surface) = open_window(
            event_loop,
            &setup.options.window,
            #[cfg(not(target_arch = "wasm32"))]
            self.lets_through,
            #[cfg(not(target_arch = "wasm32"))]
            &self.monitors,
            #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
            &self.waker,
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
            self.hold,
            #[cfg(target_os = "windows")]
            None,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            None,
            #[cfg(target_arch = "wasm32")]
            self.canvas.take(),
        )?;
        #[cfg(not(target_arch = "wasm32"))]
        {
            window.drag = Rc::clone(&self.drag);
        }
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            window.images = Some(Rc::clone(&self.images));
        }
        #[cfg(all(
            feature = "wayland",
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
            let waker = self.waker.clone();
            let display = event_loop.owned_display_handle();
            self.data_device = WaylandDataDevice::open(display, move || {
                waker.post(PlatformEvent::WaylandDataDevice);
            });
            window.data_device = self.data_device.clone();
        }
        #[cfg(not(target_arch = "wasm32"))]
        let outputs = {
            follow_monitors(&self.monitors, event_loop.available_monitors());
            self.monitors.borrow().outputs()
        };
        #[cfg(target_arch = "wasm32")]
        let outputs = Vec::new();
        Driver::open(
            setup,
            Backend::Winit(Box::new(window)),
            self.waker.clone(),
            outputs,
            surface,
        )
    }

    /// Handles one event that was posted.
    fn take(&mut self, event_loop: &dyn ActiveEventLoop, event: PlatformEvent) {
        let Some(driver) = self.driver.as_mut() else {
            return;
        };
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
        if matches!(event, PlatformEvent::AppearanceChanged(_)) {
            self.hold = None;
        }
        driver.service(event);
        self.follow(event_loop);
    }

    /// Opens the windows the app asked for, and ends the event loop once the
    /// run is over.
    fn follow(&mut self, event_loop: &dyn ActiveEventLoop) {
        let Some(driver) = self.driver.as_mut() else {
            return;
        };
        #[cfg(not(target_arch = "wasm32"))]
        while let Some(wanted) = driver.take_wanted() {
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            let mut wanted = wanted;
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            let popup = match popup::place_of(&wanted.attributes.role) {
                Some(place) => match popup::beside(driver, wanted.surface, place, wanted.parent) {
                    Ok(popup) => {
                        wanted.attributes.size = popup.size();
                        wanted.attributes.transparent = true;
                        Some(popup)
                    }
                    Err((why, reason)) => {
                        driver.refused(wanted.surface, why, &reason);
                        continue;
                    }
                },
                None => None,
            };
            let opened = open_window(
                event_loop,
                &wanted.attributes,
                self.lets_through,
                &self.monitors,
                #[cfg(feature = "a11y")]
                &self.waker,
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
                self.hold,
                #[cfg(target_os = "windows")]
                driver
                    .pane(wanted.parent)
                    .and_then(|pane| owner_window(pane.backend.winit().window.as_ref()?)),
                #[cfg(any(target_os = "macos", target_os = "windows"))]
                popup,
            );
            match opened {
                Ok((mut window, surface)) => {
                    window.drag = Rc::clone(&self.drag);
                    #[cfg(any(target_os = "macos", target_os = "windows"))]
                    if let (Some(popup), Some(mut app)) =
                        (&window.popup, driver.app.surface_mut(wanted.surface))
                    {
                        app.set_popup_position(popup.position());
                        #[cfg(target_os = "macos")]
                        if !app.takes_pointer() {
                            let _ = window.shown().set_cursor_hittest(false);
                        }
                    }
                    report_monitors(driver, &self.monitors);
                    driver.opened(wanted, Backend::Winit(Box::new(window)), surface);
                }
                Err(error) => driver.refused(wanted.surface, SurfaceError::Refused, &error),
            }
        }
        if driver.closing() {
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            self.images.borrow_mut().finish(event_loop);
            event_loop.exit();
        }
    }

    /// Hides and shows the windows that the app turned since the last time, and
    /// returns whether there were any.
    #[cfg(not(target_arch = "wasm32"))]
    fn turn_windows(&mut self, event_loop: &dyn ActiveEventLoop) -> bool {
        let turns = |driver: &&mut Driver| driver.turns && !driver.closing();
        let Some(driver) = self.driver.as_mut().filter(turns) else {
            return false;
        };
        driver.turns = false;
        let mut turned = Vec::new();
        driver.each(|pane, _| {
            if pane.backend.winit().turns() {
                turned.push(pane.id);
            }
        });
        for &surface in &turned {
            let shown = driver.on(surface, |pane, _| {
                let geometry = pane.geometry;
                let window = pane.backend.winit();
                if !window.visible {
                    return Ok(None);
                }
                let Some(options) = window.opens_again() else {
                    #[cfg(feature = "a11y")]
                    window.let_readers_in(&self.waker);
                    let info = window.show(
                        geometry,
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
                        self.hold,
                    );
                    pane.follow_new_window();
                    return Ok(Some(info));
                };
                let options = options.title(pane.title.clone());
                let (opened, info) = open_window(
                    event_loop,
                    &options,
                    self.lets_through,
                    &self.monitors,
                    #[cfg(feature = "a11y")]
                    &self.waker,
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
                    self.hold,
                    #[cfg(target_os = "windows")]
                    None,
                    #[cfg(any(target_os = "macos", target_os = "windows"))]
                    None,
                )?;
                pane.backend.winit().replace(opened);
                pane.follow_new_window();
                Ok(info)
            });
            match shown {
                Some(Ok(Some(info))) => driver.event(surface, BackendEvent::SurfaceCreated(info)),
                Some(Ok(None)) => {
                    driver.event(surface, BackendEvent::SurfaceLost);
                    driver.on(surface, |pane, _| pane.backend.winit().hide());
                }
                Some(Err(error)) => driver.event(surface, BackendEvent::ConnectionLost(error)),
                None => {}
            }
        }
        !turned.is_empty()
    }
}

/// Returns the token that somebody started the program with, the first time.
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
fn start_token(event_loop: &dyn ActiveEventLoop) -> Option<winit::window::ActivationToken> {
    use winit::platform::startup_notify::EventLoopExtStartupNotify as _;
    let token = event_loop.read_token_from_env()?;
    super::is_first_start().then_some(token)
}

/// Opens a window with the attributes `options`.
///
/// What is behind the window shows through it when it asks for that and the
/// system `lets_through`. Its first frame waits until `hold` for the desktop's
/// first appearance report. The first one that the windowing library opens may come to the front
/// with the token of the start. On Windows a dialog stays above its `owner`, and on
/// the web the window draws into the page's `page_canvas` when there is one.
///
/// A window that starts hidden has no surface yet, and on Wayland no window of the
/// windowing library either. One that shows covers a screen from the start when the
/// window system says so, and keeps that.
fn open_window(
    event_loop: &dyn ActiveEventLoop,
    options: &WindowAttributes,
    #[cfg(not(target_arch = "wasm32"))] lets_through: bool,
    #[cfg(not(target_arch = "wasm32"))] monitors: &SharedMonitors,
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))] waker: &Waker,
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
    hold: Option<Instant>,
    #[cfg(target_os = "windows")] owner: Option<isize>,
    #[cfg(any(target_os = "macos", target_os = "windows"))] popup: Option<Box<popup::Popup>>,
    #[cfg(target_arch = "wasm32")] page_canvas: Option<web_sys::HtmlCanvasElement>,
) -> Result<(WinitWindow, Option<SurfaceInfo>), PlatformError> {
    let display = event_loop
        .display_handle()
        .ok()
        .map(|handle| handle.as_raw());
    let wayland = matches!(display, Some(RawDisplayHandle::Wayland(_)));
    let x11 = matches!(
        display,
        Some(RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_))
    );
    #[cfg(not(target_arch = "wasm32"))]
    if options.output.is_some() || options.position.is_some() {
        follow_monitors(monitors, event_loop.available_monitors());
    }
    #[cfg(not(target_arch = "wasm32"))]
    let monitor = options.output.and_then(|output| {
        let monitors = monitors.borrow();
        monitors.find(output).map(|(handle, _)| handle.clone())
    });
    #[cfg(target_arch = "wasm32")]
    let monitor = None;
    let restore_size = opening_size(options);
    #[cfg(not(target_arch = "wasm32"))]
    let placed = |size: LogicalSize<f64>| {
        let place = monitors
            .borrow()
            .place(options.position, options.output, size)?;
        Some(place.position())
    };
    #[cfg(not(target_arch = "wasm32"))]
    let position = if wayland {
        None
    } else {
        placed(LogicalSize::new(
            restore_size.width.into(),
            restore_size.height.into(),
        ))
    };
    let attributes = WinitAttributes::default().with_title(without_zeros(&options.title));
    #[cfg(target_arch = "wasm32")]
    let sized_by_page = page_canvas.is_some();
    #[cfg(not(target_arch = "wasm32"))]
    let sized_by_page = false;
    let attributes = if sized_by_page {
        attributes
    } else {
        attributes.with_surface_size(LogicalSize::new(
            f64::from(options.size.width),
            f64::from(options.size.height),
        ))
    };
    let fullscreen = (options.fullscreen && !cfg!(target_arch = "wasm32"))
        .then_some(Fullscreen::Borderless(monitor));
    #[cfg(target_arch = "wasm32")]
    let lets_through = false;
    let see_through = lets_through && options.transparent;
    let attributes = attributes
        .with_transparent(see_through)
        .with_decorations(options.decorations)
        .with_resizable(options.resizable)
        .with_fullscreen(fullscreen.clone().filter(|_| options.visible))
        .with_maximized(wayland && options.maximized)
        .with_window_icon(options.icon.as_ref().and_then(window_icon))
        // The accessibility adapter must be attached before the window is
        // shown, so the window starts hidden and is shown once the
        // adapter is attached, or on X11 once the hold on its first
        // frame ends.
        .with_visible(false);
    #[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
    let attributes = match position {
        Some(position) => attributes.with_position(position),
        None => attributes,
    };
    let attributes = match options.min_size {
        Some(size) => attributes.with_min_surface_size(LogicalSize::new(
            f64::from(size.width),
            f64::from(size.height),
        )),
        None => attributes,
    };
    let attributes = match options.max_size {
        Some(size) => attributes.with_max_surface_size(LogicalSize::new(
            f64::from(size.width),
            f64::from(size.height),
        )),
        None => attributes,
    };
    #[cfg(target_os = "windows")]
    let attributes = {
        use smudge_core::window::{SurfaceRole, ToplevelKind};
        use winit::platform::windows::WindowAttributesWindows;
        match (&options.role, owner) {
            (SurfaceRole::Toplevel(ToplevelKind::Dialog { .. }), Some(owner)) => {
                let owned = WindowAttributesWindows::default().with_owner_window(owner as _);
                attributes.with_platform_attributes(Box::new(owned))
            }
            _ => attributes,
        }
    };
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
    let attributes = {
        let opens = options.visible || !wayland;
        let token = opens.then(|| start_token(event_loop)).flatten();
        for_desktop(attributes, options, token, wayland)
    };
    // A web window draws into a canvas, which the page shows only once it
    // is part of the document.
    #[cfg(target_arch = "wasm32")]
    let attributes = {
        use winit::platform::web::WindowAttributesWeb;
        let web = WindowAttributesWeb::default();
        attributes.with_platform_attributes(Box::new(match page_canvas {
            Some(canvas) => web.with_canvas(Some(canvas)),
            None => web.with_append(true),
        }))
    };
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    let window = match &popup {
        Some(popup) => {
            let attributes = popup.attributes(attributes);
            popup_parent::open(event_loop, attributes, &popup.beside).map(Some)
        }
        None => event_loop
            .create_window(attributes)
            .map(|window| Some(Window::new(window))),
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let window = (options.visible || !wayland)
        .then(|| event_loop.create_window(attributes).map(Window::new))
        .transpose();
    let window = window
        .map_err(|error| BackendError::new("the window could not be created", error))?
        .map(Arc::new);
    // On Windows a window takes its place only after it is there.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    if let (Some(popup), Some(window)) = (&popup, &window) {
        window.set_positioner(popup.positioner());
        #[cfg(target_os = "macos")]
        window.share_level(&popup.root);
    }
    let fullscreen = match &window {
        Some(window) if options.visible => window.fullscreen(),
        _ => fullscreen,
    };
    // The frame is known only now, and on macOS the creation attribute
    // positions the content instead of it.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    if position.is_some()
        && let Some(window) = &window
        && let Some(position) = placed(window.outer_size().to_logical(window.scale_factor()))
    {
        window.set_outer_position(position);
    }
    let mut geometry = Geometry::default().with_size(restore_size);
    geometry.resizable = options.resizable;
    let mut window = WinitWindow {
        #[cfg(not(target_arch = "wasm32"))]
        monitors: Rc::clone(monitors),
        #[cfg(not(target_arch = "wasm32"))]
        drag: Rc::default(),
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        images: None,
        #[cfg(not(target_arch = "wasm32"))]
        mouse_is_down: false,
        #[cfg(not(target_arch = "wasm32"))]
        on: Cell::new(None),
        #[cfg(all(
            feature = "wayland",
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        ))]
        data_device: None,
        #[cfg(target_arch = "wasm32")]
        browser_clipboard: crate::web_clipboard::BrowserClipboard::default(),
        #[cfg(target_arch = "wasm32")]
        _appearance_listeners: Vec::new(),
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
        show_after_hold: None,
        x11,
        #[cfg(not(target_arch = "wasm32"))]
        lets_through,
        see_through,
        #[cfg(not(target_arch = "wasm32"))]
        visible: options.visible,
        #[cfg(not(target_arch = "wasm32"))]
        opens: wayland.then(|| Box::new(options.clone())),
        hidden: Some(Box::new(Hidden {
            maximized: options.maximized && !cfg!(target_arch = "wasm32"),
            fullscreen,
        })),
        #[cfg(not(target_arch = "wasm32"))]
        asked: Asked::default(),
        #[cfg(not(target_arch = "wasm32"))]
        resized: false,
        translator: EventTranslator::new().with_touch_echo(x11),
        ime: InputMethod::default(),
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        adapter: None,
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        reader_generation: Arc::default(),
        shared: Rc::new(RefCell::new(
            window.as_ref().map(Arc::downgrade).unwrap_or_default(),
        )),
        window,
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        popup,
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        lends_keys: false,
    };
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    if options.visible || !window.leaves_readers() {
        window.let_readers_in(waker);
    }
    let surface = options.visible.then(|| {
        window.show(
            geometry,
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
            hold,
        )
    });
    Ok((window, surface))
}

/// Keeps `size` for when `window` opens again, unless it is maximized or over the
/// whole screen.
#[cfg(not(target_arch = "wasm32"))]
fn remember_size(opens: &mut WindowAttributes, window: &Window, size: (u32, u32)) {
    if !window.is_maximized() && window.fullscreen().is_none() {
        opens.size = logical_size(size, window.scale_factor() as f32);
    }
}

/// What the app asked of a window that the window system has not done yet. A window
/// that hides before that still comes back that way.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct Asked {
    fullscreen: Option<bool>,
    maximized: Option<bool>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Asked {
    /// Maximizes `window`, or turns that around if it is so or was just asked to be.
    fn toggle_maximize(&mut self, window: &Window) {
        let pending = self.maximized.take();
        let maximized = !pending.unwrap_or_else(|| window.is_maximized());
        window.set_maximized(maximized);
        if pending.is_some() || window.is_maximized() != maximized {
            self.maximized = Some(maximized);
        }
    }

    /// Forgets what `window` is by now.
    fn settle(&mut self, window: &Window) {
        self.fullscreen
            .take_if(|covers| *covers == window.fullscreen().is_some());
        self.maximized
            .take_if(|maximized| *maximized == window.is_maximized());
    }
}

/// What the input method knows about the text field with the focus.
#[derive(Default)]
struct InputMethod {
    allowed: bool,
    purpose: winit::window::ImePurpose,
    area: Rect,
}

impl InputMethod {
    /// Turns the input method of `window` on or off.
    fn allow(&mut self, window: &Window, allowed: bool) {
        if std::mem::replace(&mut self.allowed, allowed) == allowed {
            return;
        }
        let can = ImeCapabilities::new()
            .with_hint_and_purpose()
            .with_cursor_area();
        let request = if allowed {
            ImeEnableRequest::new(can, self.data()).map(ImeRequest::Enable)
        } else {
            Some(ImeRequest::Disable)
        };
        if let Some(request) = request {
            let _ = window.request_ime_update(request);
        }
    }

    /// Tells the input method of `window` what changed, while it is on.
    fn tell(&self, window: &Window) {
        if self.allowed {
            let _ = window.request_ime_update(ImeRequest::Update(self.data()));
        }
    }

    fn data(&self) -> ImeRequestData {
        let area = self.area;
        ImeRequestData::default()
            .with_hint_and_purpose(ImeHint::NONE, self.purpose)
            .with_cursor_area(
                dpi::LogicalPosition::new(f64::from(area.x0), f64::from(area.y0)).into(),
                LogicalSize::new(f64::from(area.width()), f64::from(area.height())).into(),
            )
    }
}

/// How a hidden window is when it shows next.
struct Hidden {
    maximized: bool,
    fullscreen: Option<Fullscreen>,
}

/// A window of the windowing library and what belongs to it alone.
pub(crate) struct WinitWindow {
    #[cfg(not(target_arch = "wasm32"))]
    monitors: SharedMonitors,
    /// The drag that left a window of the run.
    #[cfg(not(target_arch = "wasm32"))]
    drag: drag::SharedDrag,
    /// The images on their way to and from the clipboard, which the first window
    /// hands to the app.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    images: Option<image_clipboard::SharedImages>,
    /// Whether the primary button of the mouse went down here last, and not a finger.
    #[cfg(not(target_arch = "wasm32"))]
    mouse_is_down: bool,
    /// The monitor the window was on when [`WinitWindow::output`] last looked.
    #[cfg(not(target_arch = "wasm32"))]
    on: Cell<Option<OutputId>>,
    /// The core Wayland data device the app's clipboard uses, which the first
    /// window hands over.
    #[cfg(all(
        feature = "wayland",
        unix,
        not(any(
            target_os = "redox",
            target_family = "wasm",
            target_os = "android",
            target_os = "ios",
            target_os = "macos"
        ))
    ))]
    data_device: Option<WaylandDataDevice>,
    /// The browser clipboard shared with the canvas listeners.
    #[cfg(target_arch = "wasm32")]
    browser_clipboard: crate::web_clipboard::BrowserClipboard,
    /// The page and media query callbacks live only as long as this window.
    #[cfg(target_arch = "wasm32")]
    _appearance_listeners: Vec<crate::web_clipboard::Listener>,
    /// Whether the window still waits on X11 to be shown until the hold on
    /// its first frame ends, and whether to maximize it right after. A
    /// mapped X11 window with no frame sits on screen unpainted.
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
    show_after_hold: Option<bool>,
    /// Whether this is a window of X11.
    x11: bool,
    /// Whether a window of the run can show what is behind it.
    #[cfg(not(target_arch = "wasm32"))]
    lets_through: bool,
    /// Whether what is behind this window shows through it.
    pub(super) see_through: bool,
    /// Whether the app wants the window to show.
    #[cfg(not(target_arch = "wasm32"))]
    visible: bool,
    /// How the window opens again on Wayland, where hiding a window closes it.
    #[cfg(not(target_arch = "wasm32"))]
    opens: Option<Box<WindowAttributes>>,
    /// How the window shows next, while it is off the screen.
    hidden: Option<Box<Hidden>>,
    /// What the window system has yet to do.
    #[cfg(not(target_arch = "wasm32"))]
    asked: Asked,
    /// Whether the window took a new size at once, which no event tells.
    #[cfg(not(target_arch = "wasm32"))]
    resized: bool,
    /// The translator that turns window events into input events.
    translator: EventTranslator,
    /// What the input method of the window was told.
    ime: InputMethod,
    /// The bridge that maps the app's accessibility projection onto the
    /// platform's, when the platform builds with accessibility.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(super) adapter: Option<Adapter>,
    /// Counts the readers of the adapter's tree as they arrive.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(super) reader_generation: Arc<AtomicUsize>,
    /// The window the surface presents to. A hidden one on Wayland has none.
    ///
    /// The shared handle is an `Arc` because the wgpu surface target must be
    /// sendable; everything else in the window stays on the main thread.
    pub(super) window: Option<Arc<Window>>,
    /// The same window for the callbacks of the app, which outlive it.
    shared: Rc<RefCell<Weak<Window>>>,
    /// What the window is beside its parent, if it is a popup. It goes after the window,
    /// because it keeps the window of the parent.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    popup: Option<Box<popup::Popup>>,
    /// Whether one of its menus hears of the keys that the window gets.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub(super) lends_keys: bool,
}

/// The monitors, which the windows of a run share.
#[cfg(not(target_arch = "wasm32"))]
type SharedMonitors = Rc<RefCell<Monitors<MonitorHandle>>>;

/// Takes the monitors the windowing library lists `now`.
#[cfg(not(target_arch = "wasm32"))]
fn follow_monitors(monitors: &SharedMonitors, now: impl Iterator<Item = MonitorHandle>) {
    let now = now.map(|handle| {
        let monitor = Monitor::read(&handle);
        (handle, monitor)
    });
    monitors.borrow_mut().follow(now);
}

/// Returns the news of the windows of `driver` that took a new size at once.
#[cfg(not(target_arch = "wasm32"))]
fn take_resized(driver: &mut Driver) -> Vec<(SurfaceId, BackendEvent)> {
    let mut news = Vec::new();
    driver.each(|pane, _| {
        let backend = pane.backend.winit();
        if std::mem::take(&mut backend.resized)
            && let Some(window) = &backend.window
        {
            let resized = BackendEvent::Configured {
                size: window.surface_size().into(),
                scale: window.scale_factor() as f32,
                maximized: window.is_maximized(),
            };
            news.push((pane.id, resized));
        }
    });
    news
}

/// Returns `size` as the windowing library takes one for the content of a window,
/// which has a pixel at least, or `None` when it is no size.
#[cfg(not(target_arch = "wasm32"))]
fn content_size(size: Size) -> Option<LogicalSize<f64>> {
    let is_size = size.width.is_finite() && size.height.is_finite();
    is_size.then(|| {
        LogicalSize::new(
            f64::from(size.width.max(1.0)),
            f64::from(size.height.max(1.0)),
        )
    })
}

impl WinitWindow {
    /// Returns whether the app hid the window or showed it again and the window
    /// system has not heard of it.
    #[cfg(not(target_arch = "wasm32"))]
    fn turns(&self) -> bool {
        self.visible == self.hidden.is_some()
    }

    /// Takes the window off the screen, after its surface is gone.
    ///
    /// A window manager of X11 forgets the state of a window that it lets go. It
    /// hears first that the window gives that up, so that the size underneath
    /// comes back as well.
    #[cfg(not(target_arch = "wasm32"))]
    fn hide(&mut self) {
        #[cfg(feature = "a11y")]
        if self.leaves_readers() {
            self.adapter = None;
        }
        for request in [
            SurfaceRequest::PointerLock(false),
            SurfaceRequest::CursorVisible(true),
            SurfaceRequest::Cursor(Cursor::Default),
            SurfaceRequest::ImeAllowed(false),
            SurfaceRequest::ImePurpose(ImePurpose::Normal),
        ] {
            self.request(request);
        }
        let output = self.output();
        let Some(window) = &self.window else {
            return;
        };
        if let Some(opens) = &mut self.opens {
            remember_size(opens, window, window.surface_size().into());
        }
        let asked = std::mem::take(&mut self.asked);
        let fullscreen = match (asked.fullscreen, window.fullscreen()) {
            (Some(true), None) => Some(Fullscreen::Borderless(None)),
            (Some(false), _) => None,
            (_, fullscreen) => fullscreen,
        };
        let is_maximized = window.is_maximized();
        if self.x11 {
            if window.fullscreen().is_some() {
                window.set_fullscreen(None);
            }
            if is_maximized || asked.maximized == Some(true) {
                window.set_maximized(false);
            }
        }
        window.set_visible(false);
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
        let is_maximized = self.show_after_hold.take().unwrap_or(is_maximized);
        self.hidden = Some(Box::new(Hidden {
            maximized: asked.maximized.unwrap_or(is_maximized),
            fullscreen,
        }));
        if let Some(opens) = &mut self.opens {
            opens.output = output.filter(|_| {
                self.hidden
                    .as_ref()
                    .is_some_and(|next| next.fullscreen.is_some())
            });
            self.window = None;
        }
    }

    /// Returns whether a hidden window has to leave the accessibility tree itself.
    /// Windows and macOS keep a hidden window from the readers.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    fn leaves_readers(&self) -> bool {
        self.x11 || self.opens.is_some()
    }

    /// Lets the accessibility readers find the window, which must not show yet,
    /// unless they already can.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    fn let_readers_in(&mut self, waker: &Waker) {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if self.popup.is_some() {
            return;
        }
        let (Some(window), None) = (&self.window, &self.adapter) else {
            return;
        };
        let (link, readers) = ReaderLink::new(waker);
        self.reader_generation = readers;
        self.adapter = Adapter::new(window, link);
    }

    /// Returns what the input method was told for this window, and the window that it
    /// writes in, which is `own` unless this is a popup.
    fn input_method<'a>(&'a mut self, own: &'a Window) -> (&'a mut InputMethod, &'a Window) {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let Some(popup) = &mut self.popup {
            return (&mut popup.ime, &popup.root);
        }
        (&mut self.ime, own)
    }

    /// Returns how a window opens that the app shows again and that closed when
    /// it hid, as on Wayland.
    #[cfg(not(target_arch = "wasm32"))]
    fn opens_again(&self) -> Option<WindowAttributes> {
        let next = self.hidden.as_ref()?;
        let mut options = WindowAttributes::clone(self.opens.as_ref()?);
        options.visible = true;
        options.maximized = next.maximized;
        options.fullscreen = next.fullscreen.is_some();
        options.size = opening_size(&options);
        Some(options)
    }

    /// Goes on with the window that `opened` in place of the one that hid.
    #[cfg(not(target_arch = "wasm32"))]
    fn replace(&mut self, opened: Self) {
        let shared = Rc::clone(&self.shared);
        shared.replace(opened.shared.take());
        #[cfg(all(
            feature = "wayland",
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        ))]
        let data_device = self.data_device.take();
        *self = Self {
            shared,
            drag: Rc::clone(&self.drag),
            #[cfg(all(
                feature = "wayland",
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
            ..opened
        };
    }

    /// Returns the window, which a shown one has on every system.
    pub(super) fn shown(&self) -> &Arc<Window> {
        self.window
            .as_ref()
            .expect("a window with a surface is open")
    }

    /// Returns whether the window is maximized.
    pub(super) fn is_maximized(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|window| window.is_maximized())
    }

    /// Returns whether the window covers a screen now.
    pub(super) fn covers_screen(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|window| window.fullscreen().is_some())
    }

    /// Returns whether the windowing library names the window `id`.
    pub(super) fn is(&self, id: WindowId) -> bool {
        self.window.as_ref().is_some_and(|window| window.id() == id)
    }

    /// Asks the window for a redraw.
    pub(super) fn request_redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Hands `update` to the accessibility reader, if there is one.
    #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
    pub(super) fn update_a11y(&mut self, update: impl FnOnce() -> accesskit::TreeUpdate) {
        if let Some(adapter) = &mut self.adapter {
            adapter.update_if_active(update);
        }
    }

    /// Returns whether the window has the input focus.
    pub(super) fn has_focus(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|window| window.has_focus())
    }

    /// Shows the window as it was left, or as the app wants it by now, and
    /// returns its surface. `geometry` is the last one the app knows.
    ///
    /// On X11 the window waits for the end of the `hold` on its first frame, and is
    /// maximized after it shows, because only a mapped window can be. Elsewhere that
    /// comes first, because on Windows it can itself show the window.
    ///
    /// Password fields turn the input method off on X11 and Windows. Neither takes
    /// the purpose of the text, and both still combine dead keys without the input
    /// method. macOS does so only through it.
    fn show(
        &mut self,
        geometry: Geometry,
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
        hold: Option<Instant>,
    ) -> SurfaceInfo {
        let next = self.hidden.take();
        let maximize = next.as_ref().is_some_and(|next| next.maximized);
        let window = Arc::clone(self.shown());
        let window = &*window;
        let mut geometry = observe_size(
            geometry,
            window.surface_size().into(),
            window.scale_factor() as f32,
            window.is_maximized(),
        );
        if let Some(next) = next
            && next.fullscreen != window.fullscreen()
        {
            window.set_fullscreen(next.fullscreen);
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
        if self.x11 {
            if hold.is_some() {
                self.show_after_hold = Some(maximize);
            } else {
                show_x11(window, maximize, &mut self.asked);
            }
        }
        if !self.x11 {
            if maximize && !window.is_maximized() {
                window.set_maximized(true);
            }
            // A popup on macOS shows from the start, and to show it here would hand it
            // the keyboard.
            #[cfg(target_os = "macos")]
            let shows = self.popup.is_some() && window.is_visible() == Some(true);
            #[cfg(not(target_os = "macos"))]
            let shows = false;
            if !shows {
                window.set_visible(true);
            }
        }
        geometry.maximized = window.is_maximized();
        geometry.fullscreen = window.fullscreen().is_some();
        let scale = window.scale_factor() as f32;
        geometry.position = window_position(window, scale);
        #[cfg(not(target_arch = "wasm32"))]
        follow_monitors(&self.monitors, window.available_monitors());
        SurfaceInfo {
            size: window.surface_size().into(),
            scale,
            geometry,
            #[cfg(not(target_arch = "wasm32"))]
            output: self.output(),
            #[cfg(target_arch = "wasm32")]
            output: None,
            ime_off_for_passwords: self.x11 || cfg!(target_os = "windows"),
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
            first_frame_hold: hold,
        }
    }

    /// Returns whether the window covers a screen, or does so when it shows next.
    #[cfg(not(target_arch = "wasm32"))]
    fn is_fullscreen(&self) -> bool {
        match &self.hidden {
            Some(next) => next.fullscreen.is_some(),
            None => self.covers_screen(),
        }
    }

    /// Lets the window cover a screen or not, at the latest when it shows next.
    #[cfg(not(target_arch = "wasm32"))]
    fn cover(&mut self, fullscreen: Option<Fullscreen>) {
        match &mut self.hidden {
            Some(next) => next.fullscreen = fullscreen,
            None => {
                let covers = fullscreen.is_some();
                if let Some(window) = &self.window {
                    window.set_fullscreen(fullscreen);
                    if self.asked.fullscreen.is_some() || window.fullscreen().is_some() != covers {
                        self.asked.fullscreen = Some(covers);
                    }
                }
            }
        }
    }

    /// Returns what is not known to be missing on this window system.
    ///
    /// A Wayland compositor announces which window actions it lacks, but the
    /// windowing library does not pass that on.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn capabilities(&self) -> Vec<Capability> {
        let known: &[Capability] = if cfg!(target_os = "windows") {
            &[
                Capability::SeveralWindows,
                Capability::Toplevel,
                Capability::DialogParent,
                Capability::Maximize,
                Capability::Minimize,
                Capability::Fullscreen,
                Capability::WindowMenu,
                Capability::OutputPlacement,
                Capability::Position,
                Capability::Level,
                Capability::TaskbarExclusion,
                Capability::InputMethod,
                Capability::Hide,
                Capability::DragOut,
                Capability::Transparency,
                Capability::Popup,
            ]
        } else if self.opens.is_some() {
            &[
                Capability::SeveralWindows,
                Capability::Toplevel,
                Capability::Maximize,
                Capability::Minimize,
                Capability::Fullscreen,
                Capability::WindowMenu,
                Capability::InputMethod,
                Capability::Hide,
                Capability::DragOut,
            ]
        } else {
            &[
                Capability::SeveralWindows,
                Capability::Toplevel,
                Capability::Maximize,
                Capability::Minimize,
                Capability::Fullscreen,
                Capability::OutputPlacement,
                Capability::Position,
                Capability::Level,
                Capability::InputMethod,
                Capability::Hide,
                Capability::DragOut,
                Capability::Transparency,
                Capability::Popup,
            ]
        };
        let mut all = known.to_vec();
        let needs_that = [Capability::Transparency, Capability::Popup];
        all.retain(|one| self.lets_through || !needs_that.contains(one));
        all
    }

    /// Returns the monitor the window is on, if that is known.
    ///
    /// On X11 the windowing library guesses the monitor of a new window from the
    /// mouse pointer, and keeps the guess until the window manager reports
    /// another place. There the place of the window says more.
    #[cfg(not(target_arch = "wasm32"))]
    fn output(&self) -> Option<OutputId> {
        use winit::raw_window_handle::RawWindowHandle;

        let Some(window) = &self.window else {
            return self.on.get();
        };
        let monitors = self.monitors.borrow();
        let handle = window.window_handle().map(|handle| handle.as_raw());
        let placed = match handle {
            Ok(RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)) => {
                let corner = window.outer_position().ok();
                corner.and_then(|corner| monitors.under(corner, window.outer_size()))
            }
            _ => None,
        };
        let told = || monitors.id(&window.current_monitor()?);
        self.on.set(placed.or_else(told));
        self.on.get()
    }

    /// Moves the window to a monitor, and returns whether that is there.
    #[cfg(not(target_arch = "wasm32"))]
    fn move_to(&mut self, output: OutputId) -> bool {
        if let Some(window) = &self.window {
            follow_monitors(&self.monitors, window.available_monitors());
        }
        let shared = Rc::clone(&self.monitors);
        let monitors = shared.borrow();
        let Some((handle, monitor)) = monitors.find(output) else {
            return false;
        };
        if self.is_fullscreen() {
            self.cover(Some(Fullscreen::Borderless(Some(handle.clone()))));
        } else if let Some(window) = &self.window {
            let size = window.outer_size();
            let place = monitor.middle(size.to_logical(window.scale_factor()));
            window.set_outer_position(place.position());
        }
        true
    }

    /// Carries out `request`, and returns whether the window system took it.
    pub(super) fn request(&mut self, request: SurfaceRequest<'_>) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if let (Some(opens), SurfaceRequest::Command(command)) = (&mut self.opens, &request) {
            if matches!(command, WindowCommand::SetSize(size) if content_size(*size).is_none()) {
                return false;
            }
            opens_so(opens, command);
        }
        let Some(window) = &self.window else {
            return self.request_closed(request);
        };
        match request {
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
            SurfaceRequest::Show => {
                if self.visible
                    && let Some(maximize) = self.show_after_hold.take()
                {
                    show_x11(window, maximize, &mut self.asked);
                }
            }
            SurfaceRequest::Title(title) => window.set_title(&without_zeros(title)),
            SurfaceRequest::Icon(icon) => window.set_window_icon(icon.and_then(window_icon)),
            SurfaceRequest::Command(WindowCommand::Move) => return window.drag_window().is_ok(),
            SurfaceRequest::Command(WindowCommand::Resize(edge)) => {
                return window.drag_resize_window(resize_direction(edge)).is_ok();
            }
            SurfaceRequest::Command(WindowCommand::ToggleMaximize) =>
            {
                #[cfg(not(target_arch = "wasm32"))]
                match &mut self.hidden {
                    Some(next) => next.maximized = !next.maximized,
                    None => self.asked.toggle_maximize(window),
                }
            }
            SurfaceRequest::Command(WindowCommand::Focus) => window.focus_window(),
            SurfaceRequest::Command(WindowCommand::Minimize) => window.set_minimized(true),
            #[cfg(not(target_arch = "wasm32"))]
            SurfaceRequest::Command(WindowCommand::SetSize(size)) => {
                let Some(size) = content_size(size) else {
                    return false;
                };
                self.resized |= window.request_surface_size(size.into()).is_some();
            }
            #[cfg(not(target_arch = "wasm32"))]
            SurfaceRequest::Command(WindowCommand::SetMinSize(size)) => {
                window.set_min_surface_size(size.and_then(content_size).map(Into::into));
            }
            #[cfg(not(target_arch = "wasm32"))]
            SurfaceRequest::Command(WindowCommand::SetMaxSize(size)) => {
                window.set_max_surface_size(size.and_then(content_size).map(Into::into));
            }
            #[cfg(not(target_arch = "wasm32"))]
            SurfaceRequest::Command(WindowCommand::SetFullscreen(fullscreen)) => {
                self.cover(fullscreen.then_some(Fullscreen::Borderless(None)));
            }
            #[cfg(not(target_arch = "wasm32"))]
            SurfaceRequest::Command(WindowCommand::SetVisible(visible)) => self.visible = visible,
            #[cfg(not(target_arch = "wasm32"))]
            SurfaceRequest::Command(WindowCommand::SetResizable(resizable)) => {
                window.set_resizable(resizable);
            }
            #[cfg(not(target_arch = "wasm32"))]
            SurfaceRequest::Command(WindowCommand::SetPosition(at)) if self.opens.is_none() => {
                window.set_outer_position(dpi::LogicalPosition::new(at.x, at.y).into());
            }
            #[cfg(not(target_arch = "wasm32"))]
            SurfaceRequest::Command(WindowCommand::SetLevel(level)) if self.opens.is_none() => {
                window.set_window_level(match level {
                    WindowLevel::Normal => winit::window::WindowLevel::Normal,
                    WindowLevel::AlwaysOnTop => winit::window::WindowLevel::AlwaysOnTop,
                    WindowLevel::AlwaysOnBottom => winit::window::WindowLevel::AlwaysOnBottom,
                });
            }
            #[cfg(target_os = "windows")]
            SurfaceRequest::Command(WindowCommand::SetTaskbar(listed)) => {
                use winit::platform::windows::WindowExtWindows as _;
                window.set_skip_taskbar(!listed);
            }
            #[cfg(not(target_arch = "wasm32"))]
            SurfaceRequest::Command(WindowCommand::RequestAttention) => {
                window.request_user_attention(Some(UserAttentionType::Informational));
            }
            SurfaceRequest::Command(WindowCommand::ShowMenu(at)) => {
                window.show_window_menu(dpi::LogicalPosition::new(at.x, at.y).into());
            }
            #[cfg(not(target_arch = "wasm32"))]
            SurfaceRequest::Command(WindowCommand::MoveTo(output)) => return self.move_to(output),
            SurfaceRequest::Command(_) => return false,
            SurfaceRequest::Cursor(cursor) => window.set_cursor(cursor_icon(cursor).into()),
            SurfaceRequest::CursorVisible(visible) => window.set_cursor_visible(visible),
            SurfaceRequest::PointerLock(true) => {
                return window
                    .set_cursor_grab(CursorGrabMode::Locked)
                    .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
                    .is_ok();
            }
            SurfaceRequest::PointerLock(false) => {
                return window.set_cursor_grab(CursorGrabMode::None).is_ok();
            }
            SurfaceRequest::ImePurpose(purpose) => {
                let own = Arc::clone(window);
                let (ime, window) = self.input_method(&own);
                ime.purpose = match purpose {
                    ImePurpose::Password => winit::window::ImePurpose::Password,
                    _ => winit::window::ImePurpose::Normal,
                };
                ime.tell(window);
            }
            SurfaceRequest::ImeAllowed(allowed) => {
                if !allowed {
                    self.translator.forget_composition();
                }
                let own = Arc::clone(window);
                let (ime, window) = self.input_method(&own);
                ime.allow(window, allowed);
            }
            SurfaceRequest::ImeArea(area) => {
                #[cfg(any(target_os = "macos", target_os = "windows"))]
                let area = match &self.popup {
                    Some(popup) => popup.on_root(area),
                    None => area,
                };
                let own = Arc::clone(window);
                let (ime, window) = self.input_method(&own);
                ime.area = area;
                ime.tell(window);
            }
            SurfaceRequest::InhibitIdle(_)
            | SurfaceRequest::OpenUrl(_)
            | SurfaceRequest::Haptic(_) => return false,
        }
        true
    }

    /// Carries out `request` for a window that is closed while it hides, and
    /// returns whether it is about how the window opens again.
    fn request_closed(&mut self, request: SurfaceRequest<'_>) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if let SurfaceRequest::Command(command) = request {
            match command {
                WindowCommand::SetVisible(visible) => self.visible = visible,
                WindowCommand::SetFullscreen(fullscreen) => {
                    self.cover(fullscreen.then_some(Fullscreen::Borderless(None)));
                }
                WindowCommand::ToggleMaximize => {
                    if let Some(next) = &mut self.hidden {
                        next.maximized = !next.maximized;
                    }
                }
                WindowCommand::MoveTo(output) => return self.move_to(output),
                WindowCommand::SetSize(_)
                | WindowCommand::SetMinSize(_)
                | WindowCommand::SetMaxSize(_)
                | WindowCommand::SetResizable(_) => {}
                _ => return false,
            }
            return true;
        }
        let _ = request;
        false
    }

    /// Returns what asks the window for a redraw while it is open.
    pub(super) fn redraw_handle(&self) -> Rc<dyn Fn()> {
        let window = Rc::clone(&self.shared);
        Rc::new(move || {
            if let Some(window) = window.borrow().upgrade() {
                window.request_redraw();
            }
        })
    }

    /// Opens the system's clipboard, or one in memory when there is none.
    pub(super) fn clipboard(&self) -> Box<dyn Clipboard> {
        #[cfg(target_arch = "wasm32")]
        return Box::new(self.browser_clipboard.clone());
        #[cfg(not(target_arch = "wasm32"))]
        let system = crate::clipboard::open(|| {
            #[cfg(all(
                feature = "wayland",
                unix,
                not(any(
                    target_os = "redox",
                    target_family = "wasm",
                    target_os = "android",
                    target_os = "ios",
                    target_os = "macos"
                ))
            ))]
            return self.data_device.as_ref().map(WaylandDataDevice::clipboard);
            #[cfg(not(all(
                feature = "wayland",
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
        });
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        let system = match (system, self.images.clone()) {
            (Some(text), Some(images)) => {
                Some(Box::new(image_clipboard::SystemClipboard { text, images })
                    as Box<dyn Clipboard>)
            }
            (system, _) => system,
        };
        #[cfg(not(target_arch = "wasm32"))]
        system.unwrap_or_else(|| Box::new(MemoryClipboard::default()))
    }

    /// Hands the desktop's or the page's colors to `app`, now or as soon as
    /// the desktop reports them.
    pub(super) fn watch_appearance(&mut self, app: &mut App, waker: &Waker) {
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
        let _lasts_for_the_process = super::follow_desktop(waker);
        #[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
        app.set_system_color_scheme(self.shown().theme().map(color_scheme));
        #[cfg(target_arch = "wasm32")]
        {
            self._appearance_listeners = crate::web_appearance::watch(app, waker);
        }
        let _ = (app, waker);
    }
}

impl ApplicationHandler for Platform {
    fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        let Some(setup) = self.setup.take() else {
            return;
        };
        match self.open(event_loop, setup) {
            Ok(driver) => {
                self.driver = Some(driver);
                self.follow(event_loop);
            }
            Err(error) => {
                self.error = Some(error);
                event_loop.exit();
            }
        }
    }

    fn proxy_wake_up(&mut self, event_loop: &dyn ActiveEventLoop) {
        let posted = {
            let mut posted = self.posted.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut *posted)
        };
        for event in posted {
            self.take(event_loop, event);
        }
    }

    /// Hands `event` to the window it is for. What still arrives for a hidden window
    /// changes only the state of the keyboard.
    fn window_event(&mut self, event_loop: &dyn ActiveEventLoop, id: WindowId, event: WindowEvent) {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let WindowEvent::DataTransferReceived { serial, value, .. } = &event
            && self.images.borrow_mut().hear(*serial, &**value)
        {
            return;
        }
        let Some(driver) = self.driver.as_mut() else {
            return;
        };
        let Some(pane) = driver
            .panes
            .iter_mut()
            .find(|pane| pane.backend.is_winit(id))
        else {
            return;
        };
        let surface = pane.id;
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let WindowEvent::PointerButton { state, button, .. } = &event {
                pane.backend.winit().mouse_is_down =
                    state.is_pressed() && *button == ButtonSource::Mouse(MouseButton::Left);
            }
            let window = (id, surface);
            let heard = drag::follow(&self.drag, event_loop, window, pane.scale, &event);
            if let Some(news) = heard.news {
                driver.hear_of_drag(news);
            }
            if heard.taken {
                self.follow(event_loop);
                return;
            }
        }
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        let hears = {
            if let (Some(at), Some(pane)) = (popup::press(&event), driver.pane(surface)) {
                let at = crate::events::logical_point(at, pane.scale);
                popup::close_menus(driver, surface, Some(at));
            }
            self.lost_focus |= matches!(event, WindowEvent::Focused(false));
            popup::hearing(driver, &mut self.focus, surface, &event)
        };
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let hears = surface;
        let drops_composition = driver
            .pane(hears)
            .is_some_and(|pane| pane.drops_composition());
        #[cfg(not(target_arch = "wasm32"))]
        let takes_text = matches!(event, WindowEvent::DragEntered { .. })
            && driver.on(surface, |_, app| app.wants_text_drop()) == Some(true);
        let Some(pane) = driver.pane(surface) else {
            self.follow(event_loop);
            return;
        };
        let scale = pane.scale;
        #[cfg(not(target_arch = "wasm32"))]
        if matches!(
            event,
            WindowEvent::Moved(_)
                | WindowEvent::SurfaceResized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::Focused(_)
        ) {
            self.monitors_may_change = true;
        }
        let spare = std::mem::take(&mut pane.spare_inputs);
        let backend = pane.backend.winit();
        let Some(window) = &backend.window else {
            return;
        };
        backend.translator.recycle(spare);
        // The accessibility adapter sees every event before the app does,
        // because it reacts to moves, resizes and focus changes itself.
        #[cfg(all(feature = "a11y", not(target_arch = "wasm32")))]
        if let Some(adapter) = &mut backend.adapter {
            adapter.process_event(window, &event);
        }
        if backend.hidden.is_some()
            && !matches!(
                event,
                WindowEvent::CloseRequested | WindowEvent::Destroyed | WindowEvent::ThemeChanged(_)
            )
        {
            let ignored = backend.translator.window_event(&event, scale);
            backend.translator.recycle(ignored);
            backend.translator.flush();
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let WindowEvent::DragEntered { id, .. } = event
            && !takes(event_loop, id, takes_text)
        {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if matches!(
            event,
            WindowEvent::SurfaceResized(_) | WindowEvent::RedrawRequested
        ) {
            backend.asked.settle(window);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let (WindowEvent::SurfaceResized(size), Some(opens)) = (&event, &mut backend.opens) {
            remember_size(opens, window, (*size).into());
        }
        #[cfg(target_os = "macos")]
        let destroyed = matches!(event, WindowEvent::Destroyed);
        let event = match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => BackendEvent::Closed,
            WindowEvent::SurfaceResized(physical) => BackendEvent::Configured {
                size: physical.into(),
                scale: window.scale_factor() as f32,
                maximized: window.is_maximized(),
            },
            WindowEvent::Moved(physical) => {
                BackendEvent::Moved(desktop_position(physical, window.scale_factor() as f32))
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let scale = scale_factor as f32;
                BackendEvent::Rescaled {
                    size: window.surface_size().into(),
                    scale,
                    maximized: window.is_maximized(),
                    position: window_position(window, scale),
                }
            }
            WindowEvent::RedrawRequested => BackendEvent::Redraw(None),
            #[cfg(feature = "gpu")]
            WindowEvent::Occluded(covered) => BackendEvent::Covered(covered),
            // The window system reports a theme change on the platforms whose
            // themes are real; the arm is kept off Linux, whose stub would
            // clobber a scheme the settings portal reported.
            #[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
            WindowEvent::ThemeChanged(theme) => BackendEvent::ColorScheme(color_scheme(theme)),
            WindowEvent::Ime(Ime::Preedit(..) | Ime::Commit(_)) if drops_composition => {
                driver.settle(hears);
                self.follow(event_loop);
                return;
            }
            other => BackendEvent::Input(backend.translator.window_event(&other, scale)),
        };
        driver.event(hears, event);
        self.follow(event_loop);
        // To quit from the menu ends the process, and the loop never returns.
        #[cfg(target_os = "macos")]
        if destroyed && let Some(driver) = self.driver.take_if(|driver| driver.closing()) {
            self.error = driver.finish().err();
        }
    }

    /// Hands the pointer's raw motion to the app while a node of it holds
    /// the pointer lock, in the device's units, which the platforms do not
    /// agree on, so it passes them on unscaled.
    fn device_event(
        &mut self,
        _event_loop: &dyn ActiveEventLoop,
        _device_id: Option<DeviceId>,
        event: DeviceEvent,
    ) {
        if let Some(driver) = self.driver.as_mut()
            && let DeviceEvent::PointerMotion { delta: (x, y) } = event
            && let Some(surface) = driver.pointer_lock()
        {
            driver.on(surface, |pane, app| {
                let delta = Point {
                    x: x as f32,
                    y: y as f32,
                };
                pane.input(app, InputEvent::PointerMotion { delta });
                pane.update_cursor(app);
            });
        }
    }

    /// Handles what was posted here too. On macOS the loop leaves a wake-up out while
    /// other work of the system comes before it.
    fn about_to_wait(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.proxy_wake_up(event_loop);
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        self.images.borrow_mut().serve(event_loop);
        let Some(driver) = self.driver.as_mut() else {
            return;
        };
        // No finger follows a cursor move any more at the end of an event batch.
        driver.each(|pane, app| {
            if let Some(input) = pane.backend.winit().translator.flush() {
                pane.input(app, input);
            }
        });
        #[cfg(all(
            feature = "wayland",
            unix,
            not(any(
                target_os = "redox",
                target_family = "wasm",
                target_os = "android",
                target_os = "ios",
                target_os = "macos"
            ))
        ))]
        if let Some(device) = &self.data_device {
            device.poll(|_| (None, crate::exchange::Hears::default()));
        }
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        popup::follow_parents(driver);
        // A window that took a new size at once gets no event for it.
        #[cfg(not(target_arch = "wasm32"))]
        for (surface, resized) in take_resized(driver) {
            driver.event(surface, resized);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if std::mem::take(&mut self.monitors_may_change) || misses_monitors(driver) {
            follow_monitors(&self.monitors, event_loop.available_monitors());
            report_monitors(driver, &self.monitors);
        }
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            if std::mem::take(&mut self.lost_focus) {
                popup::leave_menus(driver);
            }
            popup::move_keyboard(driver, &mut self.focus);
        }
        let until = driver.turn();
        self.follow(event_loop);
        #[cfg(not(target_arch = "wasm32"))]
        let until = if self.turn_windows(event_loop) {
            Some(Instant::now())
        } else {
            until
        };
        // On Windows a loop that was told here to end still waits for one more event.
        event_loop.set_control_flow(match until {
            _ if event_loop.exiting() => ControlFlow::Poll,
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }
}

/// Takes the drag `id` into the app if it has files, or a text or a link that the app
/// `takes_text` for, and returns whether it does. The content arrives later.
#[cfg(not(target_arch = "wasm32"))]
fn takes(event_loop: &dyn ActiveEventLoop, id: DataTransferId, takes_text: bool) -> bool {
    let Ok(offers) = event_loop.data_transfer(id) else {
        return false;
    };
    // The windowing library has no name of its own for a link.
    #[cfg(target_os = "macos")]
    let link = {
        use objc2_foundation::NSString;
        use winit::platform::macos::PasteboardType;
        PasteboardType::from(NSString::from_str("public.url"))
    };
    let types: [(&dyn TransferType, bool); _] = [
        (&TypeHint::UriList, true),
        #[cfg(target_os = "macos")]
        (&link, takes_text),
        (&TypeHint::Plaintext, takes_text),
    ];
    let mut wanted = types.into_iter().filter(|(_, wanted)| *wanted);
    wanted
        .any(|(kind, _)| offers.has_type(kind) && event_loop.fetch_data_transfer(id, kind).is_ok())
        && event_loop
            .set_valid_dnd_actions(id, &[winit::event_loop::DndAction::Copy])
            .is_ok()
}

/// Returns whether the monitors may be others than the windows of `driver` know. On
/// Wayland no event tells that a window reached its first monitor, and no window
/// hears of a new monitor while all of them are hidden.
#[cfg(not(target_arch = "wasm32"))]
fn misses_monitors(driver: &mut Driver) -> bool {
    let mut windows = driver.panes.iter_mut().map(|pane| pane.backend.winit());
    let mut all_hide = true;
    let unplaced = windows.any(|window| {
        all_hide &= window.hidden.is_some();
        window.window.is_some() && window.on.get().is_none()
    });
    unplaced || all_hide
}

/// Tells the app the monitors, and each window the one it is on.
#[cfg(not(target_arch = "wasm32"))]
fn report_monitors(driver: &mut Driver, monitors: &SharedMonitors) {
    let outputs = monitors.borrow().outputs();
    driver.follow_outputs(outputs, |pane| match &pane.backend {
        Backend::Winit(window) => window.output(),
        _ => None,
    });
}

/// Returns the native handle of `window`, for the dialogs it owns.
#[cfg(target_os = "windows")]
fn owner_window(window: &Window) -> Option<isize> {
    match window.window_handle().ok()?.as_raw() {
        winit::raw_window_handle::RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

/// Builds the presentation path the window opens with.
///
/// The GPU path asks the window system for an adapter when the choice can use
/// one. An automatic choice falls back on the CPU renderer whenever that
/// fails or finds only a software rasterizer; an explicit GPU request fails
/// the run instead.
///
/// A window that is `see_through` takes the CPU renderer.
pub(super) fn create_presenter(
    window: &Arc<Window>,
    see_through: bool,
    choice: RendererChoice,
    width: u32,
    height: u32,
    show_damage: bool,
) -> Result<Presenter, PlatformError> {
    let gpu = choice.wants_gpu(show_damage)?;
    #[cfg(feature = "gpu")]
    if let Some(explicit) = gpu.filter(|_| !see_through) {
        let target = crate::gpu::Target::Winit(Arc::clone(window));
        if let Some(gpu) = crate::gpu::GpuPath::new(target, (width, height), explicit)? {
            return Ok(Presenter::Gpu(Box::new(gpu)));
        }
    }
    #[cfg(not(feature = "gpu"))]
    let _ = gpu;
    let cpu = CpuPresenter::new(window, see_through, width, height, show_damage)?;
    Ok(Presenter::Cpu(Box::new(cpu)))
}

/// Says that the software surface failed with `error`.
fn presentation(error: SoftBufferError) -> PlatformError {
    BackendError::new("the presentation surface failed", error).into()
}

/// What holds the pixels that a window shows.
enum Canvas {
    /// The surface of the presentation library.
    Shared(Surface<SharedWindow, SharedWindow>),
    /// A layer that keeps the alpha, of a window that shows what is behind it.
    #[cfg(target_os = "macos")]
    Layer(LayerSurface),
}

impl Canvas {
    fn new(
        window: &Arc<Window>,
        #[cfg_attr(
            not(target_os = "macos"),
            expect(unused_variables, reason = "the library keeps the alpha elsewhere")
        )]
        see_through: bool,
        width: u32,
        height: u32,
    ) -> Result<Canvas, PlatformError> {
        #[cfg(target_os = "macos")]
        if see_through {
            return LayerSurface::new(window, (width, height)).map(Canvas::Layer);
        }
        let shared = SharedWindow(Arc::clone(window));
        let context = Context::new(shared.clone()).map_err(presentation)?;
        let mut surface = Surface::new(&context, shared).map_err(presentation)?;
        if let (Some(width), Some(height)) = (NonZeroU32::new(width), NonZeroU32::new(height)) {
            surface.resize(width, height).map_err(presentation)?;
        }
        Ok(Canvas::Shared(surface))
    }
}

/// The CPU renderer and the software surface it presents through.
pub(crate) struct CpuPresenter {
    canvas: Canvas,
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
        see_through: bool,
        width: u32,
        height: u32,
        show_damage: bool,
    ) -> Result<CpuPresenter, PlatformError> {
        let frames = if see_through && cfg!(not(target_arch = "wasm32")) {
            CpuFrames::with_alpha(width, height, show_damage)
        } else {
            CpuFrames::new(width, height, show_damage)
        };
        Ok(CpuPresenter {
            canvas: Canvas::new(window, see_through, width, height)?,
            window: SharedWindow(Arc::clone(window)),
            frames,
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
        match &mut self.canvas {
            Canvas::Shared(surface) => surface.resize(width, height).map_err(presentation)?,
            #[cfg(target_os = "macos")]
            Canvas::Layer(layer) => layer.resize((width.get(), height.get())),
        }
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
        cause: FrameCause,
    ) -> Result<Option<(PresentedFrame, Duration)>, PlatformError> {
        let (width, height) = (self.width, self.height);
        let skips = cause.skips_unchanged(false);
        if width == 0 || height == 0 || self.frames.skips(frame, over, skips) {
            return Ok(None);
        }
        let (drawn, age, acquire, present_start) = match &mut self.canvas {
            Canvas::Shared(surface) => {
                let acquire_start = Instant::now();
                let mut buffer = surface.buffer_mut().map_err(presentation)?;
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
                        .map_err(presentation)?;
                } else {
                    buffer.present().map_err(presentation)?;
                }
                (drawn, age, acquire, present_start)
            }
            #[cfg(target_os = "macos")]
            Canvas::Layer(layer) => {
                let (buffer, age) = layer.buffer();
                let mut drawn = self.frames.draw(frame, over, age, buffer);
                // A layer takes the whole frame at every present.
                drawn.with_damage = false;
                let present_start = Instant::now();
                self.window.0.pre_present_notify();
                layer.present(self.window.0.scale_factor())?;
                (drawn, age, Duration::ZERO, present_start)
            }
        };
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
/// through `waker`. Windows and macOS answer it on demand, so the app gets
/// it here, and again whenever the window regains the focus. Elsewhere
/// nothing reports it, and the app keeps what it set itself.
pub(super) fn watch_reduced_motion(app: &mut App, waker: &Waker) {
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
    let _lasts_for_the_process = super::follow_motion(waker);
    #[cfg(target_arch = "wasm32")]
    watch_motion_query(waker.clone());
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
    let _ = waker;
}

/// Reports the page's `prefers-reduced-motion` media query through `waker`,
/// now and on every change.
#[cfg(target_arch = "wasm32")]
fn watch_motion_query(waker: Waker) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;

    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(Some(query)) = window.match_media("(prefers-reduced-motion: reduce)") else {
        return;
    };
    waker.post(PlatformEvent::ReducedMotionChanged(query.matches()));
    let listener = Closure::<dyn Fn(web_sys::MediaQueryListEvent)>::new(
        move |event: web_sys::MediaQueryListEvent| {
            waker.post(PlatformEvent::ReducedMotionChanged(event.matches()));
        },
    );
    let _ = query.add_event_listener_with_callback("change", listener.as_ref().unchecked_ref());
    // The listener lives as long as the page, which the window does too.
    listener.forget();
}

/// The app's color scheme for the theme the window system reports.
#[cfg(any(target_os = "macos", target_os = "windows", target_arch = "wasm32"))]
fn color_scheme(theme: winit::window::Theme) -> smudge_core::theme::ColorScheme {
    match theme {
        winit::window::Theme::Light => smudge_core::theme::ColorScheme::Light,
        winit::window::Theme::Dark => smudge_core::theme::ColorScheme::Dark,
    }
}

/// Reads the outer position when the window system exposes it. Wayland does
/// not report desktop positions, and the web exposes only a canvas position.
fn window_position(window: &Window, scale: f32) -> Option<Point> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    desktop_position(window.outer_position().ok()?, scale)
}

/// Converts an image into a window icon, whose pixels the window system
/// takes as straight RGBA, or `None` when it refuses the size.
fn window_icon(image: &smudge_core::image::Image) -> Option<Icon> {
    let rgba = straight_rgba(image.pixels());
    let icon = RgbaIcon::new(rgba, image.width(), image.height()).ok()?;
    Some(icon.into())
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
fn cursor_icon(cursor: Cursor) -> CursorIcon {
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
fn resize_direction(edge: smudge_core::window::ResizeEdge) -> ResizeDirection {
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

/// Tells the window system the name of the app, the kind of the window that
/// `options` describe, and the `token` of the start.
///
/// On Wayland the first name is the `xdg_toplevel` app id and the second is ignored.
/// On X11 they are the class and the instance of the WM_CLASS.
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
fn for_desktop(
    attributes: WinitAttributes,
    options: &WindowAttributes,
    token: Option<winit::window::ActivationToken>,
    wayland: bool,
) -> WinitAttributes {
    let name = options.app_id.as_deref().map(without_zeros);
    #[cfg(feature = "wayland")]
    if wayland {
        let mut on_wayland = winit::platform::wayland::WindowAttributesWayland::default();
        if let Some(name) = name {
            on_wayland = on_wayland.with_name(name, "");
        }
        if let Some(token) = token {
            on_wayland = on_wayland.with_activation_token(token);
        }
        return attributes.with_platform_attributes(Box::new(on_wayland));
    }
    #[cfg(feature = "x11")]
    if !wayland {
        use smudge_core::window::{SurfaceRole, ToplevelKind};
        use winit::platform::x11::{WindowAttributesX11, WindowType};

        let mut on_x11 = WindowAttributesX11::default();
        let kind = match options.role {
            SurfaceRole::Toplevel(ToplevelKind::Dialog { .. }) => Some(WindowType::Dialog),
            SurfaceRole::Toplevel(ToplevelKind::Utility) => Some(WindowType::Utility),
            _ => None,
        };
        if let Some(kind) = kind {
            on_x11 = on_x11.with_x11_window_type(vec![kind]);
        }
        if let Some(name) = name {
            on_x11 = on_x11.with_name(name.clone(), name);
        }
        if let Some(token) = token {
            on_x11 = on_x11.with_activation_token(token);
        }
        return attributes.with_platform_attributes(Box::new(on_x11));
    }
    attributes
}

/// Returns `text` without its zero bytes, at which the window systems end a name
/// and the windowing library panics.
fn without_zeros(text: &str) -> String {
    text.replace('\0', "")
}

/// Returns how far apart to start the frames of an app that keeps itself
/// awake in `window`, or `None` when the window system paces redraws itself.
///
/// The period is the refresh period of the window's monitor, or of a 60 Hz
/// display when the monitor does not report its rate.
pub(super) fn frame_period(window: &Window) -> Option<Duration> {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    #[cfg(all(
        feature = "wayland",
        any(
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        )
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
            .and_then(|monitor| monitor.current_video_mode()?.refresh_rate_millihertz())
            .map_or(DEFAULT_PERIOD, |millihertz| {
                Duration::from_secs_f64(1_000.0 / f64::from(millihertz.get()))
            }),
    )
}

/// Shows the window on X11 and maximizes it right after when `maximize` is
/// set, since X11 maximizes only a mapped window. The window manager does that in
/// its own time, so `asked` notes it until then.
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
fn show_x11(window: &Window, maximize: bool, asked: &mut Asked) {
    window.set_visible(true);
    if maximize {
        window.set_maximized(true);
        asked.maximized = Some(true);
    }
}

/// A window of the windowing library.
pub(crate) struct Window {
    inner: Box<dyn winit::window::Window>,
    /// The level that it was put on last, which its popups share on macOS.
    #[cfg(target_os = "macos")]
    level: Mutex<winit::window::WindowLevel>,
}

impl Window {
    fn new(inner: Box<dyn winit::window::Window>) -> Window {
        Window {
            inner,
            #[cfg(target_os = "macos")]
            level: Mutex::default(),
        }
    }
}

impl Deref for Window {
    type Target = dyn winit::window::Window;

    fn deref(&self) -> &Self::Target {
        &*self.inner
    }
}

#[cfg(target_os = "macos")]
impl Window {
    fn level(&self) -> MutexGuard<'_, winit::window::WindowLevel> {
        self.level.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps the window above or below the others.
    fn set_window_level(&self, level: winit::window::WindowLevel) {
        *self.level() = level;
        self.inner.set_window_level(level);
    }

    /// Puts a popup on the level of `root`, the window it belongs to. The system leaves
    /// one on a lower level behind that window.
    fn share_level(&self, root: &Window) {
        let level = *root.level();
        let before = *self.level();
        if before != level {
            self.set_window_level(level);
        }
    }

    /// Returns whether the window is maximized, without a change to it.
    ///
    /// For a window without a frame or of a fixed size, the windowing library puts another
    /// style on it for the moment of the question. That reports a new size, whose handler
    /// asks again. Such a window is maximized while it fills the room that the menu bar
    /// and the Dock leave on a monitor.
    fn is_maximized(&self) -> bool {
        if self.is_decorated() && self.is_resizable() {
            return self.inner.is_maximized();
        }
        let (Some(main_thread), Ok(corner)) =
            (objc2::MainThreadMarker::new(), self.outer_position())
        else {
            return false;
        };
        let scale = self.scale_factor();
        let corner = corner.to_logical::<f64>(scale);
        let size = self.outer_size().to_logical::<f64>(scale);
        let screens = objc2_app_kit::NSScreen::screens(main_thread);
        // The system counts upwards from the bottom of the first screen.
        let Some(top) = screens.iter().next().map(|first| first.frame().size.height) else {
            return false;
        };
        screens.iter().any(|screen| {
            let room = screen.visibleFrame();
            let sides = [
                (corner.x, room.origin.x),
                (corner.y, top - room.origin.y - room.size.height),
                (size.width, room.size.width),
                (size.height, room.size.height),
            ];
            sides.iter().all(|(is, full)| (is - full).abs() <= 1.0)
        })
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.inner.rwh_06_window_handle().window_handle()
    }
}

impl HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.inner.rwh_06_display_handle().display_handle()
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
