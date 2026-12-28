//! The pool, apart from the one that the process shares.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::task::Wake;
use std::time::Instant;

use super::*;

const PATIENCE: Duration = Duration::from_secs(20);

fn pool(idle: Duration) -> &'static Pool {
    Box::leak(Box::new(Pool::new(idle)))
}

struct Unpark(thread::Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn wait<T: Send + 'static>(mut job: Blocking<T>) -> T {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let until = Instant::now() + PATIENCE;
    loop {
        if let Poll::Ready(value) = Pin::new(&mut job).poll(&mut Context::from_waker(&waker)) {
            return value;
        }
        assert!(Instant::now() < until, "the job never ended");
        thread::park_timeout(PATIENCE);
    }
}

/// Holds every thread of `pool` until the sender that comes back drops.
fn hold(pool: &'static Pool) -> (mpsc::Sender<()>, Vec<Blocking<()>>) {
    let (release, gate) = mpsc::channel::<()>();
    let gate = Arc::new(Mutex::new(gate));
    let (started, starts) = mpsc::channel();
    let held = (0..max_threads())
        .map(|_| {
            let (gate, started) = (Arc::clone(&gate), started.clone());
            run_on(pool, move || {
                started.send(()).expect("the test waits");
                let _ = gate.lock().map(|gate| gate.recv());
            })
        })
        .collect();
    for _ in 0..max_threads() {
        starts
            .recv_timeout(PATIENCE)
            .expect("every job has a thread");
    }
    (release, held)
}

#[test]
fn threads_start_with_the_first_job_and_exit_when_idle() {
    let pool = pool(Duration::from_millis(5));
    assert_eq!(pool.lock().threads, 0);
    assert_eq!(wait(run_on(pool, || 3)), 3);
    let until = Instant::now() + PATIENCE;
    while pool.lock().threads > 0 {
        assert!(Instant::now() < until, "an idle thread never exits");
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(wait(run_on(pool, || 4)), 4, "the pool starts again");
}

#[test]
fn a_waiting_thread_takes_the_next_job() {
    let pool = pool(PATIENCE);
    for number in 0..20 {
        assert_eq!(wait(run_on(pool, move || number)), number);
        let until = Instant::now() + PATIENCE;
        while pool.lock().waiting == 0 {
            assert!(Instant::now() < until, "the thread never waits");
            thread::yield_now();
        }
    }
    assert_eq!(pool.lock().threads, 1);
}

#[test]
fn a_job_dropped_before_it_starts_never_runs_and_a_detached_one_does() {
    let pool = pool(PATIENCE);
    let (release, held) = hold(pool);
    let ran = Arc::new(AtomicUsize::new(0));
    let job = |number: usize| {
        let ran = Arc::clone(&ran);
        run_on(pool, move || ran.fetch_add(number, Ordering::SeqCst))
    };
    let (dropped, detached, awaited) = (job(1), job(10), job(100));
    assert_eq!(pool.lock().threads, max_threads(), "no more threads start");
    drop(dropped);
    detached.detach();
    assert_eq!(pool.lock().queue.len(), 2);
    drop(release);
    held.into_iter().for_each(wait);
    wait(awaited);
    assert_eq!(wait(run_on(pool, || ())), ());
    let until = Instant::now() + PATIENCE;
    while ran.load(Ordering::SeqCst) != 110 {
        assert!(Instant::now() < until, "ran {ran:?}");
        thread::yield_now();
    }
}

#[test]
fn work_that_started_comes_back_from_a_cancel() {
    let pool = pool(PATIENCE);
    let (release, mut held) = hold(pool);
    let job = held.pop().expect("there is one thread at least");
    let job = job.try_cancel().expect_err("it runs");
    drop(release);
    wait(job);
}

#[test]
fn a_job_is_either_taken_back_or_runs_once() {
    let pool = pool(PATIENCE);
    let running = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let mut taken = 0;
    for round in 0..10_000u32 {
        let ran = Arc::new(AtomicUsize::new(0));
        let job = run_on(pool, {
            let (ran, running, most) = (Arc::clone(&ran), Arc::clone(&running), Arc::clone(&most));
            move || {
                most.fetch_max(running.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                ran.fetch_add(1, Ordering::SeqCst);
                running.fetch_sub(1, Ordering::SeqCst);
                round
            }
        });
        for _ in 0..round % 64 {
            std::hint::spin_loop();
        }
        match job.try_cancel() {
            Ok(()) => {
                taken += 1;
                assert_eq!(ran.load(Ordering::SeqCst), 0);
            }
            Err(job) => {
                assert_eq!(wait(job), round);
                assert_eq!(ran.load(Ordering::SeqCst), 1);
            }
        }
    }
    println!("{taken} of 10000 were taken back");
    assert!(most.load(Ordering::SeqCst) <= max_threads());
}

#[test]
fn a_panic_reaches_who_waits_and_the_thread_goes_on() {
    let pool = pool(PATIENCE);
    let failed = run_on(pool, || -> u32 { panic!("the work fails") });
    let result = catch_unwind(AssertUnwindSafe(|| wait(failed)));
    let panic = result.expect_err("the panic of the work");
    assert_eq!(panic.downcast_ref(), Some(&"the work fails"));
    assert_eq!(wait(run_on(pool, || 1)), 1);
}
