//! The windows with their title bars: their order and their place.

use smithay::desktop::space::SpaceElement;
use smithay::desktop::{Window, WindowSurfaceType};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_surface::XdgSurface;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Serial, Size};
use smithay::wayland::compositor::{SubsurfaceCachedState, get_parent, with_states};
use smithay::wayland::shell::xdg::{
    SurfaceCachedState, ToplevelSurface, XdgToplevelSurfaceData, XdgToplevelSurfaceRoleAttributes,
};
use smudge::commands::SurfaceId;

use crate::Compositor;
use crate::pointer::Hold;
use crate::title_bars::{HEIGHT, TitleBar};

/// The window of a client below its title bar.
pub struct Framed {
    /// The surfaces of the client.
    pub window: Window,
    /// The main surface with what the client and the compositor agree on.
    pub toplevel: ToplevelSurface,
    /// The object that hears of the errors of the client's main surface.
    pub role: XdgSurface,
    /// The title bar, whose surface names the window everywhere.
    pub bar: TitleBar,
    /// The first configuration since the window opened or hid. The client
    /// answers it, or a later one, before it shows pixels.
    pub configured_from: Option<Serial>,
    /// Whether the client has pixels for the window.
    pub is_mapped: bool,
    /// The top left corner of the title bar.
    pub location: Point<i32, Logical>,
}

impl Compositor {
    /// Finds the window with a title bar.
    pub fn window(&self, bar: SurfaceId) -> Option<&Framed> {
        self.windows.iter().find(|framed| framed.bar.id() == bar)
    }

    /// Finds the window with a title bar to change it.
    pub fn window_mut(&mut self, bar: SurfaceId) -> Option<&mut Framed> {
        let mut windows = self.windows.iter_mut();
        windows.find(|framed| framed.bar.id() == bar)
    }

    /// The topmost window that shows, which is the active one.
    pub fn active(&self) -> Option<&Framed> {
        self.windows.iter().rfind(|framed| framed.is_mapped)
    }

    /// The size of the output in logical pixels.
    pub fn output_size(&self) -> Size<i32, Logical> {
        let mode = self.output.current_mode().expect("the output has a mode");
        let scale = self.output.current_scale().fractional_scale();
        mode.size.to_f64().to_logical(scale).to_i32_floor()
    }

    /// Puts a window above the others and makes it the active one.
    pub fn raise(&mut self, bar: SurfaceId) {
        if let Some(index) = self.windows.iter().position(|one| one.bar.id() == bar) {
            let framed = self.windows.remove(index);
            self.windows.push(framed);
            self.activate_top();
        }
    }

    /// Gives the keyboard and the look of the active window to the topmost.
    pub fn activate_top(&mut self) {
        self.screen.changed = true;
        self.give_keys(None);
        let active = self.active().map(|framed| framed.bar.id());
        for framed in self.windows.iter().filter(|framed| framed.is_mapped) {
            let is_active = Some(framed.bar.id()) == active;
            framed.bar.set_active(is_active);
            if framed.window.set_activated(is_active) {
                framed.toplevel.send_pending_configure();
            }
        }
    }

    /// Ends what the pointer does with a window that goes away. The buttons
    /// that are down stay with it, so no other window hears of them.
    pub fn let_go(&mut self, bar: SurfaceId) {
        if matches!(self.hold, Some(Hold::Move(moving, _)) if moving == bar) {
            self.hold = Some(Hold::Nothing);
        }
    }

    /// Takes a window off the output after its client took its pixels away. It
    /// starts over with the next commit.
    pub fn hide(&mut self, bar: SurfaceId) {
        let mut windows = self.windows.iter_mut();
        if let Some(framed) = windows.find(|framed| framed.bar.id() == bar) {
            self.bars.resize(&mut framed.bar, 0, 1.0);
            framed.window.output_leave(&self.output);
            framed.unmap();
        }
    }

