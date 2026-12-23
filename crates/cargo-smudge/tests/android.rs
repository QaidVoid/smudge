//! Integration tests for `cargo smudge android build` and `run`.
//!
//! Cargo builds a small app for real. The SDK, the NDK and the JDK are
//! folders of scripts that write down how they were called and make the
//! files the next step reads, so the tests need none of the three.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// What every script starts with: it writes its name and its arguments
/// down, one on each line, and fails when the test asks it to.
const CALLED: &str = r#"#!/bin/sh
name=${0##*/}
case "$*" in *tools.r8*) name=r8;; *apksigner.jar*) name=apksigner;; esac
{ echo "== $name"; printf '%s\n' "$@"; } >> "$FAKE_LOG"
if [ "$name" = "$FAKE_FAILURE" ]; then echo "broken on purpose" >&2; exit 1; fi
for last; do :; done
after() { want=$1; shift; while [ "$1" != "$want" ]; do shift; done; out=$2; }
"#;

/// What each script does, by its path below the scratch directory. Each
/// passes on the contents of what it reads, so the APK shows what it was
/// made of.
const TOOLS: [(&str, &str); 15] = [
    ("sdk/build-tools/36.1.0/aapt2", AAPT2),
    ("sdk/build-tools/36.1.0/zipalign", ZIPALIGN),
    ("NDK/aarch64-linux-android29-clang", CLANG),
    ("NDK/aarch64-linux-android29-clang++", "exit 1"),
    ("NDK/x86_64-linux-android29-clang", CLANG),
    ("NDK/x86_64-linux-android29-clang++", "exit 1"),
    ("NDK/llvm-ar", "exit 1"),
    ("NDK/llvm-strip", STRIP),
    (
        "NDK/llvm-readelf",
        "printf 'NeededLibraries [\\n  libc.so\\n%s]\\n' \"${FAKE_NEEDED:+  $FAKE_NEEDED
}\"",
    ),
    ("jdk/bin/javac", JAVAC),
    ("jdk/bin/jar", JAR),
    ("jdk/bin/keytool", KEYTOOL),
    ("jdk/bin/java", JAVA),
    ("sdk/build-tools/9.0.0/aapt2", "exit 1"),
    ("sdk/platform-tools/adb", ADB),
];

/// Joins the object files, which hold the names of the app's functions.
const CLANG: &str = r#"after -o "$@"; : > "$out.new"
for each; do case "$each" in *.o) cat "$each" >> "$out.new";; esac; done
mv "$out.new" "$out""#;

/// Copies the library, late enough for another build to replace it.
const STRIP: &str = "after -o \"$@\"; sleep 0.3; cat \"$last\" > \"$out\"";

/// Compiles resources, or writes the first APK and the rules `aapt2`
/// derives from the manifest.
const AAPT2: &str = r#"if [ "$1" = compile ]; then
    after --dir "$@"; dir=$out; after -o "$@"
    find "$dir" -type f -exec cat {} + > "$out"; exit
fi
after --manifest "$@"; manifest=$out
after -o "$@"; { echo base; cat "$manifest"; } > "$out"
for each; do case "$each" in *.zip) cat "$each" >> "$out";; esac; done
after --proguard "$@"; echo "-keep class A" > "$out""#;

/// Plays a phone and an emulator, whose log holds the lines of two apps.
const ADB: &str = r#"case "$*" in
    "devices -l") printf 'List of devices attached\n%s\n' "$FAKE_DEVICES";;
    *getprop*) echo x86_64,arm64-v8a;;
    *install*) if [ "$FAKE_FAILURE" = "other key" ]; then
        echo "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: signatures do not match]" >&2; exit 1
    fi
        if [ -n "$FAKE_SLOW" ]; then
            touch "$FAKE_LOG.installing"
            for _ in 1 2 3 4 5 6 7 8; do grep -q SECOND "$last" && break; sleep 0.5; done
            cat "$last" > "$FAKE_LOG.installed"
        fi; echo Success;;
    *get-current-user*) echo 10;;
    *"list packages --user 10 "*) echo "package:dev.smudge.hello.beta uid:1010300"
        echo "package:dev.smudge.hello uid:1010234";;
    *"list packages"*) echo "package:dev.smudge.hello uid:10234,1010234";;
    *"am start --user 10 "*) echo "Starting: Intent { cmp=com.example.Error/dev.smudge.SmudgeActivity }";;
    *"am start"*) echo "Error: no user was named";;
    *date*) echo 1700000000;;
    *logcat*) echo "12-22 19:00:00.123 10300  41  43 I smudge  : of another app"
        echo "12-22 19:00:00.124 10234  45  46 I smudge  : of another person"
        echo "12-22 19:00:00.124       1010234    47 I smudge  : of a process"
        echo "12-22 19:00:00.125 1010234  42  44 I smudge  : of this app"
        if [ -n "$FAKE_IDLE" ]; then echo $$ > "$FAKE_LOG.pid"; exec sleep 30; fi;;
esac"#;

