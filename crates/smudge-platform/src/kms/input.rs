//! What mice, touchpads, touch screens and keyboards tell, as input of the app.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::{Duration, Instant};

use evdev::raw_stream::RawDevice;
use evdev::{AbsoluteAxisCode, KeyCode, PropType, RelativeAxisCode};
use smudge_core::geometry::{Point, Size};
use smudge_core::input::{InputEvent, Pointer, PointerButton, PointerId};

use super::keys::Keys;

const SYN: u16 = 0;
const KEY: u16 = 1;
const REL: u16 = 2;
const ABS: u16 = 3;

const SYN_REPORT: u16 = 0;
const SYN_DROPPED: u16 = 3;

const REL_X: u16 = 0;
const REL_Y: u16 = 1;
const REL_HWHEEL: u16 = 6;
const REL_WHEEL: u16 = 8;
const REL_WHEEL_HI_RES: u16 = 11;
const REL_HWHEEL_HI_RES: u16 = 12;

const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;

const BTN_LEFT: u16 = 0x110;
const BTN_TASK: u16 = 0x117;
const BTN_TOUCH: u16 = 0x14a;
const BTN_STYLUS: u16 = 0x14b;
const BTN_STYLUS2: u16 = 0x14c;

/// How many logical pixels a notch of the wheel scrolls, and how many steps a wheel that
/// tells finer ones has for each notch.
const NOTCH: f32 = 40.0;
const NOTCH_STEPS: f32 = 120.0;

/// How far the pointer goes for each millimetre on a touchpad, before it speeds up, and
/// how far two fingers scroll.
const PAD_SPEED: f32 = 10.0;

/// How wide a touchpad counts that does not tell its size, in millimetres.
const PAD_WIDTH: f32 = 100.0;

/// How long and how far fingers may stay and move on a touchpad for a tap.
const TAP_TIME: Duration = Duration::from_millis(200);
const TAP_WAY: f32 = 2.0;

/// The most fingers that a device can tell apart.
const MOST_SLOTS: usize = 32;

/// One word of a device, as Linux has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Raw {
    pub(super) kind: u16,
    pub(super) code: u16,
    pub(super) value: i32,
    /// When it was, on a clock that only tells the time between two words.
    pub(super) time: Duration,
}

/// The values of an axis, and how many of them make a millimetre, if that is known.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Axis {
    pub(super) least: i32,
    pub(super) most: i32,
    pub(super) per_millimetre: Option<f32>,
}

impl Axis {
    /// Returns where `value` is between the ends, from 0 to 1.
    fn part(self, value: i32) -> f32 {
        let length = (f64::from(self.most) - f64::from(self.least)).max(1.0);
        ((f64::from(value) - f64::from(self.least)) / length).clamp(0.0, 1.0) as f32
    }

    /// Returns how many millimetres `values` are.
    fn millimetres(self, values: f32) -> f32 {
        let length = (self.most as f32 - self.least as f32).max(1.0);
        values / self.per_millimetre.unwrap_or(length / PAD_WIDTH)
    }
}

/// What a device can tell.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct About {
    /// Whether its fingers are on a screen, under what they touch.
    pub(super) direct: bool,
    /// Whether it tells of fingers, as touchpads do.
    pub(super) fingers: bool,
    /// Whether it has the buttons of a mouse or a pen.
    pub(super) buttons: bool,
    /// Whether it tells when it is touched.
    pub(super) touch: bool,
    /// Whether it tells parts of a notch of its wheel.
    pub(super) fine_wheel: bool,
    /// The place of a pointer on it.
    pub(super) place: Option<[Axis; 2]>,
    /// The places of several fingers on it.
    pub(super) places: Option<[Axis; 2]>,
}

/// A device that is open.
pub(super) trait Source {
    /// Returns what tells of [`Source::read`].
    fn fd(&self) -> BorrowedFd<'_>;

