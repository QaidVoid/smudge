#!/bin/sh
# Packs the app with the real Android tools and looks for what the ads crate
# brings, then packs it without the crate and looks again. It needs no device.
# The tools come from ANDROID_HOME, ANDROID_NDK_HOME and JAVA_HOME, as for
# `cargo smudge android build`. The first run on a machine downloads the
# libraries of the crate, which needs a network.
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../../.." && pwd)"
case "${CARGO_TARGET_DIR:-}" in
    "" | /*) ;;
    *) CARGO_TARGET_DIR="$(pwd)/$CARGO_TARGET_DIR" ;;
esac
target="${CARGO_TARGET_DIR:-$root/target}/consumers"
tools="$(printf '%s\n' "$ANDROID_HOME"/build-tools/* | sort -V | tail -n 1)"
apk="$target/android/debug/consumer-android-ads.apk"
copy="$target/android-ads"
export XDG_DATA_HOME="$target/android-ads-data"

# The tests of the workspace run beside this check and start the
# `cargo-smudge` in the workspace's target directory, so this one is built
# elsewhere.
cargo build -q --manifest-path "$root/Cargo.toml" --target-dir "$target/packer" -p cargo-smudge
smudge="$target/packer/debug/cargo-smudge"
rm -rf "$copy"
mkdir -p "$target"
cp -r "$here/.." "$copy"
cp "$root/Cargo.lock" "$copy/Cargo.lock"
sed -i.old "s|\.\./\.\./\.\./crates|$root/crates|" "$copy/Cargo.toml"
cd "$copy"
export CARGO_TARGET_DIR="$target"

# Packs the app and writes its contents as text to the file `found`.
pack() {
    rm -f "$apk"
    "$smudge" smudge android build --target arm64-v8a > "$copy/said"
    "$tools/aapt2" dump xmltree --file AndroidManifest.xml "$apk" > "$copy/found"
    unzip -p "$apk" 'classes*.dex' > "$copy/classes.dex"
    unzip -p "$apk" 'lib/arm64-v8a/*' > "$copy/library.so"
    cargo tree --edges normal --prefix none --target aarch64-linux-android >> "$copy/found"
    tr -c '[:print:]' '\n' < "$copy/classes.dex" >> "$copy/found"
    tr -c '[:print:]' '\n' < "$copy/library.so" >> "$copy/found"
    grep -q 'dev/smudge/SmudgeActivity;' "$copy/found"
}

# Prints everything in the app that the crate could have brought.
brought() {
    grep -Eo 'com\.google\.android\.gms[A-Za-z._]*|android\.permission\.INTERNET|dev/smudge/ads/Ads;|dev\.smudge\.ads\.Ads|com/google/android/(ump|libraries/ads)|^smudge-ads v|ca-app-pub' "$copy/found" | sort -u
}

pack
with="$(brought)"
for part in \
    'android.permission.INTERNET' \
    'ca-app-pub' \
    'com.google.android.gms.ads.APPLICATION_ID' \
    'com.google.android.gms.permission.AD_ID' \
    'com/google/android/libraries/ads' \
    'com/google/android/ump' \
    'dev.smudge.ads.Ads' \
    'dev/smudge/ads/Ads;' \
    'smudge-ads v'; do
    printf '%s\n' "$with" | grep -qxF "$part" || {
        printf 'the APK lacks %s and holds:\n%s\n' "$part" "$with" >&2
        exit 1
    }
done

# aapt2 prints the attributes of an element in the order of their numbers, so the
# value of an entry follows its name.
entry() {
    grep -A 1 -F "name(0x01010003)=\"$1\"" "$copy/found" | grep -qF "value(0x01010024)=$2" || {
        printf 'the manifest lacks %s with the value %s\n' "$1" "$2" >&2
        exit 1
    }
}
entry com.google.android.gms.ads.APPLICATION_ID '"ca-app-pub-3940256099942544~3347511713"'
entry dev.smudge.ads.REAL false

sed -i.old '/^smudge-ads = /d; /^ads-app-id = /d' Cargo.toml
cat > src/lib.rs <<'APP'
//! The same app without ads.

use smudge::prelude::*;

smudge::android_main!(main);

/// Opens the window.
pub fn main() -> Result<(), PlatformError> {
    run(WindowOptions::new("Ads", Size::new(320.0, 160.0)), || label("None").into_any())
}
APP
pack
without="$(brought || true)"
[ -z "$without" ] || {
    printf 'without the crate, the APK still holds:\n%s\n' "$without" >&2
    exit 1
}
echo ADS_OK
