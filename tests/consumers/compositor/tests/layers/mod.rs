//! The bars, launchers and wallpapers that other programs open as layer
//! surfaces.

use consumer_compositor::{LEFT_BUTTON, RIGHT_BUTTON};
use smithay::backend::input::ButtonState;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{self, ZwlrLayerShellV1};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1,
};

use crate::typing::Typist;
use crate::{
    BLUE, Client, Desk, ESCAPE, LETTER, MAXIMIZE, OUTPUT, Place, RED, Told, WINDOW, YELLOW, buffer,
    colors,
};

type Layer = zwlr_layer_shell_v1::Layer;

/// A layer surface of a client.
pub struct Layered {
    surface: WlSurface,
    layer: ZwlrLayerSurfaceV1,
    color: [u8; 4],
    /// The size that the compositor asked for last.
    wanted: (u32, u32),
}

/// What a client asks for its layer surface.
struct Wish {
    layer: Layer,
    size: (u32, u32),
    anchor: Anchor,
    zone: i32,
    /// The margins at the top, right, bottom and left.
    margin: (i32, i32, i32, i32),
    keys: KeyboardInteractivity,
    color: [u8; 4],
}

/// The height of the bars and of a title bar.
const BAR: i32 = 30;

/// A bar along a whole edge that reserves its space.
fn bar(edge: Anchor) -> Wish {
    Wish {
        layer: Layer::Top,
        size: (0, BAR as u32),
        anchor: edge | Anchor::Left | Anchor::Right,
        zone: BAR,
        margin: (0, 0, 0, 0),
        keys: KeyboardInteractivity::None,
        color: RED,
    }
}

/// A surface in the middle of the output that reserves nothing.
fn middle(layer: Layer, size: (u32, u32), keys: KeyboardInteractivity) -> Wish {
    Wish {
        layer,
        size,
        anchor: Anchor::empty(),
        zone: 0,
        margin: (0, 0, 0, 0),
        keys,
        color: YELLOW,
    }
}

impl Desk {
    /// Lets a client open a layer surface, and returns its place among those.
    fn open_layer(&mut self, client: usize, wish: &Wish) -> usize {
        self.clients[client].open_layer(wish);
        self.rest();
        self.clients[client].told.layers.len() - 1
    }

    /// Lets a client take the pixels of its first layer surface away.
    fn hide_layer(&mut self, client: usize) {
        let surface = &self.clients[client].told.layers[0].surface;
        surface.attach(None, 0, 0);
        surface.commit();
        self.rest();
    }

    /// Lets a client open a popup next to its first layer surface, which may
    /// take the pointer and the keyboard.
    fn open_layer_popup(
        &mut self,
        client: usize,
        at: (i32, i32),
        size: (i32, i32),
        takes_input: bool,
    ) {
        let client = &mut self.clients[client];
        let handle = client.queue.handle();
        let surface = client.compositor.create_surface(&handle, ());
        let role = client.shell.get_xdg_surface(&surface, &handle, ());
        let place = client.positioner(Place::below(at, size));
        let popup = role.get_popup(None, &place, &handle, ());
        client.told.layers[0].layer.get_popup(&popup);
        if takes_input {
            let serial = client.told.serials.last().expect("a press opens it");
            popup.grab(&client.seat, *serial);
        }
        surface.commit();
        client.told.popups.push(crate::Popup {
            surface,
            role,
            popup,
            area: (0, 0, 0, 0),
            color: BLUE,
            is_dismissed: false,
        });
        self.rest();
    }

    /// Adds a program that has layer surfaces and no window.
    fn add_shell(&mut self) -> usize {
        self.connect("");
        let index = self.clients.len() - 1;
        self.clients[index].told.waits = false;
        index
    }
}

impl Client {
    /// Answers the last configuration of its first layer surface.
    fn answer_layer(&self) {
        let layer = &self.told.layers[0];
        let serial = self.told.unanswered.expect("a configuration");
        layer.layer.ack_configure(serial);
        let size = (layer.wanted.0 as i32, layer.wanted.1 as i32);
        self.attach(&layer.surface, size);
    }

    fn assert_too_early(&self) {
        let code = zwlr_layer_surface_v1::Error::InvalidSurfaceState as u32;
        self.assert_error(&self.told.layers[0].layer, code);
    }

    fn open_layer(&mut self, wish: &Wish) {
        let handle = self.queue.handle();
        let surface = self.compositor.create_surface(&handle, ());
        let name = "test".to_owned();
        let layer =
            self.layer_shell
                .get_layer_surface(&surface, None, wish.layer, name, &handle, ());
        ask(&layer, wish);
        surface.commit();
        self.told.layers.push(Layered {
            surface,
            layer,
            color: wish.color,
            wanted: (0, 0),
        });
    }
}

