//! User-visible runtime warnings, without a window or a logging facade.

/// Reports a warning to stderr on native targets and the console on the web.
pub fn warn(message: &str) {
    #[cfg(not(target_family = "wasm"))]
    {
        use std::io::Write as _;

        // A background or piped app can have no writable stderr. A warning
        // must not interrupt the operation that emitted it.
        let _ = writeln!(std::io::stderr().lock(), "smudge: {message}");
    }
    #[cfg(target_family = "wasm")]
    web_sys::console::warn_1(&format!("smudge: {message}").into());
}