/// Lists the classes of Android, or adds the contents of each stored file.
const JAR: &str = r#"if [ "$1" = --list ]; then echo android/app/Service.class; exit; fi
after --file "$@"; apk=$out
while [ $# -gt 0 ]; do
    if [ "$1" = -C ]; then cat "$2/$3" >> "$apk"; shift 2; fi
    shift
done"#;

/// Compiles each source in the argument file to a class of its own.
const JAVAC: &str = r#"after -d "$@"; classes=$out
sed 's/^"//; s/"$//; s/\\\(.\)/\1/g' "${last#@}" | while IFS= read -r source; do
    package=$(sed -n 's/^ *package \([A-Za-z.]*\);.*/\1/p' "$source" | head -n 1 | tr . /)
    mkdir -p "$classes/$package"
    cat "$source" > "$classes/$package/$(basename "$source" .java).class"
done"#;

/// Copies the APK.
const ZIPALIGN: &str = r#"for last; do from=$to; to=$last; done; cat "$from" > "$to""#;

/// Makes a key in two parts, or reads one.
const KEYTOOL: &str = r#"after -keystore "$@"
if [ "$1" = -list ]; then [ -s "$out" ]; exit; fi
echo half >> "$out"; sleep 0.5; echo key >> "$out""#;

/// Plays R8 and `apksigner`, which both run on `java`. The signer stops
/// half way when the test asks it to or the key is empty. It puts what it
/// reads between the library and the directory of the archive that
/// [`Scratch::library`] made, which ends with the place of that directory.
const JAVA: &str = r#"if [ "$name" = r8 ]; then
    after --output "$@"; echo dex > "$out/classes.dex"
    for each; do case "$each" in
        *.pro) cat "$each" >> "$out/classes.dex";;
        @*) while IFS= read -r class; do cat "$class" >> "$out/classes.dex"; done < "${each#@}";;
    esac; done
elif [ "$3" = verify ]; then
    if [ "$FAKE_FAILURE" = signature ]; then echo "broken on purpose" >&2; exit 1; fi
else
    after --ks "$@"; key=$out
    after --out "$@"; echo half > "$out"
    if [ "$FAKE_FAILURE" = signing ] || ! [ -s "$key" ]; then
        echo "broken on purpose" >&2; exit 1
    fi
    { cat "$FAKE_LOG.library" "$last"; echo signed; } > "$out"
    at=$(wc -c < "$out")
    cat "$FAKE_LOG.directory" >> "$out"
    printf "$(printf '\\%03o\\%03o\\%03o\\0\\0\\0' \
        $((at & 255)) $((at >> 8 & 255)) $((at >> 16 & 255)))" >> "$out"
fi"#;

/// A phone in the list of devices.
const PHONE: &str = "PHONE1 device usb:1-2 model:Pixel_8";

/// A copy of the fixture beside fake tools, in a directory whose name a
/// shell would take apart. It is removed again when the test passes.
struct Scratch(PathBuf);

