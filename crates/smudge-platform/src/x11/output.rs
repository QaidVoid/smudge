//! The monitors, and how large things are on them.

use smudge_core::window::OutputId;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use x11rb::connection::Connection as _;
use x11rb::protocol::randr::{self, ConnectionExt as _, ModeFlag, ModeInfo, MonitorInfo};
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, Window,
};

use super::{Shell, settings};
use crate::backend::monitors::Monitor;

/// How many bytes of the resources of the server and of the settings of the desktop
/// are read. Any program can write them.
pub(super) const LONGEST: u32 = 1 << 20;

/// How many monitors and how many parts of the graphics card that drive them are
/// looked at.
const MOST: usize = 64;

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

/// Returns the scale that `dpi` dots per inch stand for, if that is a sensible one.
fn scale_of(dpi: f32) -> Option<f32> {
    let scale = dpi / PLAIN_DPI;
    (0.25..=20.0).contains(&scale).then_some(scale)
}

/// Returns the scale that the resolution for text in the `resources` of the server
/// stands for, if they have a sensible one.
pub(super) fn text_scale(resources: &[u8]) -> Option<f32> {
    scale_of(resource(resources, "Xft.dpi")?.parse().ok()?)
}

/// Returns the scale that the `settings` of the desktop ask for, if they do.
fn desktop_scale(settings: &[u8]) -> Option<f32> {
    let dpi = settings::number(settings, b"Xft/DPI")?;
    scale_of(dpi as f32 / 1024.0)
}

/// Returns the scale of a monitor of `size` pixels on `room` millimeters, in twelfths.
/// One that does not know how large it is has the scale 1.
fn measured_scale(size: (u16, u16), room: (u32, u32)) -> f32 {
    let pixels = f32::from(size.0) * f32::from(size.1);
    let room = room.0 as f32 * room.1 as f32;
    let per_inch = (pixels / room).sqrt() * 25.4;
    let scale = (per_inch * 12.0 / PLAIN_DPI).round() / 12.0;
    if (1.0..=20.0).contains(&scale) {
        scale
    } else {
        1.0
    }
}

/// Returns how often a monitor in `mode` shows a new picture, in thousandths of a
/// hertz.
fn refresh_rate(mode: &ModeInfo) -> Option<u32> {
    let mut dots = u64::from(mode.htotal) * u64::from(mode.vtotal);
    if mode.mode_flags.contains(ModeFlag::DOUBLE_SCAN) {
        dots *= 2;
    }
    let mut rate = (u64::from(mode.dot_clock) * 1000).checked_div(dots)?;
    if mode.mode_flags.contains(ModeFlag::INTERLACE) {
        rate *= 2;
    }
    u32::try_from(rate).ok().filter(|rate| *rate > 0)
}

impl Shell {
    /// Returns the scale of the monitor `output`, or that of the first one.
    pub(super) fn scale_on(&self, output: Option<OutputId>) -> f32 {
        let monitors = self.monitors.borrow();
        let found = output.and_then(|output| monitors.find(output));
        let found = found.or_else(|| monitors.first());
        let scale = found.map(|(_, monitor)| monitor.scale as f32);
        scale.or(self.chosen_scale()).unwrap_or(1.0)
    }

    /// Returns the scale that the person chose for every monitor.
    fn chosen_scale(&self) -> Option<f32> {
        self.desktop_scale.get().or(self.text_scale.get())
    }

    /// Reads the settings of the desktop from the window that has them.
    pub(super) fn read_settings(&self) {
        let name = self.atoms._XSETTINGS_SETTINGS;
        let read = |window: Window| {
            let sent = self
                .connection
                .get_property(false, window, name, name, 0, LONGEST / 4);
            Some(sent.ok()?.reply().ok()?.value)
        };
        let settings = self.settings.and_then(read);
        let scale = settings.and_then(|settings| desktop_scale(&settings));
        self.desktop_scale.set(scale);
    }