fn ask(layer: &ZwlrLayerSurfaceV1, wish: &Wish) {
    let (top, right, bottom, left) = wish.margin;
    layer.set_size(wish.size.0, wish.size.1);
    layer.set_anchor(wish.anchor);
    layer.set_exclusive_zone(wish.zone);
    layer.set_margin(top, right, bottom, left);
    layer.set_keyboard_interactivity(wish.keys);
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for Told {
    fn event(
        told: &mut Told,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        (): &(),
        _: &Connection,
        handle: &QueueHandle<Told>,
    ) {
        let (_, shm) = told.surface.as_ref().expect("shared memory");
        let mut layers = told.layers.iter_mut();
        let one = layers.find(|one| one.layer == *layer).expect("a surface");
        if let zwlr_layer_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
        {
            one.wanted = (width, height);
            if told.waits {
                told.unanswered = Some(serial);
                return;
            }
            layer.ack_configure(serial);
            let size = (width as i32, height as i32);
            let pixels = buffer(shm, size, one.color, handle);
            one.surface.attach(Some(&pixels), 0, 0);
            one.surface.commit();
        }
    }
}

delegate_noop!(Told: ZwlrLayerShellV1);

#[test]
fn a_bar_of_a_program_reserves_its_space_until_it_goes() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.click(MAXIMIZE, LEFT_BUTTON);
    assert_eq!(desk.content(), (0, BAR, OUTPUT.0, OUTPUT.1));

    let shell = desk.add_shell();
    desk.open_layer(shell, &bar(Anchor::Top));
    let told = &desk.clients[shell].told;
    assert_eq!(told.layers[0].wanted, (OUTPUT.0 as u32, BAR as u32));
    assert_eq!(desk.shown(RED), (0, 0, OUTPUT.0, BAR));
    assert_eq!(desk.content(), (0, 2 * BAR, OUTPUT.0, OUTPUT.1));

    let layer = &desk.clients[shell].told.layers[0];
    layer.layer.set_size(0, 50);
    layer.layer.set_exclusive_zone(50);
    layer.surface.commit();
    desk.rest();
    assert_eq!(desk.shown(RED), (0, 0, OUTPUT.0, 50));
    assert_eq!(desk.content(), (0, 50 + BAR, OUTPUT.0, OUTPUT.1));

    desk.clients.pop();
    desk.rest();
    assert_eq!(desk.content(), (0, BAR, OUTPUT.0, OUTPUT.1));
}

#[test]
fn a_new_window_opens_beside_the_bars() {
    let mut desk = Desk::new(1.0);
    let shell = desk.add_shell();
    desk.open_layer(shell, &bar(Anchor::Top));
    desk.open("Term");
    assert_eq!(desk.content(), (60, 60 + 2 * BAR, 260, 160 + 2 * BAR));
}

#[test]
fn the_panel_of_the_compositor_makes_room_for_a_bar_below_it() {
    let mut desk = Desk::new(1.0);
    desk.compositor.open_panel(|| "12:34".to_owned());
    desk.open("Term");
    desk.click(MAXIMIZE, LEFT_BUTTON);
    let shell = desk.add_shell();
    desk.open_layer(shell, &bar(Anchor::Bottom));
    let bottom = OUTPUT.1 - BAR;
    assert_eq!(desk.shown(RED), (0, bottom, OUTPUT.0, OUTPUT.1));
    let panel = desk.area((0, bottom - 34), (OUTPUT.0, 34));
    assert!(colors(&panel) > 1, "the panel is right above it");
    assert_eq!(desk.content(), (0, BAR, OUTPUT.0, bottom - 34));
}

#[test]
fn each_layer_is_above_or_below_the_windows() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    let window = desk.content();
    let shell = desk.add_shell();
    let whole = (OUTPUT.0 as u32, OUTPUT.1 as u32);
    for layer in [Layer::Background, Layer::Bottom] {
        let mut wish = middle(layer, whole, KeyboardInteractivity::None);
        wish.color = BLUE;
        desk.open_layer(shell, &wish);
        assert_eq!(desk.shown(BLUE), (0, 0, OUTPUT.0, OUTPUT.1));
        assert_eq!(desk.content(), window, "the window is above it");
        desk.clients[shell].told.layers[0]
            .layer
            .set_layer(Layer::Top);
        desk.clients[shell].told.layers[0].surface.commit();
        desk.rest();
        assert_eq!(desk.content().2, 0, "it moved above the window");
        let gone = desk.clients[shell].told.layers.remove(0);
        gone.layer.destroy();
        gone.surface.destroy();
        desk.rest();
        assert_eq!(desk.content(), window);
    }
    let top = middle(Layer::Overlay, (60, 40), KeyboardInteractivity::None);
    desk.open_layer(shell, &top);
    let mut below = middle(Layer::Top, (80, 60), KeyboardInteractivity::None);
    below.color = RED;
    desk.open_layer(shell, &below);
    assert_eq!(desk.shown(YELLOW), (170, 130, 230, 170));
    assert_eq!(desk.shown(RED), (160, 120, 240, 180));
}

