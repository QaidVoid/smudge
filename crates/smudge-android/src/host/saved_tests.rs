use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use smudge_core::app::{on_save_state, restored_state};
use smudge_core::restore::keep;
use smudge_core::widget::panel;
use smudge_platform::WindowOptions;

use super::{Host, KEPT_FOR, MOST_IN_BUNDLE, forget};
use crate::run;

/// More than what a bundle takes.
const LARGE: usize = 100_000;

thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn log(text: &str) {
    LOG.with_borrow_mut(|log| log.push(String::from(text)));
}

/// The files of one test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let name = format!("smudge-saved-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        Folder(folder)
    }

    /// The file of the task with this number.
    fn task(&self, number: i32) -> PathBuf {
        self.0.join("state").join(name(number))
    }
}

/// The name that an activity of the task with this number gives itself.
fn name(number: i32) -> String {
    format!("0b7c1f0e-52a4-4e0b-9a3e-7d1c5b2f6a90-{number}")
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// One process of the app, which ends when it is dropped.
struct Process {
    host: Host,
    /// What the app keeps. It starts with what it got back.
    state: Rc<RefCell<Option<Vec<u8>>>>,
}

impl Process {
    /// Starts the process for an activity that has `bundle` from an earlier
    /// one.
    fn start(file: &Path, bundle: Option<&[u8]>) -> Process {
        Process::start_at(SystemTime::now(), file, bundle, &[])
    }

    /// `tasks` are those that Android knows, and none when it does not say.
    fn start_at(now: SystemTime, file: &Path, bundle: Option<&[u8]>, tasks: &[i32]) -> Process {
        let state = Rc::new(RefCell::new(None));
        let kept = Rc::clone(&state);
        let main = move || {
            let kept = Rc::clone(&kept);
            let build = move || {
                kept.replace(restored_state());
                on_save_state(move || kept.borrow().clone().unwrap_or_default());
                panel()
            };
            run::run(WindowOptions::default(), build).expect("the options are sound");
        };
        let mut host = Host::new(main, log).expect("a pair of sockets");
        let tasks: Vec<_> = [1].iter().chain(tasks).copied().collect();
        assert!(restore(&mut host, file, bundle, &tasks, now));
        host.create(1, 200, 100, 2.0);
        Process { host, state }
    }

    /// Changes the state to `size` bytes of `fill` and saves it, and returns
    /// the bundle.
    fn save(&mut self, file: &Path, fill: u8, size: usize) -> Vec<u8> {
        self.state.replace(Some(vec![fill; size]));
        self.host.save(1, file).expect("the app keeps something")
    }

    /// Checks that the app got back `size` bytes of `fill`.
    fn has(&self, fill: u8, size: usize) {
        let state = self.state.borrow();
        let state = state.as_ref().expect("the app got its state back");
        assert_eq!((state.first(), state.len()), (Some(&fill), size));
    }

    fn has_nothing(&self) {
        assert!(self.state.borrow().is_none());
    }
}

fn restore(
    host: &mut Host,
    file: &Path,
    bundle: Option<&[u8]>,
    tasks: &[i32],
    now: SystemTime,
) -> bool {
    let folder = file.parent().expect("a folder");
    let task = file.file_name().and_then(|name| name.to_str());
    let bundle = bundle.map(Vec::from);
    host.restore(folder, task.expect("a name"), bundle, tasks, now)
}

#[test]
fn a_record_that_a_bundle_cannot_take_goes_into_the_file() {
    let folder = Folder::new("routes");
    let file = folder.task(1);
    let beside = Process::start(&file, None).save(&file, 1, 0).len();
    for (more, in_file) in [(0, false), (1, true)] {
        let size = MOST_IN_BUNDLE - beside + more;
        let bundle = Process::start(&file, None).save(&file, 7, size);
        assert_eq!(bundle.is_empty(), in_file);
        assert_eq!(file.exists(), in_file);
        Process::start(&file, Some(&bundle)).has(7, size);
    }
}

#[test]
fn a_kept_bundle_finds_the_newest_file() {
    let folder = Folder::new("newest");
    let file = folder.task(1);
    let mut process = Process::start(&file, None);
    let kept = process.save(&file, 1, LARGE);
    process.save(&file, 2, LARGE);
    process.save(&file, 3, LARGE + 1);
    drop(process);
    Process::start(&file, Some(&kept)).has(3, LARGE + 1);
}

#[test]
fn a_kept_bundle_finds_a_small_state_that_is_newer() {
    let folder = Folder::new("small");
    let file = folder.task(1);
    let mut process = Process::start(&file, None);
    let kept = process.save(&file, b'x', LARGE);
    let last = process.save(&file, 2, 10);
    drop(process);
    for bundle in [kept, last] {
        Process::start(&file, Some(&bundle)).has(2, 10);
    }
    let left = fs::read(&file).expect("the file");
    assert!(!left.contains(&b'x'), "the old text is still on the disk");
}

#[test]
fn an_app_that_keeps_nothing_any_more_leaves_no_file() {
    let folder = Folder::new("nothing");
    let file = folder.task(1);
    let mut process = Process::start(&file, None);
    process.save(&file, 1, LARGE);
    process.host.destroyed(1, true);
    assert!(process.host.save(1, &file).is_none());
    assert!(!file.exists());
}

#[test]
fn a_record_in_a_kept_bundle_counts_and_leaves_the_file() {
    let folder = Folder::new("inline");
    let file = folder.task(1);
    let mut process = Process::start(&file, None);
    let kept = process.save(&file, 1, 10);
    process.save(&file, 2, LARGE);
    drop(process);
    Process::start(&file, Some(&kept)).has(1, 10);
    assert!(file.exists());
}

#[test]
fn a_file_that_cannot_be_written_leaves_the_bytes_of_the_app() {
    let folder = Folder::new("write");
    let file = folder.task(1);
    let page = Rc::new(RefCell::new(vec![1; 10]));
    let draft = Rc::new(RefCell::new(vec![1; LARGE]));
    let got = Rc::new(RefCell::new((None, None)));
    let starts = |bundle: Option<&[u8]>| {
        let (page, draft, got) = (page.clone(), draft.clone(), got.clone());
        let main = move || {
            let (page, draft, got) = (page.clone(), draft.clone(), got.clone());
            let build = move || {
                let back = keep("draft", move || Some(draft.borrow().clone()));
                got.replace((restored_state(), back));
                on_save_state(move || page.borrow().clone());
                panel()
            };
            run::run(WindowOptions::default(), build).expect("the options are sound");
        };
        let mut host = Host::new(main, log).expect("a pair of sockets");
        assert!(restore(&mut host, &file, bundle, &[1], SystemTime::now()));
        host.create(1, 200, 100, 2.0);
        host
    };
    let mut host = starts(None);
    let kept = host.save(1, &file).expect("an app with state");
    assert!(kept.is_empty() && file.exists());

    let way = file.with_extension("new");
    fs::create_dir(&way).expect("something is in the way");
    page.replace(vec![2; 10]);
    draft.replace(vec![2; LARGE]);
    let less = host.save(1, &file).expect("the bytes of the app");
    let told = LOG.take().join("\n");
    assert!(told.contains("could not be saved"), "{told}");
    drop(starts(Some(&less)));
    assert_eq!(got.take(), (Some(vec![2; 10]), None));
    drop(starts(Some(&kept)));
    assert_eq!(got.take(), (Some(vec![1; 10]), Some(vec![1; LARGE])));

    page.replace(vec![3; MOST_IN_BUNDLE]);
    assert_eq!(host.save(1, &file), None, "the bytes do not fit either");
    page.replace(vec![4; 10]);
    draft.replace(vec![4; 20]);
    let whole = host.save(1, &file).expect("a small state");
    assert!(!file.exists(), "the file has an older text");
    drop(starts(Some(&whole)));
    assert_eq!(got.take(), (Some(vec![4; 10]), Some(vec![4; 20])));
}

#[test]
fn a_write_that_fails_leaves_no_half_of_a_record() {
    let folder = Folder::new("half");
    let file = folder.task(1);
    fs::create_dir_all(file.join("in the way")).expect("a folder");
    let mut process = Process::start(&file, None);
    process.state.replace(Some(vec![1; LARGE]));
    assert_eq!(process.host.save(1, &file), None);
    assert!(!file.with_extension("new").exists());
}

#[test]
fn a_name_that_no_activity_has_starts_afresh() {
    let folder = Folder::new("names");
    let file = folder.task(1);
    let mut process = Process::start(&file, None);
    let bundle = process.save(&file, 1, 10);
    let kept = process.save(&file, 1, LARGE);
    let outside = folder.0.join("own.txt");
    fs::write(&outside, "text").expect("a file");
    let upper = name(1).to_uppercase();
    let long = format!("{}/../../own.txt", name(1));
    let zero = name(1).replace("-1", "-01");
    let names = [
        "",
        ".",
        "..",
        "../own.txt",
        "0b7c1f0e",
        &name(1)[..36],
        &name(1)[..37],
        &upper,
        &long,
        &zero,
        "0b7c1f0e-52a4-4e0b-9a3e-7d1c5b2f6a9\u{e9}-1",
    ];
    for name in names {
        for bundle in [&bundle, &kept] {
            let mut process = Process::start(&file, None);
            process.host.destroyed(1, true);
            let state = folder.0.join("state");
            let later = SystemTime::now() + KEPT_FOR * 2;
            let bundle = Some(bundle.clone());
            assert!(
                !(process.host).restore(&state, name, bundle, &[], later),
                "{name}"
            );
            process.host.create(1, 200, 100, 2.0);
            process.has_nothing();
        }
        assert!(outside.exists(), "{name}");
        fs::write(&file, "text").expect("a file");
    }
}

#[test]
fn a_start_removes_the_files_of_tasks_that_are_gone() {
    let folder = Folder::new("gone");
    let now = SystemTime::now();
    let files = [1, 2, 3].map(|number| folder.task(number));
    let other = folder.0.join("state").join("other");
    let half = files[2].with_extension("new");
    let starts = |tasks: &[i32]| {
        fs::create_dir_all(folder.0.join("state")).expect("the folder");
        for file in files.iter().chain([&other, &half]) {
            fs::write(file, "text").expect("a file");
        }
        Process::start_at(now, &files[0], None, tasks);
        let there = files
            .iter()
            .chain([&other, &half])
            .map(|file| file.exists());
        there.collect::<Vec<_>>()
    };
    assert_eq!(starts(&[1, 2]), [true, true, false, true, false]);
    assert_eq!(starts(&[2, 1, 3]), [true; 5]);
    assert_eq!(starts(&[]), [true; 5], "Android does not say");
    assert_eq!(starts(&[2]), [true; 5], "the own task is missing");
}

#[test]
fn only_the_window_with_the_app_counts_the_saves() {
    let folder = Folder::new("windows");
    let [file, other] = [folder.task(1), folder.task(2)];
    let build = || {
        keep("draft", || Some(vec![1]));
        panel()
    };
    let main = move || run::run(WindowOptions::default(), build).expect("the options are sound");
    let mut host = Host::new(main, log).expect("a pair of sockets");
    host.create(1, 200, 100, 2.0);
    let record = host.save(1, &file).expect("a record");
    let main = || run::run(WindowOptions::default(), panel).expect("the options are sound");
    let mut host = Host::new(main, log).expect("a pair of sockets");
    assert!(restore(
        &mut host,
        &file,
        Some(&record),
        &[1],
        SystemTime::now()
    ));
    host.create(1, 200, 100, 2.0);
    host.create(2, 200, 100, 2.0);
    for _ in 0..3 {
        assert!(host.save(1, &other).is_some());
    }
    assert!(host.save(2, &file).is_some());
    assert!(host.save(1, &other).is_some());
    assert!(host.save(2, &file).is_none());
}

#[test]
fn a_bundle_restores_as_often_as_it_comes_back() {
    let folder = Folder::new("again");
    let file = folder.task(1);
    let kept = Process::start(&file, None).save(&file, 1, LARGE);
    for _ in 0..2 {
        Process::start(&file, Some(&kept)).has(1, LARGE);
    }
}

#[test]
fn an_activity_that_finished_leaves_nothing() {
    let folder = Folder::new("finish");
    let file = folder.task(1);
    let mut process = Process::start(&file, None);
    process.save(&file, 1, LARGE);
    fs::write(file.with_extension("new"), "half").expect("a file");
    forget(&file);
    drop(process);
    let left = fs::read_dir(folder.0.join("state")).expect("the folder");
    assert_eq!(left.count(), 0);
    Process::start(&folder.task(2), None).has_nothing();
}

#[test]
fn a_start_removes_what_other_tasks_left_long_ago() {
    let folder = Folder::new("old");
    let file = folder.task(1);
    let kept = Process::start(&file, None).save(&file, 1, LARGE);
    let (old, new) = (folder.task(3), folder.task(4));
    let now = SystemTime::now();
    let ages = [
        (&file, KEPT_FOR * 2),
        (&old, KEPT_FOR + Duration::from_secs(60)),
        (&new, KEPT_FOR - Duration::from_secs(60)),
    ];
    for (path, age) in ages {
        let file = fs::OpenOptions::new().append(true).create(true).open(path);
        let file = file.expect("a file");
        file.set_modified(now - age).expect("another time");
    }
    Process::start_at(now, &file, Some(&kept), &[]).has(1, LARGE);
    assert_eq!(
        [&file, &old, &new].map(|path| path.exists()),
        [true, false, true]
    );
}

#[test]
fn what_cannot_be_read_restores_nothing_and_says_why() {
    let folder = Folder::new("damaged");
    let file = folder.task(1);
    let kept = Process::start(&file, None).save(&file, b'x', LARGE);
    let whole = fs::read(&file).expect("the file");
    let mut changed = whole.clone();
    changed[LARGE / 2] = b'y';
    let mut later = whole.clone();
    later[0] = 99;
    for (record, reason) in [
        (&whole[..LARGE / 2], "50000 bytes"),
        (&*changed, "damaged"),
        (&*later, "99"),
    ] {
        fs::write(&file, record).expect("the file");
        Process::start(&file, Some(&kept)).has_nothing();
        let told = LOG.take();
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains(reason), "{told:?}");
        assert!(!told[0].contains("xx"), "the log has the state of the app");
    }
    fs::remove_file(&file).expect("the file");
    Process::start(&file, Some(&kept)).has_nothing();
    assert!(LOG.take()[0].contains("cannot be read"));
}

#[test]
fn an_app_that_still_runs_goes_on_with_its_own_state() {
    let folder = Folder::new("runs");
    let file = folder.task(1);
    let mut process = Process::start(&file, None);
    let bundle = process.save(&file, 1, 10);
    process.state.replace(Some(vec![2; 20]));
    process.host.destroyed(1, false);
    assert!(restore(
        &mut process.host,
        &file,
        Some(&bundle),
        &[1],
        SystemTime::now()
    ));
    process.host.create(2, 200, 100, 2.0);
    process.has(2, 20);
    process.host.destroyed(2, true);
    assert!(process.host.save(2, &file).is_none(), "the app has ended");
    process.host.create(3, 200, 100, 2.0);
    process.has_nothing();
}

#[test]
fn an_app_that_starts_after_the_restored_one_ended_is_a_fresh_one() {
    let folder = Folder::new("fresh");
    let file = folder.task(1);
    let kept = Process::start(&file, None).save(&file, 1, 10);
    let mut process = Process::start(&file, Some(&kept));
    process.has(1, 10);
    process.host.destroyed(1, true);
    process.host.create(2, 200, 100, 2.0);
    process.has_nothing();
}
