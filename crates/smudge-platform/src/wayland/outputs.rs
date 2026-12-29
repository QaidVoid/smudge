//! The monitors, as the compositor describes them.

use smudge_core::geometry::{Point, Size};
use smudge_core::window::{Output, OutputId};
use wayland_client::protocol::wl_output::{self, Transform, WlOutput};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_v1::{self, ZxdgOutputV1};

use super::State;

/// How many steps of [`Monitor::scale`] make up a whole logical pixel.
pub(super) const SCALE_STEPS: u32 = 120;

/// What the compositor has said about a monitor so far.
#[derive(Default)]
struct Draft {
    name: Option<String>,
    corner: (i32, i32),
    /// The size in logical pixels, from a compositor that tells it.
    logical: Option<(i32, i32)>,
    /// The size in physical pixels before the monitor is turned.
    mode: (i32, i32),
    /// The refresh rate in thousandths of a hertz, or zero.
    refresh: i32,
    turned: bool,
    /// The scale as a whole number, rounded up.
    whole_scale: i32,
}

/// A monitor that is connected.
struct Monitor {
    /// The number of the monitor's global.
    global: u32,
    handle: WlOutput,
    details: Option<ZxdgOutputV1>,
    id: OutputId,
    draft: Draft,
    /// The scale in steps of 1/[`SCALE_STEPS`].
    scale: u32,
    /// The whole description, once there is one.
    output: Option<Output>,
}

impl Monitor {
    /// Takes the description that is complete now.
    fn describe(&mut self) {
        let draft = &self.draft;
        let (width, height) = if draft.turned {
            (draft.mode.1, draft.mode.0)
        } else {
            draft.mode
        };
        if width <= 0 || height <= 0 {
            return;
        }
        let whole = draft.whole_scale.clamp(1, 64);
        let (logical_width, logical_height) = draft
            .logical
            .filter(|size| size.0 > 0 && size.1 > 0)
            .unwrap_or((width / whole, height / whole));
        let ratio = f64::from(width) / f64::from(logical_width.max(1));
        self.scale = (ratio * f64::from(SCALE_STEPS)).round() as u32;
        let mut output = Output::new(self.id);
        output.name.clone_from(&draft.name);
        output.position = Point {
            x: draft.corner.0 as f32,
            y: draft.corner.1 as f32,
        };
        output.size = Size::new(logical_width as f32, logical_height as f32);
        output.scale = self.scale as f32 / SCALE_STEPS as f32;
        output.refresh_rate = (draft.refresh > 0).then_some(draft.refresh as f32 / 1_000.0);
        self.output = Some(output);
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        if let Some(details) = &self.details {
            details.destroy();
        }
        if self.handle.version() >= wl_output::REQ_RELEASE_SINCE {
            self.handle.release();
        }
    }
}

/// The monitors that are connected.
#[derive(Default)]
pub(super) struct Outputs {
    monitors: Vec<Monitor>,
    /// Whether they are others than the app knows.
    changed: bool,
}

impl Outputs {
    /// Adds the monitor of the global numbered `global`, which waits for its
    /// description.
    pub(super) fn add(&mut self, global: u32, handle: WlOutput, details: Option<ZxdgOutputV1>) {
        self.monitors.push(Monitor {
            global,
            handle,
            details,
            id: OutputId::unique(),
            draft: Draft::default(),
            scale: SCALE_STEPS,
            output: None,
        });
    }

    /// Drops the monitor of the global numbered `global`, if it is one.
    pub(super) fn remove(&mut self, global: u32) {
        let before = self.monitors.len();
        self.monitors.retain(|monitor| monitor.global != global);
        self.changed |= self.monitors.len() < before;
    }

    /// Returns whether the monitors changed since the last call.
    pub(super) fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Describes the monitors for the app.
    pub(super) fn list(&self) -> Vec<Output> {
        let each = self.monitors.iter();
        each.filter_map(|monitor| monitor.output.clone()).collect()
    }

    /// Returns the size in logical pixels of the monitor `id`, or that of
    /// another one while nobody knows it.
    pub(super) fn room(&self, id: Option<OutputId>) -> Size {
        let mut each = self.monitors.iter();
        let found = each.find(|monitor| Some(monitor.id) == id);
        let found = found.or(self.monitors.first());
        let output = found.and_then(|monitor| monitor.output.as_ref());
        output.map_or(Size::default(), |output| output.size)
    }