impl Scratch {
    /// Makes the directory.
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!(
            "cargo-smudge android's \"{name}\" $HOME {}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/android");
        copy(&fixture, &dir.join("app"));
        let host = if cfg!(target_os = "macos") {
            "darwin-x86_64"
        } else {
            "linux-x86_64"
        };
        let ndk = format!("ndk/toolchains/llvm/prebuilt/{host}/bin");
        for (path, script) in TOOLS {
            let path = dir.join(path.replace("NDK", &ndk));
            write(&path, &format!("{CALLED}{script}\n"));
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .expect("a script could not be made executable");
        }
        for archive in [
            "sdk/platforms/android-36/android.jar",
            "sdk/build-tools/36.1.0/lib/d8.jar",
            "sdk/build-tools/36.1.0/lib/apksigner.jar",
        ] {
            write(&dir.join(archive), "");
        }
        write(
            &dir.join("ndk/meta/system_libs.json"),
            r#"{ "libc.so": "21", "libicu.so": "31" }"#,
        );
        let scratch = Scratch(dir);
        scratch.library(0x4000);
        scratch
    }

    /// Makes the start and the end of each APK that is signed from now on.
    /// They hold a library whose one load segment has this alignment.
    fn library(&self, alignment: u64) {
        let name = b"lib/arm64-v8a/libhello_android.so";
        let numbers = |numbers: &[u64]| -> Vec<u8> {
            numbers
                .iter()
                .flat_map(|number| number.to_le_bytes())
                .collect()
        };
        let library = [
            &b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0\x03\0\xb7\0\x01\0\0\0"[..],
            &numbers(&[0, 64, 0]),
            b"\0\0\0\0\x40\0\x38\0\x01\0\0\0\0\0\0\0\x01\0\0\0\x05\0\0\0",
            &numbers(&[0, 0, 0, 120, 120, alignment]),
        ]
        .concat();
        let length = (name.len() as u16).to_le_bytes();
        let gap = 0x4000 - 30 - name.len();
        let mut start = [&b"PK\x03\x04"[..], &[0; 22], &length].concat();
        start.extend((gap as u16).to_le_bytes());
        start.extend(name);
        start.resize(0x4000, 0);
        start.extend(&library);
        let size = (library.len() as u32).to_le_bytes();
        let entry = [
            &b"PK\x01\x02"[..],
            &[0; 16],
            &size,
            &size,
            &length,
            &[0; 16],
            name,
        ]
        .concat();
        let size = (entry.len() as u32).to_le_bytes();
        let end = [&b"PK\x05\x06\0\0\0\0\x01\0\x01\0"[..], &size].concat();
        for (part, bytes) in [("library", start), ("directory", [entry, end].concat())] {
            std::fs::write(self.0.join(format!("log.{part}")), bytes)
                .expect("a file could not be written");
        }
    }

    /// The command `android build` in the app's directory, with the fake
    /// tools and `failure` as the one that fails.
    fn command(&self, args: &[&str], failure: &str) -> Command {
        self.android("build", args, failure)
    }

    /// The command `android` with `task`, as [`Scratch::command`] runs it.
    fn android(&self, task: &str, args: &[&str], failure: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-smudge"));
        command
            .current_dir(self.0.join("app/app"))
            .args(["smudge", "android", task])
            .args(args)
            .env("CARGO_NET_OFFLINE", "true")
            .env("CARGO_TARGET_DIR", self.0.join("target"))
            .env("ANDROID_HOME", self.0.join("sdk"))
            .env("ANDROID_NDK_HOME", self.0.join("ndk"))
            .env("JAVA_HOME", self.0.join("jdk"))
            .env("HOME", &self.0)
            .env("CARGO_HOME", cargo_home())
            .env("RUSTUP_HOME", rustup_home())
            .env("XDG_DATA_HOME", self.0.join("data"))
            .env("LC_ALL", "C")
            .env("FAKE_NEEDED", "")
            .env("FAKE_DEVICES", PHONE)
            .env("FAKE_SLOW", "")
            .env("FAKE_IDLE", "")
            .env("FAKE_LOG", self.0.join("log"))
            .env("FAKE_FAILURE", failure);
        command
    }

    /// Runs `android build` and answers its output and the calls of the
    /// tools, each with its arguments.
    fn build(&self, args: &[&str], failure: &str) -> (Output, Vec<Vec<String>>) {
        self.logged(&mut self.command(args, failure))
    }

    /// Runs `command` and answers the same as [`Scratch::build`].
    fn logged(&self, command: &mut Command) -> (Output, Vec<Vec<String>>) {
        let _ = std::fs::remove_file(self.0.join("log"));
        let output = command.output().expect("cargo smudge could not start");
        let log = std::fs::read_to_string(self.0.join("log")).unwrap_or_default();
        let calls = log
            .split("== ")
            .skip(1)
            .map(|call| call.lines().map(String::from).collect())
            .collect();
        (output, calls)
    }

    /// The debug APK.
    fn apk(&self) -> PathBuf {
        self.0.join("target/android/debug/hello-android.apk")
    }

    /// Whether the debug APK of `package` holds `text`.
    fn holds(&self, package: &str, text: &str) -> bool {
        let apk = self.0.join(format!("target/android/debug/{package}.apk"));
        let apk = std::fs::read(&apk).expect("an APK");
        apk.windows(text.len()).any(|part| part == text.as_bytes())
    }

    /// The debug key.
    fn key(&self) -> PathBuf {
        let data = if cfg!(target_os = "macos") {
            "Library/Application Support"
        } else {
            "data"
        };
        self.0.join(data).join("cargo-smudge/debug.keystore")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// The directory cargo keeps its own files in, which the changed home
/// directory would move.
fn cargo_home() -> PathBuf {
    std::env::var_os("CARGO_HOME").map_or_else(|| home().join(".cargo"), PathBuf::from)
}

/// The directory of the installed toolchains, for the same reason.
fn rustup_home() -> PathBuf {
    std::env::var_os("RUSTUP_HOME").map_or_else(|| home().join(".rustup"), PathBuf::from)
}

/// The user's home directory.
fn home() -> PathBuf {
    std::env::home_dir().expect("a home directory")
}

/// Copies the directory `from` to `to`.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a directory could not be made");
    for entry in std::fs::read_dir(from).expect("the fixture could not be read") {
        let path = entry.expect("an entry").path();
        let to = to.join(path.file_name().expect("a name"));
        if path.is_dir() {
            copy(&path, &to);
        } else {
            std::fs::copy(&path, &to).expect("a file could not be copied");
        }
    }
}

/// Writes `text` to a file, and makes the directories above it.
fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
    std::fs::write(path, text).expect("a file could not be written");
}

/// The names of the tools that were called, in order. The compiler asks
/// the linker about itself first, so a repeated call counts once.
fn names(calls: &[Vec<String>]) -> Vec<&str> {
    let mut names: Vec<&str> = calls.iter().map(|call| call[0].as_str()).collect();
    names.dedup();
    names
}