#[test]
fn a_layer_surface_hears_the_pointer_in_places_of_its_own() {
    let mut desk = Desk::new(1.0);
    let shell = desk.add_shell();
    desk.open_layer(shell, &bar(Anchor::Bottom));
    desk.click((50, OUTPUT.1 - 10), LEFT_BUTTON);
    let told = &desk.clients[shell].told;
    assert_eq!(told.buttons, [true, false]);
    assert_eq!(told.pointer, (50.0, f64::from(BAR - 10)));
    assert_eq!(told.pointed.as_ref(), Some(&told.layers[0].surface));

    desk.button(ButtonState::Pressed);
    desk.point(60, 100);
    desk.rest();
    let place = desk.clients[shell].told.pointer;
    assert_eq!(place, (60.0, f64::from(100 - OUTPUT.1 + BAR)), "it is held");
    desk.button(ButtonState::Released);
    desk.rest();
    assert!(!desk.clients[shell].told.has_pointer);
}

#[test]
fn a_surface_that_wants_the_keyboard_alone_has_it_until_it_goes() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    let shell = desk.add_shell();
    let wish = middle(Layer::Top, (100, 60), KeyboardInteractivity::Exclusive);
    desk.open_layer(shell, &wish);
    assert!(desk.clients[shell].told.has_keys);
    desk.click((30, 60), LEFT_BUTTON);
    desk.key(LETTER);
    desk.rest();
    assert_eq!(
        desk.clients[0].told.keys,
        [],
        "a press on a window changes nothing"
    );
    assert_eq!(
        desk.clients[shell].told.keys,
        [(LETTER, true), (LETTER, false)]
    );

    let gone = desk.clients[shell].told.layers.remove(0);
    gone.layer.destroy();
    desk.rest();
    assert!(desk.clients[0].told.has_keys && !desk.clients[shell].told.has_keys);
}

#[test]
fn a_surface_that_wants_the_keyboard_on_demand_gets_it_with_a_press() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    let shell = desk.add_shell();
    let wish = middle(Layer::Top, (100, 60), KeyboardInteractivity::OnDemand);
    desk.open_layer(shell, &wish);
    desk.open_layer(shell, &bar(Anchor::Bottom));
    assert!(desk.clients[0].told.has_keys);
    desk.click((OUTPUT.0 / 2, OUTPUT.1 / 2), LEFT_BUTTON);
    assert!(desk.clients[shell].told.has_keys && !desk.clients[0].told.has_keys);
    desk.click((30, OUTPUT.1 - 10), LEFT_BUTTON);
    assert!(desk.clients[0].told.has_keys, "a bar takes no keys");
    desk.click((OUTPUT.0 / 2, OUTPUT.1 / 2), LEFT_BUTTON);
    desk.click((30, 60), LEFT_BUTTON);
    assert!(desk.clients[0].told.has_keys, "the window has them again");
}

#[test]
fn a_hidden_layer_surface_frees_its_space_and_starts_over() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.click(MAXIMIZE, LEFT_BUTTON);
    let shell = desk.add_shell();
    desk.open_layer(shell, &bar(Anchor::Top));
    let surface = desk.clients[shell].told.layers[0].surface.clone();
    desk.hide_layer(shell);
    assert_eq!(desk.content(), (0, BAR, OUTPUT.0, OUTPUT.1));

    let layer = &mut desk.clients[shell].told.layers[0];
    layer.wanted = (0, 0);
    ask(&layer.layer, &bar(Anchor::Top));
    surface.commit();
    desk.rest();
    let wanted = desk.clients[shell].told.layers[0].wanted;
    assert_eq!(wanted, (OUTPUT.0 as u32, BAR as u32), "it is asked again");
    assert_eq!(desk.shown(RED), (0, 0, OUTPUT.0, BAR));
    assert_eq!(desk.content(), (0, 2 * BAR, OUTPUT.0, OUTPUT.1));

    desk.hide_layer(shell);
    ask(&desk.clients[shell].told.layers[0].layer, &bar(Anchor::Top));
    desk.clients[shell].attach(&surface, (OUTPUT.0, BAR));
    desk.rest();
    desk.clients[shell].assert_too_early();
}

