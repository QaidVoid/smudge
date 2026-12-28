//! The files that people drag over the windows from other programs, and
//! the drags of the app itself.

use crate::backend::BackendEvent;
use crate::driver::Driver;

use super::Shell;
use super::text_input::shown_by;

/// Tells the windows of `driver` which files are over them and which fell. One
/// behind the lock of the session hears of none. Tells the app of its own drag too.
pub(super) fn tell(shell: &Shell, driver: &mut Driver) {
    let Some(data) = &shell.data else {
        return;
    };
    let lets = |surface| shell.lock.as_ref().is_none_or(|lock| lock.lets(surface));
    let inputs = data.poll(|surface| {
        let key = shell.owner(surface);
        let surface = key.and_then(|key| shown_by(driver, key));
        let wants = surface.and_then(|surface| driver.on(surface, |_, app| app.wants_file_hover()));
        (surface, wants == Some(true))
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