/// Panics with the command's output unless it succeeded.
fn assert_ok(output: &Output) {
    assert!(
        output.status.success(),
        "the build failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn runs_every_step_in_order_and_reuses_the_dex_file() {
    let scratch = Scratch::new("order");
    let (output, calls) = scratch.build(&[], "");
    assert_ok(&output);
    assert_eq!(
        names(&calls),
        [
            "aarch64-linux-android29-clang",
            "llvm-strip",
            "llvm-readelf",
            "aapt2",
            "javac",
            "r8",
            "jar",
            "zipalign",
            "keytool",
            "apksigner",
        ]
    );
    for (tool, arg) in [
        (
            "aarch64-linux-android29-clang",
            "-Wl,-z,max-page-size=16384",
        ),
        (
            "aarch64-linux-android29-clang",
            "-Wl,--pack-dyn-relocs=relr,--use-android-relr-tags",
        ),
        ("javac", "17"),
        ("r8", "29"),
        ("jar", "--no-compress"),
        ("jar", "classes.dex"),
        ("jar", "lib/arm64-v8a/libhello_android.so"),
    ] {
        assert!(
            calls
                .iter()
                .any(|call| call[0] == tool && call.iter().any(|each| each == arg)),
            "{tool} was not given {arg}: {calls:?}"
        );
    }
    let zipalign = calls.iter().find(|call| call[0] == "zipalign");
    assert_eq!(
        zipalign.expect("a call of zipalign")[1..5],
        ["-P", "16", "-f", "4"]
    );
    for part in [
        "base",
        "dex",
        "Java_dev_smudge_Native_answer",
        "signed",
        "parent=\"@android:style/Theme.Material.Light.NoActionBar\"",
        "parent=\"@android:style/Theme.Material.NoActionBar\"",
    ] {
        assert!(scratch.holds("hello-android", part), "{part} is missing");
    }

    let (output, calls) = scratch.build(&[], "");
    assert_ok(&output);
    let unchanged = [
        "llvm-strip",
        "llvm-readelf",
        "aapt2",
        "jar",
        "zipalign",
        "apksigner",
    ];
    assert_eq!(names(&calls), unchanged);

    let java = scratch
        .0
        .join("app/smudge-android/java/dev/smudge/Native.java");
    write(&java, "package dev.smudge; final class Native {}");
    let (output, calls) = scratch.build(&[], "");
    assert_ok(&output);
    let calls = names(&calls);
    assert!(
        calls.contains(&"javac") && calls.contains(&"r8"),
        "a changed source was not compiled: {calls:?}"
    );
}

#[test]
fn a_failed_step_shows_its_message_and_leaves_no_apk() {
    let scratch = Scratch::new("failure");
    for tool in [
        "llvm-strip",
        "llvm-readelf",
        "aapt2",
        "javac",
        "r8",
        "jar",
        "zipalign",
        "keytool",
        "signing",
    ] {
        let (output, _) = scratch.build(&[], tool);
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{tool} failed unseen");
        assert!(errors.contains("broken on purpose"), "{tool}:\n{errors}");
        assert!(!scratch.apk().exists(), "{tool} left an APK");
    }
    assert_ok(&scratch.build(&[], "").0);
    assert!(!scratch.build(&[], "signing").0.status.success());
    assert!(scratch.holds("hello-android", "signed"));
}

#[test]
fn a_library_for_small_pages_gives_no_apk() {
    let scratch = Scratch::new("pages");
    scratch.library(0x1000);
    let (output, _) = scratch.build(&[], "");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "the library was not checked");
    for part in [
        "signed.apk",
        "lib/arm64-v8a/libhello_android.so",
        "load segment 0",
        "max-page-size=16384",
    ] {
        assert!(errors.contains(part), "{part} is missing:\n{errors}");
    }
    assert!(!scratch.apk().exists(), "it left an APK");
    scratch.library(0x4000);
    assert_ok(&scratch.build(&[], "").0);
}

#[test]
fn a_release_with_a_broken_signature_gives_no_apk() {
    let scratch = Scratch::new("signature");
    let (output, _) = scratch.build(&["--release"], "signature");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "the signature was not checked");
    assert!(errors.contains("the signature of the APK"), "{errors}");
    let apk = scratch.0.join("target/android/release/hello-android.apk");
    assert!(!apk.exists(), "it left an APK");
    assert_ok(&scratch.build(&["--release"], "").0);
    assert!(apk.exists());
}

#[test]
fn builds_at_the_same_time_share_one_private_key() {
    let scratch = Scratch::new("key");
    let builds: Vec<_> = [&[][..], &["--release"], &[], &["--release"]]
        .into_iter()
        .map(|args| scratch.command(args, "").spawn().expect("a build"))
        .collect();
    for mut build in builds {
        assert!(build.wait().expect("an exit").success(), "a build failed");
    }
    assert_eq!(
        std::fs::read_to_string(scratch.key()).expect("the key"),
        "half\nkey\n"
    );
    for (path, mode) in [
        (scratch.key(), 0o600),
        (scratch.key().with_file_name(""), 0o700),
    ] {
        let found = std::fs::metadata(&path).expect("the key").permissions();
        assert_eq!(found.mode() & 0o777, mode, "{}", path.display());
    }
}

#[test]
fn names_every_missing_tool_and_how_to_install_it() {
    let scratch = Scratch::new("missing");
    for gone in [
        "ndk",
        "sdk/platforms",
        "sdk/build-tools/36.1.0",
        "jdk/bin/jar",
    ] {
        let path = scratch.0.join(gone);
        if path.is_dir() {
            std::fs::remove_dir_all(path).expect("a tool could not be removed");
        } else {
            std::fs::remove_file(path).expect("a tool could not be removed");
        }
    }
    let (output, calls) = scratch.build(&[], "");
    assert!(!output.status.success());
    assert!(calls.is_empty(), "a tool ran: {calls:?}");
    let errors = String::from_utf8_lossy(&output.stderr);
    for part in [
        "sdkmanager \"platforms;android-36\"",
        "sdkmanager \"build-tools;36.1.0\"",
        "sdkmanager \"ndk;28.2.13676358\"",
        "ANDROID_NDK_HOME",
        "jar of a JDK",
        "JAVA_HOME",
    ] {
        assert!(errors.contains(part), "{part} is not in\n{errors}");
    }
}

