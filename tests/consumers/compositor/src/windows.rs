//! The windows with their title bars: their order, their size and their menu.

use std::cell::Cell;
use std::rc::Rc;

use smithay::desktop::space::SpaceElement;
use smithay::desktop::utils::under_from_surface_tree;
use smithay::desktop::{PopupKind, Window, WindowSurfaceType};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_surface::XdgSurface;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Serial, Size};
use smithay::wayland::compositor::{SubsurfaceCachedState, get_parent, with_states};
use smithay::wayland::shell::xdg::{
    SurfaceCachedState, ToplevelSurface, XdgToplevelSurfaceData, XdgToplevelSurfaceRoleAttributes,
};
use smudge::commands::{SurfaceId, WindowState};
use smudge::core::geometry::{Point as AppPoint, Rect};
use smudge::core::window::PopupPlace;

use crate::Compositor;
use crate::pointer::Hold;
use crate::protocols::configure;
use crate::title_bars::{Drawn, HEIGHT};

/// How far around a window its edges reach, in logical pixels.
const EDGE: f64 = 5.0;

/// How far a corner reaches along the edges beside it.
const CORNER: f64 = 16.0;

/// How much of the length of a title bar stays in reach when the output or the
/// bars on it change.
const REACHABLE: i32 = 120;

/// The smallest window that an edge can make, unless the client wants less.
const SMALLEST: (i32, i32) = (140, 20);

/// The directions an edge or corner pulls a window in: -1 for the left and the
/// top, 1 for the right and the bottom, and 0 for a direction that stays.
pub type Pull = (i32, i32);

/// The window of a client below its title bar.
pub struct Framed {
    /// The surfaces of the client.
    pub window: Window,
    /// The main surface with what the client and the compositor agree on.
    pub toplevel: ToplevelSurface,
    /// The object that hears of the errors of the client's main surface.
    pub role: XdgSurface,
    /// The title bar, whose surface names the window everywhere.
    pub bar: Drawn,
    /// What the window is called, by its client or by the user.
    pub title: String,
    /// The first configuration since the window opened or hid. The client
    /// answers it, or a later one, before it shows pixels.
    pub configured_from: Option<Serial>,
    /// Whether the client has pixels for the window.
    pub is_mapped: bool,
    /// The top left corner of the title bar.
    pub location: Point<i32, Logical>,
    /// What the title bar knows of the window.
    pub state: WindowState,
    /// Where the window was and what size it had before it was maximized.
    floating: (Point<i32, Logical>, Size<i32, Logical>),
    /// The edge that resizes the window, until the client has drawn the last
    /// size or the window is maximized.
    pulled: Option<Pulled>,
}

/// An edge of a window that the pointer pulled.
#[derive(Clone, Copy)]
struct Pulled {
    pull: Pull,
    /// The bottom right corner of the window, which stays when the left or the
    /// top edge moves. A move of the window shifts it.
    corner: Point<i32, Logical>,
    /// The configuration that ended the resize once the pointer let go. The
    /// client may still draw older sizes until it has drawn this one.
    last: Option<Serial>,
}

/// The menu of a window, or the field for its name.
pub struct Menu {
    /// The surface that shows it.
    pub drawn: Drawn,
    /// What it belongs to on that title bar, or on the output without one.
    pub anchor: PopupPlace,
    /// Its top left corner on the output, in logical pixels.
    pub place: Point<i32, Logical>,
    /// The title bar of the window. The launcher has none.
    pub owner: Option<SurfaceId>,
    /// The name that the field chose for the window.
    pub name: Rc<Cell<Option<String>>>,
}

impl Menu {
    /// A menu that opens at a place on a title bar.
    fn of(bar: SurfaceId, at: (i32, i32), drawn: Drawn, name: Rc<Cell<Option<String>>>) -> Menu {
        let (x, y) = (at.0 as f32, at.1 as f32);
        Menu {
            drawn,
            anchor: PopupPlace::new(Rect::new(x, y, x, y)).grab(true),
            place: Point::default(),
            owner: Some(bar),
            name,
        }
    }
}

