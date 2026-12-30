//! Exercises which message gets the descriptors that come from a bus: however the reads cut
//! the messages, each has its own or none, and nothing stays open.

#![no_main]

use std::fs::File;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};

use libfuzzer_sys::fuzz_target;

#[path = "../../crates/smudge-platform/src/bus/files.rs"]
mod files;

use files::{Files, MOST};

fn open() -> OwnedFd {
    File::open("/dev/null").expect("every system has it").into()
}

fuzz_target!(|steps: &[u8]| {
    let lowest = open().as_raw_fd();
    let mut files = Files::default();
    let (mut came, mut read) = (0_usize, 0);
    let mut waiting: Vec<(usize, RawFd)> = Vec::new();
    for step in steps.as_chunks::<3>().0 {
        let [kind, length, count] = step.map(usize::from);
        if kind % 2 == 0 {
            let new: Vec<OwnedFd> = (0..count % 8).map(|_| open()).collect();
            came += length + 1;
            waiting.extend(new.iter().map(|file| (came, file.as_raw_fd())));
            assert_eq!(files.arrive(length + 1, new), waiting.len() <= MOST);
            if waiting.len() > MOST {
                break;
            }
        } else if read + length < came {
            read += length + 1;
            let is_own = |(end, _): &(usize, RawFd)| *end <= read;
            let own: Vec<RawFd> = waiting
                .extract_if(.., |one| is_own(one))
                .map(|one| one.1)
                .collect();
            let announced = if kind % 4 == 1 { own.len() } else { count % 8 };
            let got = files.next(length + 1, announced as u32);
            assert_eq!(got.is_some(), announced == own.len());
            if let Some(got) = got {
                let got: Vec<RawFd> = got.iter().map(AsRawFd::as_raw_fd).collect();
                assert_eq!(got, own);
            } else {
                break;
            }
        }
    }
    drop(files);
    assert_eq!(open().as_raw_fd(), lowest, "a descriptor stays open");
});