#[test]
fn a_key_left_unfinished_by_a_stopped_build_is_not_used() {
    let scratch = Scratch::new("stopped");
    let mut stopped = scratch.command(&[], "").spawn().expect("a build");
    let log = scratch.0.join("log");
    while !std::fs::read_to_string(&log).is_ok_and(|log| log.contains("== keytool")) {
        assert!(
            stopped.try_wait().expect("a state").is_none(),
            "no key was made"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    stopped.kill().expect("the build could not be stopped");
    stopped.wait().expect("an exit");
    assert_ok(&scratch.build(&[], "").0);
    assert_eq!(
        std::fs::read_to_string(scratch.key()).expect("the key"),
        "half\nkey\n"
    );
}

#[test]
fn names_a_damaged_key_and_what_a_new_one_means() {
    let scratch = Scratch::new("damaged");
    write(&scratch.key(), "");
    let (output, _) = scratch.build(&[], "");
    assert!(!output.status.success());
    let errors = String::from_utf8_lossy(&output.stderr);
    for part in [&*scratch.key().display().to_string(), "was removed"] {
        assert!(errors.contains(part), "{part} is not in\n{errors}");
    }
    write(&scratch.key(), "whole");
    let (output, _) = scratch.build(&[], "signing");
    assert!(!String::from_utf8_lossy(&output.stderr).contains("damaged"));
}

#[test]
fn compiles_java_again_when_a_tool_or_a_dex_file_changed() {
    let scratch = Scratch::new("stamp");
    assert_ok(&scratch.build(&[], "").0);
    let again = |what: &str| {
        let (output, calls) = scratch.build(&[], "");
        assert_ok(&output);
        assert!(names(&calls).contains(&"r8"), "{what} went unseen");
        assert!(scratch.holds("hello-android", "dex"), "{what} lost the dex");
    };
    write(&scratch.0.join("sdk/build-tools/36.1.0/lib/d8.jar"), "new");
    again("a new R8");
    write(
        &scratch.0.join("sdk/platforms/android-36/source.properties"),
        "Pkg.Revision=3",
    );
    again("a new platform");
    let build = std::fs::read_dir(scratch.0.join("target/android/build"))
        .expect("a build directory")
        .next()
        .expect("the app's own")
        .expect("an entry");
    let dex = build.path().join("debug/dex/classes.dex");
    std::fs::remove_file(dex).expect("the dex file could not be removed");
    again("a lost dex file");
}

#[test]
fn refuses_a_library_that_needs_one_android_lacks() {
    let scratch = Scratch::new("needed");
    for name in [
        "libc++_shared.so",
        "libc++.so",
        "vendor_runtime",
        "libicu.so",
    ] {
        let output = scratch
            .command(&[], "")
            .env("FAKE_NEEDED", name)
            .output()
            .expect("cargo smudge could not start");
        assert!(!output.status.success(), "{name} was accepted");
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(errors.contains(&format!("needs {name},")), "{errors}");
    }
}

/// Adds two packages to the fixture whose libraries have the same name,
/// and which need `smudge-android` through the feature `phone` of the first.
fn add_twins(scratch: &Scratch) {
    let workspace = scratch.0.join("app");
    write(
        &workspace.join("Cargo.toml"),
        "[workspace]\nmembers = [\"alpha\", \"beta\", \"smudge-android\"]\nresolver = \"3\"\n",
    );
    for (name, dependency) in [("alpha", "optional = true"), ("beta", "optional = false")] {
        write(
            &workspace.join(name).join("Cargo.toml"),
            &format!(
                "[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\
                 [lib]\nname = \"mobile\"\n\
                 [features]\ndefault = [\"phone\"]\nphone = [{}]\n\
                 [dependencies]\n\
                 smudge-android = {{ path = \"../smudge-android\", {dependency} }}\n\
                 [package.metadata.smudge.android]\nid = \"com.example.{name}\"\n",
                if name == "alpha" {
                    "\"dep:smudge-android\""
                } else {
                    ""
                },
            ),
        );
        write(
            &workspace.join(name).join("src/lib.rs"),
            &format!("#[unsafe(no_mangle)]\npub extern \"C\" fn app_{name}() {{}}\n"),
        );
    }
}

#[test]
fn packages_with_one_library_name_keep_their_own_library() {
    let scratch = Scratch::new("twins");
    add_twins(&scratch);
    let twins = ["alpha", "beta"];
    for _ in 0..2 {
        let builds = twins.map(|name| {
            let mut build = scratch.command(&["-p", name], "");
            build
                .current_dir(scratch.0.join("app"))
                .env("CARGO_BUILD_BUILD_DIR", scratch.0.join("shared"));
            build.spawn().expect("a build")
        });
        for mut build in builds {
            assert!(build.wait().expect("an exit").success(), "a build failed");
        }
        for name in twins {
            assert!(
                scratch.holds(name, &format!("app_{name}")),
                "{name} holds the other library"
            );
        }
    }
    assert!(
        !scratch.0.join("shared").exists(),
        "the packages share a build directory"
    );
}

#[test]
fn refuses_an_app_built_without_its_android_side() {
    let scratch = Scratch::new("feature");
    add_twins(&scratch);
    let alpha = scratch.0.join("app/alpha/Cargo.toml");
    let text = std::fs::read_to_string(&alpha).expect("a manifest");
    write(
        &alpha,
        &text.replace("default = [\"phone\"]", "default = []"),
    );
    let beta = scratch.0.join("app/beta/Cargo.toml");
    let text = std::fs::read_to_string(&beta).expect("a manifest");
    write(
        &beta,
        &text.replace(
            "[dependencies]\n",
            "[dependencies]\nalpha = { path = \"../alpha\", features = [\"phone\"] }\n",
        ),
    );
    let output = scratch
        .command(&["-p", "alpha"], "")
        .current_dir(scratch.0.join("app"))
        .output()
        .expect("cargo smudge could not start");
    assert!(!output.status.success(), "the app was accepted");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(errors.contains("without smudge-android"), "{errors}");
}

#[test]
fn refuses_smudge_android_as_a_build_dependency() {
    let scratch = Scratch::new("build");
    let app = scratch.0.join("app/app");
    let manifest = app.join("Cargo.toml");
    let text = std::fs::read_to_string(&manifest).expect("a manifest");
    write(
        &manifest,
        &text.replace("[dependencies]", "[build-dependencies]"),
    );
    write(
        &app.join("build.rs"),
        "fn main() { println!(\"{}\", smudge_android::ANSWER); }",
    );
    write(&app.join("src/lib.rs"), "pub fn main() {}");
    let (output, _) = scratch.build(&[], "");
    assert!(!output.status.success(), "the app was accepted");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(errors.contains("without smudge-android"), "{errors}");
}

#[test]
fn takes_the_newest_ndk_that_is_complete_and_relative_folders() {
    let scratch = Scratch::new("ndk");
    let sdk = scratch.0.join("app/app/@sdk");
    std::fs::rename(scratch.0.join("sdk"), &sdk).expect("the SDK could not be moved");
    std::fs::create_dir_all(sdk.join("ndk/99.0.0/toolchains")).expect("a directory");
    std::fs::rename(scratch.0.join("ndk"), sdk.join("ndk/28.0.0"))
        .expect("the NDK could not be moved");
    let output = scratch
        .command(&[], "")
        .env("ANDROID_HOME", "@sdk")
        .env_remove("ANDROID_NDK_HOME")
        .output()
        .expect("cargo smudge could not start");
    assert_ok(&output);
    let log = std::fs::read_to_string(scratch.0.join("log")).expect("a log");
    assert!(
        !log.lines().any(|line| line.starts_with("@sdk")),
        "a tool would read an argument file: {log}"
    );
}

#[test]
fn refuses_an_sdk_path_java_takes_apart() {
    let scratch = Scratch::new("separator");
    let sdk = scratch.0.join("a:b");
    std::fs::rename(scratch.0.join("sdk"), &sdk).expect("the SDK could not be moved");
    let output = scratch
        .command(&[], "")
        .env("ANDROID_HOME", &sdk)
        .output()
        .expect("cargo smudge could not start");
    assert!(!output.status.success(), "the path was accepted");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(errors.contains("separator"), "{errors}");
}

/// Adds a crate to the fixture's app that brings a Java class, a resource, a
/// service, a rule for the shrinker and a permission.
fn add_camera(scratch: &Scratch) {
    let camera = scratch.0.join("app/camera");
    for (file, text) in [
        (
            "Cargo.toml",
            "[package]\nname = \"camera\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\
             [package.metadata.smudge.android]\npermissions = [\"android.permission.CAMERA\"]\n\
             java = \"java\"\nresources = \"res\"\nmanifest = \"entries.xml\"\n\
             rules = \"rules.pro\"\n",
        ),
        ("src/lib.rs", ""),
        ("java/cam/Scan.java", "package cam; class Scan {}\n"),
        ("java/cam/Watch.java", "package cam; class Watch {}\n"),
        (
            "res/values/strings.xml",
            "<resources><!-- a word --></resources>\n",
        ),
        ("rules.pro", "-keep class cam.Scan\n"),
        (
            "entries.xml",
            "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\
             <application><service android:name=\"cam.Watch\"/></application></manifest>",
        ),
    ] {
        write(&camera.join(file), text);
    }
    let workspace = scratch.0.join("app/Cargo.toml");
    let text = std::fs::read_to_string(&workspace).expect("a manifest");
    write(
        &workspace,
        &text.replace("[\"app\"", "[\"app\", \"camera\""),
    );
    let app = scratch.0.join("app/app/Cargo.toml");
    let text = std::fs::read_to_string(&app).expect("a manifest");
    let with = "[dependencies]\ncamera = { path = \"../camera\" }\n";
    write(&app, &text.replace("[dependencies]\n", with));
}

#[test]
fn a_crate_brings_its_parts_and_takes_them_with_it() {
    let scratch = Scratch::new("parts");
    let app = scratch.0.join("app/app/Cargo.toml");
    let without = std::fs::read_to_string(&app).expect("a manifest");
    add_camera(&scratch);
    let parts = [
        "class Scan",
        "a word",
        "cam.Watch",
        "-keep class cam.Scan",
        "android.permission.CAMERA",
    ];
    let (output, _) = scratch.build(&[], "");
    assert_ok(&output);
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        said.contains("android.permission.CAMERA, needed by camera 1.0.0"),
        "the permission was added unseen:\n{said}"
    );
    for part in parts {
        assert!(scratch.holds("hello-android", part), "{part} is missing");
    }

    let (output, calls) = scratch.build(&[], "");
    assert_ok(&output);
    let calls = names(&calls);
    assert!(
        !calls.contains(&"javac") && !calls.contains(&"r8"),
        "nothing changed, and Java was compiled again: {calls:?}"
    );
    write(
        &scratch.0.join("app/camera/rules.pro"),
        "-keep class cam.**\n",
    );
    let (output, _) = scratch.build(&[], "");
    assert_ok(&output);
    assert!(scratch.holds("hello-android", "-keep class cam.**"));

    write(&app, &without);
    let (output, _) = scratch.build(&[], "");
    assert_ok(&output);
    for part in parts {
        assert!(!scratch.holds("hello-android", part), "{part} stayed");
    }
}

#[test]
fn names_a_part_that_is_not_there() {
    let scratch = Scratch::new("lost");
    add_camera(&scratch);
    std::fs::remove_file(scratch.0.join("app/camera/rules.pro")).expect("the rules");
    let (output, _) = scratch.build(&[], "");
    assert!(!output.status.success(), "the lost file went unseen");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(
        errors.contains("camera names") && errors.contains("rules.pro"),
        "{errors}"
    );
}

#[test]
fn run_installs_on_the_only_device_and_prints_only_the_apps_lines() {
    let scratch = Scratch::new("run");
    let (output, calls) = scratch.logged(&mut scratch.android("run", &[], ""));
    let said = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("Pixel 8"), "{said}\n{errors}");
    assert!(said.contains(": of this app"), "{said}\n{errors}");
    for other in ["of another app", "of another person", "of a process"] {
        assert!(!said.contains(other), "{said}");
    }
    assert!(errors.contains("no log any more"), "{errors}");
    assert!(
        calls
            .iter()
            .any(|call| call[0] == "x86_64-linux-android29-clang"),
        "the app was not built for the device: {calls:?}"
    );
    let adb: Vec<_> = calls.iter().filter(|call| call[0] == "adb").collect();
    assert_eq!(adb[0][1..], ["devices", "-l"]);
    for call in &adb[1..] {
        assert_eq!(call[1..3], ["-s", "PHONE1"], "a call names no device");
    }
    for (word, arg) in [
        ("install", "-r"),
        ("start", "dev.smudge.hello/dev.smudge.SmudgeActivity"),
        ("logcat", "1700000000.000"),
    ] {
        assert!(
            adb.iter().any(|call| {
                call.iter().any(|each| each == word) && call.iter().any(|each| each == arg)
            }),
            "adb was not told to {word} with {arg}: {adb:?}"
        );
    }
}

