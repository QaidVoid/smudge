//! The frames of an app in the two buffers of a monitor.
//!
//! A buffer is written only while it is off the screen, so never between a flip and the
//! word that it is done. Each buffer has an age, the number of frames since it was
//! shown, and gets what changed since. A buffer whose content is not known has the age
//! zero and gets the whole picture.

use std::cell::{Cell, RefCell};
use std::io;
use std::rc::Rc;

use smudge_core::app::FrameOutput;
use smudge_core::diagnostics::warn;
use smudge_core::geometry::PixelRect;

use super::cursor::Picture;
use super::device::{Card, put};
use crate::backend::{ExternalPresenter, Outcome};
use crate::present::{CpuFrames, DamageHistory, missing_region};

/// What the run loop and the presenter of a monitor share.
#[derive(Default)]
pub(super) struct Shared {
    /// Whether a flip is under way, so no buffer is free.
    pub(super) flipping: Cell<bool>,
    /// Whether the mode is set, so that the monitor shows the app.
    pub(super) lit: Cell<bool>,
    /// The pointer that the presenter draws, where the card has none of its own.
    pub(super) pointer: RefCell<Option<Pointer>>,
}

/// A picture on the monitor, with where its top left corner is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Pointer {
    pub(super) picture: Rc<Picture>,
    pub(super) corner: (i32, i32),
}

impl Pointer {
    /// Returns the part of a monitor of `size` that it covers.
    fn area(&self, size: (u32, u32)) -> Option<PixelRect> {
        let span = |from: i32, length: u32, room: u32| {
            let end = i64::from(from) + i64::from(length);
            let start = i64::from(from).clamp(0, room.into());
            let end = end.clamp(start, room.into());
            (end > start).then_some((start as u32, (end - start) as u32))
        };
        let (x, width) = span(self.corner.0, self.picture.size.0, size.0)?;
        let (y, height) = span(self.corner.1, self.picture.size.1, size.1)?;
        Some(PixelRect {
            x,
            y,
            width,
            height,
        })
    }

    /// Returns `under` with the pointer over it, at a pixel of its area.
    fn over(&self, x: u32, y: u32, under: u32) -> u32 {
        let column = (i64::from(x) - i64::from(self.corner.0)) as usize;
        let row = (i64::from(y) - i64::from(self.corner.1)) as usize;
        let pixel = self.picture.pixels[row * self.picture.size.0 as usize + column];
        let rest = 255 - (pixel >> 24);
        let mix = |shift: u32| {
            let under = (under >> shift & 0xff) * rest;
            ((pixel >> shift & 0xff) + (under + 127) / 255).min(255) << shift
        };
        mix(16) | mix(8) | mix(0)
    }
}

/// One of the two buffers.
#[derive(Default)]
struct Slot {
    /// How many frames ago it was shown, or zero when its content is not known.
    age: u8,
    /// Where the pointer is drawn into it.
    pointer: Option<PixelRect>,
}

/// Draws the frames in memory of its own, and copies to a buffer what it lacks, because
/// the memory of a card is slow to read.
pub(super) struct Frames {
    card: Rc<dyn Card>,
    shared: Rc<Shared>,
    renderer: CpuFrames,
    size: (u32, u32),
    /// The last frame.
    pixels: Vec<u32>,
    /// Whether [`Frames::pixels`] holds a frame.
    drawn: bool,
    /// What each of the last frames changed.
    history: DamageHistory,
    slots: [Slot; 2],
    /// The buffer on the screen, once the mode is set.
    front: Option<usize>,
    /// The pointer on the screen, where the presenter draws it.
    pointer: Option<Pointer>,
    /// The screen shows an older frame than the last one.
    behind: bool,
    /// Whether the last frame had the devtools over it.
    overlaid: bool,
    /// Scratch for what a buffer lacks and for what a frame changed.
    missing: Vec<PixelRect>,
    changed: Vec<PixelRect>,
}

impl Frames {
    /// Presents to the buffers that `card` has open, of `size` pixels each.
    pub(super) fn new(card: Rc<dyn Card>, shared: Rc<Shared>, size: (u32, u32)) -> Frames {
        Frames {
            card,
            shared,
            renderer: CpuFrames::new(size.0, size.1, false),
            size,
            pixels: vec![0; size.0 as usize * size.1 as usize],
            drawn: false,
            history: DamageHistory::default(),
            slots: Default::default(),
            front: None,
            pointer: None,
            behind: false,
            overlaid: false,
            missing: Vec::new(),
            changed: Vec::new(),
        }
    }

