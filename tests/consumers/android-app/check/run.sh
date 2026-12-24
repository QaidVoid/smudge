#!/bin/sh
# Builds the app and its checks, installs both on one device and prints what
# they found.
# Usage: run.sh SERIAL [--pixels | --scroll SECONDS | --cards SECONDS |
# --idle SECONDS | --motion SECONDS | --chart SECONDS | --around | --hands |
# --looks | --language | --services | --reader | --menu | --typing COUNT |
# --edits | --quiet | --bridge | --permissions | --files | --hosted | --slots |
# --step | --surfaces | --tenth SECONDS] [--release | --built].
# run.sh --build only builds both for an emulator, which needs no device, and a
# run with --built takes what is there. A check that does not end in its time
# has failed, and the run stops with it.
# The tools come from ANDROID_HOME and JAVA_HOME, as for `cargo smudge android
# build`. With --pixels it compares pages of cells with the CPU renderer. An
# emulator has to keep its own density for that, because the one of Android 10
# rounds a picture with an opacity one shade too far at a density of 420. With
# --scroll or --cards it measures the memory and the frames of a list of text
# or of cards that scrolls. With --idle it counts what wakes an app that has
# nothing to do, and with --motion the refreshes that a moving list misses.
# With --chart it looks for pauses in a chart that gets sixty samples a second
# and for frames that no sample caused.
# With --around it compares the insets, the size of text and the way of the
# back action with what Android says. On an emulator it changes the font scale
# for that and puts it back, and a phone keeps its own. With --hands a view
# inside the app gives a finger up, which has to scroll the list behind it, a
# touchpad scrolls the list and drags on it, the scrollbar comes and goes with
# the finger, a wheel scrolls the list both ways and the mouse pointer has the
# icons that the app asks for. With --looks it changes the dark
# theme, the animations and the contrast of the system while the app runs, and
# sets them to Android's own values at the end, which runs only on an emulator.
# With --language it changes the languages and the clock of the system, on an
# emulator too, the language of the app alone and the keyboard, and sets them
# back also when it is interrupted.
# With --services it checks the
# clipboard, links, a screen that stays on and what a finger feels, which runs
# only on an emulator, and one without a mail app, and takes a debug build. With --reader it reads the app as a screen reader
# does and acts in it, which takes a debug build. With --menu it opens the menu over the fields of
# the app and over an EditText with a finger, and compares when it opens, what
# it holds and what each item does. It also selects text outside of a field, and
# runs only on an emulator too. With --typing it sends as many random sequences
# of calls to the fields of the app and to an EditText, and compares them,
# which takes a debug build, because a release build renames the classes. On an
# emulator it also copies, cuts and pastes as the panel of a keyboard does.
# With --edits it times edits of a long text in the app and in an EditText. In a
# release build the app may take no longer, and a debug build only reports the
# times. With --quiet a keyboard of its own types words, which the log must not
# hold, and that keyboard takes the place of the system's meanwhile. With
# --bridge the app calls Java code of its own while the activity comes and goes,
# on an emulator too. With --permissions it presses the buttons of Android's
# dialogs and takes a permission from the app, which runs only on an emulator
# and clears the app's data. With --files it saves, opens and shares files, with
# a provider of its own in the place of the system's, and ends the app at each
# step of a save, which takes a debug build. killed.sh does so with the system's
# screens. With --hosted views of Android stand in a list of the app, which
# takes a debug build too. With --slots it goes through such views with the keys
# and as a screen reader. With --step it flings such a list, compares where the
# views are in every picture with where the app drew their rows, and checks that
# against copies of the window. With --surfaces it does so with a SurfaceView in
# every fourth row and measures on the screen how far their surfaces are behind.
# Both take a debug build. With --tenth it flings a list with a view in every
# tenth row and counts the refreshes that it misses, for a phone with a release
# build. Otherwise it checks the life of the app and turns the screen, which
# suits an emulator.
# tests/gates.sh runs none. After a change to how or when SmudgeView draws, run
# the script without an option too, besides the option that belongs to the
# change. After one to how the frames or the views of Android come to the
# screen, run it with --step as well.
set -eu
serial="$1"
shift
check=.Check
extras=
limit=600
case "${1:-}" in
    --pixels)
        extras='-e pixels 1'
        limit=480
        shift
        ;;
    --scroll)
        extras="-e scroll $2"
        limit=$(($2 + 240))
        shift 2
        ;;
    --cards)
        extras="-e cards 1 -e scroll $2"
        limit=$(($2 + 240))
        shift 2
        ;;
    --idle | --motion | --chart)
        check=.Pace
        extras="-e scene ${1#--} -e seconds $2"
        limit=$(($2 + 240))
        shift 2
        ;;
    --around)
        check=.Around
        limit=240
        shift
        ;;
    --looks)
        check=.Looks
        limit=360
        shift
        ;;
    --language)
        check=.Language
        shift
        ;;
    --hands)
        check=.Hands
        limit=240
        shift
        ;;
    --services)
        check=.Services
        limit=480
        shift
        ;;
    --reader)
        check=.Reader
        limit=480
        shift
        ;;
    --menu)
        check=.Menus
        shift
        ;;
    --typing)
        check=.Typing
        extras="-e count $2"
        shift 2
        ;;
    --edits)
        check=.Typing
        extras='-e edits 1'
        shift
        ;;
    --quiet)
        check=.Typing
        extras='-e quiet 1'
        limit=120
        shift
        ;;
    --bridge)
        check=.Bridge
        limit=360
        shift
        ;;
    --permissions)
        check=.Permissions
        extras='-e part asks'
        limit=480
        shift
        ;;
    --files)
        check=.Exports
        limit=180
        shift
        ;;
    --step | --surfaces)
        check=.Step
        extras="-e scene ${1#--} -e seconds 12"
        limit=240
        shift
        ;;
    --tenth)
        check=.Step
        extras="-e scene tenth -e seconds $2"
        limit=$(($2 + 240))
        echo "Unlock the phone, leave it alone for $2 seconds once the list moves, and watch whether each narrow blue bar and the wide blue field beside it move as one piece."
        shift 2
        ;;
    --hosted)
        check=.Hosted
        limit=600
        shift
        ;;
    --slots)
        check=.Slots
        shift
        ;;
