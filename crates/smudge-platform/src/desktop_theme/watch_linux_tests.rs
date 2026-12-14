//! The event reader's trailing deadline with deterministic event times.

use super::Quiet;
use std::time::{Duration, Instant};

#[test]
fn edits_restart_the_quiet_interval_but_unrelated_wakes_do_not() {
    let start = Instant::now();
    let mut quiet = Quiet::default();
    let mut at = |millis, edit| quiet.advance(start + Duration::from_millis(millis), edit);
    assert!(!at(0, true));
    assert!(!at(48, true));
    assert!(!at(50, false));
    assert!(!at(97, false));
    assert!(at(98, false));
    assert!(!at(120, false));
    assert!(!at(130, true));
    assert!(!at(180, true));
    assert!(!at(229, false));
    assert!(at(230, false));
}
