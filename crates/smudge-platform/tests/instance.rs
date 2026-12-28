//! Several processes of one app.
//!
//! This is a test program without the standard test runner, because the event loop of
//! a window needs the main thread: the program starts itself again as the app. The
//! processes meet in a directory below the target directory, and none of them shows a
//! window.

#![allow(clippy::print_stdout, reason = "the results are the output")]

fn main() -> std::process::ExitCode {
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    return desktop::main();
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    std::process::ExitCode::SUCCESS
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod desktop {
    use std::ffi::OsString;
    use std::io::{BufRead, BufReader, Write};
    use std::panic::catch_unwind;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, ExitCode, Stdio};
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
    use std::thread;
    use std::time::{Duration, Instant};

    use smudge_core::app::on_activate;
    use smudge_core::channel as messages;
    use smudge_core::widget::panel;
    use smudge_core::window::{self, WindowAttributes};
    use smudge_platform::backend::{
        DriverHandle, ExternalPresenter, ExternalWindow, Setup, SurfaceRequest,
    };
    use smudge_platform::{
        BackendError, Instance, PlatformError, RendererChoice, RunUntil, WindowOptions, run_with,
        single_instance,
    };

    /// How long a process may take for anything.
    const PATIENCE: Duration = Duration::from_secs(20);

    /// The argument that makes this program the app.
    const APP: &str = "--app";

    /// The app without a window system.
    const PLAIN: &str = "plain";

    /// The app on the event loop of a window that never shows.
    const HIDDEN: &str = "hidden";

    type Check = fn(&Directory);

    const CHECKS: &[(&str, Check)] = &[
        (
            "a_second_process_hands_its_start_over",
            a_second_process_hands_its_start_over,
        ),
        (
            "a_killed_process_is_in_nobodys_way",
            a_killed_process_is_in_nobodys_way,
        ),
        (
            "one_of_eight_processes_wins_and_hears_of_the_others",
            one_of_eight_processes_wins_and_hears_of_the_others,
        ),
        (
            "starts_wait_for_a_handler_until_too_many_do",
            starts_wait_for_a_handler_until_too_many_do,
        ),
        (
            "a_busy_app_takes_a_start_once_and_late",
            a_busy_app_takes_a_start_once_and_late,
        ),
        (
            "an_event_loop_without_a_window_hears_of_a_start",
            an_event_loop_without_a_window_hears_of_a_start,
        ),
    ];

    pub(super) fn main() -> ExitCode {
        let mut args = std::env::args_os().skip(1);
        if args.next().is_some_and(|first| first == APP) {
            let kind = args.next().expect("the kind of the app");
            return app(kind == HIDDEN, args.collect());
        }
        let mut failed = 0;
        for (name, check) in CHECKS {
            let passes = catch_unwind(|| check(&Directory::new())).is_ok();
            println!("test {name} ... {}", if passes { "ok" } else { "FAILED" });
            failed += u32::from(!passes);
        }
        println!("{} checks, {failed} failed", CHECKS.len());
        ExitCode::from(u8::from(failed > 0))
    }

    /// Where the processes of a check meet.
    struct Directory(PathBuf);

    impl Directory {
        fn new() -> Directory {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let count = COUNT.fetch_add(1, Ordering::Relaxed);
            let name = format!("i{}-{count}", std::process::id());
            let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
            let _ = std::fs::remove_dir_all(&path);
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            builder.create(&path).expect("the directory is writable");
            Directory(path)
        }

        /// Starts the app with `args`. On Unix it gets nothing of the session.
        fn start(&self, kind: &str, args: &[&str]) -> Process {
            let mut command = Command::new(std::env::current_exe().expect("it has a path"));
            #[cfg(unix)]
            command.env_clear();
            command
                .args([APP, kind])
                .args(args)
                .env("XDG_RUNTIME_DIR", &self.0)
                .env("TMPDIR", &self.0)
                .env("LOCALAPPDATA", &self.0)
                .current_dir(&self.0)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped());
            let mut child = command.spawn().expect("the test starts itself");
            let output = child.stdout.take().expect("the output is piped");
            let (send, lines) = channel();
            thread::spawn(move || {
                let mut lines = BufReader::new(output).lines().map_while(Result::ok);
                lines.try_for_each(|line| send.send(line))
            });
            Process { child, lines }
        }

        /// Starts the app, which is the first one, and waits until it hears of it.
        fn first(&self, kind: &str) -> Process {
            let first = self.start(kind, &["own"]);
            assert_eq!(first.line(), "primary");
            assert_eq!(first.line(), "heard own");
            first
        }

        /// Starts the app with `name`, and returns what became of it.
        fn later(&self, name: &str) -> String {
            self.start(PLAIN, &[name]).line()
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    struct Process {
        child: Child,
        lines: Receiver<String>,
    }

    impl Process {
        fn line(&self) -> String {
            let line = self.lines.recv_timeout(PATIENCE);
            line.expect("the process says something")
        }

        fn say(&mut self, line: &str) {
            let input = self.child.stdin.as_mut().expect("the input is piped");
            writeln!(input, "{line}").expect("the process listens");
        }

        fn says_nothing_for(&self, time: Duration) -> bool {
            self.lines.recv_timeout(time) == Err(RecvTimeoutError::Timeout)
        }

        /// Ends the input of the process, and returns whether it ends without an error.
        fn finish(mut self) -> bool {
            drop(self.child.stdin.take());
            let end = Instant::now() + PATIENCE;
            while Instant::now() < end {
                if let Some(status) = self.child.try_wait().expect("it is a child") {
                    return status.success();
                }
                thread::sleep(Duration::from_millis(5));
            }
            false
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    fn a_second_process_hands_its_start_over(directory: &Directory) {
        let first = directory.first(PLAIN);
        thread::sleep(Duration::from_millis(500));
        let began = Instant::now();
        let second = directory.start(PLAIN, &["a file", "", "ümläut"]);
        assert_eq!(first.line(), "heard a file,,ümläut");
        let took = began.elapsed();
        assert!(took < Duration::from_secs(1), "it took {took:?}");
        assert_eq!(second.line(), "forwarded");
        assert!(second.finish());
        assert!(first.says_nothing_for(Duration::from_millis(200)));
        assert!(first.finish());

        let next = directory.first(PLAIN);
        assert!(next.finish());
    }

    fn a_killed_process_is_in_nobodys_way(directory: &Directory) {
        for _ in 0..2 {
            drop(directory.first(PLAIN));
            let files = std::fs::read_dir(&directory.0).expect("it is there");
            assert_eq!(files.count(), 2, "the lock and what the killed one left");
        }
        let next = directory.first(PLAIN);
        assert_eq!(directory.later("later"), "forwarded");
        assert_eq!(next.line(), "heard later");
        assert!(next.finish());
    }

    fn one_of_eight_processes_wins_and_hears_of_the_others(directory: &Directory) {
        drop(directory.first(PLAIN));
        let names: Vec<String> = (0..8).map(|one| format!("start {one}")).collect();
        let each = names.iter().map(|name| directory.start(PLAIN, &[name]));
        let each: Vec<Process> = each.collect();
        let (mut winners, others): (Vec<_>, Vec<_>) = each
            .into_iter()
            .map(|one| (one.line(), one))
            .partition(|(line, _)| line == "primary");
        assert_eq!(winners.len(), 1);
        assert!(others.iter().all(|(line, _)| line == "forwarded"));
        let (_, winner) = winners.remove(0);
        let mut heard: Vec<String> = names.iter().map(|_| winner.line()).collect();
        heard.sort();
        let wanted: Vec<_> = names.iter().map(|name| format!("heard {name}")).collect();
        assert_eq!(heard, wanted);
        assert!(winner.finish());
    }

    fn starts_wait_for_a_handler_until_too_many_do(directory: &Directory) {
        let mut first = directory.start(PLAIN, &["deaf"]);
        assert_eq!(first.line(), "primary");
        let names: Vec<String> = (1..64).map(|one| one.to_string()).collect();
        for name in &names {
            assert_eq!(directory.later(name), "forwarded");
        }
        assert_eq!(directory.later("too many"), "Err(Unacknowledged)");
        first.say("listen");
        assert_eq!(first.line(), "heard deaf");
        for name in &names {
            assert_eq!(first.line(), format!("heard {name}"));
        }
        assert_eq!(directory.later("next"), "forwarded");
        assert_eq!(first.line(), "heard next");
        assert!(first.finish());
    }

    fn a_busy_app_takes_a_start_once_and_late(directory: &Directory) {
        let mut first = directory.first(PLAIN);
        first.say("sleep");
        assert_eq!(first.line(), "sleeps");
        let began = Instant::now();
        assert_eq!(directory.later("patient"), "Err(Unacknowledged)");
        assert!(began.elapsed() < Duration::from_millis(1900));
        assert_eq!(first.line(), "heard patient");
        assert!(first.says_nothing_for(Duration::from_millis(500)));
        assert!(first.finish());
    }

    /// The event loop of the system is the one that the app would have. On Linux it
    /// needs a server, which the tests with servers have.
    fn an_event_loop_without_a_window_hears_of_a_start(directory: &Directory) {
        if cfg!(target_os = "linux") {
            return;
        }
        let first = directory.first(HIDDEN);
        thread::sleep(Duration::from_millis(500));
        let began = Instant::now();
        assert_eq!(directory.later("later"), "forwarded");
        assert_eq!(first.line(), "heard later");
        assert!(began.elapsed() < Duration::from_secs(1));
        assert!(first.finish());
    }

    /// Runs the app until its input ends, if this is the first process of it.
    fn app(is_hidden: bool, args: Vec<OsString>) -> ExitCode {
        let is_deaf = args.first().is_some_and(|first| first == "deaf");
        let guard = match single_instance("a.app", args) {
            Ok(Instance::Primary(guard)) => guard,
            Ok(Instance::Forwarded) => {
                println!("forwarded");
                return ExitCode::SUCCESS;
            }
            Err(error) => {
                println!("Err({error:?})");
                return ExitCode::SUCCESS;
            }
        };
        println!("primary");
        let ended = if is_hidden {
            run_with(options(false), panel, move |_| react(is_deaf))
        } else {
            run_without_a_window(is_deaf)
        };
        drop(guard);
        if let Err(error) = &ended {
            println!("{error}");
        }
        ExitCode::from(u8::from(ended.is_err()))
    }

    fn options(is_visible: bool) -> WindowOptions {
        WindowOptions {
            window: WindowAttributes::new().visible(is_visible),
            run_until: RunUntil::Quit,
            renderer: RendererChoice::Cpu,
            ..WindowOptions::default()
        }
    }

    /// Says what each start brings.
    fn listen() {
        on_activate(|start| {
            assert!(start.cwd.is_some(), "each process has a directory");
            let args = start.args.iter().map(|one| one.to_string_lossy());
            println!("heard {}", args.collect::<Vec<_>>().join(","));
        });
    }

    /// Does what the check says, until the input ends.
    fn react(is_deaf: bool) {
        if !is_deaf {
            listen();
        }
        let heard = messages::channel(|line: Option<String>| match line.as_deref() {
            Some("listen") => listen(),
            Some("sleep") => {
                println!("sleeps");
                thread::sleep(Duration::from_secs(2));
            }
            _ => window::quit(),
        });
        thread::spawn(move || {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                let _ = heard.send(Some(line));
            }
            let _ = heard.send(None);
        });
    }

    /// A window that never has a surface.
    struct NoWindow;

    impl ExternalWindow for NoWindow {
        fn request(&self, _: SurfaceRequest<'_>) -> bool {
            false
        }

        fn request_redraw(&self) {}

        fn presenter(&self, _: (u32, u32)) -> Result<Box<dyn ExternalPresenter>, PlatformError> {
            Err(BackendError::new("nothing shows", "there is no window").into())
        }
    }

    fn run_without_a_window(is_deaf: bool) -> Result<(), PlatformError> {
        let (wake, woken) = channel();
        let setup = Setup::new(options(true), panel, move |_| react(is_deaf))?;
        let mut driver = DriverHandle::open(setup, Rc::new(NoWindow), move || {
            let _ = wake.send(());
        })?;
        while !driver.closing() {
            let wait = driver.turn().map_or(PATIENCE, |until| {
                until.saturating_duration_since(Instant::now())
            });
            if !driver.closing() {
                let _ = woken.recv_timeout(wait);
            }
        }
        driver.finish()
    }
}
