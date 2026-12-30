//! The graphics cards and the input devices of a seat, as the kernel lists them.

use std::fs;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use rustix::fs::OFlags;

/// The seat of a machine that has one.
const FIRST_SEAT: &str = "seat0";

/// A device that is there, which nobody opened yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Node {
    pub(super) path: PathBuf,
    /// Its major and its minor number.
    pub(super) number: (u32, u32),
}

impl Node {
    /// Opens the device, which only a program may that has the permission. Its reads
    /// never wait.
    pub(super) fn open(&self) -> io::Result<OwnedFd> {
        let flags = OFlags::NONBLOCK | OFlags::NOCTTY;
        let mut options = fs::OpenOptions::new();
        options.read(true).write(true);
        options.custom_flags(flags.bits().cast_signed());
        Ok(options.open(&self.path)?.into())
    }
}

/// Where the kernel and the device manager say what is there.
pub(super) struct Machine {
    /// The folder of the kernel's classes.
    pub(super) classes: PathBuf,
    /// The folder of what the device manager knows of each device.
    pub(super) known: PathBuf,
    pub(super) devices: PathBuf,
    pub(super) seat: String,
}

impl Machine {
    /// Describes this machine, with the seat that the environment names.
    pub(super) fn here() -> Machine {
        let seat = std::env::var("XDG_SEAT").ok();
        Machine {
            classes: "/sys/class".into(),
            known: "/run/udev/data".into(),
            devices: "/dev".into(),
            seat: seat
                .filter(|seat| !seat.is_empty())
                .unwrap_or_else(|| FIRST_SEAT.into()),
        }
    }

    /// Returns the cards of the seat, best first: the one with the monitor `connector`
    /// if that is given, those with any monitor, and among equal ones the card that the
    /// machine starts with.
    pub(super) fn cards(&self, connector: Option<&str>) -> Vec<Node> {
        let mut cards = self.nodes("drm", "card", "dri");
        cards.sort_by_cached_key(|(name, _)| {
            let monitors = self.monitors(name);
            let named =
                connector.is_some_and(|connector| monitors.iter().any(|one| one == connector));
            let first = self.classes.join("drm").join(name).join("device/boot_vga");
            let first = fs::read_to_string(first).is_ok_and(|text| text.trim() == "1");
            (!named, monitors.is_empty(), !first)
        });
        cards.into_iter().map(|(_, node)| node).collect()
    }

    /// Returns the input devices of the seat.
    pub(super) fn inputs(&self) -> Vec<Node> {
        let inputs = self.nodes("input", "event", "input").into_iter();
        inputs.map(|(_, node)| node).collect()
    }

    /// Returns the connectors of `card` that have a monitor.
    fn monitors(&self, card: &str) -> Vec<String> {
        let folder = self.classes.join("drm");
        let connectors = names(&folder).into_iter().filter_map(|name| {
            let connector = name.strip_prefix(card)?.strip_prefix('-')?.to_owned();
            let status = fs::read_to_string(folder.join(&name).join("status")).ok()?;
            (status.trim() == "connected").then_some(connector)
        });
        connectors.collect()
    }

    /// Returns the devices of `class` whose names are `prefix` and a number, by that
    /// number.
    fn nodes(&self, class: &str, prefix: &str, folder: &str) -> Vec<(String, Node)> {
        let mut found: Vec<(u32, String, Node)> = Vec::new();
        for name in names(&self.classes.join(class)) {
            let place = name.strip_prefix(prefix).and_then(|end| end.parse().ok());
            let number = fs::read_to_string(self.classes.join(class).join(&name).join("dev"));
            let (Some(place), Some(number)) = (place, number.ok().as_deref().and_then(numbers))
            else {
                continue;
            };
            if self.seat_of(number) == self.seat {
                let path = self.devices.join(folder).join(&name);
                found.push((place, name, Node { path, number }));
            }
        }
        found.sort_by_key(|(place, ..)| *place);
        let found = found.into_iter();
        found.map(|(_, name, node)| (name, node)).collect()
    }

    fn seat_of(&self, (major, minor): (u32, u32)) -> String {
        let known = fs::read_to_string(self.known.join(format!("c{major}:{minor}")));
        let known = known.unwrap_or_default();
        let seat = known
            .lines()
            .find_map(|line| line.strip_prefix("E:ID_SEAT="));
        seat.unwrap_or(FIRST_SEAT).to_owned()
    }
}

fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

/// Reads a text such as `226:0`.
fn numbers(text: &str) -> Option<(u32, u32)> {
    let (major, minor) = text.trim().split_once(':')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

#[cfg(test)]
#[path = "nodes_tests.rs"]
mod tests;
