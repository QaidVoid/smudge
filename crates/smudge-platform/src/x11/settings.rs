//! The settings that the desktop hands to every app through the server.

/// How many settings are looked at.
const MOST: u32 = 4096;

/// Reads the number called `name` from `settings`, which another program wrote.
pub(super) fn number(settings: &[u8], name: &[u8]) -> Option<i32> {
    let is_little = *settings.first()? == 0;
    let mut rest = settings.get(8..)?;
    let mut take = |length: usize| {
        let (taken, left) = rest.split_at_checked(length)?;
        rest = left;
        Some(taken)
    };
    let word = |bytes: &[u8]| {
        let bytes = bytes.try_into().ok()?;
        Some(if is_little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    };
    let half = |bytes: &[u8]| {
        let bytes = bytes.try_into().ok()?;
        Some(if is_little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    };
    for _ in 0..word(take(4)?)?.min(MOST) {
        let kind = take(2)?[0];
        let length = usize::from(half(take(2)?)?);
        let own = &take(length.next_multiple_of(4))?[..length];
        take(4)?;
        match kind {
            0 => {
                let value = word(take(4)?)?;
                if own == name {
                    return Some(value.cast_signed());
                }
            }
            1 => {
                let length = word(take(4)?)? as usize;
                take(length.checked_next_multiple_of(4)?)?;
            }
            2 => {
                take(8)?;
            }
            _ => return None,
        }
    }
    None
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
