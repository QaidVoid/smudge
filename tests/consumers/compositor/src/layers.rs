//! The surfaces that other programs put beside, above or below the windows:
//! bars, launchers, notifications and wallpapers.

use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::delegate_layer_shell;
use smithay::desktop::utils::with_surfaces_surface_tree;
use smithay::reexports::wayland_protocols_wlr::layer_shell::v1::server::zwlr_layer_surface_v1;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use smithay::utils::{Logical, Point, Rectangle, Serial, Size};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::wlr_layer::{
    Anchor, ExclusiveZone, KeyboardInteractivity, Layer, LayerSurface, LayerSurfaceCachedState,
    LayerSurfaceData, WlrLayerShellHandler, WlrLayerShellState,
};
use smithay::wayland::shell::xdg::PopupSurface;

use crate::Compositor;
use crate::popups::dismiss_popups;
use crate::windows::{place_in_tree, surface_in};

/// The layers above the windows, from the top down.
pub const ABOVE: [Layer; 2] = [Layer::Overlay, Layer::Top];

/// The layers below the windows, from the top down.
pub const BELOW: [Layer; 2] = [Layer::Bottom, Layer::Background];

/// The layer surfaces and the space they leave.
pub struct Layers {
    state: WlrLayerShellState,
    /// In the order they opened, which is their order within a layer.
    all: Vec<Placed>,
    /// Whether the round has to find their places again.
    changed: bool,
    /// The one that was pressed last, if nothing else was since.
    pressed: Option<WlSurface>,
    /// What the bars leave of the output.
    pub free: Rectangle<i32, Logical>,
}

/// A layer surface and where it is.
pub struct Placed {
    surface: LayerSurface,
    /// The layer it opened on, which it returns to when it hides.
    opened_on: Layer,
    /// What the client asked for with its last commit.
    wish: LayerSurfaceCachedState,
    /// The first configuration since it opened or hid. The client answers it,
    /// or a later one, before it shows pixels.
    configured_from: Option<Serial>,
    /// Whether the client waits for that one.
    asks: bool,
    /// The size of its pixels, while it shows.
    shown: Option<Size<i32, Logical>>,
    place: Point<i32, Logical>,
}

impl Layers {
    /// Offers layer surfaces to the clients of a display.
    pub fn new(display: &DisplayHandle) -> Layers {
        Layers {
            state: WlrLayerShellState::new::<Compositor>(display),
            all: Vec::new(),
            changed: false,
            pressed: None,
            free: Rectangle::default(),
        }
    }

    /// The surfaces that show on some layers, from the top down, and where
    /// each starts.
    pub fn on(
        &self,
        layers: [Layer; 2],
    ) -> impl Iterator<Item = (&WlSurface, Point<i32, Logical>)> {
        let shown = move |layer| self.all.iter().rev().filter(move |one| one.is_on(layer));
        let found = layers.into_iter().flat_map(shown);
        found.map(|one| (one.surface.wl_surface(), one.place))
    }

    /// Where a layer surface is, while it shows.
    pub fn place(&self, surface: &WlSurface) -> Option<Point<i32, Logical>> {
        let mut all = self.on(ABOVE).chain(self.on(BELOW));
        let (_, place) = all.find(|(shown, _)| *shown == surface)?;
        Some(place)
    }
}

impl Placed {
    /// Reads what the client asks for now, and returns whether that is new.
    fn follow_client(&mut self) -> bool {
        let wish = with_states(self.surface.wl_surface(), |states| {
            let mut cached = states.cached_state.get::<LayerSurfaceCachedState>();
            *cached.current()
        });
        let parts = |wish: &LayerSurfaceCachedState| {
            let margin = wish.margin;
            let margins = [margin.top, margin.right, margin.bottom, margin.left];
            let place = (wish.layer, wish.anchor, wish.size, wish.exclusive_zone);
            (place, margins, wish.keyboard_interactivity)
        };
        let before = std::mem::replace(&mut self.wish, wish);
        parts(&before) != parts(&wish)
    }