impl Compositor {
    /// Gives a window a name, which its title bar and the panel show.
    pub fn name_window(&mut self, bar: SurfaceId, title: String) {
        self.screen.changed = true;
        self.bars.app.set_title(bar, title.clone());
        if let Some(framed) = self.window_mut(bar) {
            framed.title = title;
        }
    }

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
        self.give_keys();
        let active = self.active().map(|framed| framed.bar.id());
        for framed in self.windows.iter().filter(|framed| framed.is_mapped) {
            let is_active = Some(framed.bar.id()) == active;
            if framed.window.set_activated(is_active) {
                framed.toplevel.send_pending_configure();
            }
        }
    }

    /// Ends what the pointer and the menu do with a window that goes away. The
    /// buttons that are down stay with it, so no other window hears of them.
    pub fn let_go(&mut self, bar: SurfaceId) {
        if self
            .menu
            .as_ref()
            .is_some_and(|menu| menu.owner == Some(bar))
        {
            self.close_menu();
        }
        if let Some(framed) = self.window(bar) {
            framed.dismiss_popups();
        }
        if self.hold.as_ref().is_some_and(|hold| hold.grabs(bar)) {
            self.hold = Some(Hold::Nothing);
        }
    }

    /// Takes a window off the output after its client took its pixels away. It
    /// starts over with the next commit.
    pub fn hide(&mut self, bar: SurfaceId) {
        let mut windows = self.windows.iter_mut();
        if let Some(framed) = windows.find(|framed| framed.bar.id() == bar) {
            self.bars.resize(&mut framed.bar, (0, 0), 1.0);
            self.bars.app.set_title(bar, "");
            framed.title.clear();
            framed.window.output_leave(&self.output);
            framed.unmap();
        }
    }

    /// Follows what a client drew: the bar gets its width and its state, and a
    /// menu closes that offers what the window had before.
    pub fn follow_client(&mut self, bar: SurfaceId) {
        let scale = self.output.current_scale().fractional_scale();
        let area = self.work_area();
        let mut windows = self.windows.iter_mut();
        let Some(framed) = windows.find(|framed| framed.bar.id() == bar) else {
            return;
        };
        let width = framed.window.geometry().size.w;
        self.bars.resize(&mut framed.bar, (width, HEIGHT), scale);
        let before = (framed.state.maximized, framed.state.resizable);
        framed.follow_client(area);
        let is_same = before == (framed.state.maximized, framed.state.resizable);
        self.report(bar);
        if !is_same
            && self
                .menu
                .as_ref()
                .is_some_and(|menu| menu.owner == Some(bar))
        {
            self.close_menu();
        }
    }

    /// Tells a title bar the state and the place of its window. The place
    /// tells two clicks on one spot of the bar from a double click.
    pub fn report(&mut self, bar: SurfaceId) {
        if let Some(framed) = self.window(bar) {
            let place = AppPoint {
                x: framed.location.x as f32,
                y: framed.location.y as f32,
            };
            let state = framed.state.with_position(Some(place));
            self.bars.app.set_window_state(bar, state);
        }
    }

    /// Asks a client to fill the output, or to take its old size again. The
    /// pointer lets go of the window, because its place is not free any more.
    /// A client that asks for what it has already only gets its answer.
    pub fn maximize(&mut self, bar: SurfaceId, maximized: bool) {
        if let Some(framed) = self.window(bar)
            && framed.is_maximizing() == maximized
        {
            configure(&framed.toplevel);
            return;
        }
        if self.hold.as_ref().is_some_and(|hold| hold.grabs(bar)) {
            self.hold = Some(Hold::Nothing);
        }
        let whole = self.work_area().size;
        if let Some(framed) = self.window_mut(bar) {
            framed.set_maximized(maximized, whole);
        }
    }

    /// Moves a window as little as its title bar needs to be in reach.
    pub fn keep_in_reach(&mut self, bar: SurfaceId) {
        let area = self.work_area();
        if let Some(framed) = self.window_mut(bar) {
            framed.keep_in_reach(area);
            self.report(bar);
        }
    }

    /// Fits the title bars and the windows to the output, after that or the
    /// space on it got another size or scale.
    pub fn refit_windows(&mut self) {
        let whole = self.work_area().size;
        let mapped = self.windows.iter().filter(|framed| framed.is_mapped);
        for bar in mapped.map(|framed| framed.bar.id()).collect::<Vec<_>>() {
            self.follow_client(bar);
            self.keep_in_reach(bar);
        }
        for framed in &mut self.windows {
            if framed.is_maximizing() {
                framed.set_maximized(true, whole);
            }
        }
    }

    /// Opens the menu of a window at a place on its title bar.
    pub fn open_menu(&mut self, bar: SurfaceId, at: (i32, i32)) {
        self.close_menu();
        let Some(framed) = self.window(bar) else {
            return;
        };
        let size = framed.can_toggle().then_some(framed.state.maximized);
        let window = framed.toplevel.clone();
        let menu = self.bars.open_menu(window, size);
        self.show_menu(Menu::of(bar, at, menu, Rc::default()));
    }

    /// Opens the field for another name of a window below its title bar.
    pub fn open_rename(&mut self, bar: SurfaceId) {
        self.close_menu();
        let Some(framed) = self.window(bar) else {
            return;
        };
        let (field, name) = self.bars.open_field(framed.title.clone());
        self.show_menu(Menu::of(bar, (0, HEIGHT), field, name));
    }

    /// Shows a menu, which has the keyboard until it closes.
    pub fn show_menu(&mut self, menu: Menu) {
        self.menu = Some(menu);
        self.fit_menu();
        self.give_keys();
    }

    /// Gives the window menu the size of its items and a place on the output.
    pub fn fit_menu(&mut self) {
        let whole = self.output_size();
        let scale = self.output.current_scale().fractional_scale();
        let Some(menu) = &mut self.menu else {
            return;
        };
        let mut windows = self.windows.iter();
        let owner = windows.find(|framed| Some(framed.bar.id()) == menu.owner);
        let corner = owner.map_or_else(Point::default, |framed| framed.location);
        let start = Point::default() - corner;
        let end = start + whole;
        let room = Rect::new(start.x as f32, start.y as f32, end.x as f32, end.y as f32);
        let area = self.bars.fit(&mut menu.drawn, menu.anchor, room, scale);
        menu.place = corner + Point::from((area.x0 as i32, area.y0 as i32));
        self.screen.changed = true;
    }

    /// Closes the window menu, if one shows.
    pub fn close_menu(&mut self) {
        if let Some(menu) = self.menu.take() {
            self.bars.app.close_surface(menu.drawn.id());
            self.screen.changed = true;
            self.give_keys();
        }
    }
}

