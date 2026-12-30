//! The descriptors that come beside the bytes of messages, each for the message that it
//! came with.

use std::os::fd::OwnedFd;

/// The most descriptors that may wait for the rest of a message, which is also the most
/// that the kernel hands over at once.
pub(super) const MOST: usize = 253;

/// What came and belongs to no message yet.
///
/// The kernel ends a read inside of what was sent together with descriptors. So they
/// belong to the message that has the last byte of the read that brought them.
#[derive(Default)]
pub(super) struct Files {
    /// How many bytes came, and how many of them are of messages that are read.
    came: u64,
    read: u64,
    /// Descriptors, each with how many bytes had come after the read that brought them.
    waiting: Vec<(u64, OwnedFd)>,
}

impl Files {
    /// Takes in that a read brought `bytes` bytes and `files`. Returns whether so many may
    /// wait.
    pub(super) fn arrive(
        &mut self,
        bytes: usize,
        files: impl IntoIterator<Item = OwnedFd>,
    ) -> bool {
        self.came += bytes as u64;
        let came = self.came;
        self.waiting
            .extend(files.into_iter().map(|file| (came, file)));
        self.waiting.len() <= MOST
    }

    /// Returns the descriptors of the next message, which is `length` bytes long and says
    /// that it has `announced`, or `None` when another number came with it.
    pub(super) fn next(&mut self, length: usize, announced: u32) -> Option<Vec<OwnedFd>> {
        self.read += length as u64;
        let own = self.waiting.partition_point(|(came, _)| *came <= self.read);
        let own: Vec<OwnedFd> = self.waiting.drain(..own).map(|(_, file)| file).collect();
        (own.len() == announced as usize).then_some(own)
    }
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
