//! The first process of the machine. Each line that the host sends is a command for the
//! shell, or one about an input device of the kernel's `uinput`.

use std::collections::HashMap;
use std::fs::{OpenOptions, create_dir_all};
use std::io::{BufRead, BufReader, Error, ErrorKind, Result, Write};
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode as Axis, AttributeSet, InputEvent, KeyCode, PropType,
    RelativeAxisCode as Wheel, UinputAbsSetup,
};
use rustix::mount::{MountFlags, mount};
use rustix::termios::{OptionalActions, tcgetattr, tcsetattr};

const PLACES: [(&str, &str, &str); 7] = [
    ("proc", "/proc", ""),
    ("sysfs", "/sys", ""),
    ("devtmpfs", "/dev", ""),
    ("devpts", "/dev/pts", ""),
    ("debugfs", "/sys/kernel/debug", ""),
    ("cgroup2", "/sys/fs/cgroup", ""),
    ("cgroup", "/sys/fs/cgroup/elogind", "none,name=elogind"),
];

pub(crate) fn serve() {
    for (kind, at, options) in PLACES {
        let _ = create_dir_all(at);
        let options = std::ffi::CString::new(options).expect("no zero");
        if let Err(error) = mount(kind, at, kind, MountFlags::empty(), Some(&*options)) {
            eprintln!("{at}: {error}");
        }
    }
    let line = OpenOptions::new().read(true).write(true).open("/dev/ttyS1");
    let line = line.expect("the machine has a second serial line");
    let mut settings = tcgetattr(&line).expect("it is a terminal");
    settings.make_raw();
    tcsetattr(&line, OptionalActions::Now, &settings).expect("it is a terminal");
    let mut devices = HashMap::new();
    let mut say = &line;
    say.write_all(b"hello\n").expect("the host listens");
    for command in BufReader::new(&line).lines() {
        let command = command.expect("the host is there");
        let answer = obey(&command, &mut devices).unwrap_or_else(|error| format!("no: {error}"));
        let answer = format!("= {}\n", answer.trim_end().replace('\n', "|"));
        say.write_all(answer.as_bytes()).expect("the host listens");
    }
}

fn obey(command: &str, devices: &mut HashMap<String, VirtualDevice>) -> Result<String> {
    let (word, rest) = command.split_once(' ').unwrap_or((command, ""));
    match word {
        "plug" => drop(devices.insert(rest.to_owned(), device(rest)?)),
        "unplug" => drop(devices.remove(rest)),
        "emit" => {
            let (name, reports) = rest.split_once(' ').ok_or(ErrorKind::InvalidInput)?;
            let device = devices.get_mut(name).ok_or(ErrorKind::NotFound)?;
            emit(device, reports)?;
        }
        _ => {
            let shell = Command::new("/bin/sh").args(["-c", command]).output()?;
            return Ok(String::from_utf8_lossy(&shell.stdout).into_owned());
        }
    }
    Ok(String::new())
}

/// Sends reports, which `/` separates. A single number waits for that many milliseconds.
fn emit(device: &mut VirtualDevice, reports: &str) -> Result<()> {
    for report in reports.split('/') {
        let numbers = report.split_whitespace().map(str::parse);
        let numbers: Vec<i32> = numbers
            .collect::<std::result::Result<_, _>>()
            .map_err(Error::other)?;
        if let [wait] = numbers[..] {
            sleep(Duration::from_millis(wait.unsigned_abs().into()));
            continue;
        }
        let words = numbers.as_chunks::<3>().0.iter();
        let words =
            words.map(|[kind, code, value]| InputEvent::new(*kind as u16, *code as u16, *value));
        device.emit(&words.collect::<Vec<_>>())?;
    }
    Ok(())
}

fn device(name: &str) -> Result<VirtualDevice> {
    let (keys, axes, kind): (Vec<u16>, &[(Axis, i32, i32)], _) = match name {
        "mouse" => (vec![0x110, 0x111], &[], None),
        "touchpad" => (
            vec![0x110, 0x145, 0x14a, 0x14d],
            &PAD,
            Some(PropType::POINTER),
        ),
        "screen" => (vec![0x14a], &SCREEN, Some(PropType::DIRECT)),
        _ => ((1..249).collect(), &[], None),
    };
    let keys: AttributeSet<KeyCode> = keys.into_iter().map(KeyCode).collect();
    let mut device = VirtualDevice::builder()?.name(name).with_keys(&keys)?;
    if name == "mouse" {
        let wheels = [Wheel::REL_X, Wheel::REL_Y, Wheel::REL_WHEEL];
        device = device.with_relative_axes(&wheels.into_iter().collect::<AttributeSet<_>>())?;
    }
    for (axis, most, per_millimetre) in axes {
        let about = AbsInfo::new(0, 0, *most, 0, 0, *per_millimetre);
        device = device.with_absolute_axis(&UinputAbsSetup::new(*axis, about))?;
    }
    if let Some(kind) = kind {
        device = device.with_properties(&std::iter::once(kind).collect::<AttributeSet<_>>())?;
    }
    device.build()
}

const PAD: [(Axis, i32, i32); 6] = fingers(1000, 600, 10);
const SCREEN: [(Axis, i32, i32); 6] = fingers(4000, 4000, 0);

const fn fingers(width: i32, height: i32, per_millimetre: i32) -> [(Axis, i32, i32); 6] {
    [
        (Axis::ABS_X, width, per_millimetre),
        (Axis::ABS_Y, height, per_millimetre),
        (Axis::ABS_MT_SLOT, 4, 0),
        (Axis::ABS_MT_TRACKING_ID, 65_535, 0),
        (Axis::ABS_MT_POSITION_X, width, per_millimetre),
        (Axis::ABS_MT_POSITION_Y, height, per_millimetre),
    ]
}
