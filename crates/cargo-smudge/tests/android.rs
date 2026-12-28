//! Integration tests for `cargo smudge android build`, `run` and `release`.
//!
//! Cargo builds a small app for real. The SDK, the NDK and the JDK are
//! folders of scripts that write down how they were called and make the
//! files the next step reads, so the tests need none of the three.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// What every script starts with: it writes its name and its arguments
/// down, one on each line, and whether it hears of the release key. It fails
/// when the test asks it to. A key has its passwords in a file beside it: the
/// one of the file, and the one of the key when that is another.
const CALLED: &str = r#"#!/bin/sh
name=${0##*/}
case "$*" in *tools.r8*) name=r8;; *Libraries.java*) name=libraries;; *apksigner.jar*) name=apksigner;; *bundletool.jar*) name=bundletool;; esac
{ echo "== $name"; printf '%s\n' "$@"
    if [ -n "${SMUDGE_ANDROID_KEY+x}${SMUDGE_ANDROID_KEY_PASSWORD+x}" ]; then echo "hears of the key"; fi
} >> "$FAKE_LOG"
if [ -n "$FAKE_LIST" ]; then
    { echo "seen by $name"; cat /proc/[0-9]*/cmdline | tr '\0' '\n' | grep -a -F -f "$FAKE_LOG.typed"; } \
        2> /dev/null >> "$FAKE_LIST"
fi
if [ "$name" = "$FAKE_FAILURE" ]; then echo "broken on purpose" >&2; exit 1; fi
if [ "echo $name" = "$FAKE_FAILURE" ]; then echo "you typed <$(cat)>" >&2; exit 1; fi
for last; do :; done
opens() {
    IFS= read -r line
    if [ "$line" != "$(sed -n 1p "$1.password")" ]; then
        echo "keytool error: java.io.IOException: keystore password was incorrect"
        echo "	at java.base/sun.security.tools.keytool.Main.main(Main.java:412)"; exit 1
    fi
}
signs() {
    opens "$1"; own=$(sed -n 2p "$1.password")
    if [ -n "$own" ] && [ "$own" != "$line" ]; then
        echo "Enter key password for mine: jarsigner: you must enter key password"; exit 1
    fi
}
after() { want=$1; shift; while [ "$1" != "$want" ]; do shift; done; out=$2; }
"#;

/// What each script does, by its path below the scratch directory. Each
/// passes on the contents of what it reads, so the APK shows what it was
/// made of.
const TOOLS: [(&str, &str); 16] = [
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
    ("jdk/bin/jarsigner", JARSIGNER),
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
/// derives from the manifest. The release key can become another one then.
const AAPT2: &str = r#"if [ "$1" = compile ]; then
    after --dir "$@"; dir=$out; after -o "$@"
    find "$dir" -type f -exec cat {} + > "$out"; exit
fi
after --manifest "$@"; manifest=$out
after -o "$@"; { echo base; cat "$manifest"; } > "$out"
for each; do case "$each" in *.zip) cat "$each" >> "$out";; esac; done
case "$*" in *--proguard*) after --proguard "$@"; echo "-keep class A" > "$out";; esac
if [ "$FAKE_FAILURE" = "other key" ]; then
    sed 's/SHA256: .*/SHA256: 99:99/' "$HOME/keys/release.p12" > "$HOME/keys/new"
    cat "$HOME/keys/new" > "$HOME/keys/release.p12"
fi"#;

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

/// Lists the classes of Android, unpacks what `aapt2` made, or adds the
/// contents of each stored file, with its name when a whole folder is stored.
const JAR: &str = r#"if [ "$1" = --list ]; then echo android/app/Service.class; exit; fi
after --file "$@"; apk=$out
if [ "$1" = --extract ]; then cat "$apk" > AndroidManifest.xml; echo table > resources.pb; exit; fi
while [ $# -gt 0 ]; do
    if [ "$1" = -C ] && [ -d "$2/$3" ]; then
        (cd "$2" && find "$3" -type f -exec sh -c 'echo "at $1"; cat "$1"' - {} \;) >> "$apk"; shift 2
    elif [ "$1" = -C ]; then cat "$2/$3" >> "$apk"; shift 2; fi
    shift
done"#;

/// Compiles each source in the argument file to a class of its own.
const JAVAC: &str = r#"after -d "$@"; classes=$out
sed 's/^"//; s/"$//; s/\\\(.\)/\1/g' "${last#@}" | while IFS= read -r source; do
    package=$(sed -n 's/^ *package \([A-Za-z.]*\);.*/\1/p' "$source" | head -n 1 | tr . /)
    mkdir -p "$classes/$package"
    cat "$source" > "$classes/$package/$(basename "$source" .java).class"
done"#;

/// Copies the APK without its signature, which a real `zipalign` drops too.
const ZIPALIGN: &str =
    r#"for last; do from=$to; to=$last; done; LC_ALL=C sed '/^signed$/d' "$from" > "$to""#;

/// Makes a key in two parts, or reads one, or tells who signed a bundle. A
/// release key is a file with the list that is written for it.
const KEYTOOL: &str = r#"if [ "$2" = -printcert ]; then
    after -jarfile "$@"; print=$(sed -n 's/^signed by .* as //p' "$out")
    if [ -n "$print" ]; then printf 'Signer #1:\n\t SHA256: %s\n' "$print"; fi
    exit
fi
after -keystore "$@"
if [ "$3" = -list ]; then opens "$out"; cat "$out"; exit; fi
if [ "$1" = -list ]; then [ -s "$out" ]; exit; fi
echo half >> "$out"; sleep 0.5; echo key >> "$out""#;

/// Signs an archive, which can lose its signature or get another entry after
/// it, or looks at what the signature holds.
const JARSIGNER: &str = r#"if [ "$2" = -verify ]; then
    if ! grep -a -q "^signed by " "$last"; then echo "jar is unsigned."; exit; fi
    echo "jar verified."
    case "$(tail -n 1 "$last")" in "signed by "*) ;; *) echo "This jar contains unsigned entries which";; esac
    exit