#[test]
fn a_bar_follows_the_size_of_the_output() {
    let mut desk = Desk::new(1.0);
    let shell = desk.add_shell();
    desk.open_layer(shell, &bar(Anchor::Top));
    let resized = desk.compositor.resize((300, 200), 1.0);
    resized.expect("the output has another size");
    desk.rest();
    let wanted = desk.clients[shell].told.layers[0].wanted;
    assert_eq!(wanted, (300, BAR as u32));
}

#[test]
fn a_layer_surface_that_asks_for_too_much_ends_nothing() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.click(MAXIMIZE, LEFT_BUTTON);
    let shell = desk.add_shell();
    let all = Anchor::all();
    for extreme in [i32::MIN, i32::MIN + 1, -1, i32::MAX - 1, i32::MAX] {
        for anchor in [Anchor::Top, Anchor::Left | Anchor::Right, all] {
            let size = (extreme.max(1) as u32, i32::MAX as u32);
            let mut wish = middle(Layer::Top, size, KeyboardInteractivity::None);
            (wish.anchor, wish.zone) = (anchor, extreme);
            wish.margin = (extreme, extreme, extreme, extreme);
            desk.open_layer(shell, &wish);
        }
    }
    desk.clients.pop();
    desk.rest();
    assert_eq!(desk.content(), (0, BAR, OUTPUT.0, OUTPUT.1));
}

#[test]
fn a_popup_of_a_bar_shows_above_the_windows_and_gets_the_pointer_and_the_keys() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    let shell = desk.add_shell();
    desk.open_layer(shell, &bar(Anchor::Bottom));
    let outputs = desk.clients[shell].told.outputs;
    desk.click((100, OUTPUT.1 - 5), LEFT_BUTTON);
    desk.open_layer_popup(shell, (OUTPUT.0 - 20, -170), (60, 40), true);
    let area = (OUTPUT.0 - 60, 100, OUTPUT.0, 140);
    assert_eq!(desk.shown(BLUE), area, "it slides onto the output");
    let told = &desk.clients[shell].told;
    assert_eq!(told.outputs, outputs + 1);
    assert_eq!(told.typed.as_ref(), Some(&told.popups[0].surface));
    assert!(told.has_keys && !desk.clients[0].told.has_keys);

    desk.point(area.0, area.1);
    desk.point(area.0 + 5, area.1 + 7);
    desk.rest();
    let told = &desk.clients[shell].told;
    assert_eq!(told.pointed.as_ref(), Some(&told.popups[0].surface));
    assert_eq!(told.pointer, (5.0, 7.0));

    desk.click((100, 100), LEFT_BUTTON);
    assert!(desk.clients[shell].told.popups[0].is_dismissed);
    assert!(desk.clients[0].told.has_keys);
}

#[test]
fn a_popup_of_a_bar_gives_the_keyboard_back_when_it_closes() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    let shell = desk.add_shell();
    desk.open_layer(shell, &bar(Anchor::Top));
    desk.click((300, 5), LEFT_BUTTON);
    desk.open_layer_popup(shell, (300, 30), (60, 40), true);
    assert!(desk.clients[shell].told.has_keys);
    desk.clients[shell].close_popup();
    desk.rest();
    assert_eq!(desk.shown_or_none(BLUE), None);
    assert!(desk.clients[0].told.has_keys);
}

#[test]
fn a_popup_of_a_wallpaper_is_above_the_windows() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    let shell = desk.add_shell();
    let whole = (OUTPUT.0 as u32, OUTPUT.1 as u32);
    let wallpaper = middle(Layer::Background, whole, KeyboardInteractivity::None);
    desk.open_layer(shell, &wallpaper);
    desk.open_layer_popup(shell, (100, 100), (60, 40), false);
    assert_eq!(desk.shown(BLUE), (100, 100, 160, 140));
}

#[test]
fn a_popup_closes_when_its_bar_hides_or_the_output_changes() {
    for hides in [true, false] {
        let mut desk = Desk::new(1.0);
        let shell = desk.add_shell();
        desk.open_layer(shell, &bar(Anchor::Top));
        desk.open_layer_popup(shell, (10, 30), (60, 40), false);
        assert_eq!(desk.shown(BLUE), (10, 30, 70, 70));
        if hides {
            desk.hide_layer(shell);
        } else {
            let resized = desk.compositor.resize((390, 290), 1.0);
            resized.expect("the output has another size");
            desk.rest();
        }
        assert!(desk.clients[shell].told.popups[0].is_dismissed);
    }
}

