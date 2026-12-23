//! The phone or emulator an app runs on, reached through `adb`.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{ABIS, Abi, step};

/// A device that takes commands.
#[derive(Debug)]
pub(super) struct Device {
    /// The `adb` executable.
    adb: PathBuf,
    /// The name `adb` knows the device by.
    serial: String,
    /// The name people know it by.
    pub(super) model: String,
}

/// One line of the list of devices.
#[derive(Debug, PartialEq)]
struct Listed {
    /// The name `adb` knows the device by.
    serial: String,
    /// Whether it takes commands, in the words of `adb`.
    state: String,
    /// The name people know it by.
    model: String,
}

impl Device {
    /// Finds the device `wanted`, by its model or its serial number, or the
    /// only one there is.
    ///
    /// # Errors
    ///
    /// Returns that there is none, or that several need a choice.
    pub(super) fn find(adb: PathBuf, wanted: Option<&str>) -> Result<Device, String> {
        let output = step("adb", Command::new(&adb).args(["devices", "-l"]))?;
        let device = choose(list(&output), wanted)?;
        Ok(Device {
            adb,
            serial: device.serial,
            model: device.model,
        })
    }

    /// A call of `adb` that reaches only this device.
    fn adb(&self) -> Command {
        let mut command = Command::new(&self.adb);
        command.arg("-s").arg(&self.serial);
        command
    }

    /// Runs a command on the device and answers what it wrote.
    ///
    /// # Errors
    ///
    /// Returns what it wrote when it failed.
    fn shell(&self, words: &[&str]) -> Result<String, String> {
        step("adb", self.adb().arg("shell").args(words))
    }

    /// The architecture the device prefers among those an app can have.
    ///
    /// # Errors
    ///
    /// Returns that it has none of them, or why it did not answer.
    pub(super) fn abi(&self) -> Result<Abi, String> {
        let known = self.shell(&["getprop", "ro.product.cpu.abilist"])?;
        known
            .trim()
            .split(',')
            .find_map(|name| ABIS.iter().find(|abi| abi.name == name))
            .copied()
            .ok_or_else(|| {
                format!(
                    "{} runs {}, and an app is built for arm64-v8a or x86_64",
                    self.model,
                    known.trim()
                )
            })
    }

    /// Installs `apk`, the app `id`, over an older version of it.
    ///
    /// # Errors
    ///
    /// Returns why the device refused it.
    pub(super) fn install(&self, apk: &Path, id: &str) -> Result<(), String> {
        let refused = match step("adb install", self.adb().args(["install", "-r"]).arg(apk)) {
            Ok(output) if output.contains("Success") => return Ok(()),
            Ok(output) => output,
            Err(reason) => reason,
        };
        if refused.contains("INSTALL_FAILED_UPDATE_INCOMPATIBLE") {
            return Err(format!(
                "{id} is on {} already, signed with another key, and Android updates an app \
                 only with the same key. It may come from a store or from another computer. To \
                 run this build, remove that app from the device first, which deletes its data. \
                 This command never removes an app",
                self.model
            ));
        }
        Err(refused)
    }

    /// Starts the app `id` and prints what it logs until this command is
    /// stopped or nobody reads its output.
    ///
    /// The log is read by the user Android gave the app for the person who
    /// uses the device now, so no other app's lines appear, and those of a process
    /// that ends at once or starts again do.
    ///
    /// # Errors
    ///
    /// Returns why the app did not start, or that the device went away.
    pub(super) fn start(&self, id: &str) -> Result<(), String> {
        let person = self.shell(&["am", "get-current-user"])?;
        let person = person.trim();
        let packages = self.shell(&["pm", "list", "packages", "--user", person, "-U", id])?;
        let user = user(&packages, id)
            .ok_or_else(|| format!("{} does not name the user of {id}", self.model))?;
        let now = self.shell(&["date", "+%s"])?;
        let activity = format!("{id}/dev.smudge.SmudgeActivity");
        let started = self.shell(&["am", "start", "--user", person, "-n", &activity])?;
        if started
            .lines()
            .any(|line| line.trim_start().starts_with("Error"))
        {
            return Err(format!("{id} did not start:\n{started}"));
        }
        println!("{id} runs on {}. Its log follows.", self.model);

        let mut log = self
            .adb()
            .args(["logcat", "-v", "threadtime", "-v", "uid", "-T"])
            .arg(format!("{}.000", now.trim()))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| format!("adb could not start: {error}"))?;
        #[cfg(unix)]
        stop_with(&log);
        let lines = log.stdout.take().map(BufReader::new);
        let mut out = std::io::stdout();
        for line in lines.into_iter().flat_map(|lines| lines.split(b'\n')) {
            let Ok(line) = line else { break };
            let line = String::from_utf8_lossy(&line);
            if let Some(line) = own(&line, user)
                && writeln!(out, "{line}").is_err()
            {
                let _ = log.kill();
                let _ = log.wait();
                return Ok(());
            }
        }
        let _ = log.kill();
        let _ = log.wait();
        Err(format!("{} sends no log any more", self.model))
    }
}

