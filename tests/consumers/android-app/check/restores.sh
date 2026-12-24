#!/bin/sh
# Ends the app's process in the background, as Android does when it needs the
# memory, and checks that the app comes back with its text, its selection, its
# place in a list, its own bytes and a file in its own folder. It does so with a
# small state and with one that needs a file, also when Android keeps no
# activity in the background. An app that the person has ended starts afresh. It
# runs only on an emulator, because it clears the app's data and changes that
# setting, which it puts back.
# Usage: restores.sh SERIAL [APK]. Without an APK it builds the app.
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
    ( cd "$here/.." && SMUDGE_SCENE=restores CARGO_TARGET_DIR="$target/consumers" "$target/debug/cargo-smudge" smudge android build --target x86_64 )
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
told() { device shell run-as "$app" cat cache/told 2>/dev/null | tr -d '\r'; }
process() { device shell pidof "$app" | tr -d '\r'; }
files() { device shell run-as "$app" ls no_backup/smudge-state 2>/dev/null | tr -d '\r'; }
is_shown() { device shell dumpsys window | grep -q "mCurrentFocus=.* $app/"; }
# Android has the state of each activity of the app once all have stopped.
is_stopped() {
    device shell dumpsys activity activities | tr -d '\r' |
        awk -v app=" $app/" '/\* Hist / { mine = index($0, app) } mine && / state=/ && !/ state=(STOPPED|DESTROYED)/ { runs = 1 } END { exit runs }'
}
has_ended() {
    device shell am kill "$app"
    [ -z "$(process)" ]
}
# Opens the app as its icon does.
open_app() {
    device shell am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER \
        -n "$app/dev.smudge.SmudgeActivity" >/dev/null
}
# Opens it and waits until it tells the result.
opens() {
    device shell run-as "$app" rm -f cache/told
    open_app
    tries=0
    until [ -n "$(told)" ]; do
        tries=$((tries + 1))
        [ "$tries" -lt 60 ] || fail "the app says nothing where it should $1: $2"
        sleep 1
    done
    [ "$(told)" = "restore-check: $1" ] || fail "$2: $(told)"
    echo "ok $2"
}
hides() {
    await 60 'the app does not show' is_shown
    device shell input keyevent KEYCODE_HOME
    await 60 'the app does not stop' is_stopped
}
is_ended() { await 60 'the process goes on' has_ended; }

setting="$(device shell settings get global always_finish_activities | tr -d '\r')"
restore_setting() {
    if [ "$setting" = null ]; then
        device shell settings delete global always_finish_activities >/dev/null
    else
        device shell settings put global always_finish_activities "$setting"
    fi
}
trap restore_setting EXIT
device install -r "$apk" >/dev/null

for size in small large; do
    device shell pm clear "$app" >/dev/null
    [ "$size" = small ] || device shell run-as "$app" sh -c "'mkdir -p cache && touch cache/large'"
    opens fresh "the first start with a $size state"
    for time in first second; do
        hides
        is_ended
        opens pass "a $size state comes back the $time time"
    done
    if [ "$size" = small ]; then
        [ -z "$(files)" ] || fail 'a small state needs no file'
    else
        [ "$(files | wc -l)" -eq 1 ] || fail "the files are $(files)"
    fi
done

device shell settings put global always_finish_activities 1
hides
before="$(process)"
[ -n "$before" ] || fail 'the process ended without a reason'
device shell run-as "$app" rm cache/told
open_app
await 60 'the app does not show' is_shown
sleep 3
[ "$(process)" = "$before" ] || fail 'another process shows the app'
[ -z "$(told)" ] || fail 'the app started anew'
echo 'ok an app without an activity goes on where it was'
hides
is_ended
opens pass 'the state comes back without an activity in the background'
restore_setting

hides
is_ended
# Android 10 still lists the task without an activity in it.
has_no_activity() { ! device shell am stack list | grep -q "topActivity=ComponentInfo{$app/"; }
has_no_files() { [ -z "$(files)" ]; }
task="$(device shell am stack list | tr -d '\r' |
    awk -v app="$app/" '/^[A-Za-z]*(Stack|Task) id=/ { sub(/.* id=/, ""); id = $1 } index($0, "taskId=") && index($0, app) { print id; exit }')"
[ -n "$task" ] || fail 'the app has no task'
[ -n "$(files)" ] || fail 'the large state has no file'
device shell am stack remove "$task"
await 60 'the activity stays' has_no_activity
opens fresh 'the person has removed the app, which starts afresh'
await 60 'a removed app leaves its file' has_no_files
echo 'ok the file of the removed app is gone'
echo RESTORES_PASSED