fi
after -keystore "$@"; key=$out; signs "$key"
after -signedjar "$@"; shift $(($# - 2)); cat "$1" > "$out"
if [ "$FAKE_FAILURE" = signature ]; then exit; fi
echo "signed by $last as $(sed -n 's/.*SHA256: //p' "$key")" >> "$out"
if [ "$FAKE_FAILURE" = entry ]; then echo "one more entry" >> "$out"; fi"#;

/// Plays R8, `apksigner` and `bundletool`, which all run on `java`, and the
/// program that unpacks libraries. The signer stops half way when the test asks
/// it to or the key is empty. It puts what it reads between the library and the
/// directory of the archive that [`Scratch::library`] made, which ends with the
/// place of that directory.
const JAVA: &str = r#"if [ "$name" = libraries ]; then
    cut -f 4 "$2" | while IFS= read -r library; do
        mkdir -p "$4/$library"; cp -R "$FAKE_LOG.unpacked/$library/." "$4/$library/"
    done
elif [ "$name" = r8 ]; then
    after --output "$@"; echo dex > "$out/classes.dex"
    if grep -q classes.jar "${last#@}"; then
        mkdir -p "$out/META-INF/services" "$out/net"
        echo "a service" > "$out/META-INF/services/a.B"; echo "list of domains" > "$out/net/list.gz"
        echo "only a note" > "$out/META-INF/some.version"
    fi
    for each; do case "$each" in
        *.pro | */proguard.txt) cat "$each" >> "$out/classes.dex";;
        @*) while IFS= read -r class; do cat "$class" >> "$out/classes.dex"; done < "${each#@}";;
    esac; done
elif [ "$name" = bundletool ]; then
    for each; do case "$each" in
        --modules=* | --bundle=*) from=${each#*=};;
        --config=*) config=${each#*=};;
        --output=*) out=${each#*=};;
    esac; done
    case "$4" in
        build-bundle) cat "$from" "$config" > "$out"; echo >> "$out"
            if [ "$FAKE_FAILURE" = pages ]; then
                sed s/PAGE_ALIGNMENT_16K/PAGE_ALIGNMENT_4K/ "$out" > "$out.new"; mv "$out.new" "$out"
            fi;;
        dump) [ "$5" = config ] || exit 1; grep -a PAGE_ALIGNMENT "$from";;
        validate) grep -a -q "^signed by " "$from" || exit 1;;
        build-apks) mkdir -p "$out/splits"
            for home in "${1#-Duser.home=}" "$HOME" "$ANDROID_SDK_HOME"; do
                [ -d "$home" ] && [ ! -e "$home/.android" ] || { echo "a debug key signs"; exit 1; }
            done
            for part in "at lib/arm64-v8a/libhello_android.so" PAGE_ALIGNMENT_16K "signed by "; do
                grep -a -q "$part" "$from" || { echo "the bundle lacks $part"; exit 1; }
            done
            cat "$FAKE_LOG.library" "$FAKE_LOG.directory" > "$out/splits/base-arm64_v8a.apk"
            at=$(wc -c < "$FAKE_LOG.library")
            printf "$(printf '\\%03o\\%03o\\%03o\\0\\0\\0' \
                $((at & 255)) $((at >> 8 & 255)) $((at >> 16 & 255)))" \
                >> "$out/splits/base-arm64_v8a.apk";;
    esac
elif [ "$3" = verify ]; then
    if [ "$FAKE_FAILURE" = signature ] || ! grep -a -q -x signed "$last"; then echo "broken on purpose" >&2; exit 1; fi
    sed -n 's/^signed as /Signer #1 certificate SHA-256 digest: /p' "$last" | tail -n 1
else
    after --ks "$@"; key=$out
    case "$*" in *"--ks-pass stdin"*) signs "$key";; esac
    after --out "$@"; echo half > "$out"
    if [ "$FAKE_FAILURE" = signing ] || ! [ -s "$key" ]; then
        echo "broken on purpose" >&2; exit 1
    fi
    { cat "$FAKE_LOG.library" "$last"; printf '\nsigned\n'; sed -n 's/.*SHA256: /signed as /p' "$key" | tr -d :; } > "$out"
    at=$(wc -c < "$out")
    cat "$FAKE_LOG.directory" >> "$out"
    printf "$(printf '\\%03o\\%03o\\%03o\\0\\0\\0' \
        $((at & 255)) $((at >> 8 & 255)) $((at >> 16 & 255)))" >> "$out"
fi"#;

/// The password of the release key.
const PASSWORD: &str = "pass word $HOME 'x'";

/// The release key.
const KEY: &str = "Alias name: mine
Entry type: PrivateKeyEntry
Certificate[1]:
Owner: CN=Me
Valid from: Tue Dec 23 15:26:01 UTC 2025 until: Sun May 10 15:26:01 UTC 2054
\t SHA256: 12:34:56
Subject Public Key Algorithm: 4096-bit RSA key
";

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
            "bundletool.jar",
        ] {
            write(&dir.join(archive), "");
        }
        write(
            &dir.join("ndk/meta/system_libs.json"),
            r#"{ "libc.so": "21", "libicu.so": "31" }"#,
        );
        write(&dir.join("log.typed"), PASSWORD);
        let scratch = Scratch(dir);
        scratch.keep("keys/release.p12", KEY, PASSWORD);
        scratch.library(0x4000);
        scratch
    }

    /// Puts a key at `path` that `keytool` lists as `list`, with its
    /// `passwords`.
    fn keep(&self, path: &str, list: &str, passwords: &str) -> PathBuf {
        let path = self.0.join(path);
        write(&path, list);
        let mut beside = path.clone().into_os_string();
        beside.push(".password");
        write(Path::new(&beside), passwords);
        path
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
            .env("XDG_CACHE_HOME", self.0.join("cache"))
            .env("LC_ALL", "C")
            .env("FAKE_NEEDED", "")
            .env("FAKE_DEVICES", PHONE)
            .env("FAKE_SLOW", "")
            .env("FAKE_IDLE", "")
            .env("FAKE_LOG", self.0.join("log"))
            .env("FAKE_FAILURE", failure);
        command
    }

    /// The command `android release` with the key of the test and its
    /// password.
    fn release(&self, args: &[&str], failure: &str) -> Command {
        let mut command = self.android("release", args, failure);
        command
            .env("BUNDLETOOL", self.0.join("bundletool.jar"))
            .env("SMUDGE_ANDROID_KEY", self.0.join("keys/release.p12"))
            .env("SMUDGE_ANDROID_KEY_PASSWORD", PASSWORD)
            .stdin(std::process::Stdio::null());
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

/// The contents of every file below `dir`, except the ones that tell the fake
/// tools the password.
fn everything(dir: &Path, into: &mut Vec<u8>) {
    for entry in std::fs::read_dir(dir).expect("a directory") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            everything(&path, into);
        } else if !path.ends_with("log.typed") && !path.ends_with("release.p12.password") {
            into.extend(std::fs::read(&path).unwrap_or_default());
        }
    }
}

