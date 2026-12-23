//! The keyboard of the input method, through which it hands back the keys that
//! it has no use for and types others.

use std::fs::File;
use std::os::unix::fs::FileExt;

use smithay::input::keyboard::{KeyboardTarget, Keycode, ModifiersState, SerializedMods};
use smithay::reexports::wayland_protocols_misc::zwp_virtual_keyboard_v1::server::zwp_virtual_keyboard_manager_v1::{
    self, ZwpVirtualKeyboardManagerV1,
};
use smithay::reexports::wayland_protocols_misc::zwp_virtual_keyboard_v1::server::zwp_virtual_keyboard_v1::{
    self, ZwpVirtualKeyboardV1,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_keyboard::KeymapFormat;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::utils::SERIAL_COUNTER;

use crate::Compositor;
use crate::input_method::is_trusted;

/// Whether a file has the keymap of the compositor, with or without the zero
/// at its end. The file is read and never mapped, because a program can cut it
/// short at any time.
fn has_keymap(file: File, size: u32, keymap: &str) -> bool {
    let size = size as usize;
    if size.wrapping_sub(keymap.len()) > 1 {
        return false;
    }
    let mut read = vec![0; size];
    let is_read = file.read_exact_at(&mut read, 0).is_ok();
    is_read
        && read
            .strip_prefix(keymap.as_bytes())
            .is_some_and(|end| end.iter().all(|byte| *byte == 0))
}

impl GlobalDispatch<ZwpVirtualKeyboardManagerV1, ()> for Compositor {
    fn bind(
        _: &mut Compositor,
        _: &DisplayHandle,
        _: &Client,
        manager: New<ZwpVirtualKeyboardManagerV1>,
        (): &(),
        init: &mut DataInit<'_, Compositor>,
    ) {
        init.init(manager, ());
    }

    fn can_view(client: Client, (): &()) -> bool {
        is_trusted(&client)
    }
}

impl Dispatch<ZwpVirtualKeyboardManagerV1, ()> for Compositor {
    fn request(
        compositor: &mut Compositor,
        _: &Client,
        _: &ZwpVirtualKeyboardManagerV1,
        request: zwp_virtual_keyboard_manager_v1::Request,
        (): &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, Compositor>,
    ) {
        if let zwp_virtual_keyboard_manager_v1::Request::CreateVirtualKeyboard { id, .. } = request
        {
            let keyboard = init.init(id, ());
            compositor.input_method.keyboards.push((keyboard, None));
        }
    }
}

/// The keys go through the seat, as those of the user do, so that every client
/// hears of the same ones. The seat has one keymap, so a keyboard with another
/// one types nothing.
impl Dispatch<ZwpVirtualKeyboardV1, ()> for Compositor {
    fn request(
        compositor: &mut Compositor,
        _: &Client,
        object: &ZwpVirtualKeyboardV1,
        request: zwp_virtual_keyboard_v1::Request,
        (): &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Compositor>,
    ) {
        use zwp_virtual_keyboard_v1::{Error, Request};

        let method = &mut compositor.input_method;
        let mut keyboards = method.keyboards.iter_mut();
        let Some((_, has_ours)) = keyboards.find(|(keyboard, _)| keyboard == object) else {
            return;
        };
        match request {
            Request::Keymap { format, fd, size } => {
                let is_ours = format == KeymapFormat::XkbV1 as u32
                    && has_keymap(File::from(fd), size, &method.keymap);
                if !is_ours {
                    eprintln!("the input method types with a keymap of its own, which is ignored");
                }
                *has_ours = Some(is_ours);
            }
            Request::Key { .. } | Request::Modifiers { .. } if has_ours.is_none() => {
                object.post_error(Error::NoKeymap, "there is no keymap yet");
            }
            Request::Key { time, key, state } if *has_ours == Some(true) => {
                if let Some(code) = key.checked_add(8) {
                    compositor.typed_key(object, Keycode::new(code), state == 1, time);
                }
            }
            Request::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
            } if *has_ours == Some(true) => {
                let keyboard = compositor.seat.get_keyboard();
                if let Some(client) = keyboard.and_then(|keyboard| keyboard.current_focus()) {
                    let held = ModifiersState {
                        serialized: SerializedMods {
                            depressed: mods_depressed,
                            latched: mods_latched,
                            locked: mods_locked,
                            layout_effective: group,
                        },
                        ..ModifiersState::default()
                    };
                    let serial = SERIAL_COUNTER.next_serial();
                    let seat = compositor.seat.clone();
                    KeyboardTarget::modifiers(&client, &seat, compositor, held, serial);
                }
            }
            _ => {}
        }
    }

    fn destroyed(compositor: &mut Compositor, _: ClientId, object: &ZwpVirtualKeyboardV1, (): &()) {
        let keyboards = &mut compositor.input_method.keyboards;
        keyboards.retain(|(keyboard, _)| keyboard != object);
        compositor.release_typed(object);
    }
}
