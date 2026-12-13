//! User-visible runtime warnings, without a window or a logging facade.

/// Reports a warning to stderr on native targets and the console on the web.
/// Failure to write to stderr does not prevent the operation from proceeding.
pub fn warn(message: &str) {
    #[cfg(not(target_family = "wasm"))]
    {
        use std::io::Write as _;

        let _ = writeln!(std::io::stderr().lock(), "smudge: {message}");
    }
    #[cfg(target_family = "wasm")]
    web_sys::console::warn_1(&format!("smudge: {message}").into());
}
