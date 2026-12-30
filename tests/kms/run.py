#!/usr/bin/env python3
"""Shows an app on the bare display of a virtual machine, and compares what is there.

The machine has a kernel of its own and no network, window or device of this one. It needs
qemu, cpio, kmod and the target x86_64-unknown-linux-musl, and the modules of the kernel in
/lib/modules. With elogind, eudev, polkit, dbus, dash and util-linux installed here, it
also logs in on two terminals and switches between them.
"""

import argparse
import atexit
import json
import os
import pathlib
import queue
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent
TARGET = "x86_64-unknown-linux-musl"
MODULES = ["virtio_pci", "virtio-gpu", "bochs", "evdev", "uinput"]
TOOLS = ["/bin/sh", "/usr/bin/modprobe"] + [f"/usr/bin/{name}" for name in ["cat", "chmod", "mkdir", "sleep"]]
LOGIN = ["/usr/libexec/elogind/elogind", "/usr/libexec/elogind/elogind-cgroups-agent"]
LOGIN += ["/usr/lib/polkit-1/polkitd", "/usr/bin/dbus-daemon", "/usr/bin/udevd", "/usr/bin/udevadm"]
LOGIN += ["/usr/bin/agetty", "/usr/bin/login", "/usr/bin/setpriv", "/usr/bin/setsid"]
LOGIN += ["/usr/lib/security/pam_elogind.so", "/usr/lib/security/pam_permit.so"]
SETTINGS = ["/etc/dbus-1/system.conf", "/usr/share/dbus-1", "/etc/elogind", "/etc/udev"]
SETTINGS += ["/usr/lib/udev/rules.d", "/usr/share/polkit-1/actions"]
SETTINGS += ["/usr/share/polkit-1/polkitd.conf", "/usr/share/polkit-1/policyconfig-1.dtd"]
XKB = ["/usr/share/X11/xkb/", "/usr/share/X11/locale/en_US.UTF-8", "/usr/share/X11/locale/C"]
XKB += ["/usr/share/X11/locale/locale.alias", "/usr/share/X11/locale/compose.dir"]
FILES = {
    "etc/passwd": "root:x:0:0::/:/bin/sh\ndbus:x:22:22::/:/bin/false\n"
    "polkitd:x:23:23::/:/bin/false\nperson:x:1000:1000::/:/bin/sh\n",
    "etc/group": "root:x:0:\ntty:x:5:\ndbus:x:22:\npolkitd:x:23:\nvideo:x:12:\ninput:x:25:\nperson:x:1000:\n",
    "etc/shadow": "person::19000::::::\n",
    "etc/nsswitch.conf": "passwd: files\ngroup: files\nshadow: files\n",
    "etc/pam.d/login": "auth required pam_permit.so\naccount required pam_permit.so\n"
    "session required pam_permit.so\nsession required pam_elogind.so\n",
    "etc/polkit-1/rules.d/none": "",
    "usr/share/polkit-1/rules.d/none": "",
    "usr/bin/services": """#!/bin/sh
chmod 1777 /tmp; mkdir -p /run/dbus /run/udev; udevd --daemon; udevadm trigger; udevadm settle
dbus-daemon --system
/usr/lib/polkit-1/polkitd --no-debug >/tmp/polkitd 2>&1 &
/usr/libexec/elogind/elogind >/tmp/elogind 2>&1 &
sleep 0.5
for n in 1 2; do setsid agetty --autologin person --noclear tty$n linux & done
""",
    "usr/bin/later": "#!/bin/sh\nsleep 1\nexec kiosk --number 2\n",
    "usr/bin/kiosk": '#!/bin/sh\nsh -c \'echo $$ >/run/app; exec ${LEGACY:-/init} "$@"\' sh "$@" >/dev/ttyS1 2>&1\necho "ended $?" >/dev/ttyS1\n',
}
QUICK = 0.1


def quiet(*command, **options):
    return subprocess.run(command, check=True, stdout=subprocess.PIPE, **options).stdout


def copy(source, root):
    """Copies a file or folder of this system, and what a program loads."""
    source = pathlib.Path(source)
    into = root / str(source).lstrip("/")
    into.parent.mkdir(parents=True, exist_ok=True)
    if source.is_dir():
        shutil.copytree(source, into, dirs_exist_ok=True)
        return
    shutil.copy(source, into)
    if os.access(source, os.X_OK):
        for word in subprocess.run(
            ["ldd", source], capture_output=True, text=True, check=False
        ).stdout.split():
            if word.startswith("/") and not (root / word.lstrip("/")).exists():
                copy(word, root)


