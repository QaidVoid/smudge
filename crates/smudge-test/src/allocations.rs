//! Counts what a thread allocates.
//!
//! ```
//! use smudge_test::allocations::{CountingAllocator, allocations};
//!
//! #[global_allocator]
//! static ALLOCATOR: CountingAllocator = CountingAllocator;
//!
//! let before = allocations();
//! let list = vec![1, 2, 3];
//! assert_eq!(allocations() - before, 1);
//! # drop(list);
//! ```

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

/// The system's allocator, which also counts the allocations of each thread.
///
/// A test installs it with `#[global_allocator]` and reads the count from
/// [`allocations`]. Other tests that run at the same time do not change it.
pub struct CountingAllocator;

// SAFETY: every call is forwarded to the system's allocator unchanged. The
// count is a cell of the thread that needs no allocation and no destructor.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller keeps the promises of this method.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller keeps the promises of this method.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, memory: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count();
        // SAFETY: the caller keeps the promises of this method, and `memory`
        // came from the system's allocator.
        unsafe { System.realloc(memory, layout, size) }
    }

    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        // SAFETY: the caller keeps the promises of this method, and `memory`
        // came from the system's allocator.
        unsafe { System.dealloc(memory, layout) }
    }
}

fn count() {
    ALLOCATIONS.set(ALLOCATIONS.get() + 1);
}

/// Returns how often this thread has allocated or grown memory, or zero in a
/// program that does not install the [`CountingAllocator`].
pub fn allocations() -> u64 {
    ALLOCATIONS.get()
}
