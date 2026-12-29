//! What a terminal allocates. The counting allocator needs a program of its
//! own.

#![cfg(feature = "terminal")]

use smudge_core::style::px;
use smudge_test::Harness;
use smudge_test::allocations::{CountingAllocator, allocations};
use smudge_widgets::terminal::{TerminalIo, terminal};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[test]
fn a_frame_without_new_output_allocates_nothing() {
    let io = TerminalIo::new();
    let shown = io.clone();
    let mut harness = Harness::new(700.0, 500.0, 1.0, move || {
        terminal(shown.clone()).width(px(700.0)).height(px(500.0))
    });
    harness.settle();
    io.feed(
        "\x1b[31mred\x1b[m and e\u{301} plain\r\n"
            .repeat(60)
            .as_bytes(),
    );
    harness.settle();
    let app = harness.app();
    for _ in 0..3 {
        app.frame();
    }
    let before = allocations();
    for _ in 0..100 {
        app.frame();
    }
    assert_eq!(allocations() - before, 0);
}
