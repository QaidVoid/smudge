//! The app, which its binary and its Android library share.

use std::ffi::c_void;

/// Runs the app.
pub fn main() {
    println!("{}", smudge_android::ANSWER);
}

/// The native method the activity calls.
#[unsafe(no_mangle)]
pub extern "C" fn Java_dev_smudge_Native_answer(_env: *mut c_void, _class: *mut c_void) -> i32 {
    smudge_android::ANSWER
}
