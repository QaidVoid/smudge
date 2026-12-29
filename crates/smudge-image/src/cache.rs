use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
#[cfg(not(any(target_arch = "wasm32", unix)))]
use std::time::SystemTime;

#[cfg(not(target_arch = "wasm32"))]
use crate::FileFormat;
use crate::{Decoded, LoadResolution, LoadResult, Waiter};

/// What tells one encoded image from another.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Content {
    /// A hash of the bytes and how many there are.
    Bytes(u64, usize),
    #[cfg(not(target_arch = "wasm32"))]
    File(Revision),
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Bytes(u64, usize, LoadResolution),
    /// The content and the step below its natural size.
    Display((Content, u8)),
    #[cfg(feature = "svg")]
    SvgBytes(u64, usize, u32, LoadResolution),
    #[cfg(not(target_arch = "wasm32"))]
    File(PathBuf, Revision, FileFormat),
}

#[cfg(all(unix, not(target_arch = "wasm32")))]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Revision {
    pub(super) device: u64,
    pub(super) inode: u64,
    pub(super) len: u64,
    pub(super) modified: (i64, i64),
    pub(super) changed: (i64, i64),
}

#[cfg(not(any(target_arch = "wasm32", unix)))]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Revision {
    pub(super) modified: SystemTime,
    pub(super) len: u64,
}

#[derive(Default)]
pub(super) struct Cache {
    hash: RandomState,
    state: Mutex<State>,
}

struct State {
    entries: HashMap<Key, Entry>,
    capacity: usize,
    retained_bytes: usize,
    clock: u64,
    #[cfg(test)]
    visits: std::cell::Cell<usize>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            capacity: 64 * 1024 * 1024,
            retained_bytes: 0,
            clock: 0,
            #[cfg(test)]
            visits: std::cell::Cell::new(0),
        }
    }
}

enum Entry {
    Loading(Vec<Waiter>),
    Ready(Ready),
}

struct Ready {
    image: Weak<Decoded>,
    retained: Option<Arc<Decoded>>,
    recent: u64,
}

pub(super) enum Request {
    Hit(Arc<Decoded>, Waiter),
    Pending,
    Decode,
}

impl Cache {
    pub(super) fn bytes_key(&self, bytes: &[u8], mode: LoadResolution) -> Key {
        Key::Bytes(self.hash(bytes), bytes.len(), mode)
    }

    /// Hashes the content of `bytes`, which keys a load of encoded bytes
    /// together with the length.
    pub(super) fn hash(&self, bytes: &[u8]) -> u64 {
        self.hash.hash_one(bytes)
    }

    pub(super) fn get(&self, key: &Key) -> Option<Arc<Decoded>> {
        self.state().get(key)
    }

    pub(super) fn request(&self, key: &Key, waiter: Waiter) -> Request {
        let mut state = self.state();
        if let Some(image) = state.get(key) {
            return Request::Hit(image, waiter);
        }
        if let Some(Entry::Loading(waiters)) = state.entries.get_mut(key) {
            waiters.push(waiter);
            return Request::Pending;
        }
        state
            .entries
            .insert(key.clone(), Entry::Loading(vec![waiter]));
        Request::Decode
    }

    /// Keeps an image that was decoded without a request, and returns the one
    /// that is there already if there is one.
    pub(super) fn keep(&self, key: Key, image: Arc<Decoded>) -> Arc<Decoded> {
        let mut state = self.state();
        if let Some(known) = state.get(&key) {
            return known;
        }
        state.insert(key, &image);
        image
    }

    pub(super) fn needed(&self, key: &Key) -> bool {
        let removed = {
            let mut state = self.state();
            if let Some(Entry::Loading(waiters)) = state.entries.get(key)
                && waiters.iter().any(Waiter::is_live)
            {
                return true;
            }
            state.entries.remove(key)
        };
        drop(removed);
        false
    }

    pub(super) fn finish(&self, key: Key, result: LoadResult, reusable: bool) {
        let mut waiters = {
            let mut state = self.state();
            let Some(Entry::Loading(waiters)) = state.entries.remove(&key) else {
                return;
            };
            if let Ok(image) = &result
                && reusable
            {
                state.insert(key, image);
            }
            waiters
        };
        if let Some(last) = waiters.pop() {
            for waiter in waiters {
                waiter.deliver(result.clone());
            }
            last.deliver(result);
        }
    }

    pub(super) fn set_capacity(&self, bytes: usize) {
        let mut state = self.state();
        state.capacity = bytes;
        state.trim_to(bytes, true);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl State {
    fn get(&mut self, key: &Key) -> Option<Arc<Decoded>> {
        let Some(Entry::Ready(ready)) = self.entries.get_mut(key) else {
            return None;
        };
        let image = ready.image.upgrade()?;
        self.clock += 1;
        ready.recent = self.clock;
        Some(image)
    }

    fn insert(&mut self, key: Key, image: &Arc<Decoded>) {
        self.clock += 1;
        let size = image.bytes();
        let retained = self.capacity.checked_sub(size).and_then(|target| {
            self.trim_to(target, false);
            (self.retained_bytes <= target).then(|| Arc::clone(image))
        });
        if retained.is_some() {
            self.retained_bytes += size;
        } else {
            self.prune();
        }
        self.entries.insert(
            key,
            Entry::Ready(Ready {
                image: Arc::downgrade(image),
                retained,
                recent: self.clock,
            }),
        );
    }

    /// Releases retained images until at most `bytes` remain, or as far as
    /// that goes without releasing held ones unless `include_held` is set.
    /// One victim takes one pass and no allocation. Any further ones are
    /// collected and ordered together in a second pass.
    fn trim_to(&mut self, bytes: usize, include_held: bool) {
        if self.retained_bytes <= bytes {
            return;
        }
        let oldest = self
            .candidates(include_held)
            .min_by_key(|(order, _)| *order)
            .and_then(|(_, ready)| ready.retained.take());
        let released = oldest.map_or(0, |image| image.bytes());
        self.retained_bytes -= released;
        if released != 0 && self.retained_bytes > bytes {
            let mut retained_bytes = self.retained_bytes;
            let mut victims: Vec<_> = self.candidates(include_held).collect();
            if bytes != 0 {
                victims.sort_unstable_by_key(|(order, _)| *order);
            }
            for (_, ready) in victims {
                if retained_bytes <= bytes {
                    break;
                }
                if let Some(image) = ready.retained.take() {
                    retained_bytes -= image.bytes();
                }
            }
            self.retained_bytes = retained_bytes;
        }
        self.prune();
    }

    /// Visits every entry and yields the retained images that may be released,
    /// with the order they leave in.
    fn candidates(
        &mut self,
        include_held: bool,
    ) -> impl Iterator<Item = ((bool, u64), &mut Ready)> {
        #[cfg(test)]
        let visits = &self.visits;
        self.entries.values_mut().filter_map(move |entry| {
            #[cfg(test)]
            visits.update(|count| count + 1);
            match entry {
                Entry::Ready(ready) if ready.retained.is_some() => {
                    let held = ready.image.strong_count() > 1;
                    (include_held || !held).then_some(((held, ready.recent), ready))
                }
                _ => None,
            }
        })
    }

    fn prune(&mut self) {
        self.entries.retain(|_, entry| {
            #[cfg(test)]
            self.visits.update(|count| count + 1);
            match entry {
                Entry::Loading(_) => true,
                Entry::Ready(ready) => ready.image.strong_count() != 0,
            }
        });
    }
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;
