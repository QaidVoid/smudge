//! A window as the graphics driver wants to have it.

use std::sync::{Arc, OnceLock};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use x11rb::protocol::xproto::{Window, WindowWrapper};
use x11rb::xcb_ffi::XCBConnection;

/// The connection of the C library that the graphics driver uses, once a window needs
/// it. There is none where that library is missing.
pub(super) type DriverConnection = Arc<OnceLock<Option<XCBConnection>>>;

/// Lends a window to the graphics driver and to dialog libraries.
///
/// The backend's own connection does without the C library, so they get another one,
/// which all windows share. The window goes with this value at the latest.
pub(crate) struct LentWindow {
    window: Window,
    connection: DriverConnection,
    /// Knows the window's handle. It has a connection of its own, because it wants to
    /// own the one through which it takes the window away.
    wrapped: OnceLock<Option<WindowWrapper<XCBConnection>>>,
}

impl LentWindow {
    pub(super) fn new(window: Window, connection: &DriverConnection) -> LentWindow {
        LentWindow {
            window,
            connection: Arc::clone(connection),
            wrapped: OnceLock::new(),
        }
    }
}

fn connect() -> Option<XCBConnection> {
    XCBConnection::connect(None).ok().map(|(own, _)| own)
}

impl HasWindowHandle for LentWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let wrapped = self
            .wrapped
            .get_or_init(|| Some(WindowWrapper::for_window(connect()?, self.window)));
        let wrapped = wrapped.as_ref().ok_or(HandleError::Unavailable)?;
        wrapped.window_handle()
    }
}

impl HasDisplayHandle for LentWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        let connection = self.connection.get_or_init(connect);
        connection
            .as_ref()
            .ok_or(HandleError::Unavailable)?
            .display_handle()
    }
}