def build_root(folder, release, logs_in):
    """Lays out the files of the machine, and returns the archive that it starts with."""
    build = folder / "guest"
    shutil.copytree(HERE, build, ignore=shutil.ignore_patterns("target"))
    manifest = (HERE / "Cargo.toml").read_text().replace("../..", str(ROOT))
    (build / "Cargo.toml").write_text(manifest)
    shutil.copy(ROOT / "Cargo.lock", build)
    target = ROOT / "target/kms"
    flags = os.environ | {"CARGO_TARGET_DIR": str(target)}
    quiet("cargo", "build", "-q", "--release", "--target", TARGET, cwd=build, env=flags)
    root = folder / "root"
    for place in ["bin", "sbin", "lib", "lib64"]:
        (root / place).parent.mkdir(parents=True, exist_ok=True)
        (root / place).symlink_to("usr/bin" if "bin" in place else "usr/lib")
    for place in ["usr/bin", "usr/lib", "tmp", "run", "var", "dev", "proc", "sys"]:
        (root / place).mkdir(parents=True, exist_ok=True)
    (root / "usr/lib64").symlink_to("lib")
    (root / "var/run").symlink_to("../run")
    for source in TOOLS + XKB + (LOGIN + SETTINGS if logs_in else []):
        copy(source, root)
    shutil.copy("/usr/bin/kmod", root / "usr/bin/modprobe")
    shutil.copy(target / TARGET / "release/kms-guest", root / "init")
    (root / "Xinit").symlink_to("init")
    for name, text in FILES.items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_text(text)
    for script in ["kiosk", "later", "services"]:
        (root / "usr/bin" / script).chmod(0o755)
    for module in MODULES:
        for line in quiet("modprobe", "-S", release, "-D", module, text=True).splitlines():
            if line.startswith("insmod"):
                copy(line.split()[1], root)
    for index in pathlib.Path("/lib/modules", release).glob("modules.*"):
        copy(index, root)
    names = quiet("find", ".", "-print0", cwd=root)
    archive = ["cpio", "--quiet", "-0", "-o", "-H", "newc", "--owner=0:0"]
    (folder / "archive").write_bytes(quiet(*archive, cwd=root, input=names))


class Machine:
    """A running virtual machine with one graphics card."""

    def __init__(self, folder, kernel, card):
        self.folder, self.said, self.answers = folder, [], queue.Queue()
        for name in ["line", "control"]:
            (folder / name).unlink(missing_ok=True)
        command = ["qemu-system-x86_64", "-M", "q35", "-m", "1G", "-smp", "4", "-display", "none"]
        command += ["-accel", "kvm", "-accel", "tcg", "-cpu", "max", "-nodefaults", "-no-reboot"]
        command += ["-nic", "none", "-vga", "none", "-device", f"{card},id=card"]
        command += ["-kernel", kernel, "-initrd", str(folder / "archive")]
        command += ["-append", "console=tty0 console=ttyS0 quiet panic=-1 atkbd.softrepeat=1"]
        command += ["-serial", f"file:{folder}/kernel.log", "-serial", "chardev:line"]
        command += ["-chardev", f"socket,id=line,path={folder}/line,server=on,wait=off"]
        command += ["-qmp", f"unix:{folder}/control,server=on,wait=off"]
        self.process = subprocess.Popen(command, stdin=subprocess.DEVNULL)
        atexit.register(self.stop)
        self.control = self.connect("control").makefile("rw")
        self.control.readline()
        self.ask("qmp_capabilities")
        self.line = self.connect("line")
        threading.Thread(target=self.listen, daemon=True).start()
        self.hear("hello", 0)

    def stop(self):
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait()

    def connect(self, name):
        for _ in range(200):
            end = socket.socket(socket.AF_UNIX)
            try:
                end.connect(str(self.folder / name))
                return end
            except OSError:
                time.sleep(0.02)
        sys.exit("the machine does not start")

    def listen(self):
        for line in self.line.makefile("r", errors="replace"):
            line = line.strip()
            if line.startswith("="):
                self.answers.put(line[2:])
            else:
                self.said.append(line)

    def tell(self, command):
        """Does something in the machine, and returns what that writes."""
        self.line.sendall(command.encode() + b"\n")
        return self.answers.get(timeout=20)

    def ask(self, name, **arguments):
        self.control.write(json.dumps({"execute": name, "arguments": arguments}) + "\n")
        self.control.flush()
        answers = map(json.loads, self.control)
        answer = next(answer for answer in answers if "event" not in answer)
        assert "error" not in answer, answer

    def hear(self, text, since, patience=8):
        """Waits until the app or the machine says something."""
        end = time.monotonic() + patience
        while time.monotonic() < end:
            if any(line.startswith(text) for line in self.said[since:]):
                return True
            time.sleep(0.01)
        return False

    def press(self, *keys):
        self.ask("send-key", keys=[{"type": "qcode", "data": key} for key in keys], **{"hold-time": 20})
        time.sleep(0.05)

    def type(self, text):
        names = {" ": ["spc"], "\n": ["ret"], "-": ["minus"], "/": ["slash"], ">": ["shift", "dot"]}
        names |= {"=": ["equal"], "&": ["shift", "7"], "_": ["shift", "minus"]}
        for one in text:
            self.press(*names.get(one, ["shift", one.lower()] if one.isupper() else [one]))

    def picture(self):
        path = self.folder / "picture"
        self.ask("screendump", filename=str(path), device="card")
        return path.read_bytes()

    def shows(self, wanted):
        """Whether the display comes to show a picture and stays so."""
        for _ in range(60):
            if self.picture() == wanted:
                time.sleep(QUICK)
                return self.picture() == wanted
            time.sleep(0.05)
        return False

    def start(self, arguments, before=""):
        """Starts the app without a login, and returns what was said until then."""
        since = len(self.said)
        self.tell(f"{before} kiosk {arguments} </dev/tty1 >/dev/null 2>&1 &")
        self.hear("ready", since)
        time.sleep(3 * QUICK)
        return since