    /// Returns what the device can tell.
    fn about(&self) -> About;

    /// Keeps what the device tells from everybody else, such as the terminal behind the
    /// app.
    ///
    /// # Errors
    ///
    /// Returns an error while another program does that.
    fn grab(&mut self) -> io::Result<()>;

    /// Adds what the device told since the last call to `out`. Never waits.
    ///
    /// # Errors
    ///
    /// Returns the error of a device that is gone.
    fn read(&mut self, out: &mut Vec<Raw>) -> io::Result<()>;
}

/// A device that the kernel drives.
pub(super) struct KernelSource(RawDevice);

impl KernelSource {
    /// Takes the device behind `node`, whose reads never wait.
    pub(super) fn new(node: OwnedFd) -> io::Result<KernelSource> {
        RawDevice::from_fd(node).map(KernelSource)
    }
}

impl Source for KernelSource {
    fn grab(&mut self) -> io::Result<()> {
        self.0.grab()
    }

    fn fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }

    fn about(&self) -> About {
        let device = &self.0;
        let has = |key| {
            let keys = device.supported_keys();
            keys.is_some_and(|keys| keys.contains(key))
        };
        let turns = |axis| {
            let axes = device.supported_relative_axes();
            axes.is_some_and(|axes| axes.contains(axis))
        };
        let mut axes = Vec::new();
        if let Ok(all) = device.get_absinfo() {
            axes.extend(all.map(|(axis, info)| {
                let resolution = info.resolution();
                let axis_info = Axis {
                    least: info.minimum(),
                    most: info.maximum(),
                    per_millimetre: (resolution > 0).then_some(resolution as f32),
                };
                (axis, axis_info)
            }));
        }
        let pair = |x, y| {
            let find = |wanted| axes.iter().find(|(axis, _)| *axis == wanted);
            Some([find(x)?.1, find(y)?.1])
        };
        About {
            direct: device.properties().contains(PropType::DIRECT),
            fingers: has(KeyCode::BTN_TOOL_FINGER),
            buttons: has(KeyCode::BTN_LEFT) || has(KeyCode::BTN_TOOL_PEN),
            touch: has(KeyCode::BTN_TOUCH),
            fine_wheel: turns(RelativeAxisCode::REL_WHEEL_HI_RES),
            place: pair(AbsoluteAxisCode::ABS_X, AbsoluteAxisCode::ABS_Y),
            places: pair(
                AbsoluteAxisCode::ABS_MT_POSITION_X,
                AbsoluteAxisCode::ABS_MT_POSITION_Y,
            ),
        }
    }

    fn read(&mut self, out: &mut Vec<Raw>) -> io::Result<()> {
        let events = match self.0.fetch_events() {
            Ok(events) => events,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(error) => return Err(error),
        };
        out.extend(events.map(|event| {
            Raw {
                kind: event.event_type().0,
                code: event.code(),
                value: event.value(),
                time: event
                    .timestamp()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default(),
            }
        }));
        Ok(())
    }
}

/// How a device points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// By how far it moves, or not at all.
    Mouse,
    /// At a place of the screen, as a pen or the pointer of a virtual machine does.
    Place,
    /// With fingers on the screen, with whether it tells them apart.
    Screen(bool),
    /// With fingers beside the screen, with whether it tells them apart.
    Pad(bool),
}

impl About {
    fn way(&self) -> Way {
        let several = self.places.is_some();
        if self.fingers && !self.direct && (several || self.place.is_some()) {
            Way::Pad(several)
        } else if several && !self.buttons {
            Way::Screen(true)
        } else if self.place.is_some() && self.buttons {
            Way::Place
        } else if self.place.is_some() && self.touch {
            Way::Screen(false)
        } else {
            Way::Mouse
        }
    }

    fn axes(&self) -> [Axis; 2] {
        self.places.or(self.place).unwrap_or_default()
    }
}

