//! What a live chart allocates. The counting allocator needs a program of its
//! own.

use smudge_core::style::px;
use smudge_test::Harness;
use smudge_test::allocations::{CountingAllocator, allocations};
use smudge_widgets::chart::{LiveSeries, live_line};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[test]
fn adding_a_sample_allocates_nothing() {
    let series = LiveSeries::new(500);
    let shown = series.clone();
    let mut harness = Harness::new(100.0, 40.0, 1.0, move || {
        live_line(&shown).width(px(100.0)).height(px(40.0))
    });
    harness.settle();
    for _ in 0..3 {
        series.push(Some(1.0));
        harness.settle();
    }
    let before = allocations();
    for at in 0..2000 {
        series.push((at % 7 != 0).then_some(at as f32));
    }
    series.extend(&[1.0; 2000]);
    assert_eq!(allocations() - before, 0);
}