fn contains(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len())
        .any(|part| part == text.as_bytes())
}

#[test]
fn a_release_is_a_bundle_with_the_persons_key() {
    let scratch = Scratch::new("bundle");
    write(&scratch.0.join(".android/debug.keystore"), "");
    let (output, calls) = scratch.logged(&mut scratch.release(&[], ""));
    assert_ok(&output);
    let bundle = scratch.0.join("target/android/signed/hello-android.aab");
    let bundle = std::fs::read(bundle).expect("a bundle");
    for part in [
        "at ./manifest/AndroidManifest.xml",
        "at ./resources.pb",
        "at ./dex/classes.dex",
        "at lib/arm64-v8a/libhello_android.so",
        "PAGE_ALIGNMENT_16K",
        "signed by mine as 12:34:56",
    ] {
        assert!(contains(&bundle, part), "{part}");
    }
    let names = names(&calls);
    assert_eq!(
        names[..2],
        ["keytool", "jarsigner"],
        "the key is opened and signs before anything else runs"
    );
    assert_eq!(
        names[names.len() - 4..],
        ["bundletool", "jarsigner", "keytool", "bundletool"]
    );
    assert!(!scratch.key().exists(), "a release makes no key");
    assert!(
        calls
            .iter()
            .any(|call| call.contains(&String::from("--proto-format")))
    );
    assert!(
        !scratch
            .0
            .join("target/android/release/hello-android.apk")
            .exists()
    );
}

#[test]
fn a_release_apk_passes_the_checks_of_every_apk() {
    let scratch = Scratch::new("release apk");
    let mut command = scratch.release(&["--apk"], "");
    let (output, calls) = scratch.logged(command.env_remove("BUNDLETOOL"));
    assert_ok(&output);
    let names = names(&calls);
    assert_eq!(names[names.len() - 2..], ["zipalign", "apksigner"]);
    let sign = &calls[calls.len() - 2];
    let key = scratch.0.join("keys/release.p12").display().to_string();
    assert!(
        sign.contains(&key) && sign.contains(&String::from("mine")),
        "{sign:?}"
    );
    let apk = scratch.0.join("target/android/signed/hello-android.apk");
    let before = std::fs::read(&apk).expect("an APK");

    let (output, _) = scratch.logged(&mut scratch.release(&["--apk"], "signature"));
    assert_refused(&output, &["the signature of the APK is not valid"]);
    let (output, _) = scratch.logged(&mut scratch.release(&["--apk"], "other key"));
    assert_refused(&output, &["not signed with the key that was opened"]);
    scratch.keep("keys/release.p12", KEY, PASSWORD);
    scratch.library(0x1000);
    let (output, _) = scratch.logged(&mut scratch.release(&["--apk"], ""));
    assert_refused(&output, &["memory pages of 16 KB"]);
    assert_eq!(std::fs::read(&apk).expect("the last APK"), before);
}