    fn is_on(&self, layer: Layer) -> bool {
        self.shown.is_some() && self.wish.layer == layer
    }

    /// Whether the client answered a configuration since the surface opened or
    /// hid, so its pixels may show.
    fn is_configured(&self) -> bool {
        let answered = with_states(self.surface.wl_surface(), |states| {
            let data = states.data_map.get::<LayerSurfaceData>();
            let data = data.expect("a layer surface has attributes");
            let attributes = data.lock().expect("no reader panicked");
            attributes.configure_serial
        });
        answered.is_some() && self.configured_from.is_some() && answered >= self.configured_from
    }

    /// Forgets what the client asked for, as if the surface had just opened.
    fn start_over(&mut self) {
        self.configured_from = None;
        let wish = LayerSurfaceCachedState {
            layer: self.opened_on,
            ..Default::default()
        };
        with_states(self.surface.wl_surface(), |states| {
            let mut cached = states.cached_state.get::<LayerSurfaceCachedState>();
            *cached.pending() = wish;
            *cached.current() = wish;
        });
        self.wish = wish;
    }

    /// Tells the client which size fits, at first and whenever that changes.
    fn configure(&mut self, size: Size<i32, Logical>) {
        self.surface
            .with_pending_state(|state| state.size = Some(size));
        if std::mem::take(&mut self.asks) {
            self.configured_from = Some(self.surface.send_configure());
        } else if self.configured_from.is_some() {
            self.surface.send_pending_configure();
        }
    }
}

impl WlrLayerShellHandler for Compositor {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layers.state
    }

    /// Every surface goes on the one output there is.
    fn new_layer_surface(
        &mut self,
        surface: LayerSurface,
        _: Option<WlOutput>,
        layer: Layer,
        _: String,
    ) {
        self.layers.all.push(Placed {
            surface,
            opened_on: layer,
            wish: Default::default(),
            configured_from: None,
            asks: false,
            shown: None,
            place: Point::default(),
        });
    }

    /// A popup of a layer surface has no parent until now.
    fn new_popup(&mut self, _: LayerSurface, popup: PopupSurface) {
        self.popups.commit(popup.wl_surface());
    }

    fn layer_destroyed(&mut self, surface: LayerSurface) {
        self.forget_layer(surface.wl_surface());
    }
}

delegate_layer_shell!(Compositor);

impl Compositor {
    /// Whether a surface is a layer surface.
    pub fn is_layer(&self, surface: &WlSurface) -> bool {
        let mut all = self.layers.all.iter();
        all.any(|one| one.surface.wl_surface() == surface)
    }

    /// Forgets a layer surface whose client destroyed it.
    pub fn forget_layer(&mut self, surface: &WlSurface) {
        if self.is_layer(surface) {
            self.layer_hidden(surface);
            let all = &mut self.layers.all;
            all.retain(|one| one.surface.wl_surface() != surface);
        }
    }

    /// Takes a layer surface off the output. The keyboard goes back to the
    /// windows, and stays there when the surface shows again.
    fn layer_hidden(&mut self, surface: &WlSurface) {
        dismiss_popups(surface);
        with_surfaces_surface_tree(surface, |surface, _| self.output.leave(surface));
        self.layers.pressed.take_if(|pressed| pressed == surface);
        self.layers.changed = true;
    }

    /// Asks the clients to close the popups of all layer surfaces.
    pub fn dismiss_layer_popups(&self) {
        let shown = self.layers.on(ABOVE).chain(self.layers.on(BELOW));
        shown.for_each(|(surface, _)| dismiss_popups(surface));
    }

