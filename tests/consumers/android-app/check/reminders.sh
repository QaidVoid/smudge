#!/bin/sh
# Schedules a notification for every day and lets Android post it while the app
# has no process. It sets the clock and the time zone, restarts the device and
# installs the app again, taps on what appears, and turns a channel off in the
# settings. It runs only on an emulator with root access, whose clock it leaves
# in another year.
# Usage: reminders.sh SERIAL [APK]. Without an APK it builds the app.
set -eu
serial="$1"
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../../.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"
adb="$ANDROID_HOME/platform-tools/adb"
app=dev.smudge.consumer
library=libconsumer_android_app.so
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
    ( cd "$here/.." && SMUDGE_SCENE=notes CARGO_TARGET_DIR="$target/consumers" "$target/debug/cargo-smudge" smudge android build --target x86_64 )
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
booted() { [ "$(device shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ]; }
# The connection breaks while adb starts anew, so this asks again.
is_root() {
    [ "$(device shell id -u 2>/dev/null | tr -d '\r')" = 0 ] || {
        device root >/dev/null 2>&1 || true
        false
    }
}
become_root() {
    await 60 'the emulator gives no root access' is_root
}
# Sets the local time, written as MMDDhhmmYYYY.ss.
clock() { device shell date "$1" >/dev/null; }

told() { device shell run-as "$app" cat cache/told 2>/dev/null | tr -d '\r'; }
has_told() { [ "$(told)" = "$1" ]; }
# Waits until the app has heard this, and nothing else.
hears() {
    await 60 "the app did not hear $1" has_told "$1"
    sleep 1
    has_told "$1" || fail "the app heard more than $1: $(told)"
    device shell run-as "$app" rm cache/told
    echo "ok $2"
}
is_shown() { device shell dumpsys window | grep -q "mCurrentFocus=.* $app/"; }
open_app() {
    device shell am start -W -n "$app/dev.smudge.SmudgeActivity" >/dev/null
    await 60 'the app does not show' is_shown
}
# Has the app carry out one line, which src/notes.rs reads. The app cannot read
# a file that root wrote.
wish() {
    echo "$1" | device shell "run-as $app sh -c 'cat >cache/wish'"
    device shell input tap 400 900
}
pid() { device shell pidof "$app" | tr -d '\r'; }
has_ended() {
    device shell am kill "$app"
    [ -z "$(pid)" ]
}
kill_app() {
    device shell input keyevent KEYCODE_HOME
    await 60 'the process goes on' has_ended
}

# The time of each alarm that the app has, in milliseconds.
alarms() {
    device shell dumpsys alarm | tr -d '\r' |
        sed -n -E "s/.*RTC_WAKEUP #[0-9]+: Alarm\{.*[wW]hen ([0-9]+) .*$app\}.*/\1/p"
}
has_alarm() { [ "$(alarms)" = "$1" ]; }
has_no_alarm() { [ -z "$(alarms)" ]; }
is_disabled() { ! is_enabled; }
# Waits until there is one alarm, at this local time.
alarm_at() {
    wanted="$(device shell date -d "'$1'" +%s | tr -d '\r')000"
    await 60 "$2: there is no single alarm at $wanted" has_alarm "$wanted"
    echo "ok $2"
}
# How long Android may hold that alarm back.
window() {
    device shell dumpsys alarm | tr -d '\r' |
        awk '/RTC_WAKEUP #/ { mine = index($0, "'"$app"'}") } mine && match($0, /window=[^ ]*/) { print substr($0, RSTART + 7, RLENGTH - 7); exit }'
}
# The next nine o'clock on the device's own clock.
next_nine() {
    device shell 'now=$(date +%s); [ "$(date +%H)" -lt 9 ] || now=$((now + 86400)); date -d "@$now" "+%Y-%m-%d 09:00"' | tr -d '\r'
}
# The local minute in which the notification with this id was posted.
posted() {
    device shell dumpsys notification --noredact | tr -d '\r' >"$dump"
    millis="$(awk -v key="|$1|" '
        /NotificationRecord\(/ { mine = index($0, "pkg='"$app"'") && index($0, key) }
        mine && /^ *mUpdateTimeMs=/ { split($0, part, "="); print part[2] + 0; exit }
        /mArchive|Snoozed notifications/ { exit }
    ' "$dump")"
    [ -z "$millis" ] || device shell date -d "@$((millis / 1000))" "'+%Y-%m-%d %H:%M'" | tr -d '\r'
}
is_posted() { [ -n "$(posted "$1")" ]; }
is_posted_on() { posted "$1" | grep -q "^$2"; }
is_enabled() {
    device shell dumpsys package "$app" | sed -n '/enabledComponents:/,/^ *$/p' | grep -q dev.smudge.Reminders
}

# Taps on the first part of the screen that the pattern describes.
tap() {
    tries=0
    while [ "$tries" -lt 40 ]; do
        device exec-out uiautomator dump /dev/tty 2>/dev/null | sed 's/<node/\n<node/g' >"$parts"
        place="$(grep -E "$1" "$parts" | head -n 1 |
            sed -E 's/.*bounds="\[([0-9]+),([0-9]+)\]\[([0-9]+),([0-9]+)\]".*/\1 \2 \3 \4/' |
            awk '{print int(($1 + $3) / 2), int(($2 + $4) / 2)}')"
        if [ -n "$place" ]; then
            # shellcheck disable=SC2086
            device shell input tap $place
            return
        fi
        tries=$((tries + 1))
        sleep 1
    done
    fail "no $1 on the screen"
}
tap_note() {
    device shell cmd statusbar expand-notifications
    tap "text=\"Note $1\""
}

parts="$(mktemp)"
dump="$(mktemp)"
trap 'rm -f "$parts" "$dump"' EXIT
level="$(device shell getprop ro.build.version.sdk | tr -d '\r')"
become_root
device shell pm clear "$app" >/dev/null 2>&1 || true
device install -r "$apk" >/dev/null
device shell settings put global auto_time 0
device shell settings put global auto_time_zone 0
device shell cmd alarm set-timezone Europe/Berlin >/dev/null
clock 032612002027.00
open_app
[ -z "$(alarms)" ] || fail 'an app without a schedule has an alarm'
is_enabled && fail 'the receiver is on without a schedule'

if [ "$level" -ge 33 ]; then
    wish 'send now'
    hears 'Err(NotAllowed)' 'the app hears that nothing is allowed'
    wish 'daily day 9 0'
    hears 'Err(NotAllowed)' 'the schedule says so too'
    alarm_at '2027-03-27 09:00' 'it is kept all the same'
    clock 032709302027.00
    sleep 5
    is_posted day && fail 'a notification without a permission'
    clock 032612002027.00
    device shell pm grant "$app" android.permission.POST_NOTIFICATIONS
fi
wish 'send now nowhere'
hears 'Err(UnknownChannel)' 'the app hears of a channel that it did not declare'
wish 'send now nameless'
hears 'Err(UnknownChannel)' 'one without a name is not declared'
device logcat -d -s smudge:E | grep -q "the channel 'nameless' needs" || fail 'nothing tells about its name'
wish 'daily day 24 0'
hears 'Err(NoSuchTime)' 'the app hears of a time that no day has'
wish 'cancel day'
hears asked 'the schedule is taken back'
await 60 'an alarm outlives its schedule' has_no_alarm
await 60 'the receiver outlives the schedule' is_disabled

wish 'daily day 12 0'
hears 'Ok(())' 'a notification is scheduled'
wish 'daily day 9 0'
hears 'Ok(())' 'the same one at another time takes its place'
alarm_at '2027-03-27 09:00' 'there is one alarm for both'
if [ "$level" -lt 31 ]; then longest=0; else longest=+1h0m0s0ms; fi
[ "$(window)" = "$longest" ] || fail "the alarm can wait for $(window) and not for $longest"
echo "ok it can wait for $longest"
is_enabled || fail 'the receiver is off'

clock 032708592027.00
sleep 5
alarm_at '2027-03-27 09:00' 'a change of the clock leaves one alarm'
is_posted day && fail 'a notification before its time'
kill_app
device shell 'input keyevent KEYCODE_SLEEP; dumpsys battery unplug; dumpsys deviceidle enable; dumpsys deviceidle force-idle deep' >/dev/null
[ "$(device shell dumpsys deviceidle get deep | tr -d '\r')" = IDLE ] || fail 'the device does not sleep'
await 200 'the alarm posts nothing' is_posted day
echo "ok a notification comes while the device sleeps and the app has no process, at $(posted day)"
[ -n "$(pid)" ] || fail 'no process is left to look at'
device shell cat "/proc/$(pid)/maps" >"$dump"
grep -q '/' "$dump" || fail 'the memory of the process cannot be read'
grep -q "$library" "$dump" && fail 'the process has loaded the library of the app'
echo 'ok the process that posted it has not loaded the library'
alarm_at '2027-03-28 09:00' 'the next alarm is on the day with 23 hours'
device shell 'dumpsys deviceidle unforce; dumpsys battery reset; input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard' >/dev/null
sleep 2

device shell am kill "$app"
tap_note day
hears 'tapped day' 'a tap starts the app, which learns the id'
is_gone() { ! is_posted day; }
await 60 'a notification outlives the tap' is_gone
kill_app
device shell am start -W -n "$app/dev.smudge.SmudgeActivity" -a dev.smudge.notification.TAPPED -i day -f 0x10100000 >/dev/null
sleep 3
[ -z "$(told)" ] || fail 'the list of recent apps repeats a tap'
echo 'ok the list of recent apps repeats no tap'
wish 'send now other'
hears 'Ok(())' 'a notification is sent'
tap_note now
hears 'tapped now' 'a tap reaches the app that is open'

kill_app
clock 032812012027.00
sleep 8
is_posted day && fail 'a notification that is more than three hours late'
alarm_at '2027-03-29 09:00' 'a day that is over is left out'
clock 032911302027.00
await 60 'nothing comes within three hours' is_posted_on day '2027-03-29 11:30'
echo 'ok a late one comes within three hours'
device shell cmd alarm set-timezone America/New_York >/dev/null
alarm_at '2027-03-30 09:00' 'another time zone has the same time of the day'

device install -r "$apk" >/dev/null
sleep 8
alarm_at '2027-03-30 09:00' 'an update leaves one alarm'
device reboot
is_away() { ! booted; }
await 60 'the emulator does not restart' is_away
device wait-for-device
await 200 'the emulator does not start again' booted
become_root
sleep 30
device shell cat "/proc/$(pid)/maps" 2>/dev/null | grep -q "$library" && fail 'the start of the device loads the library'
# The emulator takes the time from its host again when it starts.
alarm_at "$(next_nine)" 'a restart leaves one alarm'
device shell am force-stop "$app"
open_app
alarm_at "$(next_nine)" 'the next start of the app brings back what a forced stop ended'

device shell am start -W -a android.settings.CHANNEL_NOTIFICATION_SETTINGS --es android.provider.extra.APP_PACKAGE "$app" --es android.provider.extra.CHANNEL_ID other >/dev/null
sleep 3
tap 'resource-id="[^"]*(switch_bar|main_switch_bar|switch_widget)"'
sleep 1
open_app
wish 'send now other'
hears 'Err(ChannelOff)' 'the app hears that the person has turned a channel off'
device shell am force-stop "$app"
open_app
wish 'send now other'
hears 'Err(ChannelOff)' 'it stays off when the next start declares it again'
wish 'urgent other'
hears asked 'the app declares it as urgent'
wish 'send now other'
hears 'Err(ChannelOff)' 'it stays off then too'
wish 'cancel day'
hears asked 'the schedule is cancelled'
await 60 'an alarm outlives its schedule' has_no_alarm
await 60 'the receiver outlives the schedule' is_disabled
echo REMINDERS_PASSED
