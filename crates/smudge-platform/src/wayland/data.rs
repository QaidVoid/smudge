//! The files and texts that people drag over the windows from other programs, and
//! the drags of the app itself.

use crate::backend::BackendEvent;
use crate::driver::Driver;
use crate::exchange::Hears;

use super::Shell;
use super::text_input::shown_by;

/// Tells the windows of `driver` what is dragged over them and what fell. One
/// behind the lock of the session hears of nothing. Tells the app of its own drag too.
pub(super) fn tell(shell: &Shell, driver: &mut Driver) {
    let Some(data) = &shell.data else {
        return;
    };
    let lets = |surface| shell.lock.as_ref().is_none_or(|lock| lock.lets(surface));
    let inputs = data.poll(|surface| {
        let key = shell.owner(surface);
        let surface = key.and_then(|key| shown_by(driver, key));
        let wants = surface.and_then(|surface| driver.on(surface, |_, app| Hears::of(app)));
        (surface, wants.unwrap_or_default())
    });
    data.conclude(|surface| {
        !driver.closing() && lets(surface) && driver.on(surface, |_, _| ()).is_some()
    });
    for (surface, input) in inputs.into_iter().filter(|(surface, _)| lets(*surface)) {
        if driver.closing() {
            break;
        }
        driver.event(surface, BackendEvent::Input(vec![input]));
    }
    for news in data.drag_news() {
        driver.hear_of_drag(news);
    }
}
