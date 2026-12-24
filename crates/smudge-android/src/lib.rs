//! The Android window of the [Smudge](https://docs.rs/smudge) GUI library.
//!
//! An app never names this crate. It calls `smudge::android_main!` once and
//! starts through the same `run` functions as everywhere else. The Java side
//! lies in the `java` directory of this crate, from where
//! `cargo smudge android build` packs it into the app.
//!
//! The app runs on Android's UI thread. Each frame becomes two streams of
//! numbers, which Java copies and replays on the hardware canvas of the view.
//!
//! The library is empty on every other system.

#![deny(unsafe_code)]

#[cfg(any(target_os = "android", all(test, unix)))]
mod atlas;
#[cfg(any(target_os = "android", all(test, unix)))]
mod bitmaps;
#[cfg(any(target_os = "android", all(test, unix)))]
pub mod bridge;
#[cfg(any(target_os = "android", all(test, unix)))]
mod covers;
#[cfg(any(target_os = "android", all(test, unix)))]
mod encode;
#[cfg(any(target_os = "android", all(test, unix)))]
pub mod files;
#[cfg(any(target_os = "android", all(test, unix)))]
mod host;
#[cfg(target_os = "android")]
#[allow(
    unsafe_code,
    reason = "Java reaches Rust through raw pointers, and Android's log is a C function."
)]
mod jni;
#[cfg(any(target_os = "android", all(test, unix)))]
mod motion;
#[cfg(any(target_os = "android", all(test, unix)))]
pub mod notify;
#[cfg(any(target_os = "android", all(test, unix)))]
mod paths;
#[cfg(any(target_os = "android", all(test, unix)))]
pub mod permissions;
#[cfg(any(target_os = "android", all(test, unix)))]
mod pictures;
#[cfg(any(target_os = "android", all(test, unix)))]
mod pieces;
#[cfg(any(target_os = "android", all(test, unix)))]
mod prints;
#[cfg(any(target_os = "android", all(test, unix)))]
mod run;
#[cfg(any(target_os = "android", all(test, unix)))]
mod wire;

#[cfg(target_os = "android")]
#[doc(hidden)]
pub use jni::load;
#[cfg(any(target_os = "android", all(test, unix)))]
pub use run::{files_dir, run, run_view, run_view_with, run_with};