#[test]
fn run_builds_nothing_before_the_device_is_clear() {
    let scratch = Scratch::new("several");
    let two = format!("{PHONE}\nemulator-5560 device model:sdk_gphone64");
    let (output, calls) = scratch.logged(scratch.android("run", &[], "").env("FAKE_DEVICES", &two));
    assert!(!output.status.success(), "a device was guessed");
    let errors = String::from_utf8_lossy(&output.stderr);
    for part in ["--device", "Pixel 8", "sdk gphone64"] {
        assert!(errors.contains(part), "{part} is not in\n{errors}");
    }
    assert_eq!(names(&calls), ["adb"]);
}

#[test]
fn run_never_removes_an_app_signed_with_another_key() {
    let scratch = Scratch::new("other");
    let (output, calls) = scratch.logged(&mut scratch.android("run", &[], "other key"));
    assert!(!output.status.success(), "the refusal went unseen");
    let errors = String::from_utf8_lossy(&output.stderr);
    for part in ["dev.smudge.hello", "another key", "deletes its data"] {
        assert!(errors.contains(part), "{part} is not in\n{errors}");
    }
    let count = |word: &str| {
        let named = calls
            .iter()
            .filter(|call| call.iter().any(|arg| arg == word));
        named.count()
    };
    assert_eq!((count("install"), count("uninstall")), (1, 0), "{calls:?}");
}

