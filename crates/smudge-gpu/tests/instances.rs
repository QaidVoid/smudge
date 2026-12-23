//! Instances that several threads make at the same time.

use std::sync::Barrier;
use std::thread;

#[test]
fn threads_may_make_instances_at_the_same_time() {
    let threads = 8;
    let start = Barrier::new(threads);
    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                start.wait();
                for _ in 0..3 {
                    drop(smudge_gpu::instance());
                }
            });
        }
    });
}