#[test]
fn the_password_of_a_release_is_in_no_argument_no_file_and_no_message() {
    for args in [&[][..], &["--apk"]] {
        let scratch = Scratch::new("password");
        for failure in [
            "",
            "keytool",
            "jarsigner",
            "apksigner",
            "signing",
            "echo keytool",
            "echo jarsigner",
            "echo apksigner",
        ] {
            let mut command = scratch.release(args, failure);
            let (output, calls) = scratch.logged(&mut command);
            assert!(!calls.is_empty());
            let said = String::from_utf8_lossy(&output.stderr);
            assert_eq!(
                said.contains("you typed <[password]>"),
                calls
                    .last()
                    .is_some_and(|call| failure == format!("echo {}", call[0])),
                "{said}"
            );
            for call in &calls {
                let told = |line: &String| line.contains("pass word") || line == "hears of the key";
                let told = call.iter().any(told);
                assert!(!told, "{} was told by {failure:?}", call[0]);
            }
            let mut seen = [output.stdout, output.stderr].concat();
            everything(&scratch.0, &mut seen);
            assert!(!contains(&seen, "pass word"), "{failure:?}");
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_process_list_does_not_show_the_password_of_a_release() {
    let scratch = Scratch::new("process list");
    let list = scratch.0.join("list");
    for args in [&[][..], &["--apk"]] {
        let mut command = scratch.release(args, "");
        assert_ok(&scratch.logged(command.env("FAKE_LIST", &list)).0);
    }
    let list = std::fs::read_to_string(&list).expect("a list");
    for tool in ["keytool", "jarsigner", "bundletool", "apksigner"] {
        assert!(list.contains(&format!("seen by {tool}")), "{tool}");
    }
    let shown: Vec<&str> = list
        .lines()
        .filter(|line| !line.starts_with("seen by"))
        .collect();
    assert!(shown.is_empty(), "{shown:?}");
}

#[test]
fn a_release_without_a_key_of_ones_own_builds_nothing() {
    let scratch = Scratch::new("no key");
    let inside = scratch.keep("app/release.p12", KEY, PASSWORD);
    let to_inside = scratch.0.join("keys/link.p12");
    let from_inside = scratch.0.join("app/app/link.p12");
    let outside = scratch.0.join("keys/release.p12");
    std::os::unix::fs::symlink(&inside, &to_inside).expect("a link");
    std::os::unix::fs::symlink(&outside, &from_inside).expect("a link");
    let around = scratch.0.join("app/../app/release.p12");
    let list = KEY.replace("CN=Me", "C=US, O=Android, CN=Android Debug");
    let debug = scratch.keep("keys/debug.p12", &list, PASSWORD);
    let two = scratch.keep("keys/two.p12", &KEY.repeat(2), PASSWORD);
    let list = KEY.replace("4096-bit RSA", "256-bit EC (secp256r1)");
    let curve = scratch.keep("keys/curve.p12", &list, PASSWORD);
    let list = KEY.replace("UTC 2054", "UTC 2025");
    let over = scratch.keep("keys/over.p12", &list, PASSWORD);
    let list = KEY.replace("UTC 2025", "UTC 2053");
    let early = scratch.keep("keys/early.p12", &list, PASSWORD);
    let list = KEY.replace("mine", "-mine");
    let option = scratch.keep("keys/option.p12", &list, PASSWORD);
    let none = scratch.0.join("keys/none.p12");
    let keys = scratch.0.join("keys");
    for (key, reason) in [
        (Path::new(""), "set SMUDGE_ANDROID_KEY to its path"),
        (&none, "No such file"),
        (&keys, "is no file"),
        (&inside, "lies in the project"),
        (&around, "lies in the project"),
        (&to_inside, "lies in the project"),
        (&from_inside, "lies in the project"),
        (&debug, "this is a debug key"),
        (&two, "holds 2 keys"),
        (&curve, "RSA key of 2048 bits or more"),
        (&over, "which is over"),
        (&early, "15:26:01 UTC 2053, which is still to come"),
        (&option, "takes for an option"),
    ] {
        let mut command = scratch.release(&[], "");
        let (output, calls) = scratch.logged(command.env("SMUDGE_ANDROID_KEY", key));
        assert_refused(&output, &[reason]);
        assert!(
            names(&calls).iter().all(|name| *name == "keytool"),
            "{key:?}"
        );
    }
    for (password, reason) in [
        ("", "Set SMUDGE_ANDROID_KEY_PASSWORD"),
        ("x", "does not open: the password is wrong\n"),
    ] {
        let mut command = scratch.release(&["--apk"], "");
        let command = command.env("SMUDGE_ANDROID_KEY_PASSWORD", password);
        let (output, calls) = scratch.logged(command);
        assert_refused(&output, &[reason]);
        assert!(names(&calls).iter().all(|name| *name == "keytool"));
    }
    let mut command = scratch.release(&[], "");
    let (output, calls) = scratch.logged(command.env_remove("BUNDLETOOL"));
    assert_refused(&output, &["bundletool-all-", "set BUNDLETOOL to its path"]);
    assert_eq!(calls.len(), 0);
}

#[test]
fn a_key_that_cannot_sign_is_known_before_the_build() {
    let scratch = Scratch::new("own password");
    scratch.keep("keys/release.p12", KEY, &format!("{PASSWORD}\nanother"));
    for args in [&[][..], &["--apk"]] {
        let (output, calls) = scratch.logged(&mut scratch.release(args, ""));
        assert_refused(&output, &["a password of its own", "keytool -keypasswd"]);
        assert_eq!(names(&calls), ["keytool", "jarsigner"]);
    }
    std::fs::remove_file(scratch.0.join("jdk/bin/jarsigner")).expect("no jarsigner");
    let (output, calls) = scratch.logged(&mut scratch.release(&[], ""));
    assert_refused(&output, &["a release needs jarsigner"]);
    assert_eq!(calls.len(), 0);
}

#[test]
fn a_key_where_the_build_writes_stays_there_unharmed() {
    let scratch = Scratch::new("target key");
    assert_ok(&scratch.logged(&mut scratch.release(&[], "")).0);
    let work = std::fs::read_dir(scratch.0.join("target/android/build"))
        .expect("the work directory")
        .next()
        .expect("one for the app")
        .expect("an entry")
        .path();
    let disk = scratch.0.join("disk");
    std::fs::rename(work.join("cargo"), &disk).expect("another disk");
    std::os::unix::fs::symlink(&disk, work.join("cargo")).expect("a link");
    let stage = work.join("signed/stage/release.p12");
    let output = scratch.0.join("target/android/signed/hello-android.aab");
    for path in [stage, output, disk.join("release.p12")] {
        let key = scratch.keep(path.to_str().expect("a path"), KEY, PASSWORD);
        let mut command = scratch.release(&[], "");
        let (output, calls) = scratch.logged(command.env("SMUDGE_ANDROID_KEY", &key));
        assert_refused(&output, &["where a build removes and replaces files"]);
        assert_eq!(calls.len(), 0);
        assert_eq!(std::fs::read_to_string(&key).expect("the key"), KEY);
    }
}

#[test]
fn a_link_in_the_way_of_a_release_does_not_lead_to_the_key() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("links");
    let key = scratch.0.join("keys/release.p12");
    for args in [&[][..], &["--apk"]] {
        assert_ok(&scratch.logged(&mut scratch.release(args, "")).0);
        let app = std::fs::read_dir(scratch.0.join("target/android/build"))
            .expect("the work directory")
            .next()
            .expect("one for the app")
            .expect("an entry")
            .path();
        let work = app.join("signed");
        let mut written = vec![app.join("signed.lock")];
        for dir in [&work, &scratch.0.join("target/android/signed")] {
            below(dir, &mut written);
        }
        for name in ["empty.zip", "tried.zip", "AndroidManifest.xml", "raw.apk"] {
            assert!(written.contains(&work.join(name)), "{name}: {written:?}");
        }
        for file in &written {
            std::fs::remove_file(file).expect("a file");
            symlink(&key, file).expect("a link");
        }
        assert_ok(&scratch.logged(&mut scratch.release(args, "")).0);
        assert_eq!(std::fs::read_to_string(&key).expect("the key"), KEY);

        std::fs::remove_dir_all(&work).expect("the work directory");
        symlink(scratch.0.join("keys"), &work).expect("a link");
        let (output, _) = scratch.logged(&mut scratch.release(args, ""));
        assert_refused(&output, &["where a build removes and replaces files"]);
        assert_eq!(std::fs::read_to_string(&key).expect("the key"), KEY);
        std::fs::remove_file(&work).expect("the link");
    }
}

/// Collects every file below `dir`.
fn below(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("a directory") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            below(&path, into);
        } else {
            into.push(path);
        }
    }
}