/// A finger on a device.
#[derive(Clone, Copy, Default)]
struct Finger {
    /// Whether it is down, now and at the last report.
    down: bool,
    was_down: bool,
    place: [i32; 2],
    /// Where it was at the last report.
    before: [i32; 2],
    moved: bool,
    /// What the app calls it.
    id: u64,
}

/// What a device told so far.
pub(super) struct Device {
    about: About,
    way: Way,
    /// The keys and buttons that are down.
    pressed: Vec<u16>,
    /// What the device told since its last report.
    motion: [f32; 2],
    wheel: [f32; 2],
    place: [i32; 2],
    placed: bool,
    buttons: Vec<(u16, bool)>,
    fingers: Vec<Finger>,
    slot: usize,
    /// Words were lost, so that nothing counts up to the next report.
    lost: bool,
    last_motion: Option<Duration>,
    tap: Option<Tap>,
}

/// Fingers on a touchpad that may become a tap.
struct Tap {
    since: Duration,
    /// The most that were down at once.
    fingers: usize,
    /// How far they went, in millimetres.
    way: f32,
}

impl Device {
    pub(super) fn new(about: About) -> Device {
        Device {
            way: about.way(),
            about,
            pressed: Vec::new(),
            motion: [0.0; 2],
            wheel: [0.0; 2],
            place: [0; 2],
            placed: false,
            buttons: Vec::new(),
            fingers: vec![Finger::default(); 1],
            slot: 0,
            lost: false,
            last_motion: None,
            tap: None,
        }
    }

    /// Returns whether the device moves the pointer.
    pub(super) fn points(&self) -> bool {
        self.about.buttons || matches!(self.way, Way::Pad(_) | Way::Place)
    }

    fn finger(&mut self) -> &mut Finger {
        &mut self.fingers[self.slot]
    }
}

/// The pointer, the fingers and the keys of all devices.
pub(super) struct Inputs {
    keys: Keys,
    /// The size of the display in logical pixels.
    size: Size,
    /// Where the pointer is.
    pub(super) position: Point,
    /// Whether the app hears how far the pointer goes, and the pointer stays.
    pub(super) locked: bool,
    last_finger: u64,
    clock: Option<(Duration, Instant)>,
    /// Terminals that keys asked for.
    pub(super) terminal: Option<u32>,
}

impl Inputs {
    pub(super) fn new(keys: Keys) -> Inputs {
        Inputs {
            keys,
            size: Size::default(),
            position: Point::default(),
            locked: false,
            last_finger: 0,
            clock: None,
            terminal: None,
        }
    }

    /// Takes the size of a new display, whose middle the pointer goes to.
    pub(super) fn resize(&mut self, size: Size) {
        self.size = size;
        self.position = Point {
            x: size.width / 2.0,
            y: size.height / 2.0,
        };
    }

    /// Adds what the app hears of `raw` from `device` to `inputs`.
    pub(super) fn take(&mut self, device: &mut Device, raw: Raw, inputs: &mut Vec<InputEvent>) {
        if device.lost {
            device.lost = (raw.kind, raw.code) != (SYN, SYN_REPORT);
            return;
        }
        match (raw.kind, raw.code) {
            (SYN, SYN_REPORT) => self.report(device, raw.time, inputs),
            (SYN, SYN_DROPPED) => {
                self.release(device, inputs);
                device.lost = true;
            }
            (KEY, code) => self.key(device, code, raw.value, inputs),
            (REL, REL_X) => device.motion[0] += raw.value as f32,
            (REL, REL_Y) => device.motion[1] += raw.value as f32,
            (REL, REL_WHEEL_HI_RES) => device.wheel[1] -= raw.value as f32 / NOTCH_STEPS,
            (REL, REL_HWHEEL_HI_RES) => device.wheel[0] += raw.value as f32 / NOTCH_STEPS,
            (REL, REL_WHEEL) if !device.about.fine_wheel => device.wheel[1] -= raw.value as f32,
            (REL, REL_HWHEEL) if !device.about.fine_wheel => device.wheel[0] += raw.value as f32,
            (ABS, code) => absolute(device, code, raw.value),
            _ => {}
        }
    }

