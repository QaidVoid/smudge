//! What keeps this backend out of release builds.

/// Exists in a debug build alone.
///
/// The values that the rest of the crate has of this backend carry it. A release build
/// can make none of them, so the compiler leaves out all that it would do with them.
#[cfg(debug_assertions)]
pub(crate) struct DebugBuild(());

/// Exists in a debug build alone.
#[cfg(not(debug_assertions))]
pub(crate) struct DebugBuild(std::convert::Infallible);

impl DebugBuild {
    /// Returns the proof, which only the backend that a debug build asked for wants.
    pub(crate) fn proof() -> DebugBuild {
        #[cfg(debug_assertions)]
        return DebugBuild(());
        #[cfg(not(debug_assertions))]
        unreachable!("a release build opens no window through this backend");
    }
}