#[test]
fn a_popup_of_a_bar_needs_a_press_to_take_the_keyboard() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    let shell = desk.add_shell();
    desk.open_layer(shell, &bar(Anchor::Top));
    desk.clients[shell].told.serials.push(1);
    desk.open_layer_popup(shell, (10, 30), (60, 40), true);
    assert!(desk.clients[shell].told.popups[0].is_dismissed);
    assert!(desk.clients[0].told.has_keys);
}

#[test]
fn an_input_method_shows_its_suggestions_next_to_the_field_of_a_layer_surface() {
    let mut desk = Desk::new(1.0);
    let shell = desk.add_shell();
    let wish = middle(Layer::Top, (100, 60), KeyboardInteractivity::Exclusive);
    desk.open_layer(shell, &wish);
    desk.start_typist();
    desk.enable_field("text");
    desk.types(Typist::suggest);
    assert_eq!(desk.shown(RED), (160, 152, 190, 172));
}

#[test]
fn anchors_and_margins_place_a_surface() {
    let (left, right, top) = (Anchor::Left, Anchor::Right, Anchor::Top);
    let cases = [
        (
            top | right,
            (60, 40),
            (10, 20, 999, 999),
            (320, 10, 380, 50),
        ),
        (
            left | right,
            (60, 40),
            (999, 40, 999, 20),
            (160, 130, 220, 170),
        ),
        (
            Anchor::empty(),
            (60, 40),
            (999, 999, 999, 999),
            (170, 130, 230, 170),
        ),
        (left | right, (0, 40), (0, 40, 0, 20), (20, 130, 360, 170)),
        (Anchor::Bottom, (900, 40), (0, 0, 10, 0), (0, 250, 400, 290)),
    ];
    for (anchor, size, margin, area) in cases {
        let mut desk = Desk::new(1.0);
        let shell = desk.add_shell();
        let mut wish = middle(Layer::Top, size, KeyboardInteractivity::None);
        (wish.anchor, wish.margin) = (anchor, margin);
        desk.open_layer(shell, &wish);
        assert_eq!(desk.shown(YELLOW), area, "{anchor:?} {size:?} {margin:?}");
    }
}

#[test]
fn a_bar_at_each_edge_reserves_its_side_and_its_margin() {
    let down = Anchor::Top | Anchor::Bottom;
    let cases = [
        (Anchor::Left, (45, 0, 400, 300)),
        (Anchor::Left | down, (45, 0, 400, 300)),
        (Anchor::Right | down, (0, 0, 355, 300)),
        (Anchor::Top, (0, 45, 400, 300)),
        (Anchor::Bottom, (0, 0, 400, 255)),
        (Anchor::Top | Anchor::Left, (0, 0, 400, 300)),
        (Anchor::Left | Anchor::Right, (0, 0, 400, 300)),
    ];
    for (anchor, (left, top, right, bottom)) in cases {
        let mut desk = Desk::new(1.0);
        desk.compositor.open_panel(|| "12:34".to_owned());
        desk.open("Term");
        desk.click(MAXIMIZE, LEFT_BUTTON);
        let shell = desk.add_shell();
        let mut wish = middle(Layer::Background, (30, 30), KeyboardInteractivity::None);
        (wish.anchor, wish.zone, wish.margin) = (anchor, 30, (15, 15, 15, 15));
        desk.open_layer(shell, &wish);
        let content = (left, top + BAR, right, bottom - 34);
        assert_eq!(desk.content(), content, "{anchor:?}");
        let row = desk.area((0, bottom - 32), (OUTPUT.0, 1));
        let panel = row[left as usize + 1];
        let first = row.iter().position(|pixel| *pixel == panel);
        let last = row.iter().rposition(|pixel| *pixel == panel);
        let is_near =
            |at: Option<usize>, edge: i32| at.is_some_and(|at| (at as i32 - edge).abs() < 3);
        assert!(
            is_near(first, left) && is_near(last, right),
            "{anchor:?}: {first:?} {last:?}"
        );
    }
}

#[test]
fn only_what_ignores_the_bars_covers_the_space_that_they_reserve() {
    let mut desk = Desk::new(1.0);
    let shell = desk.add_shell();
    for (zone, top) in [(0, BAR), (-1, 0)] {
        let mut wish = middle(Layer::Overlay, (0, 0), KeyboardInteractivity::None);
        (wish.anchor, wish.zone) = (Anchor::all(), zone);
        desk.open_layer(shell, &wish);
        desk.open_layer(shell, &bar(Anchor::Top));
        assert_eq!(desk.shown(YELLOW), (0, top, OUTPUT.0, OUTPUT.1));
        for gone in desk.clients[shell].told.layers.drain(..) {
            gone.layer.destroy();
            gone.surface.destroy();
        }
        desk.rest();
    }
}