/// Puts `lines` into the app's table for Android.
fn configure(scratch: &Scratch, lines: &str) {
    let app = scratch.0.join("app/app/Cargo.toml");
    let text = std::fs::read_to_string(&app).expect("a manifest");
    let table = "[package.metadata.smudge.android]\n";
    write(&app, &text.replace(table, &format!("{table}{lines}\n")));
}

/// Panics unless `output` failed with every one of `parts` in its errors.
fn assert_refused(output: &Output, parts: &[&str]) {
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "it went unseen: {parts:?}");
    for part in parts {
        assert!(errors.contains(part), "{part} is not in\n{errors}");
    }
}

#[test]
fn the_apps_own_mistakes_show_before_the_library_is_built() {
    let scratch = Scratch::new("early");
    configure(&scratch, "manifest = \"entries.xml\"");
    write(
        &scratch.0.join("app/app/entries.xml"),
        "<manifest><uses-sdk/></manifest>",
    );
    let (output, calls) = scratch.build(&[], "");
    assert_refused(&output, &["entries.xml", "<uses-sdk>"]);
    assert!(calls.is_empty(), "a tool ran: {calls:?}");
}

#[test]
fn two_versions_of_a_crate_keep_their_own_resources() {
    let scratch = Scratch::new("versions");
    add_camera(&scratch);
    let newer = scratch.0.join("newer");
    copy(&scratch.0.join("app/camera"), &newer);
    for (file, from, to) in [
        ("newer/Cargo.toml", "1.0.0", "2.0.0"),
        ("newer/Cargo.toml", "java = \"java\"\n", ""),
        ("newer/res/values/strings.xml", "a word", "a newer word"),
        (
            "app/app/Cargo.toml",
            "[dependencies]\n",
            "[dependencies]\nnewer = { package = \"camera\", path = \"../../newer\" }\n",
        ),
    ] {
        let path = scratch.0.join(file);
        let text = std::fs::read_to_string(&path).expect("a file");
        write(&path, &text.replace(from, to));
    }
    let (output, _) = scratch.build(&[], "");
    assert_ok(&output);
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(said.contains("camera 1.0.0, camera 2.0.0"), "{said}");
    for word in ["a word", "a newer word"] {
        assert!(scratch.holds("hello-android", word), "{word} is missing");
    }
}

