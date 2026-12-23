//! What the person has to allow before an app can use it, such as the camera.
//!
//! Only Android asks for permissions this way. Elsewhere there is nothing to
//! ask for beforehand, so everything is [`PermissionState::Granted`] and no
//! dialog appears. A desktop decides when the app opens the device, and a
//! browser asks the person then. Shared code needs no `cfg` for this, but it
//! still handles a device that does not open.
//!
//! # Examples
//!
//! ```
//! use smudge_core::element::IntoElement;
//! use smudge_core::reactive::prelude::*;
//! use smudge_core::widget::panel;
//! use smudge_platform::permissions::{self, Permission, PermissionState};
//!
//! fn camera(start: impl Fn() + Clone + 'static) -> impl IntoElement {
//!     let state = permissions::state(Permission::Camera);
//!     let settled = PermissionState::Denied { can_ask_again: false };
//!     panel().hidden(move || state.get() == settled).on_press(move || {
//!         let start = start.clone();
//!         permissions::request(Permission::Camera, move |answer| {
//!             if answer == PermissionState::Granted {
//!                 start();
//!             }
//!         });
//!     })
//! }
//! ```

#[cfg(not(target_os = "android"))]
use std::time::Duration;

#[cfg(not(target_os = "android"))]
use smudge_core::reactive::{Owner, ReadSignal, signal_local};
#[cfg(not(target_os = "android"))]
use smudge_core::timer;

/// Something that only the person can allow.
///
/// Each one also has to be in the manifest of an Android app. The app or a
/// crate names it once, under `permissions` in
/// `[package.metadata.smudge.android]` of its `Cargo.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Permission {
    /// Taking pictures, `android.permission.CAMERA`.
    Camera,
    /// Recording sound, `android.permission.RECORD_AUDIO`.
    Microphone,
    /// Where the device is, `android.permission.ACCESS_COARSE_LOCATION`. With
    /// `android.permission.ACCESS_FINE_LOCATION` in the manifest as well, the
    /// person can choose the exact place. Either choice is
    /// [`PermissionState::Granted`].
    Location,
    /// Showing notifications, `android.permission.POST_NOTIFICATIONS`. Before
    /// Android 13 there is no dialog, and the state says whether the person has
    /// blocked them.
    Notifications,
    /// Any other permission, by the full name that Android gives it.
    Other(String),
}

impl Permission {
    /// Names a permission that has no variant here, such as
    /// `android.permission.READ_CONTACTS`.
    pub fn other(name: impl Into<String>) -> Permission {
        Permission::Other(name.into())
    }

    /// Returns the names that Android gives the permission, with a zero
    /// character between them. The first one has to be in the manifest.
    #[doc(hidden)]
    pub fn android_names(&self) -> &str {
        match self {
            Permission::Camera => "android.permission.CAMERA",
            Permission::Microphone => "android.permission.RECORD_AUDIO",
            Permission::Location => {
                "android.permission.ACCESS_COARSE_LOCATION\0\
                 android.permission.ACCESS_FINE_LOCATION"
            }
            Permission::Notifications => "android.permission.POST_NOTIFICATIONS",
            Permission::Other(name) => name,
        }
    }
}

/// What the person has said about a [`Permission`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PermissionState {
    /// The app may use it.
    Granted,
    /// The app may not use it.
    Denied {
        /// Whether a request can still show the dialog. When it cannot, only
        /// the system's settings change the answer, which
        /// [`open_settings`] shows.
        ///
        /// Android does not tell this, so it is `true` until Android has
        /// refused a request without a dialog, and again once the app returns
        /// from the background, where the person may have changed it. A
        /// request always asks Android, whatever this says, and finds out.
        can_ask_again: bool,
    },
    /// Whoever manages the device forbids it, and the person cannot allow it.
    Restricted,
    /// A request ended without a choice, because the person dismissed the
    /// dialog or the window went away. Asking again is possible. Only an answer
    /// to [`request`] is this, and never [`state`].
    Cancelled,
}

/// Returns what the person has said about `permission`, as a signal that
/// follows it.
///
/// It is always [`PermissionState::Granted`] here, because only Android asks
/// beforehand.
#[cfg(not(target_os = "android"))]
pub fn state(permission: Permission) -> ReadSignal<PermissionState> {
    let _ = permission;
    signal_local(PermissionState::Granted).0
}

/// Asks the person for `permission`, and calls `on_result` once with the answer.
///
/// `on_result` runs later in the scope that asked, and goes away with it. It
/// always gets [`PermissionState::Granted`] here, because only Android asks
/// beforehand. While no app runs on this thread there is no scope and no later,
/// so `on_result` runs before this returns.
#[cfg(not(target_os = "android"))]
pub fn request(permission: Permission, on_result: impl FnOnce(PermissionState) + 'static) {
    let _ = permission;
    if Owner::app_scope().is_none() {
        return on_result(PermissionState::Granted);
    }
    let mut on_result = Some(on_result);
    timer::after(Duration::ZERO, move || {
        if let Some(on_result) = on_result.take() {
            on_result(PermissionState::Granted);
        }
    });
}

/// Shows the app's page in the system's settings, where the person can change
/// each answer. It does nothing here, because only Android has such a page.
#[cfg(not(target_os = "android"))]
pub fn open_settings() {}

#[cfg(all(test, not(target_os = "android")))]
#[path = "permissions_tests.rs"]
mod tests;
