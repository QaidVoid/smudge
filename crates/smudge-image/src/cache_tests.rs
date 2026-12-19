use smudge_core::image::Image;

use super::*;

const ICON: usize = 32 * 32 * 4;

fn key(n: usize) -> Key {
    Key::Bytes(n as u64, 0, LoadResolution::Full)
}

fn icon() -> Arc<Decoded> {
    let image = Image::from_premultiplied_rgba(32, 32, vec![0; ICON]).expect("valid pixels");
    Arc::new(Decoded::from(image))
}

fn filled(count: usize) -> Cache {
    let cache = Cache::default();
    let mut state = cache.state();
    for n in 0..count {
        state.insert(key(n), &icon());
    }
    assert_eq!(state.retained_bytes, count * ICON);
    state.visits.set(0);
    drop(state);
    cache
}

fn kept(cache: &Cache, count: usize) -> Vec<usize> {
    let state = cache.state();
    (0..count)
        .filter(|&n| {
            matches!(
                state.entries.get(&key(n)),
                Some(Entry::Ready(ready)) if ready.retained.is_some()
            )
        })
        .collect()
}

#[test]
fn clearing_the_cache_visits_each_entry_a_fixed_number_of_times() {
    for count in [64, 512, 4096] {
        let cache = filled(count);
        cache.set_capacity(0);
        let state = cache.state();
        assert_eq!(state.retained_bytes, 0);
        assert!(state.entries.is_empty());
        let visits = state.visits.get();
        assert!(visits <= 3 * count, "{visits} visits of {count} entries");
    }
}

#[test]
fn partial_trims_and_large_insertions_do_not_rescan_for_each_victim() {
    for count in [64, 4096] {
        let cache = filled(count);
        cache.set_capacity(count * ICON / 2);
        assert_eq!(
            kept(&cache, count),
            (count / 2..count).collect::<Vec<_>>(),
            "the most recent half stays"
        );
        let visits = cache.state().visits.get();
        assert!(visits <= 3 * count, "{visits} visits of {count} entries");

        let side = (count as u32 / 4).isqrt() * 32;
        let pixels = vec![0; side as usize * side as usize * 4];
        let large = Image::from_premultiplied_rgba(side, side, pixels).expect("valid pixels");
        let mut state = cache.state();
        state.visits.set(0);
        state.insert(key(count), &Arc::new(Decoded::from(large)));
        assert_eq!(state.retained_bytes, count * ICON / 2);
        let visits = state.visits.get();
        assert!(visits <= 2 * count, "{visits} visits of {count} entries");
        drop(state);
        assert_eq!(
            kept(&cache, count + 1),
            (count * 3 / 4..count + 1).collect::<Vec<_>>()
        );
    }
}

#[test]
fn an_insertion_that_needs_one_victim_selects_it_in_one_pass() {
    let cache = filled(64);
    let mut state = cache.state();
    state.capacity = 64 * ICON;
    state.insert(key(64), &icon());
    assert_eq!(state.visits.get(), 2 * 64);
    drop(state);
    assert_eq!(kept(&cache, 65), (1..65).collect::<Vec<_>>());
}

#[test]
fn shrinking_releases_unheld_images_by_recency_before_held_ones() {
    let cache = Cache::default();
    let images: Vec<_> = (0..6).map(|_| icon()).collect();
    for (n, image) in images.iter().enumerate() {
        cache.state().insert(key(n), image);
    }
    let held = [Arc::clone(&images[0]), Arc::clone(&images[3])];
    drop(images);
    assert!(cache.get(&key(1)).is_some());

    for (capacity, expected) in [
        (5, vec![0, 1, 3, 4, 5]),
        (3, vec![0, 1, 3]),
        (2, vec![0, 3]),
        (1, vec![3]),
        (0, vec![]),
    ] {
        cache.set_capacity(capacity * ICON);
        assert_eq!(kept(&cache, 6), expected);
        assert_eq!(cache.state().retained_bytes, capacity * ICON);
    }
    for (n, image) in [0, 3].into_iter().zip(&held) {
        let shared = cache.get(&key(n)).expect("a live image is still shared");
        assert!(Arc::ptr_eq(&shared, image));
    }
}

#[test]
fn an_oversized_insertion_leaves_the_cache_alone() {
    let cache = filled(4);
    cache.set_capacity(4 * ICON);
    let pixels = vec![0; 64 * 64 * 4 + 64 * 4];
    let image = Image::from_premultiplied_rgba(64, 65, pixels).expect("valid pixels");
    let image = Arc::new(Decoded::from(image));
    cache.state().insert(key(4), &image);
    assert_eq!(kept(&cache, 5), vec![0, 1, 2, 3]);
    assert!(cache.get(&key(4)).is_some());
}

#[test]
fn clearing_the_cache_keeps_pending_loads() {
    let cache = filled(2);
    cache
        .state()
        .entries
        .insert(key(2), Entry::Loading(Vec::new()));
    cache.set_capacity(0);
    let state = cache.state();
    assert_eq!(state.entries.len(), 1);
    assert!(matches!(
        state.entries.get(&key(2)),
        Some(Entry::Loading(_))
    ));
}
