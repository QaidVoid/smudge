use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use super::*;

const APP: &str = "org.example.Test";

/// A directory of a test, which only its owner can enter and which goes with it.
struct Directory(PathBuf);

impl Directory {
    fn new() -> Directory {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("smudge-{}-{count}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            let mut private = builder;
            std::os::unix::fs::DirBuilderExt::mode(&mut private, 0o700);
            private
        };
        builder.create(&path).expect("the directory is new");
        Directory(path)
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A place that the tests can make for any directory.
trait Made: Place {
    fn at(directory: &Directory) -> Self;
}

#[cfg(unix)]
impl Made for unix::Place {
    fn at(directory: &Directory) -> Self {
        unix::Place::new(&directory.0, APP).expect("the path is short")
    }
}

impl Made for tcp::Place {
    fn at(directory: &Directory) -> Self {
        tcp::Place::new(&directory.0, APP).expect("every name fits")
    }
}

/// Runs a check for each way in which processes can meet.
macro_rules! everywhere {
    ($($name:ident),* $(,)?) => {
        #[cfg(unix)]
        mod over_a_socket {
            $(#[test] fn $name() { super::$name::<super::unix::Place>(); })*
        }
        mod over_a_port {
            $(#[test] fn $name() { super::$name::<super::tcp::Place>(); })*
        }
    };
}

everywhere!(
    a_start_arrives_once,
    a_bad_message_leaves_the_app_alone,
    the_ninth_connection_closes_at_once,
    a_start_that_is_never_confirmed_is_sent_once,
    a_process_that_never_reads_holds_nobody_up,
    a_start_waits_until_the_first_one_listens,
    without_a_listener_the_look_ends,
    a_start_takes_over_from_one_that_ends_before_it_listens,
    what_a_dead_process_left_behind_does_not_count,
    the_thread_ends_with_the_server,
    a_busy_app_gets_the_start_once,
    no_start_wins_twice_or_loses_its_place,
    starts_wait_in_order_until_the_app_runs,
);

fn start(name: &str) -> Activation {
    Activation::new([name.into()])
}

fn elect_at<P: Made>(directory: &Directory, name: &str) -> Result<Role, InstanceError> {
    elect(&directory.0, APP, &P::at(directory), &start(name))
}

fn lock(directory: &Directory) -> File {
    let lock = open_private(&directory.0.join(format!("{APP}.lock"))).expect("it opens");
    lock.try_lock().expect("nobody has it");
    lock
}

/// An app that has the lock, listens and takes each start at once.
struct Running<P: Place> {
    server: Option<Server<P>>,
    inbox: Weak<Inbox>,
    heard: Receiver<String>,
    _lock: File,
}

fn name_of(start: &Activation) -> String {
    let name = start.args.first().expect("each start has a name");
    name.to_str().expect("it is text").to_owned()
}

fn running<P: Made>(directory: &Directory) -> Running<P> {
    let lock = lock(directory);
    let inbox = Arc::new(Inbox::default());
    let (hears, heard) = channel();
    inbox.run_on(&Waker::new(move |event| {
        if let PlatformEvent::Activation(start, answer) = event {
            hears.send(name_of(&start)).expect("the test listens");
            if let Some(answer) = answer {
                answer.send(()).expect("somebody waits");
            }
        }
    }));
    let weak = Arc::downgrade(&inbox);
    let server = Server::start(P::at(directory), inbox).expect("it listens");
    Running {
        server: Some(server),
        inbox: weak,
        heard,
        _lock: lock,
    }
}

impl<P: Place> Running<P> {
    fn heard(&self) -> Vec<String> {
        self.heard.try_iter().collect()
    }
}

fn soon() -> Instant {
    Instant::now() + LOOKING
}

fn connect<P: Made>(directory: &Directory) -> P::Stream {
    let stream = P::at(directory).connect(soon()).expect("nothing fails");
    stream.expect("somebody listens")
}

/// Returns whether the other side closed `stream` within `time`.
fn closes(stream: &mut impl Stream, time: Duration) -> bool {
    stream.limit_reads(time).expect("the limit is sound");
    match stream.read(&mut [0]) {
        Ok(read) => read == 0,
        Err(error) => error.kind() == ErrorKind::ConnectionReset,
    }
}

fn a_start_arrives_once<P: Made>() {
    let directory = Directory::new();
    let app = running::<P>(&directory);
    let role = elect_at::<P>(&directory, "second").expect("the app answers");
    assert!(matches!(role, Role::Forwarded));
    assert_eq!(app.heard(), ["second"]);
}

fn a_bad_message_leaves_the_app_alone<P: Made>() {
    let directory = Directory::new();
    let app = running::<P>(&directory);
    let good = message::encode(&start("cut")).expect("it is short");

    let mut long = connect::<P>(&directory);
    let length = (message::MAX_LENGTH as u32 + 1).to_be_bytes();
    long.write_all(&length).expect("it is sent");
    assert!(
        closes(&mut long, PATIENCE / 2),
        "a long message is refused at once"
    );

    let mut wrong = connect::<P>(&directory);
    wrong.write_all(&[0, 0, 0, 1, 99]).expect("it is sent");
    assert!(
        closes(&mut wrong, PATIENCE / 2),
        "another format is refused at once"
    );

    let mut cut = connect::<P>(&directory);
    cut.write_all(&good[..good.len() - 1]).expect("it is sent");
    drop(cut);

    let mut slow = connect::<P>(&directory);
    let began = Instant::now();
    let mut over = false;
    for byte in &good {
        over = slow.write_all(&[*byte]).is_err();
        if over || began.elapsed() > PATIENCE * 2 {
            break;
        }
        thread::sleep(PATIENCE / 10);
    }
    assert!(over || closes(&mut slow, PATIENCE), "a slow message ends");

    assert!(app.heard().is_empty());
    elect_at::<P>(&directory, "good").expect("the app answers as before");
    assert_eq!(app.heard(), ["good"]);
}

fn the_ninth_connection_closes_at_once<P: Made>() {
    let directory = Directory::new();
    let app = running::<P>(&directory);
    let mut held: Vec<_> = (0..MAX_OPEN).map(|_| connect::<P>(&directory)).collect();
    let ninth = P::at(&directory).connect(Instant::now() + PATIENCE / 4);
    if let Ok(Some(mut ninth)) = ninth {
        assert!(closes(&mut ninth, PATIENCE / 4));
    }
    assert!(!closes(&mut held[0], Duration::from_millis(1)));
    drop(held);
    elect_at::<P>(&directory, "next").expect("there is room again");
    assert_eq!(app.heard(), ["next"]);
}

/// Plays an app that takes connections with `with`, and returns how many came.
fn plays<P: Made>(
    directory: &Directory,
    with: impl Fn(&mut P::Stream) + Send + 'static,
) -> (File, Arc<AtomicUsize>) {
    let lock = lock(directory);
    let mut place = P::at(directory);
    let listener = place.listen().expect("it listens");
    let count = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&count);
    thread::spawn(move || {
        let mut open = Vec::new();
        while let Ok(mut stream) = P::accept(&listener) {
            if place.check(&mut stream, soon()).is_ok() {
                counted.fetch_add(1, Ordering::Relaxed);
                with(&mut stream);
            }
            open.push(stream);
        }
    });
    (lock, count)
}

fn a_start_that_is_never_confirmed_is_sent_once<P: Made>() {
    let directory = Directory::new();
    let sent = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&sent);
    let (lock, count) = plays::<P>(&directory, move |stream| {
        let mut length = [0; 4];
        read_by(stream, &mut length, soon()).expect("the message comes");
        let mut body = vec![0; u32::from_be_bytes(length) as usize];
        read_by(stream, &mut body, soon()).expect("all of it comes");
        counted.fetch_add(1, Ordering::Relaxed);
    });
    let began = Instant::now();
    let role = elect_at::<P>(&directory, "lost");
    assert!(matches!(role, Err(InstanceError::Unacknowledged)));
    assert!(began.elapsed() < PATIENCE * 3 / 2);
    drop(lock);
    thread::sleep(PAUSES[1] * 2);
    assert_eq!(count.load(Ordering::Relaxed), 1, "it connects once");
    assert_eq!(sent.load(Ordering::Relaxed), 1, "it sends once");
}

fn a_process_that_never_reads_holds_nobody_up<P: Made>() {
    let directory = Directory::new();
    let (_lock, count) = plays::<P>(&directory, |_| {});
    let long = "x".repeat(message::MAX_LENGTH - 1024);
    let began = Instant::now();
    let role = elect_at::<P>(&directory, &long);
    assert!(matches!(role, Err(InstanceError::Unacknowledged)));
    assert!(began.elapsed() < PATIENCE * 5 / 2);
    assert_eq!(count.load(Ordering::Relaxed), 1);
}

fn a_start_waits_until_the_first_one_listens<P: Made>() {
    let directory = Directory::new();
    let held = lock(&directory);
    thread::scope(|scope| {
        let second = scope.spawn(|| elect_at::<P>(&directory, "early"));
        thread::sleep(PATIENCE / 4);
        assert!(!second.is_finished(), "it waits");
        drop(held);
        let app = running::<P>(&directory);
        let role = second.join().expect("it does not panic");
        assert!(matches!(role, Ok(Role::Forwarded)));
        assert_eq!(app.heard(), ["early"]);
    });
}

fn without_a_listener_the_look_ends<P: Made>() {
    let directory = Directory::new();
    let _lock = lock(&directory);
    let began = Instant::now();
    let role = elect_at::<P>(&directory, "nobody");
    assert!(matches!(role, Err(InstanceError::NoPrimary)));
    let took = began.elapsed();
    assert!(took >= LOOKING && took < LOOKING * 2, "it took {took:?}");
}

fn a_start_takes_over_from_one_that_ends_before_it_listens<P: Made>() {
    let directory = Directory::new();
    let held = lock(&directory);
    thread::scope(|scope| {
        let second = scope.spawn(|| elect_at::<P>(&directory, "heir"));
        thread::sleep(PATIENCE / 4);
        drop(held);
        let role = second.join().expect("it does not panic");
        let Ok(Role::Primary(_lock)) = role else {
            panic!("nobody else has the lock");
        };
        let inbox = Arc::new(Inbox::default());
        let _server = Server::start(P::at(&directory), inbox).expect("it listens");
        drop(connect::<P>(&directory));
    });
}

fn what_a_dead_process_left_behind_does_not_count<P: Made>() {
    let directory = Directory::new();
    let mut place = P::at(&directory);
    drop(place.listen().expect("it listens"));
    let left = std::fs::read_dir(&directory.0)
        .expect("it can be read")
        .count();
    assert_eq!(left, 1, "the dead process left something");
    let role = elect_at::<P>(&directory, "first").expect("the lock is free");
    assert!(matches!(role, Role::Primary(_)));
    drop(role);
    let app = running::<P>(&directory);
    elect_at::<P>(&directory, "second").expect("the app answers");
    assert_eq!(app.heard(), ["second"]);
}

fn the_thread_ends_with_the_server<P: Made>() {
    let directory = Directory::new();
    let mut app = running::<P>(&directory);
    assert!(app.inbox.upgrade().is_some());
    drop(app.server.take());
    assert!(app.inbox.upgrade().is_none(), "the thread let go of it");
    let left = P::at(&directory).connect(soon()).expect("nothing fails");
    assert!(left.is_none(), "nobody listens");
    let names = std::fs::read_dir(&directory.0).expect("it can be read");
    let names: Vec<_> = names.flatten().map(|entry| entry.file_name()).collect();
    assert_eq!(names, [format!("{APP}.lock").as_str()]);
}

fn a_busy_app_gets_the_start_once<P: Made>() {
    let directory = Directory::new();
    let _lock = lock(&directory);
    let (post, posted) = channel();
    let inbox = Arc::new(Inbox::default());
    inbox.run_on(&Waker::new(move |event| {
        post.send(event).expect("it is kept")
    }));
    let _server = Server::start(P::at(&directory), inbox).expect("it listens");
    let role = elect_at::<P>(&directory, "patient");
    assert!(matches!(role, Err(InstanceError::Unacknowledged)));
    let events: Vec<PlatformEvent> = posted.try_iter().collect();
    let [PlatformEvent::Activation(start, Some(answer))] = &events[..] else {
        panic!("the start came once");
    };
    assert_eq!(name_of(start), "patient");
    assert!(answer.try_send(()).is_err(), "nobody waits for it anymore");
}

/// Hands the place on many times, each time with another start on its way.
fn no_start_wins_twice_or_loses_its_place<P: Made>() {
    let directory = Directory::new();
    let has_it = AtomicBool::new(false);
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..8 {
                    match elect_at::<P>(&directory, "turn") {
                        Ok(Role::Primary(lock)) => {
                            assert!(!has_it.swap(true, Ordering::SeqCst), "two won");
                            let inbox = Arc::new(Inbox::default());
                            inbox.run_on(&Waker::new(|event| {
                                if let PlatformEvent::Activation(_, Some(answer)) = event {
                                    let _ = answer.send(());
                                }
                            }));
                            let seat = Seat {
                                _server: Server::start(P::at(&directory), inbox)
                                    .expect("it listens"),
                                _lock: lock,
                            };
                            thread::sleep(Duration::from_millis(2));
                            assert!(
                                std::fs::read_dir(&directory.0)
                                    .is_ok_and(|files| files.count() >= 2),
                                "nobody took the socket away"
                            );
                            has_it.store(false, Ordering::SeqCst);
                            drop(seat);
                        }
                        Ok(Role::Forwarded) | Err(InstanceError::Unacknowledged) => {}
                        Err(error) => panic!("{error}"),
                    }
                }
            });
        }
    });
}

