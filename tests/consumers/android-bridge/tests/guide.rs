//! Compiles the guide's samples for Android, of which some exist only there.
#![cfg(target_os = "android")]

#[path = "../../../../docs/check/tests/samples/android.rs"]
mod samples;
