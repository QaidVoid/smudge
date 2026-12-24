//! What a person selected last, which a middle click pastes, on a compositor that
//! a check scripts and between the programs of the checks alone.

use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};

use wayland_protocols::wp::primary_selection::zv1::server::zwp_primary_selection_device_manager_v1::{
    self, ZwpPrimarySelectionDeviceManagerV1,
};
use wayland_protocols::wp::primary_selection::zv1::server::zwp_primary_selection_device_v1::{
    self, ZwpPrimarySelectionDeviceV1,
};
use wayland_protocols::wp::primary_selection::zv1::server::zwp_primary_selection_offer_v1::{
    self, ZwpPrimarySelectionOfferV1,
};
use wayland_protocols::wp::primary_selection::zv1::server::zwp_primary_selection_source_v1::{
    self, ZwpPrimarySelectionSourceV1,
};
use wayland_server::protocol::wl_seat::WlSeat;
use wayland_server::{
    Client as Peer, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};

use crate::data::{app, ask, compositor, pair, pipe, press_both, share};
use crate::layers::{assert_says, settle};
use crate::linux::Check;
use crate::scripted::Desk;

/// The checks of this module by their names.
pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "what_one_app_selects_another_one_pastes",
        what_one_app_selects_another_one_pastes,
    ),
    (
        "an_app_goes_on_while_a_program_sends_what_was_selected",
        an_app_goes_on_while_a_program_sends_what_was_selected,
    ),
    (
        "an_app_without_the_keyboard_selects_and_pastes_nothing",
        an_app_without_the_keyboard_selects_and_pastes_nothing,
    ),
    (
        "a_press_selects_on_its_own_seat",
        a_press_selects_on_its_own_seat,
    ),
    (
        "two_apps_share_what_was_selected_on_a_real_compositor",
        two_apps_share_what_was_selected_on_a_real_compositor,
    ),
];

/// Who has the text that was selected last. The check itself has it when there is
/// no source.
type Origin = Option<ZwpPrimarySelectionSourceV1>;

/// What was selected last on each seat.
#[derive(Default)]
pub(crate) struct Primary {
    /// The devices of the clients, each with the number of its seat.
    devices: Vec<(usize, ZwpPrimarySelectionDeviceV1)>,
    /// What each program selected, with the types it has.
    sources: Vec<(ZwpPrimarySelectionSourceV1, Vec<String>)>,
    /// What each seat has.
    holds: Vec<(usize, Origin, Vec<String>)>,
    /// The seat and the serial of each selection.
    selected: Vec<(usize, u32)>,
}

impl Desk {
    /// Tells the client of the surface numbered `at` what was selected last on
    /// `seat`.
    pub(crate) fn tell_primary(&mut self, seat: usize, at: usize) {
        let client = self.surfaces[at].object.client();
        let holds = self.primary.holds.iter().find(|(of, _, _)| *of == seat);
        let holds = holds.map(|(_, origin, types)| (origin.clone(), types.clone()));
        for (of, device) in &self.primary.devices {
            if *of != seat || !device.is_alive() || device.client() != client {
                continue;
            }
            let offer = holds.as_ref().map(|(origin, types)| {
                let client = device.client().expect("the client is there");
                let offer = client.create_resource::<ZwpPrimarySelectionOfferV1, _, Desk>(
                    &self.display,
                    1,
                    origin.clone(),
                );
                let offer = offer.expect("the client is there");
                device.data_offer(&offer);
                for one in types {
                    offer.offer(one.clone());
                }
                offer
            });
            device.selection(offer.as_ref());
        }
    }
}

impl Primary {
    /// Makes `types` of `origin` what was selected last on `seat`.
    fn put(&mut self, seat: usize, origin: Origin, types: Vec<String>) {
        let at = self.holds.iter().position(|(of, _, _)| *of == seat);
        if let Some((_, Some(old), _)) = at.map(|at| self.holds.remove(at)) {
            old.cancelled();
        }
        self.holds.push((seat, origin, types));
    }
}

impl GlobalDispatch<ZwpPrimarySelectionDeviceManagerV1, ()> for Desk {
    fn bind(
        _: &mut Desk,
        _: &DisplayHandle,
        _: &Peer,
        new: New<ZwpPrimarySelectionDeviceManagerV1>,
        (): &(),
        init: &mut DataInit<'_, Desk>,
    ) {
        init.init(new, ());
    }
}

