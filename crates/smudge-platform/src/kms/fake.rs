//! A graphics card and input devices in memory.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::rc::Rc;

use rustix::event::{EventfdFlags, eventfd};
use smudge_core::geometry::PixelRect;

use super::Mode;
use super::cursor::Picture;
use super::device::{Card, Monitor};
use super::input::{About, Raw, Source};

/// What a card was asked for.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Asked {
    Mode(usize),
    Flip(usize, Option<Vec<PixelRect>>),
    Flush(usize, Vec<PixelRect>),
    DropControl,
}

/// A card that keeps its rules: nobody writes a buffer that shows or is about to.
pub(super) struct FakeCard {
    pub(super) monitors: RefCell<Vec<Monitor>>,
    pub(super) clips: bool,
    /// Whether the screen shows only what was flushed.
    pub(super) copies: bool,
    /// Whether the card has a cursor of its own.
    pub(super) cursor: bool,
    /// Whether another program shows something on it.
    pub(super) taken: Cell<bool>,
    /// What the login manager gave for it.
    pub(super) file: Option<OwnedFd>,
    pub(super) asked: RefCell<Vec<Asked>>,
    /// How many of the next flips fail.
    pub(super) broken: Cell<usize>,
    pub(super) pointer: RefCell<Option<(Picture, (i32, i32))>>,
    size: Cell<(u32, u32)>,
    buffers: RefCell<[Vec<u8>; 2]>,
    /// What the screen gets of each buffer, on a card that copies.
    copied: RefCell<[Vec<u8>; 2]>,
    front: Cell<Option<usize>>,
    coming: Cell<Option<usize>>,
    told: OwnedFd,
}

/// How many bytes a row has after its pixels.
const GAP: usize = 24;

impl FakeCard {
    /// Creates a card with one monitor of `width` by `height` pixels.
    pub(super) fn new(width: u32, height: u32) -> FakeCard {
        FakeCard {
            monitors: RefCell::new(vec![monitor("HDMI-A-1", width, height)]),
            clips: false,
            copies: false,
            cursor: true,
            taken: Cell::new(false),
            file: None,
            asked: RefCell::default(),
            broken: Cell::new(0),
            pointer: RefCell::default(),
            size: Cell::default(),
            buffers: RefCell::default(),
            copied: RefCell::default(),
            front: Cell::new(None),
            coming: Cell::new(None),
            told: event(),
        }
    }

    fn pitch(&self) -> usize {
        self.size.get().0 as usize * 4 + GAP
    }

    /// Lets the display refresh, which completes a flip.
    pub(super) fn refresh(&self) {
        if let Some(coming) = self.coming.take() {
            self.front.set(Some(coming));
            tell(&self.told);
        }
    }

    /// Returns the pixels on the screen, without the cursor of the card.
    pub(super) fn screen(&self) -> Vec<u32> {
        let front = self.front.get().expect("something shows");
        let of = if self.copies {
            &self.copied
        } else {
            &self.buffers
        };
        let (width, height) = self.size.get();
        let of = &of.borrow()[front];
        let rows = of.chunks_exact(self.pitch()).take(height as usize);
        let rows = rows.map(|row| row[..width as usize * 4].as_chunks::<4>().0);
        rows.flatten().map(|one| u32::from_le_bytes(*one)).collect()
    }

    /// Returns what was asked since the last call.
    pub(super) fn asked(&self) -> Vec<Asked> {
        self.asked.take()
    }
}

impl Card for FakeCard {
    fn take_control(&self) -> io::Result<()> {
        if self.taken.get() {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        Ok(())
    }

    fn drop_control(&self) {
        self.asked.borrow_mut().push(Asked::DropControl);
    }

    fn fd(&self) -> BorrowedFd<'_> {
        self.told.as_fd()
    }

    fn monitors(&self) -> io::Result<Vec<Monitor>> {
        Ok(self.monitors.borrow().clone())
    }

    fn open(&self, monitor: &Monitor, mode: usize) -> io::Result<()> {
        let mode = monitor.modes[mode];
        self.size.set((mode.width, mode.height));
        let empty = vec![0xaa; self.pitch() * mode.height as usize];
        self.buffers.replace([empty.clone(), empty.clone()]);
        self.copied.replace([empty.clone(), empty]);
        self.front.set(None);
        self.coming.set(None);
        Ok(())
    }