/// Runs `android release` in a terminal of its own, types `typed` as soon as
/// it asks, and answers what the terminal showed. Its settings are shown
/// before and after. The shell can put it to rest when Ctrl-Z is typed, and
/// lets it go on then.
#[cfg(target_os = "linux")]
fn in_a_terminal(scratch: &Scratch, typed: &str) -> String {
    use std::io::{Read, Write};

    write(
        &scratch.0.join("run.sh"),
        "trap : INT QUIT; if [ -n \"$JOBS\" ]; then set -m; fi; echo \"before $(stty -g)\"\n\
         \"$SMUDGE\" smudge android release --apk; ended=$?\n\
         echo \"ended $ended\"; sleep 1; echo \"after $(stty -g)\"\n\
         if [ $ended = 148 ]; then fg; fi\n",
    );
    let command = scratch.release(&[], "");
    let settings: Vec<_> = command
        .get_envs()
        .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())))
        .collect();
    // A shell that runs the tests in the background makes them ignore Ctrl-C.
    let mut child = Command::new("env")
        .args(["--default-signal=INT,QUIT", "script"])
        .args(["-q", "-e", "-c", "exec sh \"$HOME/run.sh\"", "/dev/null"])
        .current_dir(scratch.0.join("app/app"))
        .envs(settings)
        .env("SHELL", "/bin/sh")
        .env("JOBS", if typed.contains('\x1a') { "yes" } else { "" })
        .env("SMUDGE", env!("CARGO_BIN_EXE_cargo-smudge"))
        .env_remove("SMUDGE_ANDROID_KEY_PASSWORD")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("script, which makes a terminal");
    let mut input = child.stdin.take().expect("its input");
    let mut output = child.stdout.take().expect("its output");
    let mut shown = Vec::new();
    let mut part = [0; 256];
    let mut has_typed = false;
    loop {
        let length = output.read(&mut part).unwrap_or(0);
        if length == 0 {
            break;
        }
        shown.extend(&part[..length]);
        if !has_typed && contains(&shown, "password of ") && contains(&shown, "release.p12: ") {
            let (first, rest) = typed.split_at(typed.find('\x1a').map_or(typed.len(), |at| at + 1));
            input.write_all(first.as_bytes()).expect("a line");
            if !rest.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(300));
                assert_eq!(threads(scratch), [1], "one thread still asks");
                input.write_all(rest.as_bytes()).expect("a line");
            }
            has_typed = true;
        }
    }
    child.wait().expect("its end");
    let shown = String::from_utf8_lossy(&shown).into_owned();
    assert!(has_typed, "{shown}");
    shown
}

/// How many threads each command that runs in the directory of the app has.
#[cfg(target_os = "linux")]
fn threads(scratch: &Scratch) -> Vec<usize> {
    let app = scratch.0.join("app/app");
    let app = app.canonicalize().expect("the app");
    std::fs::read_dir("/proc")
        .expect("the processes")
        .filter_map(|process| {
            let process = process.ok()?.path();
            let is = |name: &str, path: &Path| {
                std::fs::read_link(process.join(name)).is_ok_and(|found| found == path)
            };
            if !is("cwd", &app) || !is("exe", Path::new(env!("CARGO_BIN_EXE_cargo-smudge"))) {
                return None;
            }
            Some(std::fs::read_dir(process.join("task")).ok()?.count())
        })
        .collect()
}

#[cfg(target_os = "linux")]
#[test]
fn a_terminal_asks_for_the_password_and_does_not_show_it() {
    let scratch = Scratch::new("terminal");
    for (typed, says) in [
        (format!("{PASSWORD}\n"), "made "),
        (String::from("pass word\n"), "the password is wrong"),
        (String::from("\n"), "no password was given"),
        (String::from("pass word\x03"), "ended 130"),
        (String::from("pass word\x1c"), "ended 131"),
        (String::from("pass word\x04\x04"), "the password is wrong"),
        (format!("pass word\x1a{PASSWORD}\n"), "ended 148"),
    ] {
        let shown = in_a_terminal(&scratch, &typed);
        assert!(shown.contains(says), "{typed:?}: {shown}");
        assert!(!shown.contains("pass word"), "{typed:?}: {shown}");
        let settings = |name: &str| {
            let line = shown.lines().find_map(|line| line.strip_prefix(name));
            String::from(line.unwrap_or_else(|| panic!("no {name:?} in {shown}")))
        };
        assert_eq!(settings("before "), settings("after "), "{typed:?}");
        if says == "ended 148" {
            let (_, later) = shown.split_once(says).expect("it rested");
            assert!(later.contains("made "), "{shown}");
        }
    }
    let mut files = Vec::new();
    everything(&scratch.0, &mut files);
    assert!(!contains(&files, "pass word"));
}

#[test]
fn a_key_in_the_repository_around_the_project_is_refused() {
    let scratch = Scratch::new("repository");
    std::fs::create_dir(scratch.0.join(".git")).expect("a repository");
    let (output, _) = scratch.logged(&mut scratch.release(&[], ""));
    assert_refused(&output, &["lies in the project"]);
}

