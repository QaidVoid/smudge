//! The files that people drag over the windows from other programs.

use crate::backend::BackendEvent;
use crate::driver::Driver;

use super::Shell;
use super::text_input::shown_by;

/// Tells the windows of `driver` which files are over them and which fell.
pub(super) fn tell(shell: &Shell, driver: &mut Driver) {
    let Some(data) = &shell.data else {
        return;
    };
    let inputs = data.poll(|surface| {
        let key = shell.owner(surface);
        let surface = key.and_then(|key| shown_by(driver, key));
        let wants = surface.and_then(|surface| driver.on(surface, |_, app| app.wants_file_hover()));
        (surface, wants == Some(true))
    });
    data.conclude(|surface| !driver.closing() && driver.on(surface, |_, _| ()).is_some());
    for (surface, input) in inputs {
        if driver.closing() {
            break;
        }
        driver.event(surface, BackendEvent::Input(vec![input]));
    }
}