fn starts_wait_in_order_until_the_app_runs<P: Made>() {
    let directory = Directory::new();
    let _lock = lock(&directory);
    let inbox = Arc::new(Inbox::default());
    inbox.keep(start("own"), None);
    let _server = Server::start(P::at(&directory), Arc::clone(&inbox)).expect("it listens");
    let mut names = vec!["own".to_owned()];
    thread::scope(|scope| {
        for turn in 0..3 {
            let name = format!("early {turn}");
            names.push(name.clone());
            let directory = &directory;
            scope.spawn(move || {
                let role = elect_at::<P>(directory, &name);
                assert!(matches!(role, Ok(Role::Forwarded)));
            });
            thread::sleep(PATIENCE / 10);
        }
        let (hears, heard) = channel();
        inbox.run_on(&Waker::new(move |event| {
            if let PlatformEvent::Activation(start, answer) = event {
                hears.send(name_of(&start)).expect("the test listens");
                if let Some(answer) = answer {
                    let _ = answer.send(());
                }
            }
        }));
        assert_eq!(heard.try_iter().collect::<Vec<_>>(), names);
    });
}

/// A place where nobody comes, which looks at the lock when it is cleared.
struct Watched {
    lock: PathBuf,
    wake: Sender<()>,
    woken: Mutex<Receiver<()>>,
    was_locked: Arc<AtomicBool>,
}