impl Framed {
    /// Creates a window that shows at `location` once its client has pixels.
    pub fn new(
        toplevel: ToplevelSurface,
        role: XdgSurface,
        bar: Drawn,
        location: Point<i32, Logical>,
    ) -> Framed {
        Framed {
            window: Window::new_wayland_window(toplevel.clone()),
            toplevel,
            role,
            bar,
            title: String::new(),
            configured_from: None,
            is_mapped: false,
            location,
            state: WindowState::default(),
            floating: Default::default(),
            pulled: None,
        }
    }

    /// Whether the title bar and the menu may change between the whole output
    /// and the old size.
    pub fn can_toggle(&self) -> bool {
        self.state.resizable || self.state.maximized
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

    /// Finds the surface of the window at a place and where that surface is.
    pub fn surface_under(
        &self,
        location: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        surface_in(self.toplevel.wl_surface(), self.origin(), location)
    }

    /// Finds the surface of a popup at a place and where that surface is.
    pub fn popup_under(
        &self,
        location: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let mut popups = self.popups().into_iter();
        popups.find_map(|(popup, origin)| surface_in(popup.wl_surface(), origin, location))
    }

    /// Finds the edge or corner around the window at a place outside of it. A
    /// window that fills the output, or was asked to, has none.
    pub fn edge_at(&self, place: Point<f64, Logical>) -> Option<Pull> {
        if !self.state.resizable || self.state.maximized || self.is_maximizing() {
            return None;
        }
        let size = self.window.geometry().size;
        let (left, top) = self.location.to_f64().into();
        let right = left + f64::from(size.w);
        let bottom = top + f64::from(HEIGHT + size.h);
        let side = |at: f64, start: f64, end: f64, reach: f64| {
            i32::from(at >= end - reach) - i32::from(at < start + reach)
        };
        let outside = (
            side(place.x, left, right, 0.0) != 0,
            side(place.y, top, bottom, 0.0) != 0,
        );
        let near = side(place.x, left, right, -EDGE) == 0 && side(place.y, top, bottom, -EDGE) == 0;
        let reach = |beside: bool| if beside { CORNER } else { 0.0 };
        (near && (outside.0 || outside.1)).then(|| {
            (
                side(place.x, left, right, reach(outside.1)),
                side(place.y, top, bottom, reach(outside.0)),
            )
        })
    }

    /// Whether the window is maximized, or was asked to be.
    pub fn is_maximizing(&self) -> bool {
        self.toplevel
            .with_pending_state(|state| state.states.contains(State::Maximized))
    }

    /// Lets the pointer pull an edge, and returns the size the window has.
    pub fn start_resize(&mut self, pull: Pull) -> Size<i32, Logical> {
        let size = self.window.geometry().size;
        self.pulled = Some(Pulled {
            pull,
            corner: self.location + Point::from((size.w, HEIGHT + size.h)),
            last: None,
        });
        size
    }

    /// Asks the client for a size after its edge moved, within the limits that
    /// it set. The side that is not pulled stays as it is.
    pub fn resize(&self, pull: Pull, from: Size<i32, Logical>, moved: Point<i32, Logical>) {
        let (smallest, largest) = self.size_limits();
        let side = |pull: i32, from: i32, moved: i32, ours: i32, smallest: i32, largest: i32| {
            let largest = if largest > 0 { largest } else { i32::MAX };
            match pull {
                0 => from,
                _ => (from + pull * moved).max(smallest.max(ours)).min(largest),
            }
        };
        let size = (
            side(pull.0, from.w, moved.x, SMALLEST.0, smallest.w, largest.w),
            side(pull.1, from.h, moved.y, SMALLEST.1, smallest.h, largest.h),
        );
        self.toplevel.with_pending_state(|state| {
            state.states.set(State::Resizing);
            state.size = Some(size.into());
        });
        self.toplevel.send_pending_configure();
    }

    /// Ends a resize. The opposite edge stays where it is until the client has
    /// drawn the last size.
    pub fn end_resize(&mut self) {
        self.toplevel.with_pending_state(|state| {
            state.states.unset(State::Resizing);
        });
        let last = self.toplevel.send_pending_configure();
        self.pulled = self.pulled.filter(|_| last.is_some());
        if let Some(pulled) = &mut self.pulled {
            pulled.last = last;
        }
    }

    /// Moves the window, also while its client still draws the last size of a
    /// resize.
    pub fn move_by(&mut self, moved: Point<i32, Logical>) {
        self.location += moved;
        if let Some(pulled) = &mut self.pulled {
            pulled.corner += moved;
        }
    }

    fn keep_in_reach(&mut self, area: Rectangle<i32, Logical>) {
        if self.state.maximized {
            return;
        }
        let width = self.window.geometry().size.w;
        let length = REACHABLE.min(width).min(area.size.w);
        let end = area.loc + area.size.to_point();
        let x = self.location.x.min(end.x - length);
        let y = self.location.y.min(end.y - HEIGHT);
        let place = (x.max(area.loc.x + length - width), y.max(area.loc.y));
        self.move_by(Point::from(place) - self.location);
    }

    /// Asks the client to fill an area below its title bar, or to take its old
    /// size again.
    fn set_maximized(&mut self, maximized: bool, whole: Size<i32, Logical>) {
        self.pulled = None;
        if maximized && !self.state.maximized {
            self.floating = (self.location, self.window.geometry().size);
        }
        self.toplevel.with_pending_state(|state| {
            state.states.unset(State::Resizing);
            if maximized {
                state.states.set(State::Maximized);
                state.size = Some((whole.w.max(1), (whole.h - HEIGHT).max(1)).into());
            } else {
                state.states.unset(State::Maximized);
                state.size = Some(self.floating.1);
            }
        });
        configure(&self.toplevel);
    }

    /// Takes over what the client drew itself for: its size, its limits and
    /// whether it is maximized. A maximized window starts at the corner of the
    /// work area.
    fn follow_client(&mut self, area: Rectangle<i32, Logical>) {
        let (states, drawn) = self.with_attributes(|attributes| {
            let states = attributes.current.states.clone();
            (states, attributes.current_serial)
        });
        let (smallest, largest) = self.size_limits();
        let is_fixed = smallest == largest && !smallest.is_empty();
        let was_maximized = self.state.maximized;
        self.state = WindowState::default()
            .with_maximized(states.contains(State::Maximized))
            .with_resizable(!is_fixed);
        if self.state.maximized {
            self.location = area.loc;
        } else if was_maximized {
            self.location = self.floating.0;
            self.keep_in_reach(area);
        }
        if let Some(Pulled { pull, corner, last }) = self.pulled {
            let size = self.window.geometry().size;
            if pull.0 < 0 {
                self.location.x = corner.x - size.w;
            }
            if pull.1 < 0 {
                self.location.y = corner.y - size.h - HEIGHT;
            }
            let has_ended = |last| drawn.is_some_and(|drawn| drawn.is_no_older_than(&last));
            if last.is_some_and(has_ended) {
                self.pulled = None;
            }
        }
    }

    /// Finds where a surface of the client is now, also while the pointer is
    /// elsewhere.
    pub fn place_of(&self, surface: &WlSurface) -> Option<Point<f64, Logical>> {
        let (surface, place) = place_in_tree(surface);
        let is_popup = |(popup, _): &(PopupKind, _)| *popup.wl_surface() == surface;
        let origin = match surface == *self.toplevel.wl_surface() {
            true => self.origin(),
            false => self.popups().into_iter().find(is_popup)?.1,
        };
        Some((origin + place).to_f64())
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
        self.pulled = None;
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

    /// Returns the smallest and the largest size a client allows its window,
    /// with 0 for a side without a limit.
    fn size_limits(&self) -> (Size<i32, Logical>, Size<i32, Logical>) {
        with_states(self.toplevel.wl_surface(), |states| {
            let mut cached = states.cached_state.get::<SurfaceCachedState>();
            let limits = cached.current();
            (limits.min_size, limits.max_size)
        })
    }
}

/// Finds the surface that a subsurface belongs to in the end, and where it is
/// on that one.
pub fn place_in_tree(surface: &WlSurface) -> (WlSurface, Point<i32, Logical>) {
    let mut place = Point::default();
    let mut surface = surface.clone();
    while let Some(parent) = get_parent(&surface) {
        place += with_states(&surface, |states| {
            let mut cached = states.cached_state.get::<SubsurfaceCachedState>();
            cached.current().location
        });
        surface = parent;
    }
    (surface, place)
}

/// Finds the surface at a place among one that starts at `origin` and its
/// subsurfaces, and where it starts.
pub fn surface_in(
    surface: &WlSurface,
    origin: Point<i32, Logical>,
    location: Point<f64, Logical>,
) -> Option<(WlSurface, Point<f64, Logical>)> {
    let kind = WindowSurfaceType::TOPLEVEL | WindowSurfaceType::SUBSURFACE;
    let (surface, origin) = under_from_surface_tree(surface, location, origin, kind)?;
    Some((surface, origin.to_f64()))
}
