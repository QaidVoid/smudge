//! What the pointers of Android do, as input of the app.

use std::time::Instant;

use smudge_core::geometry::Point;
use smudge_core::input::{InputEvent, Pointer, PointerButton, PointerId};

use crate::wire;

/// How many pointers of one tool Android numbers at most.
const NUMBERS: u64 = 32;

/// The buttons of a mouse by Android's bits. The first one is the main one.
const MOUSE: [(i32, PointerButton); 5] = [
    (1, PointerButton::Primary),
    (2, PointerButton::Secondary),
    (4, PointerButton::Middle),
    (8, PointerButton::Back),
    (16, PointerButton::Forward),
];

/// The buttons on the side of a pen by Android's bits.
const PEN: [(i32, PointerButton); 2] =
    [(32, PointerButton::Secondary), (64, PointerButton::Middle)];

/// One call of the native method `motion`, as the [`wire`] module describes
/// it.
#[derive(Clone, Copy)]
pub(crate) struct Motion<'a> {
    pub(crate) action: i32,
    pub(crate) which: i32,
    pub(crate) buttons: i32,
    pub(crate) who: &'a [i32],
    pub(crate) times: &'a [i64],
    pub(crate) axes: &'a [f32],
}

/// The tool a pointer belongs to.
#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Finger,
    Mouse,
    Pen,
    Eraser,
}

/// The pointers over a view.
#[derive(Default)]
pub(crate) struct Pointers {
    /// The buttons that a mouse and that a pen hold, by Android's bits.
    held: [i32; 2],
    /// Those that are down, with their last place.
    contacts: Vec<(Tool, Pointer, Point)>,
}

/// Returns the first of `samples` samples to copy, and how many. Of more than
/// one call takes these are the newest.
pub(crate) fn newest(samples: i32) -> (i32, i32) {
    let taken = samples.clamp(0, 4096);
    (samples.max(0) - taken, taken)
}

