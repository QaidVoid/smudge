//! What the pointer looks like over clients and over what Smudge draws.

use consumer_compositor::CursorIcon;
use consumer_compositor::launcher::Program;
use wayland_client::delegate_noop;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::{
    Shape, WpCursorShapeDeviceV1,
};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;

use crate::{Desk, F3, LOGO, OUTPUT, RED, Told, buffer};
use smithay::backend::input::KeyState;

delegate_noop!(Told: WpCursorShapeManagerV1);
delegate_noop!(Told: WpCursorShapeDeviceV1);

/// The side of a client's picture for the pointer.
const SIDE: i32 = 12;

impl Desk {
    /// Lets a client show a picture as the pointer, which points at a place in
    /// that.
    fn wear(&mut self, client: usize, points_at: (i32, i32)) -> WlSurface {
        let scale = self.scale as i32;
        let side = SIDE * scale;
        let client = &self.clients[client];
        let handle = client.queue.handle();
        let picture = client.compositor.create_surface(&handle, ());
        let entered = client.told.entered.expect("the pointer is over the client");
        let (x, y) = points_at;
        client.mouse.set_cursor(entered, Some(&picture), x, y);
        let pixels = buffer(&client.shm, (side, side), RED, &handle);
        picture.set_buffer_scale(scale);
        picture.attach(Some(&pixels), 0, 0);
        picture.frame(&handle, ());
        picture.commit();
        self.rest();
        picture
    }
}

#[test]
fn a_picture_of_a_client_goes_along_with_the_pointer() {
    for scale in [1.0, 2.0] {
        let mut desk = Desk::new(scale);
        desk.open("Term");
        desk.point(100, 100);
        desk.rest();
        let outputs = desk.clients[0].told.outputs;
        desk.wear(0, (4, 2));
        assert_eq!(desk.compositor.cursor(), None);
        assert_eq!(desk.look((96, 98), (SIDE, SIDE)), [RED]);
        assert_ne!(desk.look((95, 98), (1, SIDE)), [RED]);
        assert_ne!(desk.look((96, 98 + SIDE), (SIDE, 1)), [RED]);
        let told = &desk.clients[0].told;
        assert_eq!((told.frames, told.outputs), (1, outputs + 1));

        desk.point(120, 110);
        desk.rest();
        assert_eq!(desk.look((116, 108), (SIDE, SIDE)), [RED]);
        assert_ne!(desk.look((96, 98), (SIDE, SIDE)), [RED]);

        desk.point(350, 280);
        desk.rest();
        assert_eq!(desk.compositor.cursor(), Some(CursorIcon::Default));
        assert_eq!(desk.shown_or_none(RED), None);
        assert_eq!(desk.clients[0].told.outputs, outputs, "it left the output");
    }
}

#[test]
fn a_client_shifts_its_picture_against_the_pointer() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.point(100, 100);
    desk.rest();
    let picture = desk.wear(0, (4, 2));
    let client = &desk.clients[0];
    let pixels = buffer(&client.shm, (SIDE, SIDE), RED, &client.queue.handle());
    picture.attach(Some(&pixels), -3, 5);
    picture.commit();
    desk.rest();
    assert_eq!(desk.shown(RED), (93, 103, 93 + SIDE, 103 + SIDE));
}

#[test]
fn a_client_hides_the_pointer_or_gives_it_a_shape() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.point(100, 100);
    desk.rest();
    assert_eq!(desk.compositor.cursor(), Some(CursorIcon::Default));
    let client = &desk.clients[0];
    let entered = client.told.entered.expect("the pointer is over the client");
    client.mouse.set_cursor(entered, None, 0, 0);
    desk.rest();
    assert_eq!(desk.compositor.cursor(), None);

    let client = &desk.clients[0];
    client.shapes.set_shape(entered, Shape::Crosshair);
    desk.rest();
    assert_eq!(desk.compositor.cursor(), Some(CursorIcon::Crosshair));
}

#[test]
fn a_picture_that_its_client_destroys_leaves_the_output() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    desk.point(100, 100);
    desk.rest();
    desk.wear(0, (0, 0)).destroy();
    desk.rest();
    assert_eq!(desk.shown_or_none(RED), None);
}

#[test]
fn the_edges_and_the_surfaces_of_smudge_choose_a_shape() {
    let mut desk = Desk::new(1.0);
    desk.open("Term");
    for (place, shape) in [
        ((222, 100), CursorIcon::EResize),
        ((17, 100), CursorIcon::WResize),
        ((100, 152), CursorIcon::SResize),
        ((222, 152), CursorIcon::SeResize),
        ((100, 34), CursorIcon::Default),
    ] {
        desk.point(place.0, place.1);
        desk.rest();
        assert_eq!(desk.compositor.cursor(), Some(shape), "{place:?}");
    }
    let program = Program {
        name: "Program".to_owned(),
        command: "true".to_owned(),
    };
    desk.compositor.offer_programs(vec![program], "none");
    desk.key_goes(LOGO, KeyState::Pressed);
    desk.key(F3);
    desk.key_goes(LOGO, KeyState::Released);
    desk.rest();
    desk.point(OUTPUT.0 / 2, OUTPUT.1 / 6 + 20);
    desk.rest();
    assert_eq!(desk.compositor.cursor(), Some(CursorIcon::Text));
}
