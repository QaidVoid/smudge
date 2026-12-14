//! The settings portal's reply and signal bodies. A missing or malformed
//! value is not a change. A complete out-of-range accent is a change back
//! to the desktop's default.

use smudge_core::geometry::Color;

/// The namespace the settings portal uses for desktop preferences.
pub(crate) const APPEARANCE: &str = "org.freedesktop.appearance";

/// The user's light or dark preference.
pub(crate) const COLOR_SCHEME: &str = "color-scheme";

/// The user's choice of an accent, if any.
pub(crate) const ACCENT_COLOR: &str = "accent-color";

/// The user's contrast preference.
pub(crate) const CONTRAST: &str = "contrast";

/// The user's motion preference.
pub(crate) const REDUCED_MOTION: &str = "reduced-motion";

/// A complete setting of the expected type for its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Setting {
    /// The unsigned scheme preference.
    Scheme(u32),
    /// The chosen opaque sRGB color, or no preference.
    Accent(Option<Color>),
    /// Whether the desktop asks for more contrast.
    Contrast(bool),
    /// The unsigned motion preference.
    Motion(u32),
}

impl Setting {
    /// The portal key for this value.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Scheme(_) => COLOR_SCHEME,
            Self::Accent(_) => ACCENT_COLOR,
            Self::Contrast(_) => CONTRAST,
            Self::Motion(_) => REDUCED_MOTION,
        }
    }
}

/// Decodes a reply to ReadOne, or to Read with its extra variant wrapper.
pub(super) fn reply(bytes: &[u8], big_endian: bool, key: &str, wrapped: bool) -> Option<Setting> {
    let mut cursor = Cursor::over(bytes, big_endian);
    if wrapped && cursor.signature()? != "v" {
        return None;
    }
    cursor.setting(key)
}

/// Decodes a SettingChanged body for a recognized appearance key.
pub(super) fn change(bytes: &[u8], big_endian: bool) -> Option<Setting> {
    let mut cursor = Cursor::over(bytes, big_endian);
    if cursor.string()? != APPEARANCE {
        return None;
    }
    let key = cursor.string()?;
    cursor.setting(key)
}

/// Reads the arguments of one message body out of the bytes the message
/// carried, keeping to the alignments the protocol fixes per type.
pub(super) struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
    big_endian: bool,
}

impl<'a> Cursor<'a> {
    /// Starts a cursor over one body, whose offsets begin at zero however
    /// the message's header sat.
    pub(super) fn over(bytes: &'a [u8], big_endian: bool) -> Cursor<'a> {
        Cursor {
            bytes,
            at: 0,
            big_endian,
        }
    }

    fn align(&mut self, to: usize) {
        self.at += (to - self.at % to) % to;
    }

    fn u8(&mut self) -> Option<u8> {
        let byte = self.bytes.get(self.at).copied()?;
        self.at += 1;
        Some(byte)
    }

    fn u32(&mut self) -> Option<u32> {
        self.align(4);
        let chunk = self.bytes.get(self.at..self.at + 4)?;
        self.at += 4;
        let chunk: [u8; 4] = chunk.try_into().expect("the slice holds the integer");
        Some(if self.big_endian {
            u32::from_be_bytes(chunk)
        } else {
            u32::from_le_bytes(chunk)
        })
    }

    fn double(&mut self) -> Option<f64> {
        self.align(8);
        let chunk = self.bytes.get(self.at..self.at + 8)?.try_into().ok()?;
        self.at += 8;
        Some(if self.big_endian {
            f64::from_be_bytes(chunk)
        } else {
            f64::from_le_bytes(chunk)
        })
    }

    /// Reads one string, whose length leads and which ends in a nul byte.
    pub(super) fn string(&mut self) -> Option<&'a str> {
        let length = self.u32()? as usize;
        self.text(length)
    }

    /// Reads one type name, which leads every variant.
    fn signature(&mut self) -> Option<&'a str> {
        let length = self.u8()? as usize;
        self.text(length)
    }

    fn text(&mut self, length: usize) -> Option<&'a str> {
        let end = self.at.checked_add(length)?;
        let text = std::str::from_utf8(self.bytes.get(self.at..end)?).ok()?;
        self.at = end;
        if self.u8()? != 0 || text.contains('\0') {
            return None;
        }
        Some(text)
    }

    /// The last variant of a reply or signal. A struct and its doubles
    /// keep eight-byte alignment relative to the start of the whole body.
    pub(super) fn setting(&mut self, key: &str) -> Option<Setting> {
        let value = match (key, self.signature()?) {
            (COLOR_SCHEME, "u") => Setting::Scheme(self.u32()?),
            (REDUCED_MOTION, "u") => Setting::Motion(self.u32()?),
            (CONTRAST, "u") => Setting::Contrast(self.u32()? == 1),
            (ACCENT_COLOR, "(ddd)") => {
                let rgb = [self.double()?, self.double()?, self.double()?];
                let accent = rgb.iter().all(|c| (0.0..=1.0).contains(c)).then(|| {
                    let [r, g, b] = rgb.map(|c| (255.0 * c).round() as u8);
                    Color::rgb(r, g, b)
                });
                Setting::Accent(accent)
            }
            _ => return None,
        };
        (self.at == self.bytes.len()).then_some(value)
    }
}