impl Place for Watched {
    type Stream = std::net::TcpStream;
    type Listener = Receiver<()>;

    fn listen(&mut self) -> io::Result<Receiver<()>> {
        let (_, nothing) = channel();
        let woken = self.woken.get_mut().expect("nobody panicked");
        Ok(std::mem::replace(woken, nothing))
    }

    fn accept(woken: &Receiver<()>) -> io::Result<std::net::TcpStream> {
        let _ = woken.recv();
        Err(ErrorKind::ConnectionAborted.into())
    }

    fn check(&self, _: &mut std::net::TcpStream, _: Instant) -> io::Result<()> {
        Ok(())
    }

    fn connect(&self, _: Instant) -> io::Result<Option<std::net::TcpStream>> {
        Ok(None)
    }

    fn wake(&self) -> bool {
        self.wake.send(()).is_ok()
    }

    fn clear(&self) {
        let is_free = takes(&open_private(&self.lock).expect("it opens"));
        self.was_locked
            .store(!is_free.expect("it can be asked"), Ordering::Release);
    }
}

#[test]
fn the_lock_is_free_only_after_the_place_is_cleared() {
    let directory = Directory::new();
    let (wake, woken) = channel();
    let was_locked = Arc::new(AtomicBool::new(false));
    let place = Watched {
        lock: directory.0.join(format!("{APP}.lock")),
        wake,
        woken: Mutex::new(woken),
        was_locked: Arc::clone(&was_locked),
    };
    drop(Seat {
        _lock: lock(&directory),
        _server: Server::start(place, Arc::default()).expect("it listens"),
    });
    assert!(was_locked.load(Ordering::Acquire));
    drop(lock(&directory));
}

