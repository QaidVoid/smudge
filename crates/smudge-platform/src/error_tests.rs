//! Tests for the error a run returns.

use std::error::Error;
use std::io;

use smudge_core::window::Capability;

use super::{BackendError, PlatformError};

#[test]
fn a_backend_error_says_what_failed_and_keeps_the_cause() {
    let cause = io::Error::other("no memory");
    let error = PlatformError::from(BackendError::new("the window could not be created", cause));
    assert_eq!(
        error.to_string(),
        "the window could not be created: no memory"
    );
    let source = error.source().expect("the cause is kept");
    assert!(source.is::<io::Error>());
}

#[test]
fn an_unsupported_capability_is_named() {
    let error = PlatformError::Unsupported(Capability::SeveralWindows);
    assert!(error.to_string().ends_with("showing more than one window"));
    assert!(error.source().is_none());
}
