//! The names that this backend shares with the server and with other clients.

x11rb::atom_manager! {
    /// The atoms of this backend.
    pub(super) Atoms:
    /// The answers with the atoms, which have not come yet.
    AtomsCookie {
        ABS_PRESSURE: b"Abs Pressure" as &[u8],
        ABS_TILT_X: b"Abs Tilt X",
        ABS_TILT_Y: b"Abs Tilt Y",
        UTF8_STRING,
        WM_DELETE_WINDOW,
        WM_PROTOCOLS,
        _NET_WM_NAME,
        _NET_WM_PID,
        _NET_WM_PING,
        _NET_WM_SYNC_REQUEST,
        _NET_WM_SYNC_REQUEST_COUNTER,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DIALOG,
        _NET_WM_WINDOW_TYPE_NORMAL,
        _NET_WM_WINDOW_TYPE_UTILITY,
    }
}