#[test]
fn an_app_that_does_not_run_yet_keeps_only_so_many_starts() {
    let inbox = Inbox::default();
    for _ in 0..MAX_WAITING {
        inbox.keep(start("kept"), None);
    }
    let began = Instant::now();
    assert!(!inbox.hand_over(start("one too many")));
    assert!(began.elapsed() < PATIENCE / 2, "it is refused at once");
}

#[test]
fn an_app_id_has_the_form_of_a_domain() {
    for good in ["org.example.Notes", "a.b", "org.my-app.Tool_2"] {
        assert!(is_app_id(good), "{good}");
    }
    for bad in [
        "", "notes", ".a", "a.", "a..b", "a/b.c", "../a.b", "a b.c", "ä.b", "a.b\0",
    ] {
        assert!(!is_app_id(bad), "{bad:?}");
    }
}

#[cfg(unix)]
mod on_unix {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn mode(path: &Path) -> u32 {
        let about = std::fs::metadata(path).expect("it is there");
        about.permissions().mode() & 0o777
    }

    fn allow(path: &Path, mode: u32) {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(path, mode).expect("it belongs to the test");
    }

    #[test]
    fn only_the_person_can_reach_the_socket_and_the_lock() {
        let directory = Directory::new();
        let _app = running::<unix::Place>(&directory);
        for name in ["lock", "instance"] {
            assert_eq!(mode(&directory.0.join(format!("{APP}.{name}"))), 0o600);
        }
    }

