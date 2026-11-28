use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::channel::{UiSender, channel};
use smudge_core::reactive::{Owner, provide_context, use_context};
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
        let queue = use_context::<Rc<Queue>>().unwrap_or_else(|| {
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

fn arm(queue: Rc<Queue>) {
    timer::after(Duration::ZERO, move || {
        let job = queue.pending.borrow_mut().pop_front();
        if let Some(job) = job {
            job.run();
        }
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