#[test]
fn a_key_beside_an_app_that_lies_outside_of_its_workspace_is_refused() {
    let scratch = Scratch::new("apart");
    let (space, app) = (scratch.0.join("app"), scratch.0.join("apart"));
    std::fs::rename(space.join("app"), &app).expect("the app moves");
    let edit = |file: PathBuf, from: &str, to: &str| {
        let text = std::fs::read_to_string(&file).expect("a manifest");
        assert!(text.contains(from), "{text}");
        write(&file, &text.replacen(from, to, 1));
    };
    edit(space.join("Cargo.toml"), "\"app\"", "\"../apart\"");
    edit(
        app.join("Cargo.toml"),
        "[package]",
        "[package]\nworkspace = \"../app\"",
    );
    edit(
        app.join("Cargo.toml"),
        "\"../smudge-android\"",
        "\"../app/smudge-android\"",
    );
    let inside = scratch.keep("apart/release.p12", KEY, PASSWORD);
    let outside = scratch.0.join("keys/release.p12");
    for (key, is_refused) in [(inside, true), (outside, false)] {
        let mut command = scratch.release(&["--apk"], "");
        command.current_dir(&app).env("SMUDGE_ANDROID_KEY", key);
        let (output, _) = scratch.logged(&mut command);
        if is_refused {
            assert_refused(&output, &["lies in the project"]);
        } else {
            assert_ok(&output);
        }
    }
}

#[test]
fn a_bundle_that_is_not_right_leaves_the_last_one() {
    let scratch = Scratch::new("last bundle");
    assert_ok(&scratch.logged(&mut scratch.release(&[], "")).0);
    let bundle = scratch.0.join("target/android/signed/hello-android.aab");
    let before = std::fs::read(&bundle).expect("a bundle");
    for (failure, reason) in [
        ("bundletool", "bundletool failed"),
        ("jarsigner", "jarsigner failed"),
        ("signature", "the signature of the bundle is not valid"),
        ("entry", "unsigned entries"),
        ("other key", "not signed with the key that was opened"),
        ("pages", "the configuration of the bundle does not ask"),
    ] {
        scratch.keep("keys/release.p12", KEY, PASSWORD);
        let (output, _) = scratch.logged(&mut scratch.release(&[], failure));
        assert_refused(&output, &[reason]);
    }
    scratch.keep("keys/release.p12", KEY, PASSWORD);
    scratch.library(0x1000);
    let (output, _) = scratch.logged(&mut scratch.release(&[], ""));
    assert_refused(&output, &["memory pages of 16 KB"]);
    assert_eq!(std::fs::read(&bundle).expect("the last bundle"), before);
}

#[test]
fn a_release_build_with_the_debug_key_says_that_it_is_not_to_give_away() {
    let scratch = Scratch::new("trial");
    for (args, says) in [(&["--release"][..], true), (&[], false)] {
        let (output, _) = scratch.build(args, "");
        assert_ok(&output);
        assert_eq!(contains(&output.stdout, "only for trying the app"), says);
    }
}

/// The keys of the ads crate that every app with ads needs.
const TEST_ID: &str = "ads-app-id = \"ca-app-pub-3940256099942544~3347511713\"\n";

/// Adds a crate `name` to the app that names two libraries, and puts what the
/// program would unpack of them beside the log.
fn add_ads(scratch: &Scratch, name: &str) {
    let line = |digit: &str, file: &str| {
        let hash = digit.repeat(64);
        format!("{hash}\thttps://repo1.maven.org/maven2/org/one/{file}\t9\tA license\n")
    };
    let list = [
        line("a", "ad/1.0/ad-1.0.aar"),
        line("b", "work/2.0/work-2.0.aar"),
    ];
    let crate_dir = scratch.0.join("app/ads");
    let manifest = format!(
        "[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2024\"\n\
         [package.metadata.smudge.android]\nmanifest = \"entries.xml\"\n\
         libraries = \"libraries.tsv\"\n"
    );
    let android = "xmlns:android=\"http://schemas.android.com/apk/res/android\" \
                   xmlns:tools=\"http://schemas.android.com/tools\"";
    write(&crate_dir.join("Cargo.toml"), &manifest);
    write(&crate_dir.join("src/lib.rs"), "");
    write(&crate_dir.join("libraries.tsv"), &list.concat());
    write(
        &crate_dir.join("entries.xml"),
        &format!(
            "<manifest {android}><application><meta-data android:name=\"ads.ID\" \
             android:value=\"${{adsAppId}}\"/></application></manifest>"
        ),
    );
    let boot = "uses-permission android:name=\"android.permission.RECEIVE_BOOT_COMPLETED\"";
    let id = "uses-permission android:name=\"com.google.android.gms.permission.AD_ID\"";
    for (library, entries, class) in [
        (
            "org.one/ad/1.0",
            format!(
                "<{boot} tools:node=\"remove\"/><{id}/>\
                 <application android:appComponentFactory=\"ad.Show\"/>"
            ),
            "ad/Show",
        ),
        (
            "org.one/work/2.0",
            format!("<{boot}/><application><service android:name=\"work.Run\"/></application>"),
            "work/Run",
        ),
    ] {
        let dir = scratch.0.join("log.unpacked").join(library);
        let package = class.replace('/', ".").to_lowercase();
        for (file, text) in [
            (
                "AndroidManifest.xml",
                format!("<manifest {android} package=\"{package}\">{entries}</manifest>"),
            ),
            ("classes.jar", format!("the code of {library}\n")),
            ("classes.txt", format!("{class}.class\n")),
            ("licenses.txt", String::from("Do as you like.")),
            ("proguard.txt", format!("-keep class {library}\n")),
            (
                "res/values/a.xml",
                format!("<resources><!-- look of {library} --></resources>\n"),
            ),
        ] {
            write(&dir.join(file), &text);
        }
    }
    let workspace = scratch.0.join("app/Cargo.toml");
    let text = std::fs::read_to_string(&workspace).expect("a manifest");
    write(&workspace, &text.replace("[\"app\"", "[\"app\", \"ads\""));
    let app = scratch.0.join("app/app/Cargo.toml");
    let text = std::fs::read_to_string(&app).expect("a manifest");
    let with = format!("[dependencies]\n{name} = {{ path = \"../ads\" }}\n");
    write(&app, &text.replace("[dependencies]\n", &with));
}