    /// Reads the resolution for text again, which somebody changed.
    pub(super) fn read_resources(&self) {
        let kinds = (AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING);
        let sent = self
            .connection
            .get_property(false, self.root, kinds.0, kinds.1, 0, LONGEST / 4);
        if let Some(resources) = sent.ok().and_then(|sent| sent.reply().ok()) {
            self.text_scale.set(text_scale(&resources.value));
        }
    }

    /// Asks which monitors there are.
    pub(super) fn ask_for_monitors(&self) {
        let now = self.list_monitors().unwrap_or_default();
        self.monitors.borrow_mut().follow(now.into_iter());
    }

    fn list_monitors(&self) -> Option<Vec<(u32, Monitor)>> {
        if !self.has_monitors {
            return None;
        }
        let connection = &self.connection;
        let monitors = connection.randr_get_monitors(self.root, true).ok()?;
        let resources = connection
            .randr_get_screen_resources_current(self.root)
            .ok()?;
        let mut monitors = monitors.reply().ok()?.monitors;
        monitors.truncate(MOST);
        monitors.sort_by_key(|monitor| !monitor.primary);
        let asked = monitors
            .iter()
            .map(|monitor| connection.get_atom_name(monitor.name).ok());
        let asked: Vec<_> = asked.collect();
        let resources = resources.reply().ok();
        let parts = resources.iter().flat_map(|own| {
            let parts = own.crtcs.iter().take(MOST);
            parts.filter_map(|part| {
                connection
                    .randr_get_crtc_info(*part, own.config_timestamp)
                    .ok()
            })
        });
        let parts: Vec<_> = parts.collect();
        let parts = parts.into_iter().filter_map(|part| part.reply().ok());
        let rates: Vec<(Vec<randr::Output>, Option<u32>)> = parts
            .map(|part| {
                let mut modes = resources.iter().flat_map(|own| &own.modes);
                let mode = modes.find(|mode| mode.id == part.mode);
                (part.outputs, mode.and_then(refresh_rate))
            })
            .collect();
        let chosen = self.chosen_scale();
        let names = asked.into_iter().map(|asked| {
            let name = asked?.reply().ok()?.name;
            Some(String::from_utf8_lossy(&name).into_owned())
        });
        let describe = |(monitor, name): (MonitorInfo, Option<String>)| {
            let drives = |outputs: &[randr::Output]| {
                let mut outputs = outputs.iter();
                outputs.any(|output| monitor.outputs.contains(output))
            };
            let rate = rates.iter().find(|(outputs, _)| drives(outputs));
            let size = (monitor.width, monitor.height);
            let room = (monitor.width_in_millimeters, monitor.height_in_millimeters);
            let own = Monitor {
                name,
                corner: PhysicalPosition::new(monitor.x.into(), monitor.y.into()),
                size: PhysicalSize::new(size.0.into(), size.1.into()),
                scale: chosen.unwrap_or_else(|| measured_scale(size, room)).into(),
                refresh_rate: rate.and_then(|(_, rate)| *rate),
            };
            (monitor.name, own)
        };
        Some(monitors.into_iter().zip(names).map(describe).collect())
    }

    /// Asks the server to tell when the monitors and the settings change.
    pub(super) fn follow_desktop(&self) {
        let connection = &self.connection;
        if self.has_monitors {
            let mask = randr::NotifyMask::SCREEN_CHANGE
                | randr::NotifyMask::CRTC_CHANGE
                | randr::NotifyMask::OUTPUT_CHANGE;
            let _ = connection.randr_select_input(self.root, mask);
        }
        // A program that starts to put the windows together says so to the root window.
        let hears = EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY;
        let hears = ChangeWindowAttributesAux::new().event_mask(hears);
        for window in [Some(self.root), self.settings].into_iter().flatten() {
            let _ = connection.change_window_attributes(window, &hears);
        }
        let _ = connection.flush();
    }
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