    #[test]
    fn a_directory_that_others_can_enter_or_own_is_refused() {
        let directory = Directory::new();
        let user = unix::user().expect("a pipe opens");
        assert!(unix::is_private(&directory.0, user));
        assert!(!unix::is_private(&directory.0, user + 1));
        assert!(!unix::is_private(&directory.0.join("none"), user));
        for wide in [0o755, 0o750, 0o701] {
            allow(&directory.0, wide);
            assert!(!unix::is_private(&directory.0, user), "{wide:o}");
        }
    }

    #[test]
    fn a_name_that_is_too_long_for_a_socket_is_refused() {
        let directory = Directory::new();
        let long = format!("org.{}", "x".repeat(120));
        let place = unix::Place::new(&directory.0, &long);
        assert!(matches!(place, Err(InstanceError::InvalidAppId)));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_lock_that_fails_is_not_the_one_of_another_process() {
        const PATH_ALONE: i32 = 0o10_000_000;
        let directory = Directory::new();
        let mut options = OpenOptions::new();
        std::os::unix::fs::OpenOptionsExt::custom_flags(options.read(true), PATH_ALONE);
        let unlockable = options.open(&directory.0).expect("it is there");
        assert!(takes(&unlockable).is_err());
    }

    #[test]
    fn a_lock_that_does_not_open_elects_nobody() {
        let directory = Directory::new();
        let _app = running::<unix::Place>(&directory);
        let path = directory.0.join(format!("{APP}.lock"));
        std::fs::remove_file(&path).expect("it is there");
        std::fs::create_dir(&path).expect("the name is free");
        let role = elect_at::<unix::Place>(&directory, "unlucky");
        assert!(matches!(role, Err(InstanceError::Io(_))));
    }
}

#[test]
fn a_stranger_on_the_port_learns_nothing_of_the_start() {
    let directory = Directory::new();
    let lock = lock(&directory);
    let stranger = std::net::TcpListener::bind("127.0.0.1:0").expect("a port is free");
    let port = stranger.local_addr().expect("it has an address").port();
    let record = format!("{port} {:032x} {:032x}\n", 1, 2);
    let path = directory.0.join(format!("{APP}.endpoint"));
    std::fs::write(path, record).expect("the directory is there");
    let learned = thread::spawn(move || {
        let mut learned = Vec::new();
        for stream in stranger.incoming().take(2).flatten() {
            let mut stream = stream;
            let mut question = [0; 16];
            stream
                .read_exact(&mut question)
                .expect("the question comes");
            stream.write_all(&[0; 16]).expect("the answer goes");
            let _ = stream.read_to_end(&mut learned);
        }
        learned
    });
    let role = elect_at::<tcp::Place>(&directory, "private");
    assert!(matches!(role, Err(InstanceError::NoPrimary)));
    assert!(learned.join().expect("it does not panic").is_empty());
    drop(lock);
}

#[test]
fn a_process_without_the_secret_is_not_heard() {
    let directory = Directory::new();
    let app = running::<tcp::Place>(&directory);
    let path = directory.0.join(format!("{APP}.endpoint"));
    let record = std::fs::read_to_string(path).expect("the app wrote it");
    let port = record.split(' ').next().expect("it has a port");
    let mut stream =
        std::net::TcpStream::connect(format!("127.0.0.1:{port}")).expect("everybody can connect");
    let message = message::encode(&start("intruder")).expect("it is short");
    let _ = stream.write_all(&[&[0; 16], &message[..]].concat());
    assert!(closes(&mut stream, PATIENCE / 2));
    assert!(app.heard().is_empty());
}
