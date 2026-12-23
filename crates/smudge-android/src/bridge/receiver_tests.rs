use std::sync::mpsc;
use std::sync::mpsc::RecvTimeoutError::{Disconnected, Timeout};
use std::thread;
use std::time::{Duration, Instant};

use super::{Receiver, publish};

const NOW: Duration = Duration::ZERO;
/// Long enough for a thread to be woken, and short enough for a failure.
const LONG: Duration = Duration::from_secs(5);

fn sends(handler: i32, messages: impl IntoIterator<Item = u8>) {
    for message in messages {
        publish(handler, "samples", || Some(vec![message]));
    }
}

#[test]
fn a_full_receiver_loses_the_oldest_and_shows_the_gap_before_the_next_one() {
    let mut samples = Receiver::open(-1, "samples", 3);
    sends(-1, 0..3);
    assert_eq!((samples.recv(NOW), samples.dropped()), (Ok(vec![0]), 0));
    sends(-1, 3..6);
    let left: Vec<_> = std::iter::from_fn(|| {
        let message = samples.recv(NOW).ok()?;
        Some((message[0], samples.dropped()))
    })
    .collect();
    assert_eq!(left, [(3, 2), (4, 2), (5, 2)]);

    sends(-1, 6..8);
    publish(-1, "samples", || None);
    sends(-1, 8..9);
    let next: Vec<_> = (0..3)
        .map(|_| (samples.recv(NOW).expect("a message")[0], samples.dropped()))
        .collect();
    assert_eq!(next, [(6, 2), (7, 2), (8, 3)], "one was too long");
}

#[test]
fn a_loss_after_the_last_message_shows_with_the_next_one() {
    let mut samples = Receiver::open(-2, "samples", 1);
    sends(-2, 0..1);
    assert_eq!(samples.recv(NOW), Ok(vec![0]));
    sends(-2, 1..3);
    assert_eq!(samples.dropped(), 0, "the gap lies ahead");
    assert_eq!(samples.recv(NOW), Ok(vec![2]));
    assert_eq!(samples.dropped(), 1);
}

#[test]
fn a_receiver_tells_a_pause_from_the_end_and_waits_no_longer_than_asked() {
    let mut samples = Receiver::open(-3, "samples", 2);
    assert_eq!(samples.recv(NOW), Err(Timeout));
    let started = Instant::now();
    assert_eq!(samples.recv(Duration::from_millis(30)), Err(Timeout));
    assert!(started.elapsed() >= Duration::from_millis(30));

    sends(-3, 0..1);
    let mut newer = Receiver::open(-3, "samples", 2);
    assert_eq!(samples.recv(LONG), Ok(vec![0]), "what came is kept");
    assert_eq!(samples.recv(LONG), Err(Disconnected));
    drop(samples);
    sends(-3, 1..2);
    assert_eq!(newer.recv(NOW), Ok(vec![1]), "the newer one goes on");
}

#[test]
fn a_message_and_the_end_wake_a_thread_that_waits() {
    let mut samples = Receiver::open(-4, "samples", 1);
    let (tell, told) = mpsc::channel();
    let worker = thread::spawn(move || {
        for _ in 0..2 {
            tell.send(samples.recv(LONG)).expect("the test listens");
        }
    });
    let soon = LONG / 4;
    thread::sleep(Duration::from_millis(20));
    sends(-4, 0..1);
    assert_eq!(told.recv_timeout(soon), Ok(Ok(vec![0])));
    thread::sleep(Duration::from_millis(20));
    super::end_all(&[-4]);
    assert_eq!(told.recv_timeout(soon), Ok(Err(Disconnected)));
    worker.join().expect("the worker ends");
}

#[test]
fn the_end_shows_the_losses_that_no_message_followed() {
    let mut samples = Receiver::open(-7, "samples", 2);
    sends(-7, 0..1);
    publish(-7, "samples", || None);
    super::end_all(&[-7]);
    assert_eq!((samples.recv(NOW), samples.dropped()), (Ok(vec![0]), 0));
    assert_eq!(
        (samples.recv(NOW), samples.dropped()),
        (Err(Disconnected), 1)
    );
}

#[test]
fn a_receiver_that_ends_while_a_message_is_copied_takes_nothing_more() {
    let mut samples = Receiver::open(-8, "samples", 2);
    publish(-8, "samples", || {
        super::end_all(&[-8]);
        Some(vec![1])
    });
    assert_eq!(samples.recv(NOW), Err(Disconnected));
    assert_eq!(samples.recv(NOW), Err(Disconnected));

    let samples = Receiver::open(-8, "samples", 2);
    let mut newer = None;
    publish(-8, "samples", || {
        newer = Some(Receiver::open(-8, "samples", 2));
        Some(vec![2])
    });
    drop(samples);
    let mut newer = newer.expect("a receiver");
    assert_eq!(newer.recv(NOW), Ok(vec![2]), "it goes to the newer one");
}

/// Every message is one of four bytes that count from zero, so its place in the
/// row shows what a receiver has to say about the losses before it.
#[test]
fn every_message_of_a_busy_thread_is_received_or_lost_at_its_place() {
    const ALL: u32 = 20_000;
    let mut samples = Receiver::open(-9, "samples", 4);
    let publisher = thread::spawn(|| {
        for count in 0..ALL {
            let whole = count % 7 != 3;
            publish(-9, "samples", || {
                whole.then(|| count.to_be_bytes().to_vec())
            });
        }
        super::end_all(&[-9]);
    });
    let mut received = 0;
    loop {
        match samples.recv(LONG) {
            Ok(message) => {
                let count = u32::from_be_bytes(message.try_into().expect("four bytes"));
                assert_eq!(u64::from(count), received + samples.dropped());
                received += 1;
            }
            Err(end) => {
                assert_eq!(end, Disconnected);
                break;
            }
        }
    }
    assert_eq!(received + samples.dropped(), u64::from(ALL));
    publisher.join().expect("the publisher ends");
}

#[test]
fn a_receiver_that_takes_over_misses_nothing_of_a_busy_thread() {
    const ALL: u32 = 20_000;
    let mut samples = Receiver::open(-10, "samples", 4);
    let publisher = thread::spawn(|| {
        for _ in 0..ALL {
            publish(-10, "samples", || Some(Vec::new()));
        }
        super::end_all(&[-10]);
    });
    let mut all = 0;
    let mut drain = |mut old: Receiver| {
        let mut received = 0;
        while old.recv(LONG).is_ok() {
            received += 1;
        }
        all += received + old.dropped();
    };
    for _ in 0..500 {
        if publisher.is_finished() {
            break;
        }
        let newer = Receiver::open(-10, "samples", 4);
        drain(std::mem::replace(&mut samples, newer));
        thread::yield_now();
    }
    if publisher.is_finished() {
        super::end_all(&[-10]);
    }
    drain(samples);
    assert_eq!(all, u64::from(ALL));
    publisher.join().expect("the publisher ends");
}

#[test]
fn only_the_receiver_of_a_topic_makes_java_copy_a_message() {
    let unread = || panic!("nobody receives this");
    let samples = Receiver::open(-5, "samples", 1);
    publish(-5, "other", unread);
    publish(-6, "samples", unread);
    drop(samples);
    publish(-5, "samples", unread);
}
