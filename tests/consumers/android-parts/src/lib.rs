//! An app that needs a crate with an Android side of its own.

use consumer_android_part as _;
use smudge::prelude::*;

smudge::android_main!(main);

/// Opens the window.
pub fn main() -> Result<(), PlatformError> {
    run(WindowOptions::new("Parts", Size::new(320.0, 160.0)), || {
        label("Parts").into_any()
    })
}
