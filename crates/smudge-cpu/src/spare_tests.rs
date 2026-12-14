//! Ownership and bounds of one isolated spare, independent of concurrent renderers.

use super::{IntSize, LIMIT, Pixmap, Spare};

fn pixmap(width: u32, height: u32) -> Pixmap {
    Pixmap::new(width, height).expect("test surface has valid dimensions")
}

#[test]
fn only_one_matching_buffer_is_reused_and_returns_transparent() {
    let spare = Spare::default();
    let mut painted = pixmap(5, 3);
    painted.data_mut().fill(255);
    let first = painted.data().as_ptr();
    spare.offer(painted);
    spare.offer(pixmap(5, 3));

    let reused = spare.take(5, 3).expect("an idle surface matches");
    assert_eq!(reused.data().as_ptr(), first);
    assert_eq!(reused.data(), &[0; 60]);
    assert!(spare.take(5, 3).is_none());

    spare.offer(reused);
    assert!(spare.take(3, 5).is_none());
    assert!(spare.take(5, 3).is_none());
}

#[test]
fn idle_limit_counts_all_allocated_capacity() {
    let spare = Spare::default();
    let mut bytes = Vec::with_capacity(LIMIT + 4);
    bytes.resize(4, 0);
    let size = IntSize::from_wh(1, 1).expect("a pixel is nonempty");
    spare.offer(Pixmap::from_vec(bytes, size).expect("a pixel has four bytes"));
    assert!(spare.take(1, 1).is_none());

    spare.offer(pixmap(2048, 1024));
    assert!(spare.take(2048, 1024).is_some());
    spare.offer(pixmap(2049, 1024));
    assert!(spare.take(2049, 1024).is_none());
}

#[test]
fn contention_bypasses_both_checkout_and_return() {
    let spare = Spare::default();
    let guard = spare.0.lock().expect("the private spare has no prior user");
    assert!(spare.take(2, 2).is_none());
    spare.offer(pixmap(2, 2));
    drop(guard);
    assert!(spare.take(2, 2).is_none());
}
