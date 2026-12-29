//! The monitors, and how large things are on them.

/// How many bytes of the resources of the server are read. They are a text that any
/// program can write.
pub(super) const RESOURCES: u32 = 1 << 20;

/// The dots per inch of a monitor that shows everything in its own size.
const PLAIN_DPI: f32 = 96.0;

/// Returns what the `resources` of the server say about `name`.
pub(super) fn resource<'a>(resources: &'a [u8], name: &str) -> Option<&'a str> {
    let mut lines = resources.split(|byte| *byte == b'\n');
    lines.find_map(|line| {
        let (own, value) = str::from_utf8(line).ok()?.split_once(':')?;
        (own.trim() == name).then(|| value.trim())
    })
}

/// Returns the scale that the resolution for text in the `resources` of the server
/// stands for, if they have a sensible one.
pub(super) fn text_scale(resources: &[u8]) -> Option<f32> {
    let dpi: f32 = resource(resources, "Xft.dpi")?.parse().ok()?;
    let scale = dpi / PLAIN_DPI;
    (0.25..=20.0).contains(&scale).then_some(scale)
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