#[test]
fn a_layer_surface_draws_frames_only_while_it_shows() {
    let mut desk = Desk::new(1.0);
    let shell = desk.add_shell();
    desk.open_layer(shell, &bar(Anchor::Top));
    let handle = desk.clients[shell].queue.handle();
    let surface = desk.clients[shell].told.layers[0].surface.clone();
    assert_eq!(desk.clients[shell].told.outputs, 1);
    surface.frame(&handle, ());
    surface.commit();
    desk.rest();
    assert_eq!(desk.clients[shell].told.frames, 1);
    surface.frame(&handle, ());
    surface.attach(None, 0, 0);
    surface.commit();
    desk.rest();
    assert_eq!(desk.clients[shell].told.frames, 1);
    assert_eq!(desk.clients[shell].told.outputs, 0);
}

#[test]
fn a_menu_of_the_compositor_takes_the_keyboard_from_a_layer_surface() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    let shell = desk.add_shell();
    let wish = middle(Layer::Top, (100, 60), KeyboardInteractivity::Exclusive);
    desk.open_layer(shell, &wish);
    desk.click((60, 34), RIGHT_BUTTON);
    assert!(!desk.clients[shell].told.has_keys, "the menu has them");
    desk.key(ESCAPE);
    desk.rest();
    assert!(desk.clients[shell].told.has_keys);
}

#[test]
fn a_bar_reserves_its_space_only_while_it_shows() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.click(MAXIMIZE, LEFT_BUTTON);
    let shell = desk.add_shell();
    desk.clients[shell].told.waits = true;
    desk.open_layer(shell, &bar(Anchor::Top));
    let wanted = desk.clients[shell].told.layers[0].wanted;
    assert_eq!(wanted, (OUTPUT.0 as u32, BAR as u32));
    assert_eq!(desk.content(), (0, BAR, OUTPUT.0, OUTPUT.1));
    desk.clients[shell].answer_layer();
    desk.rest();
    assert_eq!(desk.clients[0].told.wanted, (OUTPUT.0, OUTPUT.1 - 2 * BAR));
}

#[test]
fn bars_on_one_edge_are_beside_each_other() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.click(MAXIMIZE, LEFT_BUTTON);
    let shell = desk.add_shell();
    desk.open_layer(shell, &bar(Anchor::Top));
    let mut second = bar(Anchor::Top);
    second.color = YELLOW;
    desk.open_layer(shell, &second);
    assert_eq!(desk.shown(RED), (0, 0, OUTPUT.0, BAR));
    assert_eq!(desk.shown(YELLOW), (0, BAR, OUTPUT.0, 2 * BAR));
    assert_eq!(desk.content(), (0, 3 * BAR, OUTPUT.0, OUTPUT.1));
}

#[test]
fn a_surface_that_draws_less_than_it_may_is_where_its_anchors_say() {
    let mut desk = Desk::new(1.0);
    let shell = desk.add_shell();
    let mut wish = middle(Layer::Top, (100, 60), KeyboardInteractivity::None);
    wish.anchor = Anchor::Bottom | Anchor::Right;
    desk.open_layer(shell, &wish);
    let surface = desk.clients[shell].told.layers[0].surface.clone();
    desk.clients[shell].attach(&surface, (40, 20));
    desk.rest();
    assert_eq!(desk.content(), (360, 280, 400, 300));
    desk.clients[shell].told.layers[0]
        .layer
        .set_anchor(Anchor::empty());
    surface.commit();
    desk.rest();
    assert_eq!(desk.content(), (180, 140, 220, 160));
}

#[test]
fn a_notification_in_a_corner_keeps_out_of_a_bar_that_opens_later() {
    for zone in [0, 40] {
        let mut desk = Desk::new(1.0);
        let shell = desk.add_shell();
        let mut wish = middle(Layer::Top, (60, 40), KeyboardInteractivity::None);
        (wish.anchor, wish.zone) = (Anchor::Top | Anchor::Left, zone);
        desk.open_layer(shell, &wish);
        desk.open_layer(shell, &bar(Anchor::Top));
        assert_eq!(desk.shown(YELLOW), (0, BAR, 60, BAR + 40), "{zone}");
    }
}