    fn key(&mut self, device: &mut Device, code: u16, value: i32, inputs: &mut Vec<InputEvent>) {
        let pressed = value != 0;
        let button = (BTN_LEFT..=BTN_TASK).contains(&code)
            || matches!(code, BTN_TOUCH | BTN_STYLUS | BTN_STYLUS2);
        let other = (0x100..0x160).contains(&code) || (0x220..0x224).contains(&code);
        if value == 2 {
            if !button && !other && device.pressed.contains(&code) {
                self.keys.repeat(code.into(), inputs);
            }
            return;
        }
        if button {
            match (device.way, code) {
                (Way::Screen(false) | Way::Pad(false), BTN_TOUCH) => device.finger().down = pressed,
                (Way::Screen(_) | Way::Pad(_), BTN_TOUCH) => {}
                _ => device.buttons.push((code, pressed)),
            }
        } else if !other && note(&mut device.pressed, code, pressed) {
            let terminal = self.keys.key(code.into(), pressed, inputs);
            self.terminal = terminal.or(self.terminal);
        }
    }

    /// Ends everything that is held on `device`, because it is gone or lost count.
    pub(super) fn release(&mut self, device: &mut Device, inputs: &mut Vec<InputEvent>) {
        for code in std::mem::take(&mut device.pressed) {
            if let Some(button) = button(code) {
                let (position, pointer) = (self.position, Pointer::MOUSE);
                inputs.push(InputEvent::PointerUp {
                    position,
                    button,
                    pointer,
                });
            } else {
                self.keys.key(code.into(), false, inputs);
            }
        }
        self.keys.reset_compose();
        if let Way::Screen(_) = device.way {
            for finger in device.fingers.iter().filter(|finger| finger.was_down) {
                let pointer = Pointer::touch(PointerId(finger.id));
                inputs.push(InputEvent::PointerCancelled { pointer });
            }
        }
        *device = Device::new(device.about.clone());
    }

    /// Tells the app what `device` told since its last report.
    fn report(&mut self, device: &mut Device, time: Duration, inputs: &mut Vec<InputEvent>) {
        match device.way {
            Way::Screen(_) => self.touch(device, time, inputs),
            Way::Pad(_) => self.pad(device, time, inputs),
            Way::Place if std::mem::take(&mut device.placed) => {
                let to = self.on_screen(device.about.axes(), device.place);
                self.point(to, inputs);
            }
            _ => {}
        }
        let motion = std::mem::take(&mut device.motion);
        if motion != [0.0; 2] {
            let speed = speed(device, motion, time);
            self.travel(motion, speed, inputs);
        }
        for (code, pressed) in std::mem::take(&mut device.buttons) {
            if note(&mut device.pressed, code, pressed)
                && let Some(mut button) = button(code)
            {
                let fingers = device.fingers.iter().filter(|finger| finger.down);
                let fingers = fingers.count();
                let several = matches!(device.way, Way::Pad(_)) && fingers > 1;
                if pressed && several && code == BTN_LEFT {
                    note(&mut device.pressed, BTN_LEFT, false);
                    note(&mut device.pressed, BTN_LEFT + 1, true);
                    button = PointerButton::Secondary;
                }
                self.press(button, pressed, inputs);
            } else if !pressed
                && code == BTN_LEFT
                && matches!(device.way, Way::Pad(_))
                && note(&mut device.pressed, BTN_LEFT + 1, false)
            {
                self.press(PointerButton::Secondary, false, inputs);
            }
        }
        let [x, y] = std::mem::take(&mut device.wheel);
        if (x, y) != (0.0, 0.0) {
            let delta = Point {
                x: x * NOTCH,
                y: y * NOTCH,
            };
            inputs.push(InputEvent::Wheel { delta });
        }
    }

