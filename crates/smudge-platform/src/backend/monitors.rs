//! The monitors as plain values, and where a window goes on one.

#[cfg(not(target_os = "linux"))]
use dpi::Position;
use dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use smudge_core::geometry::{Point, Size};
use smudge_core::window::{Output, OutputId};
#[cfg(not(target_os = "linux"))]
use winit::monitor::MonitorHandle;

/// A monitor as the windowing library describes it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Monitor {
    /// What the window system calls it.
    pub(crate) name: Option<String>,
    /// Its top left corner on the desktop.
    pub(crate) corner: PhysicalPosition<i32>,
    /// How many pixels it shows.
    pub(crate) size: PhysicalSize<u32>,
    /// The physical pixels per logical pixel.
    pub(crate) scale: f64,
    /// How often it shows a new picture, in thousandths of a hertz.
    pub(crate) refresh_rate: Option<u32>,
}

impl Monitor {
    #[cfg(not(target_os = "linux"))]
    /// Reads everything about a monitor at once. On Windows the windowing
    /// library panics when the monitor has just gone, so ask only for one that
    /// it listed a moment ago.
    pub(super) fn read(handle: &MonitorHandle) -> Monitor {
        let mode = handle.current_video_mode();
        Monitor {
            name: handle.name().map(Into::into),
            corner: handle.position().unwrap_or_default(),
            size: mode.map(|mode| mode.size()).unwrap_or_default(),
            scale: handle.scale_factor(),
            refresh_rate: mode.and_then(|mode| Some(mode.refresh_rate_millihertz()?.get())),
        }
    }

    /// Returns where the logical position `point` is on this monitor, or
    /// `None` when it is outside.
    fn holds(&self, point: Point) -> Option<Place> {
        let place = Place {
            logical: LogicalPosition::new(point.x.into(), point.y.into()),
            scale: self.scale,
        };
        let inside = |at: f64, start: i32, length: u32| {
            let at = (at * self.scale).round();
            at >= f64::from(start) && at < f64::from(start) + f64::from(length)
        };
        let usable = self.scale.is_finite() && self.scale > 0.0;
        (usable
            && inside(place.logical.x, self.corner.x, self.size.width)
            && inside(place.logical.y, self.corner.y, self.size.height))
        .then_some(place)
    }

    /// Returns where a window whose frame has the logical size `size` starts
    /// in the middle. A larger one starts at the corner, so that its title bar
    /// shows.
    pub(crate) fn middle(&self, size: LogicalSize<f64>) -> Place {
        let corner: LogicalPosition<f64> = self.corner.to_logical(self.scale);
        let room: LogicalSize<f64> = self.size.to_logical(self.scale);
        Place {
            logical: LogicalPosition::new(
                corner.x + (room.width - size.width).max(0.0) / 2.0,
                corner.y + (room.height - size.height).max(0.0) / 2.0,
            ),
            scale: self.scale,
        }
    }

    fn describe(&self, id: OutputId) -> Output {
        let corner: LogicalPosition<f32> = self.corner.to_logical(self.scale);
        let size: LogicalSize<f32> = self.size.to_logical(self.scale);
        let mut output = Output::new(id);
        output.name.clone_from(&self.name);
        output.position = Point {
            x: corner.x,
            y: corner.y,
        };
        output.size = Size::new(size.width, size.height);
        output.scale = self.scale as f32;
        output.refresh_rate = self.refresh_rate.map(|rate| rate as f32 / 1_000.0);
        output
    }
}

/// Where a window starts on the desktop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    /// The position in the logical pixels of the monitor it is on.
    logical: LogicalPosition<f64>,
    /// The scale of that monitor.
    scale: f64,
}

impl Place {
    /// Returns the position on a desktop whose monitors share one space of
    /// physical pixels, as on X11 and Windows.
    pub(crate) fn physical(self) -> PhysicalPosition<i32> {
        let place: PhysicalPosition<f64> = self.logical.to_physical(self.scale);
        PhysicalPosition::new(place.x.round() as i32, place.y.round() as i32)
    }

    /// Returns the position as the windowing library counts it.
    ///
    /// The monitors of a Mac share one space of logical pixels. There the
    /// windowing library would divide a physical position by the scale the
    /// window has now, which can be that of another monitor.
    #[cfg(not(target_os = "linux"))]
    pub(super) fn position(self) -> Position {
        if cfg!(target_os = "macos") {
            self.logical.into()
        } else {
            self.physical().into()
        }
    }
}