    /// Fills `buffer` with what it lacks, and `changed` with where it differs from the
    /// screen. Returns whether that is known.
    fn fill(
        &mut self,
        buffer: usize,
        with_damage: bool,
        pointer: Option<&Pointer>,
    ) -> io::Result<bool> {
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: self.size.0,
            height: self.size.1,
        };
        let region = if with_damage {
            &self.changed[..]
        } else {
            &[whole]
        };
        let slot = &mut self.slots[buffer];
        let known = missing_region(
            slot.age,
            region,
            !with_damage,
            &self.history,
            &mut self.missing,
        );
        let area = pointer.and_then(|pointer| pointer.area(self.size));
        if known {
            self.missing.extend(slot.pointer);
            self.missing.extend(area);
        } else {
            self.missing.clear();
            self.missing.push(whole);
        }
        slot.age = 0;
        slot.pointer = area;
        let (pixels, stride) = (&self.pixels, self.size.0 as usize);
        self.card.edit(buffer, &mut |bytes, pitch| {
            for rect in &self.missing {
                let (left, width) = (rect.x as usize, rect.width as usize);
                for y in rect.y as usize..(rect.y + rect.height) as usize {
                    let row = &pixels[y * stride + left..][..width];
                    put(row, &mut bytes[y * pitch + left * 4..][..width * 4]);
                }
            }
            if let Some((pointer, area)) = pointer.zip(area) {
                for y in area.y..area.y + area.height {
                    for x in area.x..area.x + area.width {
                        let under = pixels[y as usize * stride + x as usize];
                        let at = y as usize * pitch + x as usize * 4;
                        put(&[pointer.over(x, y, under)], &mut bytes[at..at + 4]);
                    }
                }
            }
        })?;
        self.card.flush(buffer, &self.missing);
        Ok(known && with_damage)
    }

    /// Shows the last frame, which changed what [`Frames::changed`] holds, or
    /// everything.
    fn show(&mut self, with_damage: bool, pointer: Option<&Pointer>) -> io::Result<()> {
        let back = self.front.map_or(0, |front| 1 - front);
        let filled = self.fill(back, with_damage, pointer);
        self.history.push(&self.changed, !with_damage);
        for slot in &mut self.slots {
            if slot.age > 0 {
                slot.age = slot.age.saturating_add(1);
            }
        }
        let known = filled?;
        if let Some(front) = self.front {
            self.changed.extend(self.slots[front].pointer);
            self.changed.extend(self.slots[back].pointer);
            let clips = known.then_some(&self.changed[..]);
            self.card.flip(back, clips)?;
            self.shared.flipping.set(true);
        } else {
            self.card.set_mode(back)?;
            self.shared.lit.set(true);
        }
        self.slots[back].age = 1;
        self.front = Some(back);
        Ok(())
    }
}

impl ExternalPresenter for Frames {
    fn present(&mut self, frame: &FrameOutput<'_>, over: Option<&FrameOutput<'_>>) -> Outcome {
        if self.shared.flipping.get() {
            return Outcome::Missed;
        }
        let overlaid = over.is_some();
        #[cfg(feature = "_devtools")]
        self.renderer.set_overlay(overlaid);
        let pointer = self.shared.pointer.borrow().clone();
        let same = self.drawn && overlaid == self.overlaid;
        let same = same && self.renderer.skips(frame, over, true);
        if same && !self.behind && pointer == self.pointer {
            return Outcome::Unchanged;
        }
        let with_damage = same || {
            let age = u8::from(self.drawn);
            let drawn = self.renderer.draw(frame, over, age, &mut self.pixels);
            self.renderer.presented(frame);
            (self.drawn, self.overlaid) = (true, overlaid);
            drawn.with_damage
        };
        self.changed.clear();
        if !same && with_damage {
            self.changed.extend_from_slice(self.renderer.region());
        }
        match self.show(with_damage, pointer.as_ref()) {
            Ok(()) => {
                self.behind = false;
                self.pointer = pointer;
                Outcome::Shown
            }
            Err(error) => {
                if !self.behind {
                    warn(&format!("the display did not take a frame: {error}"));
                }
                self.behind = true;
                Outcome::Missed
            }
        }
    }

    fn resize(&mut self, size: (u32, u32)) {
        debug_assert_eq!(size, self.size, "a mode stays as it is while it shows");
    }
}