    /// Gives a title bar the width of what its client drew.
    pub fn fit_bar(&mut self, bar: SurfaceId) {
        let scale = self.output.current_scale().fractional_scale();
        let mut windows = self.windows.iter_mut();
        if let Some(framed) = windows.find(|framed| framed.bar.id() == bar) {
            let width = framed.window.geometry().size.w;
            self.bars.resize(&mut framed.bar, width, scale);
        }
    }
}

impl Framed {
    /// Creates a window that shows at `location` once its client has pixels.
    pub fn new(
        toplevel: ToplevelSurface,
        role: XdgSurface,
        bar: TitleBar,
        location: Point<i32, Logical>,
    ) -> Framed {
        Framed {
            window: Window::new_wayland_window(toplevel.clone()),
            toplevel,
            role,
            bar,
            configured_from: None,
            is_mapped: false,
            location,
        }
    }

    /// The area of the title bar.
    pub fn bar_area(&self) -> Rectangle<i32, Logical> {
        let width = self.window.geometry().size.w;
        Rectangle::new(self.location, (width, HEIGHT).into())
    }

    /// The area below the title bar.
    pub fn content_area(&self) -> Rectangle<i32, Logical> {
        let corner = self.location + Point::from((0, HEIGHT));
        Rectangle::new(corner, self.window.geometry().size)
    }

    /// Finds the surface of the client at a place and where that surface is.
    pub fn surface_under(
        &self,
        location: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let origin = self.origin();
        let local = location - origin.to_f64();
        let (surface, offset) = self.window.surface_under(local, WindowSurfaceType::ALL)?;
        Some((surface, (origin + offset).to_f64()))
    }

    /// Finds where a surface of the client is now, also while the pointer is
    /// elsewhere.
    pub fn place_of(&self, surface: &WlSurface) -> Option<Point<f64, Logical>> {
        let mut place = self.origin();
        let mut surface = surface.clone();
        while let Some(parent) = get_parent(&surface) {
            place += with_states(&surface, |states| {
                let mut cached = states.cached_state.get::<SubsurfaceCachedState>();
                cached.current().location
            });
            surface = parent;
        }
        (surface == *self.toplevel.wl_surface()).then(|| place.to_f64())
    }

    /// Where the main surface of the client starts, which may be outside of
    /// the area its window has.
    fn origin(&self) -> Point<i32, Logical> {
        self.content_area().loc - self.window.geometry().loc
    }

    /// Whether the client answered a configuration since the window opened or
    /// hid, so its pixels may show.
    pub fn is_configured(&self) -> bool {
        let answered = self.with_attributes(|attributes| attributes.configure_serial);
        answered.is_some() && self.configured_from.is_some() && answered >= self.configured_from
    }

    /// Forgets what the client and the compositor agreed on, and what the
    /// client said about its window.
    fn unmap(&mut self) {
        self.is_mapped = false;
        self.configured_from = None;
        self.toplevel.reset_initial_configure_sent();
        self.with_attributes(|attributes| {
            attributes.title = None;
            attributes.app_id = None;
        });
        with_states(self.toplevel.wl_surface(), |states| {
            let mut cached = states.cached_state.get::<SurfaceCachedState>();
            *cached.pending() = SurfaceCachedState::default();
            *cached.current() = SurfaceCachedState::default();
        });
        self.bar.set_title(String::new());
        self.toplevel.with_pending_state(|state| {
            state.states = Default::default();
            state.size = None;
        });
    }

    /// Reads what the client and the compositor agreed on.
    pub fn with_attributes<R>(
        &self,
        read: impl FnOnce(&mut XdgToplevelSurfaceRoleAttributes) -> R,
    ) -> R {
        with_states(self.toplevel.wl_surface(), |states| {
            let data = states.data_map.get::<XdgToplevelSurfaceData>();
            let data = data.expect("a toplevel has attributes");
            read(&mut data.lock().expect("no reader panicked"))
        })
    }
}
