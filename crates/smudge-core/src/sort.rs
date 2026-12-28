//! Sorting that costs little code on the web.
//!
//! The sorts of the standard library are compiled again for each type and take
//! up to 12 KB each, which a page has to load.

/// Sorts `items` by `key`, without keeping the order of equal ones.
#[cfg_attr(not(target_arch = "wasm32"), inline)]
pub(crate) fn sort_by_key<T, K: Ord>(items: &mut [T], key: impl Fn(&T) -> K) {
    #[cfg(not(target_arch = "wasm32"))]
    items.sort_unstable_by_key(key);
    #[cfg(target_arch = "wasm32")]
    shell_sort(items, key);
}

/// Sorts with ever smaller steps, so a long list out of order takes far fewer
/// swaps than one step at a time would.
#[cfg(any(target_arch = "wasm32", test))]
fn shell_sort<T, K: Ord>(items: &mut [T], key: impl Fn(&T) -> K) {
    let mut step = 1;
    while step < items.len() / 3 {
        step = 3 * step + 1;
    }
    while step > 0 {
        for end in step..items.len() {
            let mut at = end;
            while at >= step && key(&items[at]) < key(&items[at - step]) {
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
