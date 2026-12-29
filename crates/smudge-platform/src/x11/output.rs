//! The monitors, and how large things are on them.

/// How many bytes of the resources of the server are read. They are a text that any
/// program can write.
pub(super) const RESOURCES: u32 = 1 << 20;

/// The dots per inch of a monitor that shows everything in its own size.
const PLAIN_DPI: f32 = 96.0;

/// Returns the scale that the resolution for text in the `resources` of the server
/// stands for, if they have a sensible one.
pub(super) fn text_scale(resources: &[u8]) -> Option<f32> {
    let mut lines = resources.split(|byte| *byte == b'\n');
    let dpi = lines.find_map(|line| {
        let line = str::from_utf8(line).ok()?;
        let (name, value) = line.split_once(':')?;
        (name.trim() == "Xft.dpi").then(|| value.trim().parse::<f32>().ok())?
    })?;
    let scale = dpi / PLAIN_DPI;
    (0.25..=20.0).contains(&scale).then_some(scale)
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