/// Ends `log` when a signal ends this command. A terminal tells both, and
/// anything else that stops this command alone would leave `adb` reading the
/// device's log until its next line.
#[cfg(unix)]
fn stop_with(log: &std::process::Child) {
    use std::sync::atomic::{AtomicI32, Ordering};

    /// The process to end.
    static LOG: AtomicI32 = AtomicI32::new(0);

    /// Ends the process and then this one.
    extern "C" fn stop(signal: libc::c_int) {
        // SAFETY: a handler may call `kill` and `_exit`, and the process is
        // a child of this one that nothing has waited for.
        unsafe {
            libc::kill(LOG.load(Ordering::Relaxed), libc::SIGTERM);
            libc::_exit(128 + signal);
        }
    }

    let Ok(id) = i32::try_from(log.id()) else {
        return;
    };
    LOG.store(id, Ordering::Relaxed);
    let stop: extern "C" fn(libc::c_int) = stop;
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the handler has the signature a handler needs, and it does
        // only what one may do. A signal that was ignored stays so.
        unsafe {
            if libc::signal(signal, stop as libc::sighandler_t) == libc::SIG_IGN {
                libc::signal(signal, libc::SIG_IGN);
            }
        }
    }
}

/// The devices in the output of `adb devices -l`.
fn list(output: &str) -> Vec<Listed> {
    output
        .lines()
        .skip_while(|line| !line.starts_with("List of devices"))
        .skip(1)
        .filter_map(|line| {
            let (serial, rest) = line.split_once(char::is_whitespace)?;
            let mut words = rest.split_whitespace();
            let state = words.next()?;
            Some(Listed {
                serial: String::from(serial),
                state: String::from(if rest.trim_start().starts_with(FORBIDDEN) {
                    FORBIDDEN
                } else {
                    state
                }),
                model: words
                    .find_map(|word| word.strip_prefix("model:"))
                    .map_or_else(|| String::from("a device"), |model| model.replace('_', " ")),
            })
        })
        .collect()
}

/// The state of a device this computer may not open, which `adb` follows
/// with a guess at the reason.
const FORBIDDEN: &str = "no permissions";

/// The device among `devices` that `wanted` names, or the only one.
///
/// # Errors
///
/// Returns that there is none, that several need a choice, or that the
/// device does not take commands.
fn choose(devices: Vec<Listed>, wanted: Option<&str>) -> Result<Listed, String> {
    let named = |device: &Listed| {
        wanted.is_none_or(|wanted| {
            device.serial == wanted || device.model.eq_ignore_ascii_case(&wanted.replace('_', " "))
        })
    };
    let mut found: Vec<Listed> = Vec::new();
    let mut others: Vec<Listed> = Vec::new();
    for device in devices {
        if named(&device) {
            found.push(device);
        } else {
            others.push(device);
        }
    }
    match (found.len(), wanted) {
        (0, Some(wanted)) if others.is_empty() => {
            Err(format!("{wanted} is not connected, and nothing else is"))
        }
        (0, Some(wanted)) => Err(format!(
            "{wanted} is not connected. These are:{}",
            names(&others)
        )),
        (0, None) => Err(String::from(
            "no device is connected. Turn on USB debugging on a phone and connect it, or \
             start an emulator",
        )),
        (1, _) => {
            let device = found.remove(0);
            match device.state.as_str() {
                "device" => Ok(device),
                "unauthorized" => Err(String::from(
                    "the device does not let this computer in yet. Unlock it and allow USB \
                     debugging in the dialog it shows",
                )),
                FORBIDDEN => Err(String::from(
                    "a device is connected, and this computer does not let you open it. On \
                     Linux that takes udev rules for Android devices. Install the package that \
                     brings them, often called android-udev or android-sdk-platform-tools-common, \
                     and connect the device again",
                )),
                state => Err(format!(
                    "{} is connected and does not answer. adb calls it {state}",
                    device.model
                )),
            }
        }
        _ => Err(format!(
            "several devices are connected. Name one with --device:{}",
            names(&found)
        )),
    }
}

/// The models of `devices`, one on each line. The serial number stands
/// beside a model only where the model alone does not tell them apart.
fn names(devices: &[Listed]) -> String {
    let mut text = String::new();
    for device in devices {
        let same = devices.iter().filter(|each| each.model == device.model);
        text.push_str("\n  ");
        text.push_str(&device.model);
        if same.count() > 1 {
            text.push_str(&format!(" ({})", device.serial));
        }
    }
    text
}

/// The number of the user that runs the app `id`, from the output of
/// `pm list packages -U`, which also names apps whose id only holds `id`.
fn user(packages: &str, id: &str) -> Option<u32> {
    packages.lines().find_map(|line| {
        let (package, users) = line.strip_prefix("package:")?.split_once(" uid:")?;
        let first = users.split(',').next()?;
        (package == id).then(|| first.trim().parse().ok())?
    })
}

/// The line of a log without its user, when that is `user`. After the date
/// and the time come the user, the process and the thread. A line that names
/// no user has one number less, so the number of a process is not taken for
/// one.
fn own(line: &str, user: u32) -> Option<String> {
    let mut words = line.split_ascii_whitespace().skip(2);
    let mut number = || words.next()?.parse::<u32>().ok();
    let (found, _, _) = (number()?, number()?, number()?);
    if found != user {
        return None;
    }
    let time = line.match_indices(' ').nth(1)?.0;
    let (head, rest) = line.split_at(time);
    let rest = rest.trim_start().strip_prefix(&found.to_string())?;
    Some(format!("{head}{}", rest.trim_end_matches('\r')))
}

#[cfg(test)]
#[path = "device_tests.rs"]
mod tests;