    /// Takes over what a client committed to a layer surface. The first commit
    /// has no pixels and asks for the size. A commit without pixels later hides
    /// the surface, which then starts over.
    pub fn layer_committed(&mut self, surface: &WlSurface, is_of_layer: bool) {
        self.screen.changed = true;
        let mut all = self.layers.all.iter_mut();
        let Some(layer) = all.find(|one| one.surface.wl_surface() == surface) else {
            return;
        };
        let size = with_renderer_surface_state(surface, |state| state.surface_size()).flatten();
        if size.is_some() && !layer.is_configured() {
            let error = zwlr_layer_surface_v1::Error::InvalidSurfaceState;
            let role = layer.surface.shell_surface();
            role.post_error(error, "the pixels came too early");
            return;
        }
        let before = std::mem::replace(&mut layer.shown, size);
        let is_new = size.is_none() && before.is_none() && layer.configured_from.is_none();
        layer.asks |= is_of_layer && is_new;
        self.layers.changed |= layer.follow_client() || layer.asks || size != before;
        if size.is_some() {
            with_surfaces_surface_tree(surface, |surface, _| self.output.enter(surface));
        } else if before.is_some() {
            layer.start_over();
            self.layer_hidden(surface);
        }
    }

    /// Finds the places of the layer surfaces if one of them changed. The panel
    /// and the windows follow the space that is left. This happens once in a
    /// round, however often the clients commit.
    pub fn fit_layers(&mut self) {
        if !std::mem::take(&mut self.layers.changed) {
            return;
        }
        let before = self.layers.free;
        self.arrange_layers();
        if self.layers.free != before {
            self.fit_panel();
            self.refit_windows();
        }
        self.give_keys();
    }

    /// Finds the place and the size of each layer surface. Those that reserve
    /// space come first, so the others keep out of it.
    pub fn arrange_layers(&mut self) {
        let whole = Rectangle::from_size(self.output_size());
        let mut free = whole;
        for reserves in [true, false] {
            for layer in &mut self.layers.all {
                let wish = layer.wish;
                let reserved = reserved_by(&wish);
                if reserved.is_some() != reserves {
                    continue;
                }
                let room = match wish.exclusive_zone {
                    ExclusiveZone::DontCare => whole,
                    _ => free,
                };
                let room = within_margins(&wish, room);
                let size = size_in(&wish, room);
                layer.place = place_in(&wish, room, layer.shown.unwrap_or(size));
                layer.configure(size);
                if let Some((edge, depth)) = reserved.filter(|_| layer.shown.is_some()) {
                    free = without(free, edge, depth);
                }
            }
        }
        self.layers.free = free;
        self.screen.changed = true;
    }

    /// Lets a press choose the surface that gets the keys, if it wants them on
    /// demand. A press on anything else gives them back to the active window.
    pub fn press_layer(&mut self, surface: Option<&WlSurface>) {
        let pressed = surface.map(|surface| self.root_of(surface));
        if self.layers.pressed != pressed {
            self.layers.pressed = pressed;
            self.give_keys();
        }
    }

    /// The layer surface that has the keyboard before the windows: one above
    /// them that wants it alone, or the pressed one.
    pub fn layer_with_keys(&self) -> Option<WlSurface> {
        let mut above = ABOVE.into_iter().flat_map(|layer| {
            let all = self.layers.all.iter().rev();
            all.filter(move |one| one.is_on(layer))
        });
        let wants_alone =
            |one: &&Placed| one.wish.keyboard_interactivity == KeyboardInteractivity::Exclusive;
        let pressed = self.layers.all.iter().find(|one| {
            Some(one.surface.wl_surface()) == self.layers.pressed.as_ref()
                && one.wish.keyboard_interactivity != KeyboardInteractivity::None
        });
        let found = above.find(wants_alone).or(pressed);
        found.map(|one| one.surface.wl_surface().clone())
    }

    /// Finds the surface of a client at a place of some layers.
    pub fn layer_under(
        &self,
        layers: [Layer; 2],
        location: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let mut shown = self.layers.on(layers);
        shown.find_map(|(surface, origin)| surface_in(surface, origin, location))
    }

    /// Finds where a surface of a client is now, also while the pointer is
    /// elsewhere.
    pub fn place_of(&self, surface: &WlSurface) -> Option<Point<f64, Logical>> {
        let mut windows = self.windows.iter();
        windows
            .find_map(|framed| framed.place_of(surface))
            .or_else(|| {
                let (root, place) = place_in_tree(surface);
                let mut popups = self.layers.popups().into_iter();
                let popup = popups.find(|(popup, _)| *popup.wl_surface() == root);
                let mut all = self.layers.all.iter();
                let layer = all.find(|one| *one.surface.wl_surface() == root);
                let origin = layer.map(|layer| layer.place);
                Some((origin.or(popup.map(|popup| popup.1))? + place).to_f64())
            })
    }
}

