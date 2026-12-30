use std::fs::File;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};

use super::{Files, MOST};

fn some(count: usize) -> (Vec<OwnedFd>, Vec<RawFd>) {
    let open = || OwnedFd::from(File::open("/dev/null").expect("every system has it"));
    let files: Vec<OwnedFd> = (0..count).map(|_| open()).collect();
    let numbers = files.iter().map(AsRawFd::as_raw_fd).collect();
    (files, numbers)
}

fn numbers(files: Option<Vec<OwnedFd>>) -> Option<Vec<RawFd>> {
    Some(files?.iter().map(AsRawFd::as_raw_fd).collect())
}

#[test]
fn a_message_gets_the_descriptors_that_came_with_it() {
    let mut files = Files::default();
    let (first, first_numbers) = some(2);
    let (second, second_numbers) = some(1);
    assert!(files.arrive(150, first));
    assert!(files.arrive(60, []));
    assert!(files.arrive(70, second));
    assert_eq!(numbers(files.next(100, 0)), Some(vec![]));
    assert_eq!(numbers(files.next(100, 2)), Some(first_numbers));
    assert_eq!(numbers(files.next(80, 1)), Some(second_numbers));
}

#[test]
fn a_message_with_another_number_of_descriptors_gets_none() {
    for (came, announced) in [(0, 1), (1, 0), (1, 2), (2, 1), (1, u32::MAX)] {
        let mut files = Files::default();
        assert!(files.arrive(50, some(came).0));
        assert!(files.next(50, announced).is_none(), "{came}, {announced}");
        assert!(files.waiting.is_empty(), "nothing is left for the next one");
    }
}

#[test]
fn no_more_descriptors_wait_than_one_message_can_have() {
    let mut files = Files::default();
    assert!(files.arrive(1, some(MOST).0));
    assert!(!files.arrive(1, some(1).0));
}
