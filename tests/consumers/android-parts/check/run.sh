#!/bin/sh
# Packs the app with the real Android tools and looks for what its part
# brings, then packs it without the part and looks again. It needs no device.
# The tools come from ANDROID_HOME, ANDROID_NDK_HOME and JAVA_HOME, as for
# `cargo smudge android build`.
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../../.." && pwd)"
case "${CARGO_TARGET_DIR:-}" in
    "" | /*) ;;
    *) CARGO_TARGET_DIR="$(pwd)/$CARGO_TARGET_DIR" ;;
esac
target="${CARGO_TARGET_DIR:-$root/target}/consumers"
tools="$(printf '%s\n' "$ANDROID_HOME"/build-tools/* | sort -V | tail -n 1)"
apk="$target/android/release/consumer-android-parts.apk"
copy="$target/android-parts"
export XDG_DATA_HOME="$target/android-parts-data"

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

# Prints everything in the APK the part could have brought.
found() {
    "$tools/aapt2" dump xmltree --file AndroidManifest.xml "$apk" |
        grep -Eo 'dev\.smudge\.part\.Watch|android\.permission\.CAMERA' || true
    "$tools/aapt2" dump resources "$apk" | grep -o 'string/part_word' || true
    unzip -p "$apk" classes.dex > "$copy/classes.dex"
    "$tools/dexdump" "$copy/classes.dex" |
        grep -Eo "Class descriptor.*dev/smudge/part/[A-Za-z]*" | sed 's/.*L//' || true
}

# Prints how many rules the packed file $1 holds, and fails if it is missing.
rules() {
    "$tools/aapt2" dump xmltree --file "res/xml/$1.xml" "$apk" | grep -c "E: $2 "
}

"$smudge" smudge android build --release > "$copy/said"
grep -q 'android.permission.CAMERA, needed by consumer-android-part 0.1.0' "$copy/said"
with="$(found | sort -u | tr '\n' ' ')"
want='android.permission.CAMERA dev.smudge.part.Watch dev/smudge/part/Called dev/smudge/part/Kept dev/smudge/part/Watch string/part_word '
[ "$with" = "$want" ] || {
    echo "the APK holds: $with" >&2
    exit 1
}

"$tools/aapt2" dump xmltree --file AndroidManifest.xml "$apk" > "$copy/manifest"
for attribute in dataExtractionRules fullBackupContent; do
    grep -q "$attribute" "$copy/manifest"
done
if grep -q allowBackup "$copy/manifest"; then
    echo 'the direct copy is turned off' >&2
    exit 1
fi
[ "$(rules smudge_data_extraction exclude)" = 9 ]
[ "$(rules smudge_full_backup include)" = 9 ]

sed -i.old '/^consumer-android-part = /d' Cargo.toml
sed -i.old '/^use consumer_android_part/d' src/lib.rs
"$smudge" smudge android build --release > "$copy/said"
without="$(found | tr '\n' ' ')"
[ -z "$without" ] || {
    echo "without the part, the APK still holds: $without" >&2
    exit 1
}
echo PARTS_OK