/// Takes the margins off the room of a layer surface, at the edges that it is
/// anchored to.
fn within_margins(
    wish: &LayerSurfaceCachedState,
    room: Rectangle<i32, Logical>,
) -> Rectangle<i32, Logical> {
    let margin = |edge: Anchor, margin: i32, length: i32| match wish.anchor.contains(edge) {
        true => margin.clamp(-length, length),
        false => 0,
    };
    let (w, h) = (room.size.w, room.size.h);
    let left = margin(Anchor::LEFT, wish.margin.left, w);
    let right = margin(Anchor::RIGHT, wish.margin.right, w);
    let top = margin(Anchor::TOP, wish.margin.top, h);
    let bottom = margin(Anchor::BOTTOM, wish.margin.bottom, h);
    let size = ((w - left - right).max(1), (h - top - bottom).max(1));
    Rectangle::new(room.loc + Point::from((left, top)), size.into())
}

/// The size to ask a client for. A side without a wish of its own is as long as
/// the room.
fn size_in(wish: &LayerSurfaceCachedState, room: Rectangle<i32, Logical>) -> Size<i32, Logical> {
    let side = |wanted: i32, room: i32| if wanted > 0 { wanted.min(room) } else { room };
    let w = side(wish.size.w, room.size.w);
    (w, side(wish.size.h, room.size.h)).into()
}

/// Finds where pixels of a size start in the room. They are at the edge that
/// they are anchored to, and in the middle between two or none.
fn place_in(
    wish: &LayerSurfaceCachedState,
    room: Rectangle<i32, Logical>,
    size: Size<i32, Logical>,
) -> Point<i32, Logical> {
    let along = |start: Anchor, end: Anchor, rest: i32| match (
        wish.anchor.contains(start),
        wish.anchor.contains(end),
    ) {
        (true, false) => 0,
        (false, true) => rest,
        _ => rest / 2,
    };
    let x = along(Anchor::LEFT, Anchor::RIGHT, room.size.w - size.w);
    let y = along(Anchor::TOP, Anchor::BOTTOM, room.size.h - size.h);
    room.loc + Point::from((x, y))
}

/// Finds the edge where a surface reserves space, and how much with the margin
/// there. One in a corner or between two edges reserves nothing.
fn reserved_by(wish: &LayerSurfaceCachedState) -> Option<(Anchor, i32)> {
    let ExclusiveZone::Exclusive(zone) = wish.exclusive_zone else {
        return None;
    };
    let (across, down) = (Anchor::LEFT | Anchor::RIGHT, Anchor::TOP | Anchor::BOTTOM);
    let edges = [
        (Anchor::TOP, across, wish.margin.top),
        (Anchor::BOTTOM, across, wish.margin.bottom),
        (Anchor::LEFT, down, wish.margin.left),
        (Anchor::RIGHT, down, wish.margin.right),
    ];
    let mut edges = edges.into_iter();
    let (edge, _, margin) =
        edges.find(|(edge, beside, _)| wish.anchor == *edge || wish.anchor == *edge | *beside)?;
    let zone = i32::try_from(zone).unwrap_or(i32::MAX);
    Some((edge, zone.saturating_add(margin)))
}

/// Takes the reserved space at an edge off an area.
fn without(mut free: Rectangle<i32, Logical>, edge: Anchor, depth: i32) -> Rectangle<i32, Logical> {
    if edge == Anchor::TOP || edge == Anchor::BOTTOM {
        let depth = depth.clamp(0, free.size.h);
        free.size.h -= depth;
        if edge == Anchor::TOP {
            free.loc.y += depth;
        }
    } else {
        let depth = depth.clamp(0, free.size.w);
        free.size.w -= depth;
        if edge == Anchor::LEFT {
            free.loc.x += depth;
        }
    }
    free
}