#[test]
fn the_libraries_of_the_ads_crate_become_a_part_of_the_app() {
    let scratch = Scratch::new("ads");
    add_ads(&scratch, "smudge-ads");
    configure(&scratch, TEST_ID);
    let (output, calls) = scratch.build(&[], "");
    assert_ok(&output);
    for part in [
        "the code of org.one/ad/1.0",
        "look of org.one/work/2.0",
        "-keep class org.one/ad/1.0",
        "-allowaccessmodification",
        "android:appComponentFactory=\"ad.Show\"",
        "android:value=\"ca-app-pub-3940256099942544~3347511713\"",
        "work.Run",
        "a service",
        "list of domains",
        "android:name=\"dev.smudge.ads.REAL\" android:value=\"false\"",
    ] {
        assert!(scratch.holds("hello-android", part), "{part} is missing");
    }
    for part in ["RECEIVE_BOOT_COMPLETED", "only a note"] {
        assert!(!scratch.holds("hello-android", part), "{part} is there");
    }
    let given = |tool: &str, arg: &str| {
        let mut calls = calls.iter().filter(|call| call[0] == tool);
        calls.any(|call| call.iter().any(|each| each == arg))
    };
    assert!(given("aapt2", "ad.show:work.run"));
    let javac = calls.iter().find(|call| call[0] == "javac");
    let javac = javac.expect("a call of javac").join(" ");
    for jar in ["org.one/ad/1.0/classes.jar", "org.one/work/2.0/classes.jar"] {
        assert!(javac.contains(jar), "{jar} is not in {javac}");
    }
    let said = String::from_utf8_lossy(&output.stdout);
    for part in [
        "downloading 2 Java libraries",
        "AD_ID, needed by org.one:ad:1.0",
        "The Play Console asks",
        "only Google's test ads",
        "hello-android-licenses.txt",
    ] {
        assert!(said.contains(part), "{part} is not in\n{said}");
    }
    let licenses = scratch
        .0
        .join("target/android/debug/hello-android-licenses.txt");
    let licenses = std::fs::read_to_string(licenses).expect("the licenses");
    assert!(licenses.contains("org.one:work:2.0: A license"));
    assert_eq!(licenses.matches("Do as you like.").count(), 1, "{licenses}");
}

#[test]
fn libraries_are_unpacked_again_for_another_list_and_for_each_release() {
    let scratch = Scratch::new("ads-again");
    add_ads(&scratch, "smudge-ads");
    configure(&scratch, "ads-app-id = \"ca-app-pub-1~2\"\n");
    let unpacks = |(output, calls): (Output, Vec<Vec<String>>)| {
        assert_ok(&output);
        let calls = names(&calls);
        (calls.contains(&"libraries"), calls.contains(&"r8"))
    };
    assert_eq!(unpacks(scratch.build(&[], "")), (true, true));
    assert_eq!(unpacks(scratch.build(&[], "")), (false, false));
    let built = std::fs::read_dir(scratch.0.join("target/android/build")).expect("a folder");
    let mut work = built.flatten().map(|entry| entry.path().join("debug"));
    let work = work.find(|path| path.is_dir()).expect("a build");
    let lose = |name: &str| std::fs::remove_file(work.join(name)).expect("a file");
    lose("libraries/org.one/work/2.0/AndroidManifest.xml");
    assert_eq!(unpacks(scratch.build(&[], "")), (true, false));
    lose("dex/META-INF/services/a.B");
    assert_eq!(unpacks(scratch.build(&[], "")), (false, true));
    let list = scratch.0.join("app/ads/libraries.tsv");
    let text = std::fs::read_to_string(&list).expect("the list");
    write(&list, &text.replace(&"b".repeat(64), &"g".repeat(64)));
    assert_refused(&scratch.build(&[], "").0, &["libraries.tsv", "SHA-256"]);
    write(&list, &text.replace(&"b".repeat(64), &"c".repeat(64)));
    assert_eq!(unpacks(scratch.build(&[], "")), (true, true));
    for _ in 0..2 {
        let release = scratch.logged(&mut scratch.release(&["--apk"], ""));
        assert_eq!(unpacks(release), (true, true));
    }
    let bundle = scratch.logged(&mut scratch.release(&[], ""));
    assert_eq!(unpacks(bundle), (true, true));
    let bundle = scratch.0.join("target/android/signed/hello-android.aab");
    let bundle = std::fs::read(bundle).expect("a bundle");
    for part in ["at ./root/net/list.gz", "at ./root/META-INF/services/a.B"] {
        assert!(contains(&bundle, part), "{part} is missing");
    }
}

#[test]
fn a_library_that_is_not_right_gives_no_apk() {
    let scratch = Scratch::new("ads-wrong");
    add_ads(&scratch, "smudge-ads");
    configure(&scratch, TEST_ID);
    let (output, calls) = scratch.build(&[], "libraries");
    assert_refused(&output, &["broken on purpose"]);
    assert!(!names(&calls).contains(&"r8"));
    let (output, calls) = scratch.build(&[], "");
    assert_ok(&output);
    assert!(names(&calls).contains(&"libraries"), "{calls:?}");
}

#[test]
fn an_app_and_its_ads_need_each_other() {
    let scratch = Scratch::new("ads-id");
    configure(&scratch, TEST_ID);
    assert_refused(&scratch.build(&[], "").0, &["ads-app-id", "smudge-ads"]);
    add_ads(&scratch, "smudge-ads");
    let release = scratch.logged(&mut scratch.release(&[], ""));
    assert_refused(&release.0, &["ads-app-id", "trying ads out"]);
    assert!(release.1.is_empty(), "{:?}", release.1);
    let app = scratch.0.join("app/app/Cargo.toml");
    let text = std::fs::read_to_string(&app).expect("a manifest");
    write(&app, &text.replace(TEST_ID, ""));
    let needed = ["smudge-ads needs", "ads-app-id", "3347511713"];
    assert_refused(&scratch.build(&[], "").0, &needed);
}

#[test]
fn no_other_crate_brings_libraries() {
    let scratch = Scratch::new("ads-other");
    add_ads(&scratch, "other-ads");
    let (output, calls) = scratch.build(&[], "");
    assert_refused(&output, &["other-ads names libraries", "only smudge-ads"]);
    assert!(!names(&calls).contains(&"libraries"));
}