    /// Returns the protocol object of the monitor `id` while it is connected.
    pub(super) fn handle(&self, id: OutputId) -> Option<&WlOutput> {
        let mut each = self.monitors.iter();
        each.find(|monitor| monitor.id == id)
            .map(|monitor| &monitor.handle)
    }

    /// Returns the name of the monitor behind `handle`.
    pub(super) fn id(&self, handle: &WlOutput) -> Option<OutputId> {
        let mut each = self.monitors.iter();
        each.find(|monitor| monitor.handle == *handle)
            .map(|monitor| monitor.id)
    }

    /// Returns how often the monitor behind `handle` shows a new picture, in thousandths
    /// of a hertz, if it says so.
    pub(super) fn refresh_rate(&self, handle: &WlOutput) -> Option<u32> {
        let mut each = self.monitors.iter();
        let monitor = each.find(|monitor| monitor.handle == *handle)?;
        u32::try_from(monitor.draft.refresh).ok()
    }

    /// Returns the scale of the monitor `id`, or that of the only one, in steps
    /// of 1/[`SCALE_STEPS`].
    pub(super) fn likely_scale(&self, id: Option<OutputId>) -> Option<u32> {
        let mut each = self.monitors.iter();
        match each.find(|monitor| Some(monitor.id) == id) {
            Some(monitor) => Some(monitor.scale),
            None if self.monitors.len() == 1 => Some(self.monitors[0].scale),
            None => None,
        }
    }

    /// Returns the largest scale among all monitors, rounded up to a whole one.
    pub(super) fn largest_scale(&self) -> u32 {
        let scales = self.monitors.iter().map(|monitor| monitor.scale);
        scales.max().unwrap_or(SCALE_STEPS).div_ceil(SCALE_STEPS)
    }

    /// Returns the largest whole scale among the monitors `shown`.
    pub(super) fn whole_scale(&self, shown: &[WlOutput]) -> Option<u32> {
        let each = self.monitors.iter();
        let on = each.filter(|monitor| shown.contains(&monitor.handle));
        on.map(|monitor| monitor.draft.whole_scale.clamp(1, 64).unsigned_abs())
            .max()
    }

    fn monitor(&mut self, global: u32) -> Option<&mut Monitor> {
        let mut each = self.monitors.iter_mut();
        each.find(|monitor| monitor.global == global)
    }

    fn describe(&mut self, global: u32) {
        if let Some(monitor) = self.monitor(global) {
            monitor.describe();
            self.changed = true;
        }
    }
}

impl Dispatch<WlOutput, u32> for State {
    fn event(
        state: &mut Self,
        output: &WlOutput,
        event: wl_output::Event,
        global: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut outputs = state.0.outputs.borrow_mut();
        if matches!(event, wl_output::Event::Done) {
            return outputs.describe(*global);
        }
        let Some(monitor) = outputs.monitor(*global) else {
            return;
        };
        let draft = &mut monitor.draft;
        match event {
            wl_output::Event::Geometry {
                x, y, transform, ..
            } => {
                if monitor.details.is_none() {
                    draft.corner = (x, y);
                }
                draft.turned = matches!(
                    transform,
                    WEnum::Value(
                        Transform::_90
                            | Transform::_270
                            | Transform::Flipped90
                            | Transform::Flipped270
                    )
                );
            }
            wl_output::Event::Mode {
                flags: WEnum::Value(flags),
                width,
                height,
                refresh,
            } if flags.contains(wl_output::Mode::Current) => {
                draft.mode = (width, height);
                draft.refresh = refresh;
            }
            wl_output::Event::Scale { factor } => draft.whole_scale = factor,
            wl_output::Event::Name { name } => draft.name = Some(name),
            _ => {}
        }
        // The first version never says that a description is complete.
        if output.version() < wl_output::EVT_DONE_SINCE {
            outputs.describe(*global);
        }
    }
}

impl Dispatch<ZxdgOutputV1, u32> for State {
    fn event(
        state: &mut Self,
        _: &ZxdgOutputV1,
        event: zxdg_output_v1::Event,
        global: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut outputs = state.0.outputs.borrow_mut();
        let Some(monitor) = outputs.monitor(*global) else {
            return;
        };
        match event {
            zxdg_output_v1::Event::LogicalPosition { x, y } => monitor.draft.corner = (x, y),
            zxdg_output_v1::Event::LogicalSize { width, height } => {
                monitor.draft.logical = Some((width, height));
            }
            zxdg_output_v1::Event::Name { name } => monitor.draft.name = Some(name),
            // Later versions leave this to the monitor itself.
            zxdg_output_v1::Event::Done => outputs.describe(*global),
            _ => {}
        }
    }
}