impl Pointers {
    /// Returns what the app hears of `motion` on a view of `scale`, oldest
    /// sample first, in the empty buffer `inputs`. `moment` tells the time of a
    /// sample.
    pub(crate) fn read(
        &mut self,
        motion: Motion<'_>,
        scale: f32,
        mut moment: impl FnMut(i64) -> Instant,
        mut inputs: Vec<InputEvent>,
    ) -> Vec<InputEvent> {
        let (who, _) = motion.who.as_chunks::<{ wire::WHO }>();
        let (axes, _) = motion.axes.as_chunks::<{ wire::AXES }>();
        let count = who.len();
        let Some(last) = motion.times.len().checked_sub(1) else {
            return inputs;
        };
        let mut sample = |sample: usize, index: usize| {
            let who = who.get(index)?;
            let axes = axes.get(sample * count + index)?;
            let time = moment(*motion.times.get(sample)?);
            let position = Point {
                x: axes[0] / scale,
                y: axes[1] / scale,
            };
            let sound = position.x.is_finite() && position.y.is_finite();
            let (tool, pointer) = pointer(who, axes);
            sound.then_some((tool, pointer.with_time(time), position))
        };
        let which = usize::try_from(motion.which).ok();
        match motion.action {
            wire::MOVED | wire::HOVER => {
                for (at, index) in (0..=last).flat_map(|at| (0..count).map(move |i| (at, i))) {
                    if let Some((tool, pointer, position)) = sample(at, index)
                        && (motion.action == wire::MOVED || tool != Tool::Finger)
                        && !self.turn(tool, motion.buttons, pointer, position, &mut inputs)
                    {
                        self.keep(pointer, position);
                        inputs.push(InputEvent::PointerMoved { position, pointer });
                    }
                }
                if let Some((tool, pointer, position)) = sample(last, 0) {
                    self.press(tool, motion.buttons, pointer, position, &mut inputs);
                }
            }
            wire::DOWN | wire::UP => {
                let Some((tool, pointer, position)) = which.and_then(|index| sample(last, index))
                else {
                    return inputs;
                };
                for other in (0..count).filter(|other| Some(*other) != which) {
                    for at in 0..=last {
                        if let Some((tool, pointer, position)) = sample(at, other)
                            && !self.turn(tool, motion.buttons, pointer, position, &mut inputs)
                            && self.keep(pointer, position)
                        {
                            inputs.push(InputEvent::PointerMoved { position, pointer });
                        }
                    }
                }
                let down = motion.action == wire::DOWN;
                if !down {
                    self.turn(tool, motion.buttons, pointer, position, &mut inputs);
                }
                self.contacts.retain(|contact| contact.1.id != pointer.id);
                if down {
                    self.contacts.push((tool, pointer, position));
                }
                if tool != Tool::Mouse {
                    let button = PointerButton::Primary;
                    inputs.push(if down {
                        InputEvent::PointerDown {
                            position,
                            button,
                            pointer,
                        }
                    } else {
                        InputEvent::PointerUp {
                            position,
                            button,
                            pointer,
                        }
                    });
                }
                let buttons = match motion.buttons {
                    0 if down && tool == Tool::Mouse => MOUSE[0].0,
                    buttons => buttons,
                };
                self.press(tool, buttons, pointer, position, &mut inputs);
            }
            wire::CANCEL if motion.which < 0 => {
                self.held = [0; 2];
                let time = moment(motion.times[last]);
                inputs.extend(self.contacts.drain(..).map(|(_, pointer, _)| {
                    InputEvent::PointerCancelled {
                        pointer: pointer.with_time(time),
                    }
                }));
            }
            wire::CANCEL => {
                if let Some((tool, pointer, position)) = which.and_then(|index| sample(last, index))
                {
                    self.turn(tool, motion.buttons, pointer, position, &mut inputs);
                    if let Some((held, _)) = self.buttons(tool) {
                        *held = 0;
                    }
                    self.contacts.retain(|contact| contact.1.id != pointer.id);
                    inputs.push(InputEvent::PointerCancelled { pointer });
                }
            }
            wire::LEAVE => {
                let Some((tool, pointer, _)) = sample(last, 0) else {
                    return inputs;
                };
                if tool == Tool::Finger || (tool == Tool::Mouse && motion.buttons != 0) {
                    return inputs;
                }
                if tool != Tool::Mouse && std::mem::take(&mut self.held[1]) != 0 {
                    inputs.push(InputEvent::PointerCancelled { pointer });
                }
                inputs.push(InputEvent::PointerLeft { pointer });
            }
            wire::HANDED => {
                for at in 0..=last {
                    let Some((tool, pointer, position)) = which.and_then(|index| sample(at, index))
                    else {
                        continue;
                    };
                    self.contacts.retain(|contact| contact.1.id != pointer.id);
                    self.contacts.push((tool, pointer, position));
                    inputs.push(if at == 0 {
                        InputEvent::PointerHandedOver { position, pointer }
                    } else {
                        InputEvent::PointerMoved { position, pointer }
                    });
                }
            }
            wire::WHEEL => {
                let turn = which.and_then(|index| {
                    let [_, _, right, down, _] = axes.get(last * count + index)?;
                    Some((sample(last, index)?.2, right / scale, down / scale))
                });
                if let Some((position, x, y)) = turn
                    && x.is_finite()
                    && y.is_finite()
                    && (x, y) != (0.0, 0.0)
                {
                    let pointer = Pointer::MOUSE.with_time(moment(motion.times[last]));
                    inputs.push(InputEvent::PointerMoved { position, pointer });
                    inputs.push(InputEvent::Wheel {
                        delta: Point { x, y },
                    });
                }
            }
            _ => {}
        }
        inputs
    }