#[test]
fn a_surface_that_hid_has_nothing_left_of_what_it_asked_for() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.click(MAXIMIZE, LEFT_BUTTON);
    let shell = desk.add_shell();
    let mut wish = bar(Anchor::Top);
    wish.keys = KeyboardInteractivity::Exclusive;
    desk.open_layer(shell, &wish);
    desk.clients[shell].told.layers[0]
        .layer
        .set_layer(Layer::Background);
    desk.hide_layer(shell);
    let layer = &desk.clients[shell].told.layers[0];
    layer.layer.set_size(60, 40);
    layer.surface.commit();
    desk.rest();
    assert_eq!(desk.shown(RED), (170, 130, 230, 170), "on the first layer");
    assert_eq!(desk.content(), (0, BAR, OUTPUT.0, OUTPUT.1));
    assert!(desk.clients[0].told.has_keys);
}

#[test]
fn an_answer_from_before_a_surface_hid_allows_no_pixels() {
    for asks_again in [false, true] {
        let mut desk = Desk::new(1.0);
        let shell = desk.add_shell();
        desk.open_layer(shell, &bar(Anchor::Top));
        desk.clients[shell].told.waits = true;
        desk.compositor.resize((350, 300), 1.0).expect("a size");
        desk.rest();
        let before = desk.clients[shell].told.unanswered;
        desk.hide_layer(shell);
        let layer = &desk.clients[shell].told.layers[0];
        ask(&layer.layer, &bar(Anchor::Top));
        if asks_again {
            layer.surface.commit();
            desk.rest();
            assert_ne!(desk.clients[shell].told.unanswered, before);
        }
        desk.clients[shell].told.unanswered = before;
        desk.clients[shell].answer_layer();
        desk.rest();
        desk.clients[shell].assert_too_early();
    }
}

#[test]
fn a_surface_that_shows_again_hears_of_its_size_after_a_late_answer() {
    let mut desk = Desk::new(1.0);
    let shell = desk.add_shell();
    desk.open_layer(shell, &bar(Anchor::Top));
    desk.clients[shell].told.waits = true;
    desk.compositor.resize((350, 300), 1.0).expect("a size");
    desk.rest();
    desk.hide_layer(shell);
    let told = &mut desk.clients[shell].told;
    let serial = told.unanswered.expect("a configuration");
    told.waits = false;
    let layer = &told.layers[0];
    layer.layer.ack_configure(serial);
    ask(&layer.layer, &bar(Anchor::Top));
    layer.surface.commit();
    desk.rest();
    desk.compositor.resize(OUTPUT, 1.0).expect("a size");
    desk.rest();
    assert_eq!(desk.shown(RED), (0, 0, OUTPUT.0, BAR));
}

#[test]
fn a_pressed_surface_gives_the_keyboard_up_when_it_hides() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    let shell = desk.add_shell();
    let wish = middle(Layer::Top, (100, 60), KeyboardInteractivity::OnDemand);
    desk.open_layer(shell, &wish);
    desk.click((OUTPUT.0 / 2, OUTPUT.1 / 2), LEFT_BUTTON);
    assert!(desk.clients[shell].told.has_keys);
    desk.hide_layer(shell);
    assert!(desk.clients[0].told.has_keys);
    let layer = &desk.clients[shell].told.layers[0];
    ask(&layer.layer, &wish);
    layer.surface.commit();
    desk.rest();
    assert!(desk.clients[0].told.has_keys, "nobody pressed it again");
}

#[test]
fn a_program_that_starts_from_a_bar_gets_the_keyboard() {
    let mut desk = Desk::new(1.0);
    let shell = desk.add_shell();
    let wish = middle(Layer::Top, (100, 60), KeyboardInteractivity::OnDemand);
    desk.open_layer(shell, &wish);
    desk.click((OUTPUT.0 / 2, OUTPUT.1 / 2), LEFT_BUTTON);
    desk.open("Term");
    assert!(desk.clients[1].told.has_keys);
}

#[test]
fn a_surface_without_its_layer_object_frees_everything() {
    for is_role in [true, false] {
        let mut desk = Desk::new(1.0);
        desk.open("Term");
        desk.click(MAXIMIZE, LEFT_BUTTON);
        let shell = desk.add_shell();
        let mut wish = bar(Anchor::Top);
        wish.keys = KeyboardInteractivity::Exclusive;
        desk.open_layer(shell, &wish);
        assert!(!desk.clients[0].told.has_keys);
        let layer = &desk.clients[shell].told.layers[0];
        match is_role {
            true => layer.layer.destroy(),
            false => layer.surface.destroy(),
        }
        desk.rest();
        assert!(desk.clients[0].told.has_keys);
        assert_eq!(desk.content(), (0, BAR, OUTPUT.0, OUTPUT.1));
        assert_eq!(desk.clients[shell].told.outputs, usize::from(!is_role));
    }
}