failures = []


def check(is_right, what):
    print("ok   " if is_right else "FAIL ", what, flush=True)
    if not is_right:
        failures.append(what)


def step(machine, times, gap=5):
    machine.tell("emit keyboard " + "/".join([f"1 106 1 0 0 0/{gap}/1 106 0 0 0 0/{gap}"] * times))


def pictures(machine, name, before):
    """Compares frames that repaint a part with frames of a fresh start."""
    wanted = {}
    for number in [0, 1, 2, 42, 72]:
        since = machine.start(f"--number {number}", before)
        wanted[number] = machine.picture()
        machine.press("f1")
        machine.hear("ended 0", since)
    check(len(set(wanted.values())) == len(wanted), f"{name}: every number has its picture")
    since = machine.start("", before)
    for number in [1, 2]:
        step(machine, 1)
        check(machine.shows(wanted[number]), f"{name}: step {number}")
    step(machine, 40)
    check(machine.shows(wanted[42]), f"{name}: 40 fast steps")
    machine.tell("plug mouse")
    time.sleep(3 * QUICK)
    for turn in range(30):
        machine.tell(f"emit mouse 2 0 {9 if turn % 2 else -8} 2 1 3 0 0 0/1/2 0 2 0 0 0")
        step(machine, 1, 2)
    machine.tell("unplug mouse")
    check(machine.shows(wanted[72]), f"{name}: 30 steps under a mouse that comes and goes")
    machine.press("f1")
    machine.hear("ended 0", since)
    check("error" not in "".join(machine.said[since:]), f"{name}: no complaint")
    return wanted


def ends(machine, name, before):
    """Looks at the console after each way to end the app."""
    console = machine.picture()
    for way in ["f1", "f3", "TERM", "KILL"]:
        since = machine.start("--mode 800", before)
        shown = machine.picture()
        machine.press(way) if way.islower() else machine.tell(f"kill -{way} $(cat /run/app)")
        ended = machine.hear("ended", since)
        check(ended and shown != console and machine.shows(console), f"{name}: the console after {way}")


def inputs(machine):
    """Lets every kind of device tell something."""

    def heard(text, reports, what):
        since = len(machine.said)
        machine.tell(f"emit {reports}")
        check(machine.hear(text, since, 2), what)

    key = "1 {0} 1 0 0 0/1 {0} 0 0 0 0".format
    before = "XKB_DEFAULT_OPTIONS=compose:ralt LANG=en_US.UTF-8"
    since = machine.start("--field", before)
    heard("text é", "keyboard " + "/".join(map(key, [100, 40, 18])), "a compose sequence")
    machine.press("f1")
    machine.hear("ended", since)
    for device in ["mouse", "touchpad", "screen"]:
        machine.tell(f"plug {device}")
    since = machine.start("")
    heard("down", "mouse " + "2 0 -300 2 1 -300 0 0 0/" * 5 + key(272), "a click")
    heard("wheel 40", "mouse 2 8 -1 0 0 0", "a wheel")
    touch = "3 57 {0} 3 53 {1} 3 54 300 1 330 1 {2} 0 0 0".format
    lift = "3 57 -1 1 330 0 1 325 0 0 0 0"
    path = "/".join(f"3 53 {300 + 10 * at} 0 0 0/8" for at in range(20))
    heard("move", f"touchpad {touch(1, 300, '1 325 1')}/{path}/{lift}", "a finger on a touchpad")
    heard("down", f"touchpad {touch(2, 300, '1 325 1')}/40/{lift}", "a tap on a touchpad")
    heard("down 320", f"screen {touch(3, 1000, '')}/40/{lift}", "a finger on the screen")
    machine.press("f1")
    machine.hear("ended", since)
    for device in ["mouse", "touchpad", "screen"]:
        machine.tell(f"unplug {device}")


