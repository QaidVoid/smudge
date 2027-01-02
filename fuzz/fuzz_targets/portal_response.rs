//! Exercises the answers of the portal's file dialogs without a bus.

#![no_main]

use std::os::unix::ffi::OsStrExt;

use libfuzzer_sys::fuzz_target;

#[expect(dead_code, reason = "the answers need only a part of it")]
#[path = "../../crates/smudge-platform/src/file_uri.rs"]
mod file_uri;
#[path = "../../crates/smudge-platform/src/bus/response.rs"]
mod response;
#[expect(dead_code, reason = "the answers need only a part of it")]
#[path = "../../crates/smudge-platform/src/bus/wire.rs"]
mod wire;

use file_uri::uri_of;
use response::read;
use wire::{In, Out};

const ANSWER: &str = "ua{sv}";

fuzz_target!(|bytes: &[u8]| {
    for big in [false, true] {
        for path in read(ANSWER, In::new(bytes, big)).paths.iter().flatten() {
            let path_bytes = path.as_os_str().as_bytes();
            assert!(path_bytes.starts_with(b"/") && !path_bytes.contains(&0));
        }
    }
    let names = bytes.split(|byte| *byte == 0);
    let paths: Vec<_> = names
        .map(|name| std::path::Path::new("/").join(std::ffi::OsStr::from_bytes(name)))
        .collect();
    let mut body = Out::default();
    body.u32(0);
    body.array(8, |out| {
        out.str("uris");
        out.signature("as");
        out.array(4, |out| {
            paths.iter().for_each(|path| out.str(&uri_of(path)))
        });
    });
    let reply = read(ANSWER, In::new(&body.0, false));
    assert_eq!((reply.code, reply.paths), (0, Some(paths)));
});
