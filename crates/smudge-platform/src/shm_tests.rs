use std::fs::File;
use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;

use rustix::fs::{SealFlags, fcntl_add_seals};
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};
use smudge_core::geometry::PixelRect;

use super::OutgoingBuffer;

/// Passes the buffer's descriptor through a socket and returns the one that
/// arrives, as a display server gets it.
fn received(buffer: &OutgoingBuffer) -> File {
    let (client, server) = UnixStream::pair().unwrap();
    let descriptors = [buffer.as_fd()];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    assert!(control.push(SendAncillaryMessage::ScmRights(&descriptors)));
    sendmsg(
        &client,
        &[IoSlice::new(b"x")],
        &mut control,
        SendFlags::empty(),
    )
    .unwrap();

    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    recvmsg(
        &server,
        &mut [IoSliceMut::new(&mut [0])],
        &mut control,
        RecvFlags::CMSG_CLOEXEC,
    )
    .unwrap();
    let descriptor = control.drain().find_map(|message| match message {
        RecvAncillaryMessage::ScmRights(mut descriptors) => descriptors.next(),
        _ => None,
    });
    File::from(descriptor.expect("a descriptor arrives"))
}

/// Reads every pixel of the memory, as a server does.
fn pixels(memory: &File) -> Vec<u32> {
    let mut bytes = vec![0; memory.metadata().unwrap().len() as usize];
    memory.read_exact_at(&mut bytes, 0).unwrap();
    bytes
        .as_chunks()
        .0
        .iter()
        .map(|pixel| u32::from_ne_bytes(*pixel))
        .collect()
}

fn rect(x: u32, y: u32, width: u32, height: u32) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn a_server_reads_the_damaged_rows_and_no_other() {
    let mut buffer = OutgoingBuffer::new(3, 4).unwrap();
    let server = received(&buffer);
    let frame: Vec<u32> = (1..=12).collect();
    buffer
        .write(&frame, &[rect(1, 1, 1, 1), rect(0, 3, 2, 1)])
        .unwrap();
    assert_eq!(pixels(&server), [0, 0, 0, 4, 5, 6, 0, 0, 0, 10, 11, 12]);
}

#[test]
fn a_server_can_change_neither_the_size_nor_the_seals() {
    let mut buffer = OutgoingBuffer::new(3, 4).unwrap();
    let server = received(&buffer);
    for size in [0, 47, 49, 4096] {
        let refused = server.set_len(size).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied, "{size}");
    }
    for seal in [SealFlags::WRITE, SealFlags::FUTURE_WRITE] {
        assert_eq!(fcntl_add_seals(&server, seal), Err(rustix::io::Errno::PERM));
    }
    assert_eq!(pixels(&server).len(), 12);
    assert_eq!(buffer.size(), 48);
    buffer.write(&[7; 12], &[rect(0, 0, 3, 4)]).unwrap();
    assert_eq!(pixels(&server), [7; 12]);
}

#[test]
fn a_held_buffer_keeps_its_pixels_until_its_release() {
    let mut buffer = OutgoingBuffer::new(2, 2).unwrap();
    let server = received(&buffer);
    let whole = [rect(0, 0, 2, 2)];
    buffer.write(&[1; 4], &whole).unwrap();
    buffer.hold();
    let refused = buffer.write(&[2; 4], &whole).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::ResourceBusy);
    assert_eq!(pixels(&server), [1; 4]);
    buffer.release();
    buffer.write(&[2; 4], &whole).unwrap();
    assert_eq!(pixels(&server), [2; 4]);
}

#[test]
fn a_size_the_protocol_cannot_count_is_refused() {
    for (width, height) in [(u32::MAX, 2), (1 << 16, 1 << 14), (1 << 15, 1 << 14)] {
        let refused = OutgoingBuffer::new(width, height).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::InvalidInput);
    }
}