    fn press(&self, button: PointerButton, pressed: bool, inputs: &mut Vec<InputEvent>) {
        let (position, pointer) = (self.position, Pointer::MOUSE);
        inputs.push(if pressed {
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

    /// Moves the pointer by `motion`, `speed` times as far.
    fn travel(&mut self, [x, y]: [f32; 2], speed: f32, inputs: &mut Vec<InputEvent>) {
        if self.locked {
            let delta = Point { x, y };
            return inputs.push(InputEvent::PointerMotion { delta });
        }
        let to = Point {
            x: self.position.x + x * speed,
            y: self.position.y + y * speed,
        };
        self.point(to, inputs);
    }

    /// Moves the pointer to `to`, or to the edge of the display before it.
    fn point(&mut self, to: Point, inputs: &mut Vec<InputEvent>) {
        let inside = |at: f32, room: f32| at.clamp(0.0, (room - 1.0).max(0.0));
        self.position = Point {
            x: inside(to.x, self.size.width),
            y: inside(to.y, self.size.height),
        };
        inputs.push(InputEvent::pointer_moved(self.position));
    }

    fn on_screen(&self, axes: [Axis; 2], place: [i32; 2]) -> Point {
        Point {
            x: axes[0].part(place[0]) * self.size.width,
            y: axes[1].part(place[1]) * self.size.height,
        }
    }

    /// Returns the moment that a device calls `time`. A frame can take longer than the
    /// way from one word to the next, so what counts is the time between them.
    fn moment(&mut self, time: Duration) -> Instant {
        const STRAY: Duration = Duration::from_secs(1);
        let now = Instant::now();
        let known = self.clock.and_then(|(first, here)| {
            let moment = here + time.checked_sub(first)?;
            (moment <= now && now - moment < STRAY).then_some(moment)
        });
        known.unwrap_or_else(|| {
            self.clock = Some((time, now));
            now
        })
    }

    /// Tells of the fingers on a screen.
    fn touch(&mut self, device: &mut Device, time: Duration, inputs: &mut Vec<InputEvent>) {
        let (axes, time) = (device.about.axes(), self.moment(time));
        let button = PointerButton::Primary;
        for finger in &mut device.fingers {
            let position = self.on_screen(axes, finger.place);
            if finger.down && !finger.was_down {
                self.last_finger += 1;
                finger.id = self.last_finger;
            }
            let pointer = Pointer::touch(PointerId(finger.id)).with_time(time);
            let input = match (finger.was_down, finger.down) {
                (false, true) => InputEvent::PointerDown {
                    position,
                    button,
                    pointer,
                },
                (true, false) => InputEvent::PointerUp {
                    position,
                    button,
                    pointer,
                },
                (true, true) if finger.moved => InputEvent::PointerMoved { position, pointer },
                _ => continue,
            };
            finger.moved = false;
            finger.was_down = finger.down;
            inputs.push(input);
        }
    }

    /// Lets one finger on a touchpad move the pointer and two scroll, and a tap click.
    fn pad(&mut self, device: &mut Device, time: Duration, inputs: &mut Vec<InputEvent>) {
        let axes = device.about.axes();
        let (mut down, mut sum, mut furthest) = (0, [0.0; 2], [0.0_f32; 2]);
        for finger in &mut device.fingers {
            if finger.down {
                down += 1;
                if finger.was_down {
                    let gone = |axis: usize| {
                        let way = finger.place[axis] as f32 - finger.before[axis] as f32;
                        axes[axis].millimetres(way)
                    };
                    let way = [gone(0), gone(1)];
                    sum = [sum[0] + way[0], sum[1] + way[1]];
                    if way[0].hypot(way[1]) > furthest[0].hypot(furthest[1]) {
                        furthest = way;
                    }
                }
                finger.before = finger.place;
            }
            finger.was_down = finger.down;
        }
        let clicked = !device.pressed.is_empty();
        if down > 0 {
            let tap = device.tap.get_or_insert(Tap {
                since: time,
                fingers: 0,
                way: 0.0,
            });
            tap.fingers = tap.fingers.max(down);
            tap.way += furthest[0].hypot(furthest[1]);
            if clicked {
                tap.way = f32::INFINITY;
            }
        } else if let Some(tap) = device.tap.take()
            && time.saturating_sub(tap.since) <= TAP_TIME
            && tap.way <= TAP_WAY
        {
            let button = match tap.fingers {
                1 => PointerButton::Primary,
                2 => PointerButton::Secondary,
                _ => PointerButton::Middle,
            };
            self.press(button, true, inputs);
            self.press(button, false, inputs);
        }
        if furthest == [0.0; 2] {
            return;
        }
        if down == 1 || clicked {
            let motion = furthest.map(|way| way * PAD_SPEED);
            let speed = speed(device, motion, time);
            self.travel(motion, speed, inputs);
        } else if down == 2 {
            let delta = Point {
                x: sum[0] / 2.0 * PAD_SPEED,
                y: sum[1] / 2.0 * PAD_SPEED,
            };
            inputs.push(InputEvent::Wheel { delta });
        }
    }
}

/// Notes that `code` is down or up, and returns whether that is news.
fn note(pressed: &mut Vec<u16>, code: u16, down: bool) -> bool {
    let at = pressed.iter().position(|one| *one == code);
    match (at, down) {
        (None, true) => pressed.push(code),
        (Some(at), false) => drop(pressed.remove(at)),
        _ => return false,
    }
    true
}

fn button(code: u16) -> Option<PointerButton> {
    Some(match code {
        BTN_LEFT | BTN_TOUCH => PointerButton::Primary,
        0x111 | BTN_STYLUS => PointerButton::Secondary,
        0x112 | BTN_STYLUS2 => PointerButton::Middle,
        0x113 | 0x116 => PointerButton::Back,
        0x114 | 0x115 => PointerButton::Forward,
        BTN_TASK => PointerButton::Other(code),
        _ => return None,
    })
}

/// Takes the word of a device about the place of a finger, a pen or a pointer.
fn absolute(device: &mut Device, code: u16, value: i32) {
    let several = matches!(device.way, Way::Screen(true) | Way::Pad(true));
    match code {
        ABS_MT_SLOT if several => {
            let slot = usize::try_from(value).unwrap_or(0).min(MOST_SLOTS - 1);
            device.slot = slot;
            if device.fingers.len() <= slot {
                device.fingers.resize(slot + 1, Finger::default());
            }
        }
        ABS_MT_TRACKING_ID if several => device.finger().down = value >= 0,
        ABS_MT_POSITION_X | ABS_MT_POSITION_Y if several => {
            let finger = device.finger();
            finger.place[usize::from(code - ABS_MT_POSITION_X)] = value;
            finger.moved = true;
        }
        ABS_X | ABS_Y if !several => {
            device.place[usize::from(code)] = value;
            device.placed = true;
            let place = device.place;
            let finger = device.finger();
            finger.place = place;
            finger.moved = true;
        }
        _ => {}
    }
}

/// Returns how many times as far the pointer goes for `motion`, which ended at `time`.
/// A slow one is exact, and a fast one crosses the display.
fn speed(device: &mut Device, [x, y]: [f32; 2], time: Duration) -> f32 {
    const EXACT: f32 = 0.5;
    const GAIN: f32 = 0.6;
    const MOST: f32 = 3.0;
    let since = device.last_motion.replace(time);
    let took = since.map_or(f32::MAX, |since| {
        time.saturating_sub(since).as_secs_f32() * 1000.0
    });
    let pace = x.hypot(y) / took.clamp(4.0, 100.0);
    (1.0 + (pace - EXACT).max(0.0) * GAIN).min(MOST)
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
