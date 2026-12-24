//! The monitors, and the one a window is on.

use super::*;

/// Names a monitor for as long as it is connected.
///
/// A monitor that comes back later has another name, so save
/// [`Output::name`] to find it again in the next run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OutputId(u64);

impl OutputId {
    /// Returns a name that no other monitor has. The windowing layer calls it
    /// for each monitor it finds.
    pub fn unique() -> OutputId {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        OutputId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// A monitor.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Output {
    /// Names the monitor while it is connected.
    pub id: OutputId,
    /// What the window system calls it, for example `DP-1`, if it tells.
    pub name: Option<String>,
    /// Its top left corner on the desktop, in its own logical pixels.
    ///
    /// Where the window system counts the desktop in physical pixels, as X11
    /// and Windows do, monitors with different scales can seem to overlap or to
    /// leave a gap.
    pub position: Point,
    /// Its size in logical pixels.
    ///
    /// In an app of ordinary windows on Wayland it is that of a monitor that is
    /// not turned, and it is smaller than the real one when the scale is a
    /// fraction, because the windowing library rounds [`scale`](Self::scale) up
    /// there. An app of desktop shell surfaces reads both as they are.
    pub size: Size,
    /// The physical pixels per logical pixel.
    pub scale: f32,
    /// How many times a second it shows a new picture, if that is known.
    pub refresh_rate: Option<f32>,
}

impl Output {
    /// Returns a monitor of which nothing but its name is known, for the
    /// windowing layer to fill in.
    pub fn new(id: OutputId) -> Output {
        Output {
            id,
            name: None,
            position: Point::default(),
            size: Size::default(),
            scale: 1.0,
            refresh_rate: None,
        }
    }
}

/// Reads the monitors that are connected.
///
/// A binding that reads this reruns when one comes, goes or changes. The list
/// is known while the first window is built already. It is empty on the web and
/// on Android, in a headless test and with no live application above the
/// running code.
///
/// # Examples
///
/// One window for each monitor, also for those that come later:
///
/// ```
/// use std::collections::HashMap;
///
/// use smudge_core::reactive::RenderEffect;
/// use smudge_core::widget::panel;
/// use smudge_core::window::{self, WindowAttributes};
///
/// fn a_window_on_each_monitor() {
///     let mut windows = HashMap::new();
///     RenderEffect::new(move || {
///         let mut before = std::mem::take(&mut windows);
///         for output in window::outputs() {
///             let shown = before.remove(&output.id).unwrap_or_else(|| {
///                 window::open(WindowAttributes::new().output(output.id), panel)
///             });
///             windows.insert(output.id, shown);
///         }
///         for (_, gone) in before {
///             gone.close();
///         }
///     });
/// }
/// ```
pub fn outputs() -> Vec<Output> {
    let known = running_book().and_then(|book| book.borrow().shared.borrow().outputs.clone());
    known.map(|known| known.get()).unwrap_or_default()
}

/// Reads the monitor the window is on. The window system chooses one when the
/// window reaches over several.
///
/// A binding that reads this reruns when the window moves to another monitor
/// and when that monitor changes. It is `None` where [`outputs`] is empty, and
/// as long as the window system does not tell, which can be while the window is
/// built.
pub fn output() -> Option<Output> {
    let book = running_book()?;
    let book = book.borrow();
    book.output.read(&book.root).clone()
}

/// Moves the window to the middle of a monitor. One that covers its screen
/// covers that monitor instead.
///
/// Where [`supports`] denies [`Capability::OutputPlacement`], only a window that covers
/// its screen moves. With no application above the running code, or once the
/// monitor is gone, the call does nothing.
pub fn set_output(output: OutputId) {
    queue(WindowCommand::MoveTo(output));
}

/// Returns the size of the monitor that the window of `book` is on.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn output_size(book: &WindowBook) -> Option<Size> {
    book.output.value.as_ref().map(|output| output.size)
}

/// Wakes the readers of the monitors when `outputs` are others.
pub(crate) fn report_outputs(book: &RefCell<SharedBook>, outputs: Vec<Output>) {
    let known = book.borrow().outputs.clone();
    if let Some(known) = known
        && known.read(|known| *known != outputs)
    {
        known.set(outputs);
    }
}

/// Wakes the readers of the window's monitor when it is another one or changed.
pub(crate) fn report_output(book: &RefCell<WindowBook>, output: Option<OutputId>) {
    let known = book.borrow().shared.borrow().outputs.clone();
    let output = known.and_then(|known| {
        known.read(|known| known.iter().find(|one| Some(one.id) == output).cloned())
    });
    let turned = book.borrow_mut().output.replace(output);
    if let Some(turned) = turned {
        DeferredWakes::run(|writes| {
            writes.set(&turned, turned.read(|turned| !*turned));
        });
    }
}

/// Returns the refresh rate of the window's monitor.
pub(crate) fn refresh_rate(book: &RefCell<WindowBook>) -> Option<f32> {
    let book = book.borrow();
    book.output.value.as_ref()?.refresh_rate
}