#[test]
fn a_part_of_one_architecture_reaches_an_apk_for_two() {
    let scratch = Scratch::new("union");
    add_camera(&scratch);
    let app = scratch.0.join("app/app/Cargo.toml");
    let text = std::fs::read_to_string(&app).expect("a manifest");
    let camera = "camera = { path = \"../camera\" }\n";
    let only = "[target.'cfg(target_arch = \"aarch64\")'.dependencies]\n";
    write(
        &app,
        &format!("{}\n{only}{camera}", text.replace(camera, "")),
    );
    let (output, _) = scratch.build(&["--target", "x86_64", "--target", "arm64-v8a"], "");
    assert_ok(&output);
    assert!(scratch.holds("hello-android", "cam.Watch"));
}

#[test]
fn rules_that_read_another_file_are_read_every_time() {
    let scratch = Scratch::new("include");
    add_camera(&scratch);
    write(
        &scratch.0.join("app/camera/rules.pro"),
        "-include more.pro\n",
    );
    assert_ok(&scratch.build(&[], "").0);
    let (output, calls) = scratch.build(&[], "");
    assert_ok(&output);
    assert!(
        names(&calls).contains(&"r8"),
        "an included file went unread"
    );
}

#[test]
fn refuses_a_component_without_its_class() {
    let scratch = Scratch::new("class");
    add_camera(&scratch);
    let entries = scratch.0.join("app/camera/entries.xml");
    let text = std::fs::read_to_string(&entries).expect("the entries");
    write(&entries, &text.replace("cam.Watch", "cam.Wach"));
    assert_refused(&scratch.build(&[], "").0, &["camera 1.0.0", "cam.Wach"]);
    write(&entries, &text.replace("cam.Watch", "android.app.Service"));
    assert_ok(&scratch.build(&[], "").0);
}

#[test]
fn the_backup_rules_of_the_app_are_packed() {
    let scratch = Scratch::new("backup");
    assert_ok(&scratch.build(&[], "").0);
    assert!(
        !scratch.holds("hello-android", "ackup"),
        "a rule was added unasked"
    );
    configure(&scratch, "backup = \"device-only\"");
    assert_ok(&scratch.build(&[], "").0);
    for part in ["<cloud-backup>", "requireFlags=\"deviceToDeviceTransfer\""] {
        assert!(scratch.holds("hello-android", part), "{part} is missing");
    }
}

#[test]
fn another_build_waits_until_the_apk_is_installed() {
    let scratch = Scratch::new("slow");
    let mut run = scratch
        .android("run", &[], "")
        .env("FAKE_SLOW", "1")
        .spawn()
        .expect("a run");
    let installing = scratch.0.join("log.installing");
    while !installing.exists() {
        assert!(
            run.try_wait().expect("a state").is_none(),
            "nothing was installed"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    configure(&scratch, "permissions = [\"a.SECOND\"]");
    assert_ok(&scratch.build(&[], "").0);
    run.wait().expect("an exit");
    assert!(scratch.holds("hello-android", "a.SECOND"));
    let installed = std::fs::read(scratch.0.join("log.installed")).expect("an APK");
    assert!(
        !installed.windows(8).any(|part| part == b"a.SECOND"),
        "the APK of another build was installed"
    );
}

#[test]
fn a_signal_to_the_command_alone_ends_the_log_too() {
    let scratch = Scratch::new("signal");
    let mut run = scratch
        .android("run", &[], "")
        .env("FAKE_IDLE", "1")
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("a run");
    let pid = scratch.0.join("log.pid");
    let pid = loop {
        match std::fs::read_to_string(&pid) {
            Ok(pid) if pid.ends_with('\n') => break pid,
            _ => assert!(
                run.try_wait().expect("a state").is_none(),
                "no log was read"
            ),
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    std::thread::sleep(std::time::Duration::from_millis(300));
    let kill = |signal: &str, pid: &str| {
        let mut kill = Command::new("kill");
        kill.args([signal, pid]).stderr(std::process::Stdio::null());
        kill.status().expect("kill could not start").success()
    };
    assert!(kill("-TERM", &run.id().to_string()));
    run.wait().expect("an exit");
    for _ in 0..50 {
        if !kill("-0", pid.trim()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    kill("-KILL", pid.trim());
    panic!("adb still reads the log");
}