impl Dispatch<ZwpPrimarySelectionDeviceManagerV1, ()> for Desk {
    fn request(
        desk: &mut Desk,
        _: &Peer,
        _: &ZwpPrimarySelectionDeviceManagerV1,
        request: zwp_primary_selection_device_manager_v1::Request,
        (): &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Desk>,
    ) {
        use zwp_primary_selection_device_manager_v1::Request;
        match request {
            Request::CreateSource { id } => {
                let source = init.init(id, ());
                desk.primary.sources.push((source, Vec::new()));
            }
            Request::GetDevice { id, seat } => {
                let seat: &usize = WlSeat::data(&seat).expect("a seat of the check");
                desk.primary.devices.push((*seat, init.init(id, *seat)));
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpPrimarySelectionSourceV1, ()> for Desk {
    fn request(
        desk: &mut Desk,
        _: &Peer,
        source: &ZwpPrimarySelectionSourceV1,
        request: zwp_primary_selection_source_v1::Request,
        (): &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Desk>,
    ) {
        if let zwp_primary_selection_source_v1::Request::Offer { mime_type } = request {
            let mut each = desk.primary.sources.iter_mut();
            let (_, types) = each.find(|(one, _)| one == source).expect("a source");
            types.push(mime_type);
        }
    }
}

impl Dispatch<ZwpPrimarySelectionDeviceV1, usize> for Desk {
    fn request(
        desk: &mut Desk,
        client: &Peer,
        _: &ZwpPrimarySelectionDeviceV1,
        request: zwp_primary_selection_device_v1::Request,
        seat: &usize,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Desk>,
    ) {
        use zwp_primary_selection_device_v1::Request;
        let Request::SetSelection { source, serial } = request else {
            return;
        };
        desk.primary.selected.push((*seat, serial));
        let source = source.expect("an app never empties it");
        let mut each = desk.primary.sources.iter();
        let (_, types) = each.find(|(one, _)| *one == source).expect("a source");
        let types = types.clone();
        desk.primary.put(*seat, Some(source), types);
        let at = desk.surface_of_client(client);
        desk.tell_primary(*seat, at.expect("a client with a surface"));
    }
}

impl Dispatch<ZwpPrimarySelectionOfferV1, Origin> for Desk {
    fn request(
        desk: &mut Desk,
        _: &Peer,
        _: &ZwpPrimarySelectionOfferV1,
        request: zwp_primary_selection_offer_v1::Request,
        origin: &Origin,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Desk>,
    ) {
        if let zwp_primary_selection_offer_v1::Request::Receive { mime_type, fd } = request {
            desk.data.asked.push(mime_type.clone());
            let fd: OwnedFd = fd;
            match origin {
                Some(source) => source.send(mime_type, fd.as_fd()),
                None => desk.data.pipes.push(fd),
            }
        }
    }
}

fn what_one_app_selects_another_one_pastes() -> Result<(), String> {
    let (compositor, mut one, mut other) = pair("select");
    assert_eq!(ask(&mut one, "copy copied"), "copied true");
    assert_eq!(ask(&mut one, "select ある日"), "selected true");
    settle(&compositor, &mut one);
    let selected = compositor.with(|desk| desk.primary.selected.clone());
    assert_eq!(selected, [(0, 5)], "the serial of the newest press");
    assert_eq!(ask(&mut one, "middle"), "middle ある日");
    let asked = compositor.with(|desk| desk.data.asked.len());
    assert_eq!(asked, 0, "its own text needs no pipe");
    compositor.with(|desk| {
        desk.blur(0, 0);
        desk.focus(0, 6, 1);
    });
    settle(&compositor, &mut other);
    assert_eq!(ask(&mut other, "middle"), "middle ある日");
    assert_eq!(
        ask(&mut other, "read"),
        "read copied",
        "a copy is another text"
    );
    assert_eq!(ask(&mut other, "select mine"), "selected true");
    settle(&compositor, &mut other);
    compositor.with(|desk| {
        desk.blur(0, 1);
        desk.focus(0, 7, 0);
    });
    settle(&compositor, &mut one);
    assert_eq!(ask(&mut one, "middle"), "middle mine");
    assert!(one.finish() && other.finish());
    Ok(())
}

fn an_app_goes_on_while_a_program_sends_what_was_selected() -> Result<(), String> {
    let compositor = compositor("sel-slow", 1);
    let mut client = app(&compositor, 0);
    compositor.with(|desk| {
        let types = vec![String::from("text/plain")];
        desk.primary.put(0, None, types);
        desk.focus(0, 5, 0);
    });
    settle(&compositor, &mut client);
    client.say("middle");
    let mut writer = pipe(&compositor);
    writer.write_all(b"slow").expect("the app reads");
    settle(&compositor, &mut client);
    drop(writer);
    assert_says(&client, &["middle slow"]);
    assert!(client.finish());
    Ok(())
}

fn an_app_without_the_keyboard_selects_and_pastes_nothing() -> Result<(), String> {
    let compositor = compositor("sel-none", 1);
    let mut client = app(&compositor, 0);
    assert_eq!(ask(&mut client, "select early"), "selected false");
    compositor.with(|desk| {
        desk.primary.put(0, None, vec![String::from("text/plain")]);
        desk.focus(0, 5, 0);
        desk.blur(0, 0);
    });
    settle(&compositor, &mut client);
    assert_eq!(ask(&mut client, "select late"), "selected false");
    assert_eq!(ask(&mut client, "middle"), "middle nothing");
    assert_eq!(compositor.with(|desk| desk.primary.selected.len()), 0);
    assert!(client.finish());
    Ok(())
}

fn a_press_selects_on_its_own_seat() -> Result<(), String> {
    let compositor = compositor("sel-seats", 2);
    let mut client = app(&compositor, 0);
    compositor.with(|desk| {
        desk.focus(0, 5, 0);
        desk.focus(1, 6, 0);
    });
    settle(&compositor, &mut client);
    client.say("on a key select text");
    settle(&compositor, &mut client);
    compositor.with(|desk| press_both(desk, 7));
    assert_says(&client, &["selected true", "key", "key"]);
    settle(&compositor, &mut client);
    let selected = compositor.with(|desk| desk.primary.selected.clone());
    assert_eq!(selected, [(0, 7)]);
    assert!(client.finish());
    Ok(())
}

fn two_apps_share_what_was_selected_on_a_real_compositor() -> Result<(), String> {
    share("share-sel", "select ある日", "selected true", |other| {
        ask(other, "middle") == "middle ある日"
    })
}
