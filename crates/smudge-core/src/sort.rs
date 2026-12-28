//! Sorting that costs little code on the web and on Android.
//!
//! The sorts of the standard library are compiled again for each type and take
//! up to 20 KB each, which a page or a phone has to load.

/// Sorts `items` by `key`, without keeping the order of equal ones.
#[cfg_attr(not(any(target_arch = "wasm32", target_os = "android")), inline)]
pub(crate) fn sort_by_key<T, K: Ord>(items: &mut [T], key: impl Fn(&T) -> K) {
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    items.sort_unstable_by_key(key);
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    sort_small(items, |a, b| key(a) < key(b));
}

/// Sorts `items` so that none is `less` than the one before it, without keeping
/// the order of equal ones.
///
/// It takes far less code than the sorts of the standard library, and is slower
/// than they are for thousands of items that are out of order.
#[doc(hidden)]
pub fn sort_small<T>(items: &mut [T], less: impl Fn(&T, &T) -> bool) {
    let mut step = 1;
    while step < items.len() / 3 {
        step = 3 * step + 1;
    }
    while step > 0 {
        for end in step..items.len() {
            let mut at = end;
            while at >= step && less(&items[at], &items[at - step]) {
                items.swap(at, at - step);
                at -= step;
            }
        }
        step /= 3;
    }
}

#[cfg(test)]
#[path = "sort_tests.rs"]
mod tests;
