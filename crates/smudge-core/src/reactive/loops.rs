//! The warning about effects that write what they read, in debug builds.

use std::cell::RefCell;
use std::collections::HashSet;
use std::panic::Location;

use super::{Node, NodeId, with_runtime};

type Site = &'static Location<'static>;

#[derive(Default)]
struct Loops {
    /// The signals that the running effects read and where, those of an outer
    /// effect first.
    reads: Vec<(NodeId, Site)>,
    /// Where the reads of the innermost running effect start.
    start: usize,
    /// The read and write sites that a warning named already.
    known: HashSet<(Site, Site)>,
}

thread_local! {
    static LOOPS: RefCell<Loops> = RefCell::default();
}

/// Collects the reads of one run of an effect until it drops.
pub(super) struct Run {
    /// The start of the effect that this one interrupted.
    outer: usize,
}

impl Run {
    pub(super) fn enter() -> Run {
        LOOPS.with_borrow_mut(|loops| {
            let start = loops.reads.len();
            Run {
                outer: std::mem::replace(&mut loops.start, start),
            }
        })
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        LOOPS.with_borrow_mut(|loops| {
            loops.reads.truncate(loops.start);
            loops.start = self.outer;
        });
    }
}

/// Returns whether direct reads belong to an effect right now.
fn in_effect() -> bool {
    with_runtime(|runtime| {
        let reader = runtime.context.reader.and_then(|id| runtime.node(id));
        matches!(reader, Some(Node::Effect { .. }))
    })
}

/// Records that the code at `at` read `signal` with tracking.
pub(crate) fn read(signal: NodeId, at: Site) {
    if in_effect() {
        LOOPS.with_borrow_mut(|loops| loops.reads.push((signal, at)));
    }
}

/// Returns whether `site` lies in the sources of this library, whose own
/// effects read back what they clamp or acknowledge on purpose.
fn in_library(site: Site) -> bool {
    let here = file!();
    let Some(crates) = here.rfind("smudge-core").map(|at| &here[..at]) else {
        return false;
    };
    let Some(path) = site.file().strip_prefix(crates) else {
        return false;
    };
    path.starts_with("smudge")
        && path.split(['/', '\\']).nth(1) == Some("src")
        && !path.ends_with("_tests.rs")
}

/// Warns when the code at `at` writes `signal` in an effect that read it,
/// once for each pair of places outside the library.
pub(crate) fn written(signal: NodeId, at: Site) {
    if !in_effect() {
        return;
    }
    let mut next = LOOPS.with_borrow(|loops| loops.start);
    loop {
        let found = LOOPS.with_borrow_mut(|loops| {
            while let Some(&(source, read)) = loops.reads.get(next) {
                next += 1;
                if source == signal && loops.known.insert((read, at)) {
                    return Some(read);
                }
            }
            None
        });
        let Some(read) = found else {
            return;
        };
        if in_library(read) && in_library(at) {
            continue;
        }
        warn(&format!(
            "an effect reads a signal at {read} and writes it at {at}, so its own write runs it \
             again. Read the signal there with `read`, which does not track it, or derive the \
             value with a `Memo`"
        ));
    }
}

#[cfg(not(test))]
fn warn(message: &str) {
    crate::diagnostics::warn(message);
}

#[cfg(test)]
thread_local! {
    static WARNINGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn warn(message: &str) {
    WARNINGS.with_borrow_mut(|warnings| warnings.push(message.to_owned()));
}

/// Takes the warnings of this thread.
#[cfg(test)]
pub(super) fn take_warnings() -> Vec<String> {
    WARNINGS.take()
}
