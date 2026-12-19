use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::channel::{UiSender, channel};
use smudge_core::reactive::{Owner, provide_context};
use smudge_core::timer;

use crate::Job;

#[derive(Default)]
struct Queue {
    pending: RefCell<VecDeque<Job>>,
    busy: Cell<bool>,
    kick: OnceCell<UiSender<()>>,
}

pub(super) fn submit(root: &Owner, job: Job) {
    root.with(|| {
        let queue = root.local_context::<Rc<Queue>>().unwrap_or_else(|| {
            let queue = Rc::new(Queue::default());
            provide_context(Rc::clone(&queue));
            queue
        });
        queue.pending.borrow_mut().push_back(job);
        if !queue.busy.replace(true) {
            arm(queue);
        }
    });
}

/// Serves the queue in the next round of timers. A turn drops every load no
/// source waits for and runs the oldest of the rest. The message it sends
/// itself holds the following turn back until a frame has run.
fn arm(queue: Rc<Queue>) {
    timer::after(Duration::ZERO, move || {
        let job = {
            let mut pending = queue.pending.borrow_mut();
            pending.retain(Job::is_live);
            pending.pop_front()
        };
        let Some(job) = job else {
            queue.busy.set(false);
            return;
        };
        job.run();
        let kick = queue.kick.get_or_init(|| {
            let weak = Rc::downgrade(&queue);
            channel(move |()| {
                if let Some(queue) = weak.upgrade() {
                    if queue.pending.borrow().is_empty() {
                        queue.busy.set(false);
                    } else {
                        arm(queue);
                    }
                }
            })
        });
        let _ = kick.send(());
    });
}

#[cfg(test)]
#[path = "web_tests.rs"]
mod tests;
