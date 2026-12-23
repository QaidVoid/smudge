//! The way of data from a handler to a thread of the app.
//!
//! The table of topics belongs to the process and not to the thread of the app,
//! because a handler publishes from any thread.

use std::collections::VecDeque;
use std::fmt;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

const POISONED: &str = "nothing panics while it holds the lock of a topic";

/// The topics that somebody receives.
static TOPICS: Mutex<Vec<Arc<Topic>>> = Mutex::new(Vec::new());

struct Topic {
    handler: i32,
    name: String,
    capacity: usize,
    queue: Mutex<Queue>,
    ready: Condvar,
}

/// All that changes in a topic, under one lock.
#[derive(Default)]
struct Queue {
    /// Each message with the number of those that were published before it. One
    /// that was too long is lost behind those that wait, and one that found the
    /// queue full made the oldest one lost, so a single count could not tell
    /// where a gap is.
    messages: VecDeque<(u64, Vec<u8>)>,
    published: u64,
    ended: bool,
}

impl Topic {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().expect(POISONED)
    }

    /// The caller holds the lock of [`TOPICS`] and takes the topic out, so
    /// whoever finds a topic ended does not find it there again.
    fn end(&self) {
        self.queue().ended = true;
        self.ready.notify_all();
    }
}

/// Receives what a handler publishes under one topic, on a thread that the app
/// runs. [`Bridge::receiver`](super::Bridge::receiver) returns it.
///
/// Messages wait here without waking the user interface. A thread that has a
/// result for it sends that through a [`channel`](smudge_core::channel::channel).
///
/// It ends with the app, before the app's own cleanup runs, so that one can
/// wait for the thread. It also ends when the app asks for another receiver of
/// the same topic. It does not end when the activity goes, because the handler
/// goes on with the next one, nor with a part of the app. Such a part tells its
/// thread to stop in another way, and a short `wait` lets the thread look.
pub struct Receiver {
    topic: Arc<Topic>,
    received: u64,
    lost: u64,
}

impl Receiver {
    pub(super) fn open(handler: i32, name: &str, capacity: usize) -> Receiver {
        let receiver = Receiver::new(handler, name, capacity);
        let mut topics = TOPICS.lock().expect(POISONED);
        end(&mut topics, |other| {
            other.handler == handler && other.name == name
        });
        topics.push(Arc::clone(&receiver.topic));
        receiver
    }

    /// Returns a receiver that has ended already.
    pub(super) fn over() -> Receiver {
        let receiver = Receiver::new(0, "", 1);
        receiver.topic.end();
        receiver
    }

    fn new(handler: i32, name: &str, capacity: usize) -> Receiver {
        Receiver {
            topic: Arc::new(Topic {
                handler,
                name: String::from(name),
                capacity: capacity.max(1),
                queue: Mutex::default(),
                ready: Condvar::new(),
            }),
            received: 0,
            lost: 0,
        }
    }

    /// Returns the oldest message, and waits for one up to `wait` if there is
    /// none. A `wait` of zero returns at once.
    ///
    /// # Errors
    ///
    /// Returns [`RecvTimeoutError::Timeout`] when none came in that time, and
    /// [`RecvTimeoutError::Disconnected`] when none can come anymore and all
    /// that did were received. A loop ends then.
    ///
    /// # Panics
    ///
    /// Panics when another thread panicked inside this module, which is a bug.
    pub fn recv(&mut self, wait: Duration) -> Result<Vec<u8>, RecvTimeoutError> {
        let topic = &self.topic;
        let empty = |queue: &mut Queue| queue.messages.is_empty() && !queue.ended;
        let waited = topic.ready.wait_timeout_while(topic.queue(), wait, empty);
        let (mut queue, _) = waited.expect(POISONED);
        let next = queue.messages.pop_front();
        let before = next.as_ref().map_or(queue.published, |(before, _)| *before);
        self.lost = before - self.received;
        match next {
            Some((_, message)) => {
                self.received += 1;
                Ok(message)
            }
            None if queue.ended => Err(RecvTimeoutError::Disconnected),
            None => Err(RecvTimeoutError::Timeout),
        }
    }

    /// Returns how many messages were lost before the one that
    /// [`recv`](Receiver::recv) returned last, since the receiver exists. When
    /// it returned an error, all that were lost until then count.
    ///
    /// When the number grew with a message, the gap is right before that
    /// message. A thread that writes down samples compares it after each one:
    ///
    /// ```no_run
    /// use std::time::Duration;
    ///
    /// use smudge_android::bridge::Receiver;
    ///
    /// fn store(samples: &mut Receiver, mut write: impl FnMut(&[u8], bool)) {
    ///     let mut dropped = 0;
    ///     while let Ok(sample) = samples.recv(Duration::MAX) {
    ///         let gap = samples.dropped() > dropped;
    ///         dropped = samples.dropped();
    ///         write(&sample, gap);
    ///     }
    /// }
    /// ```
    pub fn dropped(&self) -> u64 {
        self.lost
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        let mut topics = TOPICS.lock().expect(POISONED);
        topics.retain(|other| !Arc::ptr_eq(other, &self.topic));
    }
}

impl fmt::Debug for Receiver {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Receiver")
    }
}

/// Ends the receivers of all these handlers.
pub(super) fn end_all(handlers: &[i32]) {
    let mut topics = TOPICS.lock().expect(POISONED);
    end(&mut topics, |topic| handlers.contains(&topic.handler));
}

fn end(topics: &mut Vec<Arc<Topic>>, gone: impl Fn(&Topic) -> bool) {
    topics.retain(|topic| {
        let stays = !gone(topic);
        if !stays {
            topic.end();
        }
        stays
    });
}

fn find(handler: i32, name: &str) -> Option<Arc<Topic>> {
    let topics = TOPICS.lock().expect(POISONED);
    let mut topics = topics.iter();
    topics
        .find(|topic| topic.handler == handler && topic.name == name)
        .map(Arc::clone)
}

/// Puts what `read` returns into the receiver of the topic `name`, on any
/// thread. A message that is `None` was too long and counts as lost. Without a
/// receiver, nothing is read.
///
/// A receiver that ends meanwhile takes nothing anymore, and the message goes
/// to the one that took its place.
pub(crate) fn publish(handler: i32, name: &str, read: impl FnOnce() -> Option<Vec<u8>>) {
    let Some(mut topic) = find(handler, name) else {
        return;
    };
    let message = read();
    let mut queue = loop {
        let queue = topic.queue();
        if !queue.ended {
            break queue;
        }
        drop(queue);
        match find(handler, name) {
            Some(next) => topic = next,
            None => return,
        }
    };
    let before = queue.published;
    queue.published += 1;
    if let Some(message) = message {
        if queue.messages.len() == topic.capacity {
            queue.messages.pop_front();
        }
        queue.messages.push_back((before, message));
        topic.ready.notify_one();
    }
}

#[cfg(test)]
#[path = "receiver_tests.rs"]
mod tests;
