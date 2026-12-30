//! Exercises the desktop portal's reply and signal bodies without a bus.

#![no_main]

use libfuzzer_sys::fuzz_target;
use smudge_core::geometry::Color;

#[path = "../../crates/smudge-platform/src/bus/settings.rs"]
mod body;
#[expect(dead_code, reason = "the bodies of settings need only a part of it")]
#[path = "../../crates/smudge-platform/src/bus/wire.rs"]
mod wire;

use wire::In;

use body::{ACCENT_COLOR, APPEARANCE, COLOR_SCHEME, CONTRAST, REDUCED_MOTION, Setting};

fuzz_target!(|bytes: &[u8]| {
    for big in [false, true] {
        let _ = body::change(In::new(bytes, big));
        for key in [ACCENT_COLOR, COLOR_SCHEME, REDUCED_MOTION, CONTRAST] {
            for wrapped in [false, true] {
                if let Some(setting) = body::reply(In::new(bytes, big), key, wrapped) {
                    assert_eq!(setting.key(), key);
                }
            }
        }
        let payload = &bytes[..bytes.len().min(25)];
        let integer = <[u8; 4]>::try_from(payload).ok().map(|raw| {
            if big {
                u32::from_be_bytes(raw)
            } else {
                u32::from_le_bytes(raw)
            }
        });
        check(
            payload,
            big,
            CONTRAST,
            b"\x01u\0",
            4,
            integer.map(|u| Setting::Contrast(u == 1)),
        );
        let accent = (payload.len() == 24).then(|| {
            let mut channels = [0_u8; 3];
            for (out, raw) in channels.iter_mut().zip(payload.chunks_exact(8)) {
                let chunk = raw.try_into().expect("a double spans eight bytes");
                let value = if big {
                    f64::from_be_bytes(chunk)
                } else {
                    f64::from_le_bytes(chunk)
                };
                if !value.is_finite() || value < 0.0 || value > 1.0 {
                    return Setting::Accent(None);
                }
                *out = (value * 255.0).round() as u8;
            }
            let [r, g, b] = channels;
            Setting::Accent(Some(Color::rgb(r, g, b)))
        });
        check(payload, big, ACCENT_COLOR, b"\x05(ddd)\0", 8, accent);
    }
});

fn check(
    payload: &[u8],
    big: bool,
    key: &str,
    signature: &[u8],
    align: usize,
    expected: Option<Setting>,
) {
    let mut wire = Vec::with_capacity(96);
    for wrapped in [false, true] {
        wire.clear();
        if wrapped {
            wire.extend_from_slice(b"\x01v\0");
        }
        wire.extend_from_slice(signature);
        wire.resize(wire.len().next_multiple_of(align), 0);
        wire.extend_from_slice(payload);
        assert_eq!(body::reply(In::new(&wire, big), key, wrapped), expected);
    }
    wire.clear();
    for text in [APPEARANCE, key] {
        wire.resize(wire.len().next_multiple_of(4), 0);
        let len = text.len() as u32;
        let bytes = if big {
            len.to_be_bytes()
        } else {
            len.to_le_bytes()
        };
        wire.extend_from_slice(&bytes);
        wire.extend_from_slice(text.as_bytes());
        wire.push(0);
    }
    wire.extend_from_slice(signature);
    wire.resize(wire.len().next_multiple_of(align), 0);
    wire.extend_from_slice(payload);
    assert_eq!(body::change(In::new(&wire, big)), expected);
}