#[test]
fn the_parts_of_a_layer_surface_know_their_output() {
    let mut desk = Desk::new(1.0);
    let shell = desk.add_shell();
    desk.open_layer(shell, &bar(Anchor::Top));
    let client = &desk.clients[shell];
    let handle = client.queue.handle();
    let part = client.compositor.create_surface(&handle, ());
    let surface = client.told.layers[0].surface.clone();
    let _place = (client.subcompositor).get_subsurface(&part, &surface, &handle, ());
    client.attach(&part, (20, 10));
    surface.commit();
    desk.rest();
    assert_eq!(desk.clients[shell].told.outputs, 2);
    desk.hide_layer(shell);
    assert_eq!(desk.clients[shell].told.outputs, 0);
}

#[test]
fn a_bar_that_changes_often_in_a_round_moves_the_windows_once() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.click(MAXIMIZE, LEFT_BUTTON);
    let shell = desk.add_shell();
    desk.open_layer(shell, &bar(Anchor::Top));
    desk.clients[0].told.activated.clear();
    let layer = &desk.clients[shell].told.layers[0];
    for zone in 0..100 {
        layer.layer.set_exclusive_zone(zone);
        layer.surface.commit();
    }
    desk.rest();
    assert_eq!(desk.clients[0].told.activated, [true]);
    assert_eq!(desk.content(), (0, 99 + BAR, OUTPUT.0, OUTPUT.1));
}

#[test]
fn a_floating_window_moves_so_that_its_title_stays_in_reach() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    let (left, top, right, _) = desk.content();
    desk.drag((left + 30, top - 10), (left + 30, 10));
    let shell = desk.add_shell();
    desk.open_layer(shell, &bar(Anchor::Top));
    let below = desk.content();
    assert_eq!((below.0, below.1), (left, 2 * BAR));

    let maximize = (right - 45, 2 * BAR - 15);
    desk.click(maximize, LEFT_BUTTON);
    assert_eq!(desk.content().2, OUTPUT.0, "it is maximized");
    let one = &desk.clients[shell].told.layers[0];
    one.layer.set_size(0, 80);
    one.layer.set_exclusive_zone(80);
    one.surface.commit();
    desk.rest();
    desk.click((OUTPUT.0 - 45, 80 + BAR / 2), LEFT_BUTTON);
    let restored = desk.content();
    assert_eq!((restored.0, restored.1), (left, 80 + BAR));
}

#[test]
fn a_window_beside_a_smaller_output_comes_back_in_reach() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    let (left, top, _, _) = desk.content();
    desk.drag((left + 30, top - 10), (390, 290));
    desk.compositor.resize((300, 200), 1.0).expect("a size");
    desk.rest();
    let row = desk.compositor.pixels().expect("the pixels");
    let at = |x: usize, y: usize| row[(y * 300 + x) * 4..][..3].to_vec();
    assert_ne!(at(185, 185), at(5, 5), "the bar starts at 180, 170");
    assert_eq!(at(175, 185), at(5, 5));
    assert_eq!(at(185, 165), at(5, 5));
}

#[test]
fn the_panel_covers_no_bar_when_little_space_is_left() {
    for (zone, colored) in [(290, 290), (300, 300)] {
        let mut desk = Desk::new(1.0);
        desk.compositor.open_panel(|| "12:34".to_owned());
        let shell = desk.add_shell();
        let mut wish = bar(Anchor::Top);
        (wish.layer, wish.zone) = (Layer::Background, zone);
        wish.size = (0, zone as u32);
        desk.open_layer(shell, &wish);
        assert_eq!(desk.shown(RED), (0, 0, OUTPUT.0, colored));
        let row = desk.area((0, colored - 1), (OUTPUT.0, 1));
        assert!(row.iter().all(|pixel| pixel[..3] == RED[..3]));
        desk.click((200, colored - 5), LEFT_BUTTON);
        assert_eq!(desk.clients[shell].told.buttons, [true, false]);
    }
}

#[test]
fn a_window_that_opens_after_a_bar_took_its_place_is_in_reach() {
    let mut desk = Desk::new(1.0);
    desk.connect("Term");
    desk.clients[0].surface.commit();
    desk.rest();
    let shell = desk.add_shell();
    let mut wish = bar(Anchor::Top);
    (wish.size, wish.zone) = ((0, 60), 60);
    desk.open_layer(shell, &wish);
    let client = &desk.clients[0];
    let serial = client.told.unanswered.expect("a configuration");
    client.role.ack_configure(serial);
    client.attach(&client.surface, WINDOW);
    desk.rest();
    assert_eq!(desk.content().1, 60 + BAR);
}