def sessions(machine, wanted):
    """Shares the display with another terminal, as the login manager wants it."""
    machine.tell("services >/dev/null 2>&1 </dev/null")
    time.sleep(1.5)
    monitor = "echo {} >/sys/class/drm/card0-Virtual-1/status; udevadm trigger -c change /sys/class/drm/card0"

    def types(terminal, word):
        machine.type(f"echo {word} >/tmp/{terminal}\n")
        time.sleep(2 * QUICK)
        return machine.tell(f"cat /tmp/{terminal}").strip() == word

    def launch(arguments):
        since = len(machine.said)
        machine.type(f"kiosk {arguments}\n")
        check(machine.hear("ready", since), f"the app starts in a session with {arguments}")
        time.sleep(3 * QUICK)
        return since

    check(types("one", "hello"), "somebody is logged in")
    since = launch("--number 0")
    check(machine.shows(wanted[0]), "the login manager gives the display")
    machine.press("right")
    check(machine.shows(wanted[1]), "and the keyboard")
    machine.press("ctrl", "alt", "f2")
    time.sleep(3 * QUICK)
    check(types("two", "away"), "the other terminal takes keys")
    other = machine.picture()
    check(other not in wanted.values(), "and shows")
    machine.press("ctrl", "alt", "f1")
    check(machine.shows(wanted[1]), "the app comes back")
    machine.press("right")
    check(machine.shows(wanted[2]), "with its keys, and heard none of the others")
    machine.tell(monitor.format("off"))
    check(machine.hear("monitors 0", since), "a monitor goes")
    machine.tell(monitor.format("on"))
    check(machine.hear("monitors 1", since) and machine.shows(wanted[2]), "and comes back")
    machine.press("f1")
    check(machine.hear("ended 0", since) and types("one", "ended"), "the terminal is back")
    since = len(machine.said)
    machine.type("later & kiosk\n")
    machine.hear("ready", since)
    check(machine.hear("ended 3", since), "a second app in the session is refused")
    check(machine.shows(wanted[0]), "and the first one goes on")
    since = len(machine.said)
    machine.tell("setsid setpriv --reuid=1000 --regid=1000 --clear-groups kiosk </dev/null &")
    check(machine.hear("error", since), "a program without a session is refused")
    machine.press("f1")
    machine.hear("ended 0", since)
    since = len(machine.said)
    machine.type("DISPLAY= WAYLAND_DISPLAY=w kiosk\n")
    check(machine.hear("ended 3", since), "inside of a desktop it is refused")
    for way in ["TERM", "KILL", "ABRT"]:
        since = launch("--number 2")
        machine.press("ctrl", "alt", "f2")
        time.sleep(3 * QUICK)
        machine.tell(f"kill -{way} $(cat /run/app)")
        ended = machine.hear("ended", since)
        check(ended and types("two", way), f"an end by {way} leaves the other terminal alone")
        machine.press("ctrl", "alt", "f1")
        time.sleep(3 * QUICK)
        check(types("one", way), f"and its own is back after {way}")


def main():
    arguments = argparse.ArgumentParser(description=__doc__)
    arguments.add_argument("kernel", help="the image of a kernel, such as /boot/vmlinuz-7.2.13_1")
    arguments.add_argument("release", help="its name in /lib/modules, such as 7.2.13_1")
    arguments = arguments.parse_args()
    begin = time.monotonic()
    logs_in = all(pathlib.Path(path).exists() for path in LOGIN + SETTINGS)
    with tempfile.TemporaryDirectory() as folder:
        folder = pathlib.Path(folder)
        build_root(folder, arguments.release, logs_in)
        print(f"built in {time.monotonic() - begin:.0f} s", flush=True)
        for card, module in [("bochs-display", "bochs"), ("virtio-gpu-pci", "virtio-gpu")]:
            machine = Machine(folder, arguments.kernel, card)
            machine.tell(f"for m in virtio_pci evdev uinput {module}; do modprobe $m; done; sleep 0.5")
            machine.tell(
                "echo 0 >/sys/class/graphics/fbcon/cursor_blink; echo >/run/app; chmod 666 /dev/ttyS1 /run/app"
            )
            machine.tell("plug keyboard")
            for before, way in [("", "atomic"), ("LEGACY=/Xinit", "legacy")]:
                wanted = pictures(machine, f"{module}, {way}", before)
                ends(machine, f"{module}, {way}", before)
            if module == "virtio-gpu":
                inputs(machine)
                if logs_in:
                    sessions(machine, wanted)
                else:
                    print("skip  the sessions, because the login manager is not installed here")
            machine.stop()
    print(f"{len(failures)} failures in {time.monotonic() - begin:.0f} s")
    sys.exit(bool(failures))


if __name__ == "__main__":
    main()
