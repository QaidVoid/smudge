#!/bin/sh
# Saves a file through Android's own screen while the app's process is ended,
# which Android does when it needs the memory. Then it opens that file, goes
# back from both screens, and opens it with the process ended. Last it saves a
# large file and ends the process during the write, so the app has to go on with
# the access that it kept. It runs only on an emulator, because it leaves files in
# the downloads until its end. Each run has a name of its own for them.
# Usage: killed.sh SERIAL [APK]. Without an APK it builds the app.
set -eu
serial="$1"
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../../.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"
adb="$ANDROID_HOME/platform-tools/adb"
app=dev.smudge.consumer
apk="${2:-$target/consumers/android/debug/consumer-android-app.apk}"

device() { "$adb" -s "$serial" "$@"; }
fail() {
    echo "FAILED: $1"
    screen || true
    device logcat -d -t 200 -s smudge:V AndroidRuntime:E
    exit 1
}
case "$(device shell 'getprop ro.boot.qemu; getprop ro.kernel.qemu')" in
    *1*) ;;
    *)
        echo 'this device is no emulator'
        exit 1
        ;;
esac
if [ $# -lt 2 ]; then
    cargo build -q --manifest-path "$root/Cargo.toml" -p cargo-smudge
    cp "$root/Cargo.lock" "$here/../Cargo.lock"
    ( cd "$here/.." && SMUDGE_SCENE=files CARGO_TARGET_DIR="$target/consumers" "$target/debug/cargo-smudge" smudge android build --target x86_64 )
fi

# Waits up to so many seconds until a command succeeds.
await() {
    tries="$1"
    what="$2"
    shift 2
    until "$@"; do
        tries=$((tries - 1))
        [ "$tries" -gt 0 ] || fail "$what"
        sleep 1
    done
}
is_shown() { device shell dumpsys window | grep -q "mCurrentFocus=.* $app/"; }
has_ended() {
    device shell am kill "$app"
    [ -z "$(device shell pidof "$app" | tr -d '\r')" ]
}

# Prints one line for each part of the screen.
screen() {
    device exec-out uiautomator dump /dev/tty 2>/dev/null | sed 's/<node/\n<node/g'
}

# Prints the center of the first part it reads.
center() {
    head -n 1 | sed -E 's/.*bounds="\[([0-9]+),([0-9]+)\]\[([0-9]+),([0-9]+)\]".*/\1 \2 \3 \4/' |
        awk '{print int(($1 + $3) / 2), int(($2 + $4) / 2)}'
}

# Waits until the screen has a part that the pattern describes, and prints its center.
find_part() {
    tries=0
    while [ "$tries" -lt 40 ]; do
        screen >"$parts"
        if grep -i -E "$1" "$parts" >"$parts.found"; then
            center <"$parts.found"
            return
        fi
        # A slow emulator says that a part of the system does not respond.
        if grep aerr_wait "$parts" >"$parts.found"; then
            # shellcheck disable=SC2046
            device shell input tap $(center <"$parts.found")
        fi
        tries=$((tries + 1))
        sleep 1
    done
    return 1
}
tap() {
    place="$(find_part "$1")" || fail "no $1 on the screen"
    # shellcheck disable=SC2086
    device shell input tap $place
}
# Waits until the app has heard what the pattern describes.
hears() {
    tries=0
    until has_heard "$1"; do
        tries=$((tries + 1))
        [ "$tries" -lt 60 ] || fail "the app did not hear $1"
        sleep 1
    done
    device shell run-as "$app" rm cache/told
    echo "ok $2"
}
hears_nothing() {
    [ -z "$(device shell run-as "$app" cat cache/told 2>/dev/null)" ] || fail "the app heard more"
    echo "ok $1"
}
open_app() {
    device shell am start -W -n "$app/dev.smudge.SmudgeActivity" >/dev/null
    await 60 'the app does not show' is_shown
}
# Presses the area of the app with this number, counted from the top.
press() {
    size="$(device shell wm size | tail -n 1 | tr -dc '0-9x')"
    height="${size#*x}"
    device shell input tap "$((${size%x*} / 2))" "$((height * (2 * $1 - 1) / 6))"
}
kill_app() { await 60 'the process goes on' has_ended; }
copies() { device shell run-as "$app" ls no_backup/smudge-files | tr -d '\r'; }
has_no_copies() { [ -z "$(copies)" ]; }
no_copies() { await 60 'a private copy stays' has_no_copies; }
has_heard() { device shell run-as "$app" cat cache/told 2>/dev/null | grep -q "$1"; }
# Goes back until the app is there again. The first time can close the keyboard.
goes_back() {
    device shell input keyevent KEYCODE_BACK
    tries=0
    until has_heard '^Cancelled$'; do
        tries=$((tries + 1))
        [ "$tries" -lt 60 ] || fail 'the screen stays'
        [ $((tries % 10)) -ne 0 ] || device shell input keyevent KEYCODE_BACK
        sleep 1
    done
}
mine="smudge-check-$(date +%s)-$$"
saved() { device shell ls /sdcard/Download | tr -d '\r' | grep "^$mine.*csv\$" || true; }

device shell pm clear "$app" >/dev/null 2>&1 || true
device install -r "$apk" >/dev/null
parts="$(mktemp)"
trap 'device shell rm -f "/sdcard/Download/$mine*.csv"; rm -f "$parts" "$parts.found"' EXIT

rows=200
is_whole() {
    found="$(device shell cat "'/sdcard/Download/$1'" | tr -d '\r' | grep -c ',7.5$' || true)"
    [ "$found" = "$rows" ] || fail "$1 has $found rows"
    echo "ok $1 is whole"
}
save_button='resource-id="(android:id/button1|com.android.documentsui:id/button1)"|text="save"'

open_app
device shell run-as "$app" sh -c "'echo $mine.csv >cache/name'"
press 1
tap "$save_button"
hears '^Saved$' 'a file is saved'
no_copies
name="$(saved)"
is_whole "$name"

press 1
find_part "$save_button" >/dev/null || fail 'no screen to save'
[ -n "$(copies)" ] || fail 'no private copy while the screen is open'
kill_app
echo 'ok the process has ended while the screen to save is open'
before="$(saved)"
tap "$save_button"
no_copies
new="$(saved | grep -v -x -F "$before" || true)"
[ -n "$new" ] || fail 'no second file'
is_whole "$new"
hears_nothing 'the app that has started afresh hears nothing of it'

press 1
find_part "$save_button" >/dev/null || fail 'no screen to save'
goes_back
hears '^Cancelled$' 'the person goes back'
no_copies

press 3
tap "text=\"$name\""
hears "^$name, $rows rows" 'the file is opened'
no_copies

press 3
find_part "text=\"$name\"" >/dev/null || fail 'no screen to open'
kill_app
echo 'ok the process has ended while the screen to open is there'
tap "text=\"$name\""
says_so() { device logcat -d -t 500 -s smudge:W | grep -q 'its request has ended'; }
await 60 'the log does not say that the request has ended' says_so
hears_nothing 'a choice that nobody waits for is dropped'
no_copies
press 1
find_part "$save_button" >/dev/null || fail 'the app does not go on'
goes_back
hears '^Cancelled$' 'the person goes back again'

large=300000000
device shell run-as "$app" sh -c "'yes 1234567,7.5 | head -c $large >cache/large.csv'"
device shell run-as "$app" sh -c "'echo $mine-large.csv >cache/name'"
large_size() { device shell stat -c %s "'/sdcard/Download/$mine-large.csv'" 2>/dev/null | tr -dc 0-9; }
press 1
tap "$save_button"
tries=0
size=0
while [ "${size:-0}" -eq 0 ]; do
    tries=$((tries + 1))
    [ "$tries" -lt 200 ] || fail 'nothing is written'
    size="$(large_size)"
done
device shell am force-stop "$app"
size="$(large_size)"
[ "$size" -lt "$large" ] || fail "the write was over before the process ended"
state="$(device shell run-as "$app" sh -c "'head -n 1 no_backup/smudge-files/to-*'" | tr -d '\r')"
[ "$state" = writing ] || fail "the journal says $state"
echo "ok the process has ended during the write, after $size bytes"
open_app
await 120 'a private copy stays' has_no_copies
wanted="$(device shell run-as "$app" md5sum cache/large.csv | cut -d ' ' -f 1)"
found="$(device shell md5sum "'/sdcard/Download/$mine-large.csv'" | cut -d ' ' -f 1)"
[ "$wanted" = "$found" ] || fail "the large file has $(large_size) bytes and is not whole"
echo 'ok the large file is whole after the next start'
device shell dumpsys activity permissions | grep -A3 'persistable' | grep -q "$mine" && fail 'the access stays'
echo KILLED_PASSED