    fn edit(&self, buffer: usize, edit: &mut dyn FnMut(&mut [u8], usize)) -> io::Result<()> {
        let used = [self.front.get(), self.coming.get()].contains(&Some(buffer));
        assert!(!used, "a buffer is written while it shows");
        assert_eq!(self.coming.get(), None, "a flip is still under way");
        edit(&mut self.buffers.borrow_mut()[buffer], self.pitch());
        Ok(())
    }

    fn set_mode(&self, buffer: usize) -> io::Result<()> {
        self.asked.borrow_mut().push(Asked::Mode(buffer));
        self.front.set(Some(buffer));
        Ok(())
    }

    fn flip(&self, buffer: usize, clips: Option<&[PixelRect]>) -> io::Result<()> {
        if let Some(left) = self.broken.get().checked_sub(1) {
            self.broken.set(left);
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        let clips = clips.filter(|_| self.clips).map(<[_]>::to_vec);
        self.asked.borrow_mut().push(Asked::Flip(buffer, clips));
        self.coming.set(Some(buffer));
        Ok(())
    }

    fn flush(&self, buffer: usize, written: &[PixelRect]) {
        if !self.copies {
            return;
        }
        let asked = Asked::Flush(buffer, written.to_vec());
        self.asked.borrow_mut().push(asked);
        let pitch = self.pitch();
        let (from, mut to) = (self.buffers.borrow(), self.copied.borrow_mut());
        for rect in written {
            for y in rect.y..rect.y + rect.height {
                let start = y as usize * pitch + rect.x as usize * 4;
                let row = start..start + rect.width as usize * 4;
                to[buffer][row.clone()].copy_from_slice(&from[buffer][row]);
            }
        }
    }

    fn take_flips(&self) -> io::Result<bool> {
        Ok(rustix::io::read(&self.told, &mut [0; 8]).is_ok())
    }

    fn takes_clips(&self) -> bool {
        self.clips
    }

    fn set_cursor(&self, picture: Option<&Picture>) -> io::Result<()> {
        if !self.cursor {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let shown = picture.map(|picture| (picture.clone(), (0, 0)));
        self.pointer.replace(shown);
        Ok(())
    }

    fn move_cursor(&self, x: i32, y: i32) -> io::Result<()> {
        if let Some((_, corner)) = &mut *self.pointer.borrow_mut() {
            *corner = (x, y);
        }
        Ok(())
    }
}

/// Describes a monitor with one mode.
pub(super) fn monitor(name: &str, width: u32, height: u32) -> Monitor {
    Monitor {
        name: name.to_owned(),
        modes: vec![Mode {
            width,
            height,
            refresh: Some(60),
        }],
        preferred: 0,
        millimetres: None,
    }
}

/// The hand on an input device, for a test.
#[derive(Clone)]
pub(super) struct Hand {
    raw: Rc<RefCell<VecDeque<Raw>>>,
    told: Rc<OwnedFd>,
    gone: Rc<Cell<bool>>,
}

impl Hand {
    /// Creates a device that can tell `about`, and the hand on it.
    pub(super) fn on(about: About) -> (Hand, Box<dyn Source>) {
        let hand = Hand {
            raw: Rc::default(),
            told: Rc::new(event()),
            gone: Rc::default(),
        };
        let device = FakeSource {
            hand: hand.clone(),
            about,
        };
        (hand, Box::new(device))
    }

    /// Lets the device tell `raw`.
    pub(super) fn tell(&self, raw: impl IntoIterator<Item = Raw>) {
        self.raw.borrow_mut().extend(raw);
        tell(&self.told);
    }

    /// Takes the device away.
    pub(super) fn unplug(&self) {
        self.gone.set(true);
        tell(&self.told);
    }
}

struct FakeSource {
    hand: Hand,
    about: About,
}

impl Source for FakeSource {
    fn grab(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn fd(&self) -> BorrowedFd<'_> {
        self.hand.told.as_fd()
    }

    fn about(&self) -> About {
        self.about.clone()
    }

    fn read(&mut self, out: &mut Vec<Raw>) -> io::Result<()> {
        let _ = rustix::io::read(&*self.hand.told, &mut [0; 8]);
        out.extend(self.hand.raw.borrow_mut().drain(..));
        if self.hand.gone.get() {
            return Err(io::Error::from(rustix::io::Errno::NODEV));
        }
        Ok(())
    }
}

fn event() -> OwnedFd {
    let flags = EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK;
    eventfd(0, flags).expect("the kernel has room for one")
}

fn tell(fd: &OwnedFd) {
    rustix::io::write(fd, &1_u64.to_ne_bytes()).expect("it takes a number");
}
