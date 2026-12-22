//! The desktop binary of the app.
#![forbid(unsafe_code)]

fn main() -> Result<(), smudge::prelude::PlatformError> {
    consumer_android_app::main()
}