    /// Ends the stroke of a pen that was turned over while it is down, and
    /// begins one of its other end there with the same buttons, so no stroke
    /// changes its tool. Returns whether the pen was turned over.
    fn turn(
        &mut self,
        tool: Tool,
        buttons: i32,
        pointer: Pointer,
        position: Point,
        inputs: &mut Vec<InputEvent>,
    ) -> bool {
        let other = match tool {
            Tool::Pen => Tool::Eraser,
            Tool::Eraser => Tool::Pen,
            Tool::Finger | Tool::Mouse => return false,
        };
        let Some(contact) = self.contacts.iter_mut().find(|contact| {
            contact.0 == other && contact.1.id.0 % NUMBERS == pointer.id.0 % NUMBERS
        }) else {
            return false;
        };
        let mut ended = std::mem::replace(contact, (tool, pointer, position)).1;
        ended.time = pointer.time;
        self.held[1] = 0;
        inputs.push(InputEvent::PointerCancelled { pointer: ended });
        inputs.push(InputEvent::PointerDown {
            position,
            button: PointerButton::Primary,
            pointer,
        });
        self.press(tool, buttons, pointer, position, inputs);
        true
    }

    /// Notes where a pointer that is down is now, and returns whether that is
    /// another place than before.
    fn keep(&mut self, pointer: Pointer, position: Point) -> bool {
        self.contacts
            .iter_mut()
            .find(|contact| contact.1.id == pointer.id)
            .is_some_and(|contact| std::mem::replace(&mut contact.2, position) != position)
    }

    /// The buttons that a tool holds, and those it can have.
    fn buttons(&mut self, tool: Tool) -> Option<(&mut i32, &'static [(i32, PointerButton)])> {
        let [mouse, pen] = &mut self.held;
        match tool {
            Tool::Finger => None,
            Tool::Mouse => Some((mouse, &MOUSE)),
            Tool::Pen | Tool::Eraser => Some((pen, &PEN)),
        }
    }

    /// Reports the buttons that went up and down since the last call. Android
    /// tells which are down with every event.
    fn press(
        &mut self,
        tool: Tool,
        now: i32,
        pointer: Pointer,
        position: Point,
        inputs: &mut Vec<InputEvent>,
    ) {
        let Some((held, buttons)) = self.buttons(tool) else {
            return;
        };
        let before = std::mem::replace(held, now);
        for &(bit, button) in buttons {
            if before & !now & bit != 0 {
                inputs.push(InputEvent::PointerUp {
                    position,
                    button,
                    pointer,
                });
            } else if now & !before & bit != 0 {
                inputs.push(InputEvent::PointerDown {
                    position,
                    button,
                    pointer,
                });
            }
        }
    }
}

/// Returns the pointer that `who` names, with what `axes` tell of it. Android
/// numbers the pointers of each device from zero, so every tool has numbers
/// of its own here, and the mouse has the one it has everywhere.
fn pointer(
    &[number, tool]: &[i32; wire::WHO],
    &[_, _, pressure, lean, points]: &[f32; wire::AXES],
) -> (Tool, Pointer) {
    let number = u64::from(number.unsigned_abs()) % NUMBERS + 1;
    let id = |tool: u64| PointerId(tool * NUMBERS + number);
    let (tool, pointer) = match tool {
        3 => return (Tool::Mouse, Pointer::MOUSE),
        2 => (Tool::Pen, Pointer::pen(id(1))),
        4 => (Tool::Eraser, Pointer::eraser(id(2))),
        tool => {
            let mut finger = Pointer::touch(id(0));
            finger.on_touchpad = tool == wire::TOUCHPAD;
            (Tool::Finger, finger)
        }
    };
    let pointer = pointer.with_pressure(pressure.clamp(0.0, 1.0));
    if tool == Tool::Finger {
        return (tool, pointer);
    }
    let tilt = |part: f32| (part * lean.sin()).atan2(lean.cos()).to_degrees();
    (
        tool,
        pointer.with_tilt(tilt(-points.sin()), tilt(points.cos())),
    )
}

#[cfg(test)]
#[path = "motion_tests.rs"]
mod tests;
