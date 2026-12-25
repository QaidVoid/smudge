use std::rc::Rc;

use smudge_core::element::IntoElement;
use smudge_core::window::WindowAttributes;

use super::{ClientFrame, WindowOptions, framed};

#[test]
fn an_app_without_a_frame_gets_one_and_another_keeps_its_own() {
    assert!(framed(WindowAttributes::new()).client_frame.is_some());

    let own: ClientFrame = Rc::new(|content| content.into_any());
    let options = framed(WindowOptions {
        client_frame: Some(Rc::clone(&own)),
        ..WindowOptions::default()
    });
    assert!(Rc::ptr_eq(&options.client_frame.expect("a frame"), &own));
}