esac
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../../.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}/consumers"
tools="$(printf '%s\n' "$ANDROID_HOME"/build-tools/* | sort -V | tail -n 1)"
platform="$ANDROID_HOME/platforms/android-36/android.jar"
adb="$ANDROID_HOME/platform-tools/adb"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
work="$target/android-check"
build() {
    cargo build -q --manifest-path "$root/Cargo.toml" -p cargo-smudge
    cp "$root/Cargo.lock" "$here/../Cargo.lock"
    ( cd "$here/.." && CARGO_TARGET_DIR="$target" "${CARGO_TARGET_DIR:-$root/target}/debug/cargo-smudge" smudge android build --target "$abi" "$@" )
    rm -rf "$work"
    mkdir -p "$work/classes"
    "$tools/aapt2" compile -o "$work/res.zip" --dir "$here/res"
    "$tools/aapt2" link -o "$work/raw.apk" -I "$platform" --manifest "$here/AndroidManifest.xml" "$work/res.zip"
    "$JAVA_HOME/bin/javac" --release 17 -Xlint:all -Werror -cp "$platform" -d "$work/classes" "$here"/*.java
    find "$work/classes" -name '*.class' -exec "$JAVA_HOME/bin/java" -cp "$tools/lib/d8.jar" com.android.tools.r8.D8 --min-api 29 --lib "$platform" --output "$work" {} +
    "$JAVA_HOME/bin/jar" --update --no-manifest --file "$work/raw.apk" -C "$work" classes.dex
    "$tools/zipalign" -f 4 "$work/raw.apk" "$work/aligned.apk"
    "$JAVA_HOME/bin/java" -jar "$tools/lib/apksigner.jar" sign --ks "$data/cargo-smudge/debug.keystore" --ks-pass pass:android --out "$work/check.apk" "$work/aligned.apk"
}
if [ "$serial" = --build ]; then
    abi=x86_64
    build
    exit
fi
profile=debug
[ "${1:-}" = --release ] && profile=release
if [ "$check" = .Exports ] && [ "$profile" = release ]; then
    echo '--files takes a debug build, because a release build renames the classes'
    exit 1
fi
qemu="$("$adb" -s "$serial" shell 'getprop ro.boot.qemu; getprop ro.kernel.qemu' | tr -d '\r\n')"
if [ "$check" = .Permissions ] && [ -z "$qemu" ]; then
    echo 'the check of permissions runs only on an emulator' >&2
    exit 1
fi
if [ "$check" = .Language ] && [ -z "$qemu" ]; then
    echo 'the check of the language changes the one of the system, so it runs only on an emulator' >&2
    exit 1
fi
if [ "$check" = .Looks ] && [ -z "$qemu" ]; then
    echo 'the check of looks changes settings of the system, so it runs only on an emulator' >&2
    exit 1
fi
case "$("$adb" -s "$serial" shell getprop ro.product.cpu.abi | tr -d '\r')" in
    x86_64) abi=x86_64 ;;
    *) abi=arm64-v8a ;;
esac

[ "${1:-}" = --built ] || build "$@"
"$adb" -s "$serial" install -r "$target/android/$profile/consumer-android-app.apk" >/dev/null
"$adb" -s "$serial" install -r "$work/check.apk" >/dev/null
if [ "$extras" = '-e quiet 1' ]; then
    keys=dev.smudge.consumer.check/.Keys
    trap '"$adb" -s "$serial" shell ime reset >/dev/null' EXIT
    "$adb" -s "$serial" shell ime enable "$keys"
    "$adb" -s "$serial" shell ime set "$keys"
fi
if [ "$check" = .Language ]; then
    speak() {
        checks="$("$adb" -s "$serial" shell pm path dev.smudge.consumer.check | tr -d '\r')"
        "$adb" -s "$serial" shell "CLASSPATH=${checks#package:} app_process / dev.smudge.consumer.check.Speak ${1:-}"
    }
    spoken="$(speak | tr -d '\r')"
    clock="$("$adb" -s "$serial" shell settings get system time_12_24 | tr -d '\r')"
    keyboard="$("$adb" -s "$serial" shell settings get secure default_input_method | tr -d '\r')"
    app=dev.smudge.consumer
    alone="$("$adb" -s "$serial" shell "cmd locale get-app-locales $app --user 0" 2>/dev/null | tr -d '\r' | sed -n 's/.*\[\(.*\)\].*/\1/p')"
    before() {
        speak "$spoken"
        "$adb" -s "$serial" shell ime set "$keyboard" >/dev/null
        "$adb" -s "$serial" shell "cmd locale set-app-locales $app --user 0 --locales $alone" >/dev/null 2>&1 || true
        case "$clock" in
            null) "$adb" -s "$serial" shell settings delete system time_12_24 ;;
            *) "$adb" -s "$serial" shell settings put system time_12_24 "$clock" ;;
        esac
    }
    trap before EXIT
    trap 'exit 1' HUP INT TERM