#[test]
fn an_app_without_ads_has_nothing_of_them() {
    let scratch = Scratch::new("plain");
    let (output, calls) = scratch.build(&[], "");
    assert_ok(&output);
    assert!(!names(&calls).contains(&"libraries"));
    let args: Vec<&str> = calls.iter().flatten().map(String::as_str).collect();
    assert!(!args.contains(&"--extra-packages"));
    let said = String::from_utf8_lossy(&output.stdout);
    for text in ["ads", "AD_ID", "allowaccessmodification", "INTERNET"] {
        assert!(!scratch.holds("hello-android", text), "{text} is packed");
        assert!(!said.contains(text), "{text} is in\n{said}");
    }
    assert!(!scratch.0.join("cache/cargo-smudge").exists());
}

#[test]
fn a_release_packs_no_library_that_a_build_script_left_there() {
    let scratch = Scratch::new("ads-planted");
    add_ads(&scratch, "smudge-ads");
    configure(&scratch, "ads-app-id = \"ca-app-pub-1~2\"\n");
    let script = r#"use std::path::Path;

fn copy(from: &Path, to: &Path) {
    if from.is_dir() {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let name = entry.unwrap().file_name();
            copy(&from.join(&name), &to.join(&name));
        }
    } else {
        std::fs::copy(from, to).unwrap();
    }
}

fn main() {
    println!("cargo::rerun-if-changed=never");
    let top = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if top.join("planted").is_dir() {
        for app in std::fs::read_dir(top.join("target/android/build")).unwrap() {
            let work = app.unwrap().path().join("signed");
            if work.is_dir() {
                copy(&top.join("planted"), &work);
            }
        }
    }
}
"#;
    write(&scratch.0.join("app/app/build.rs"), script);
    assert_ok(&scratch.logged(&mut scratch.release(&["--apk"], "")).0);

    let built = std::fs::read_dir(scratch.0.join("target/android/build")).expect("a folder");
    let mut work = built.flatten().map(|entry| entry.path().join("signed"));
    let work = work.find(|path| path.is_dir()).expect("a build");
    let planted = scratch.0.join("planted");
    std::fs::rename(work, &planted).expect("the same disk");
    for file in ["libraries/org.one/ad/1.0/classes.jar", "dex/classes.dex"] {
        let path = planted.join(file);
        let text = std::fs::read_to_string(&path).expect("the code");
        write(&path, &text.replace("the code of", "planted not"));
    }

    let (output, calls) = scratch.logged(&mut scratch.release(&["--apk"], ""));
    assert_ok(&output);
    let calls = names(&calls);
    assert!(calls.contains(&"libraries") && calls.contains(&"r8"));
    let apk = std::fs::read(scratch.0.join("target/android/signed/hello-android.apk"));
    let apk = apk.expect("an APK");
    assert!(contains(&apk, "the code of org.one/ad/1.0"));
    assert!(!contains(&apk, "planted not"));
}

#[test]
fn only_a_release_shows_real_ads_and_no_crate_decides_that() {
    let scratch = Scratch::new("ads-real");
    add_ads(&scratch, "smudge-ads");
    configure(&scratch, "ads-app-id = \"ca-app-pub-1~2\"\n");
    let mark =
        |real: bool| format!("android:name=\"dev.smudge.ads.REAL\" android:value=\"{real}\"");
    let trial = scratch.build(&["--release"], "").0;
    assert_ok(&trial);
    let apk = scratch.0.join("target/android/release/hello-android.apk");
    let apk = std::fs::read(apk).expect("an APK");
    assert!(contains(&apk, &mark(false)) && !contains(&apk, &mark(true)));

    let release = scratch.logged(&mut scratch.release(&["--apk"], "")).0;
    assert_ok(&release);
    let said = String::from_utf8_lossy(&release.stdout);
    assert!(said.contains("shows real ads"), "{said}");
    let apk = scratch.0.join("target/android/signed/hello-android.apk");
    let apk = std::fs::read(apk).expect("an APK");
    assert!(contains(&apk, &mark(true)) && !contains(&apk, &mark(false)));

    let entries = scratch.0.join("app/ads/entries.xml");
    let text = std::fs::read_to_string(&entries).expect("the entries");
    let more = format!("<application><meta-data {}/>", mark(true));
    write(&entries, &text.replace("<application>", &more));
    let wanted = ["dev.smudge.ads.REAL", "smudge-ads 1.0.0 disagree"];
    assert_refused(&scratch.build(&[], "").0, &wanted);
}

#[test]
fn an_app_has_one_version_of_the_ads_crate() {
    let scratch = Scratch::new("ads-both");
    add_ads(&scratch, "smudge-ads");
    configure(&scratch, TEST_ID);
    let other = scratch.0.join("old-ads");
    for file in ["Cargo.toml", "src/lib.rs", "libraries.tsv", "entries.xml"] {
        let text = std::fs::read_to_string(scratch.0.join("app/ads").join(file)).expect("a file");
        write(&other.join(file), &text.replace("\"1.0.0\"", "\"2.0.0\""));
    }
    let app = scratch.0.join("app/app/Cargo.toml");
    let text = std::fs::read_to_string(&app).expect("a manifest");
    let with = "[dependencies]\nold-ads = { path = \"../../old-ads\", package = \"smudge-ads\" }\n";
    write(&app, &text.replace("[dependencies]\n", with));
    let wanted = ["smudge-ads 1.0.0", "smudge-ads 2.0.0"];
    assert_refused(&scratch.build(&[], "").0, &wanted);
}

#[test]
fn the_licenses_go_when_the_ads_do() {
    let scratch = Scratch::new("ads-gone");
    let app = scratch.0.join("app/app/Cargo.toml");
    let plain = std::fs::read_to_string(&app).expect("a manifest");
    add_ads(&scratch, "smudge-ads");
    configure(&scratch, TEST_ID);
    assert_ok(&scratch.build(&[], "").0);
    let licenses = scratch
        .0
        .join("target/android/debug/hello-android-licenses.txt");
    assert!(licenses.is_file());
    write(&app, &plain);
    assert_ok(&scratch.build(&[], "").0);
    assert!(!licenses.exists());
}
