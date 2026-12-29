//! What was selected last on a seat, which a middle click pastes.

use std::os::fd::BorrowedFd;

use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_device_manager_v1::{
    self, ZwpPrimarySelectionDeviceManagerV1,
};
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_device_v1::{
    self, ZwpPrimarySelectionDeviceV1,
};
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_offer_v1::{
    self, ZwpPrimarySelectionOfferV1,
};
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_source_v1::{
    self, ZwpPrimarySelectionSourceV1,
};

use crate::clipboard::serve_as;
use crate::exchange::{TEXT_MIMES, offered};

use super::{CopyText, OfferTypes, State};

/// The objects of one seat for what was selected last.
pub(super) struct Primary {
    /// What tells of it and sets it.
    device: ZwpPrimarySelectionDeviceV1,
    /// What the compositor offers, while the app has the keyboard.
    offer: Option<ZwpPrimarySelectionOfferV1>,
    /// What this app selected, until something else replaces it.
    source: Option<(ZwpPrimarySelectionSourceV1, CopyText)>,
}

impl Primary {
    /// Gets the device of `seat`, whose global is `name`.
    pub(super) fn new(
        manager: &ZwpPrimarySelectionDeviceManagerV1,
        seat: &WlSeat,
        name: u32,
        queue: &QueueHandle<State>,
    ) -> Self {
        Self {
            device: manager.get_device(seat, queue, name),
            offer: None,
            source: None,
        }
    }

    /// Makes `text` what was selected last. The compositor ignores a `serial` that
    /// is older than that of the present selection.
    pub(super) fn set(
        &mut self,
        manager: &ZwpPrimarySelectionDeviceManagerV1,
        text: CopyText,
        serial: u32,
        queue: &QueueHandle<State>,
    ) {
        let source = manager.create_source(queue, text.clone());
        for mime in offered(false) {
            source.offer(mime.into());
        }
        source.offer(text.tag.clone());
        self.device.set_selection(Some(&source), serial);
        if let Some((previous, _)) = self.source.replace((source, text)) {
            previous.destroy();
        }
    }

    /// Takes the text of this app, or asks the program that has the text to write
    /// it to `pipe`, which leaves the inner value empty. Returns `None` when there
    /// is no text.
    pub(super) fn receive(&self, pipe: BorrowedFd<'_>) -> Option<Option<String>> {
        let offer = self.offer.as_ref()?;
        let types = offer.data::<OfferTypes>()?;
        if let Some((_, own)) = &self.source
            && types.tag().as_ref() == Some(&own.tag)
        {
            return Some(Some(own.text.to_string()));
        }
        offer.receive(types.text.get()?, pipe);
        Some(None)
    }

    /// Replaces what the compositor offers.
    pub(super) fn offered(&mut self, offer: Option<ZwpPrimarySelectionOfferV1>) {
        if let Some(previous) = std::mem::replace(&mut self.offer, offer) {
            previous.destroy();
        }
    }

    /// Destroys the objects.
    pub(super) fn release(mut self) {
        self.offered(None);
        if let Some((source, _)) = self.source.take() {
            source.destroy();
        }
        self.device.destroy();
    }
}

impl Dispatch<ZwpPrimarySelectionDeviceManagerV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwpPrimarySelectionDeviceManagerV1,
        _: zwp_primary_selection_device_manager_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpPrimarySelectionDeviceV1, u32> for State {
    fn event(
        state: &mut Self,
        _: &ZwpPrimarySelectionDeviceV1,
        event: zwp_primary_selection_device_v1::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let zwp_primary_selection_device_v1::Event::Selection { id } = event else {
            return;
        };
        let seat = state.seats.get_mut(name);
        if let Some(primary) = seat.and_then(|seat| seat.primary.as_mut()) {
            primary.offered(id);
        } else if let Some(offer) = id {
            offer.destroy();
        }
    }

    event_created_child!(State, ZwpPrimarySelectionDeviceV1, [
        zwp_primary_selection_device_v1::EVT_DATA_OFFER_OPCODE =>
            (ZwpPrimarySelectionOfferV1, OfferTypes::default()),
    ]);
}

impl Dispatch<ZwpPrimarySelectionOfferV1, OfferTypes> for State {
    fn event(
        _: &mut Self,
        _: &ZwpPrimarySelectionOfferV1,
        event: zwp_primary_selection_offer_v1::Event,
        types: &OfferTypes,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_primary_selection_offer_v1::Event::Offer { mime_type } = event {
            types.advertise(mime_type);
        }
    }
}

impl Dispatch<ZwpPrimarySelectionSourceV1, CopyText> for State {
    fn event(
        state: &mut Self,
        source: &ZwpPrimarySelectionSourceV1,
        event: zwp_primary_selection_source_v1::Event,
        text: &CopyText,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_primary_selection_source_v1::Event::Send { mime_type, fd }
                if TEXT_MIMES.contains(&mime_type.as_str()) || mime_type == text.tag =>
            {
                serve_as(&mime_type, &text.text, fd);
            }
            zwp_primary_selection_source_v1::Event::Cancelled => {
                let seat = state.seats.get_mut(&text.seat);
                if let Some(primary) = seat.and_then(|seat| seat.primary.as_mut())
                    && primary
                        .source
                        .as_ref()
                        .is_some_and(|(own, _)| own == source)
                {
                    primary.source = None;
                }
                source.destroy();
            }
            _ => {}
        }
    }
}