fi
# Waits up to so many seconds until a command succeeds.
await() {
    tries="$1"
    shift
    until "$@"; do
        tries=$((tries - 1))
        [ "$tries" -gt 0 ] || return 1
        sleep 1
    done
}
is_root() { [ "$("$adb" -s "$serial" shell id -u 2>/dev/null | tr -d '\r')" = 0 ]; }
# An emulator with Android 10 lets only root switch the dark theme.
if [ "$check" = .Looks ] && [ "$("$adb" -s "$serial" shell getprop ro.build.version.sdk | tr -d '\r')" = 29 ]; then
    "$adb" -s "$serial" root
    await 60 is_root
fi
# A dialog that stays open would keep every later check from the screen.
if [ "$check" = .Permissions ]; then
    trap '"$adb" -s "$serial" shell am force-stop com.android.permissioncontroller' EXIT
fi
since="$("$adb" -s "$serial" shell "date +'%m-%d %H:%M:%S.000'" | tr -d '\r')"
told() { "$adb" -s "$serial" logcat -d -T "$since" -s smudge-check:V smudge:V; }
run() {
    "$adb" -s "$serial" shell timeout "$limit" am instrument -w "$@" "dev.smudge.consumer.check/$check" | tee "$work/result"
    if ! grep -q 'INSTRUMENTATION_CODE' "$work/result"; then
        echo "FAILED: the check did not end in $limit seconds"
        "$adb" -s "$serial" shell am force-stop dev.smudge.consumer
        told
        exit 1
    fi
    grep -q 'result=PASSED' "$work/result"
}
passed=yes
has_no_task() { ! "$adb" -s "$serial" shell dumpsys activity activities | grep -q 'A=[0-9:]*dev.smudge.consumer'; }
# Clears the data of the app and waits until its task is gone. When a page of
# the settings lies in that task, this takes longer than a second, and Android
# then ends whatever process the app has.
clear() {
    "$adb" -s "$serial" shell pm clear dev.smudge.consumer >/dev/null
    if ! await 30 has_no_task; then
        echo 'the task of the app outlives its data'
        passed=no
    fi
}
[ "$check" != .Permissions ] || clear
run $extras || passed=no
if [ "$check" = .Permissions ]; then
    app=dev.smudge.consumer
    clear
    run -e part once || passed=no
    has_microphone() { "$adb" -s "$serial" shell dumpsys package "$app" | grep -q 'RECORD_AUDIO: granted=true'; }
    lost_microphone() { ! has_microphone; }
    if ! await 120 lost_microphone; then
        echo 'what was allowed once does not end'
        passed=no
    fi
    "$adb" -s "$serial" shell pm grant "$app" android.permission.CAMERA
    "$adb" -s "$serial" shell am start -W -n "$app/dev.smudge.SmudgeActivity" >/dev/null
    "$adb" -s "$serial" shell pidof "$app" >/dev/null || passed=no
    "$adb" -s "$serial" shell pm revoke "$app" android.permission.CAMERA
    has_ended() { ! "$adb" -s "$serial" shell pidof "$app"; }
    if ! await 30 has_ended; then
        echo 'the app outlived a permission that it lost'
        passed=no
    fi
    run -e part after || passed=no
    if [ "$("$adb" -s "$serial" shell getprop ro.build.version.sdk | tr -d '\r')" -ge 30 ]; then
        place=android.permission.ACCESS_COARSE_LOCATION
        "$adb" -s "$serial" shell pm grant "$app" "$place"
        run -e part granted || passed=no
        "$adb" -s "$serial" shell pm revoke "$app" "$place"
        "$adb" -s "$serial" shell pm clear-permission-flags "$app" "$place" user-set user-fixed
        run -e part forgets || passed=no
    fi
fi
# Ends the app at one point of a save, until it has met that point.
ends() {
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        run -e point "$1" -e part ends && return 1
        run -e point "$1" -e part follows && return
        grep -q 'FAILED: AGAIN' "$work/result" || return 1
    done
    return 1
}
if [ "$check" = .Exports ]; then
    check=.Ended
    for point in chosen asked open half last written away newer; do
        ends "$point" || passed=no
    done
    for point in away newer; do
        ends "$point" || passed=no
        run -e point "$point" -e part later || passed=no
    done
fi
told
[ "$passed" = yes ]
if [ "$extras" = '-e quiet 1' ]; then
    "$adb" -s "$serial" logcat -d -T "$since" -b all >"$work/log"
    if grep -i -E 'quixotry|zyzzyva' "$work/log"; then
        echo 'the log holds what was typed'
        exit 1
    fi
    echo "none of $(wc -l <"$work/log") lines of the log holds what was typed"
fi