/// The monitors that are connected, each with what the windowing library calls
/// it, `H`.
pub(crate) struct Monitors<H>(Vec<(OutputId, H, Monitor)>);

impl<H> Default for Monitors<H> {
    fn default() -> Monitors<H> {
        Monitors(Vec::new())
    }
}

impl<H: PartialEq> Monitors<H> {
    /// Takes the monitors there are now, without those of no size. On Wayland
    /// a new one is listed before the compositor described it.
    ///
    /// One keeps its id as long as both its handle and its name stay. On X11
    /// the handle alone names the part of the graphics card that drives a
    /// monitor, which can drive another one later.
    pub(crate) fn follow(&mut self, now: impl Iterator<Item = (H, Monitor)>) {
        let described = now.filter(|(_, one)| one.size.width > 0 && one.size.height > 0);
        let named = described.map(|(handle, monitor)| {
            let mut known = self.0.iter();
            let same = known.find(|(_, old, was)| *old == handle && was.name == monitor.name);
            let id = same.map_or_else(OutputId::unique, |(id, ..)| *id);
            (id, handle, monitor)
        });
        self.0 = named.collect();
    }

    /// Describes the monitors for the app.
    pub(crate) fn outputs(&self) -> Vec<Output> {
        let each = self.0.iter();
        each.map(|(id, _, monitor)| monitor.describe(*id)).collect()
    }

    /// Returns the id of the monitor that the windowing library calls
    /// `handle`.
    #[cfg(any(test, not(target_os = "linux")))]
    pub(crate) fn id(&self, handle: &H) -> Option<OutputId> {
        let found = self.0.iter().find(|(_, known, _)| known == handle);
        found.map(|(id, ..)| *id)
    }

    /// Returns the id of the monitor that shows most of a window whose frame has
    /// its top left corner at `corner`, or `None` when no monitor shows it.
    pub(crate) fn under(
        &self,
        corner: PhysicalPosition<i32>,
        size: PhysicalSize<u32>,
    ) -> Option<OutputId> {
        let shared = |from: i32, length: u32, start: i32, room: u32| {
            let end = |at: i32, length: u32| i64::from(at) + i64::from(length);
            let end = end(from, length).min(end(start, room));
            (end - i64::from(from.max(start))).max(0)
        };
        let each = self.0.iter().map(|(id, _, one)| {
            let across = shared(corner.x, size.width, one.corner.x, one.size.width);
            let down = shared(corner.y, size.height, one.corner.y, one.size.height);
            (across.saturating_mul(down), *id)
        });
        let most = each.reduce(|most, one| if one.0 > most.0 { one } else { most });
        most.filter(|(area, _)| *area > 0).map(|(_, id)| id)
    }

    /// Returns the monitor `id` while it is connected.
    pub(crate) fn find(&self, id: OutputId) -> Option<(&H, &Monitor)> {
        let found = self.0.iter().find(|(known, ..)| *known == id);
        found.map(|(_, handle, monitor)| (handle, monitor))
    }

    /// Returns the first monitor.
    #[cfg(all(feature = "x11", target_os = "linux"))]
    pub(crate) fn first(&self) -> Option<(&H, &Monitor)> {
        self.0.first().map(|(_, handle, monitor)| (handle, monitor))
    }

    /// Returns where a window opens that asks for `position` and for the
    /// monitor `output`, or `None` when the window system decides.
    ///
    /// The frame of the window has the logical size `size`. A position on the
    /// monitor it asks for counts, and otherwise it opens in the middle of
    /// that one. Without a monitor the position counts where exactly one
    /// monitor has it.
    pub(crate) fn place(
        &self,
        position: Option<Point>,
        output: Option<OutputId>,
        size: LogicalSize<f64>,
    ) -> Option<Place> {
        if let Some((_, monitor)) = output.and_then(|output| self.find(output)) {
            let wished = position.and_then(|position| monitor.holds(position));
            return Some(wished.unwrap_or_else(|| monitor.middle(size)));
        }
        let position = position?;
        let each = self.0.iter();
        let mut places = each.filter_map(|(_, _, monitor)| monitor.holds(position));
        let first = places.next()?;
        places
            .all(|other| other.physical() == first.physical())
            .then_some(first)
    }
}

#[cfg(test)]
#[path = "monitors_tests.rs"]
mod tests;
