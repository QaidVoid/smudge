use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use super::fake::{FakeLogin, OWNER, is_closed};
use super::{Login, News, Pause, Refusal};
use crate::bus::tests::fake::put_u32;

fn open(manager: &FakeLogin) -> Login {
    Login::open(&manager.sockets(), None).expect("it knows this program")
}

/// Waits for the next thing that the login manager tells.
fn next(login: &mut Login) -> Result<News, Refusal> {
    loop {
        if let Some(news) = login.hear()? {
            return Ok(news);
        }
        let wait = rustix::event::Timespec::try_from(Duration::from_secs(10)).expect("short");
        let woken = rustix::event::poll(&mut [login.watch()], Some(&wait));
        assert_eq!(woken, Ok(1), "it tells something");
        login.listen();
    }
}

/// Checks that `file` leads to `end`.
fn assert_leads(file: OwnedFd, mut end: UnixStream) {
    UnixStream::from(file).write_all(b"x").expect("it is open");
    let mut heard = String::new();
    end.read_to_string(&mut heard).expect("a text");
    assert_eq!(heard, "x");
}

#[test]
fn a_device_comes_with_its_own_descriptor() {
    let manager = FakeLogin::start();
    let mut login = open(&manager);
    assert_eq!(login.seat, "seat0");
    login.take_control().expect("nobody else has it");
    let card = login.take((226, 0)).expect("it is there");
    let keyboard = login.take((13, 64)).expect("it is there");
    assert_leads(keyboard.expect("it is active"), manager.end_of((13, 64)));
    assert_leads(card.expect("it is active"), manager.end_of((226, 0)));
    let calls = ["TakeControl 0", "TakeDevice 226:0", "TakeDevice 13:64"];
    assert_eq!(manager.calls(3), calls);
}

#[test]
fn a_paused_device_has_none_until_it_goes_on() {
    let manager = FakeLogin::start();
    manager.state().pauses = true;
    let mut login = open(&manager);
    assert!(login.take((13, 64)).expect("it is there").is_none());
    assert!(is_closed(&manager.end_of((13, 64))));
    manager.resume((13, 64));
    let Ok(News::Resumed((13, 64), file)) = next(&mut login) else {
        panic!("it goes on");
    };
    assert_leads(file, manager.end_of((13, 64)));
}

#[test]
fn a_pause_says_why() {
    let manager = FakeLogin::start();
    let mut login = open(&manager);
    let whys = [
        ("pause", Pause::Asked),
        ("force", Pause::Forced),
        ("gone", Pause::Gone),
    ];
    for (text, why) in whys {
        manager.pause((226, 0), text);
        let news = next(&mut login).expect("it is there");
        assert!(matches!(news, News::Paused((226, 0), own) if own == why));
    }
}

#[test]
fn a_refusal_has_the_words_of_the_login_manager() {
    let manager = FakeLogin::start();
    manager.state().refusals = 1;
    let refusal = open(&manager).take_control();
    assert_eq!(
        refusal,
        Err(Refusal::Said("another program has it".to_owned()))
    );
}

#[test]
fn only_the_login_manager_itself_is_heard() {
    let manager = FakeLogin::start();
    let mut login = open(&manager);
    let (end, file) = UnixStream::pair().expect("a pair of sockets");
    let mut body = vec![];
    for number in [13, 64, 0] {
        put_u32(&mut body, number, false);
    }
    manager.signal(":1.99", ("ResumeDevice", "uuh"), &body, Some(file));
    manager.pause((13, 65), "force");
    let news = next(&mut login).expect("it is there");
    assert!(matches!(news, News::Paused((13, 65), _)));
    assert!(is_closed(&end), "what the stranger sent is closed");
}

#[test]
fn a_signal_without_its_descriptor_tells_nothing() {
    let manager = FakeLogin::start();
    let mut login = open(&manager);
    manager.signal(OWNER, ("ResumeDevice", "uuh"), &[0; 12], None);
    manager.pause((13, 65), "force");
    let news = next(&mut login).expect("it is there");
    assert!(matches!(news, News::Paused((13, 65), _)));
}

#[test]
fn a_program_without_a_session_has_no_login_manager() {
    let manager = FakeLogin::start();
    manager.state().knows_nobody = true;
    assert!(Login::open(&manager.sockets(), None).is_none());
    assert!(Login::open(&[], None).is_none());
}

#[test]
fn an_end_of_the_connection_is_told() {
    let manager = FakeLogin::start();
    let mut login = open(&manager);
    manager.hang_up();
    assert_eq!(next(&mut login).map(drop), Err(Refusal::Lost));
    assert_eq!(login.take((13, 64)).map(drop), Err(Refusal::Lost));
}
