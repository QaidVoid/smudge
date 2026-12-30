#!/bin/sh
# The consumers in this directory stand outside the workspace and pin down the
# cargo feature unification the font and accessibility features rely on: a
# direct smudge-widgets consumer finds a font with its defaults, a font enabled
# by another dependency reaches the facade, a library that forwards the font
# choice builds on native and wasm, the machine's fonts alone draw text, the
# app's own fonts alone draw text and build on wasm, a headless build needs no
# window, an app with strict arguments of its own runs without a window where
# the environment asks for it, an app in a host program links no window system, every configuration
# the small-binary guide documents builds on native, the bundled-font and
# app-font ones build on wasm, wasm with system fonts alone fails, an app that
# forbids unsafe code checks for Android, so does an app with a crate that
# brings Android parts and one with ads, a window from another crate shows an app through public
# items only, an app uses a Wayland protocol of its own, the windows of an app on
# Linux load no library of a window system, also in a build for Wayland alone and
# in one for X11 alone, a static program refuses the features that load a library,
# and a build with no font source fails instead of drawing no text. An app in two
# languages builds on native and wasm, and one without the feature for them
# does not carry their crate. One builds and matches every
# pointer event as an application crate does, and one has a text editor of its
# own that input methods read and edit. A tool shows
# every kind of dialog for shell scripts, and its tests read what it prints.
# Another is a small Wayland compositor
# that draws its title bars through the `embed` feature. It needs the pixman
# and xkbcommon development files and is skipped without them, except in CI.
# Its window opens on a headless desktop, which needs labwc and bwrap and is
# skipped without them, as are the app with a protocol of its own and the one
# whose windows load no library. The check
# also reads the IR of generic reactive and text code compiled in an
# application crate, which must reach the runtime and the text system through
# calls into the core and the text crate and never address their thread-locals,
# because a hot patch built from that crate would otherwise carry empty copies
# of its own. Only `runner-probe` is not built here, because it runs on Windows and
# macOS alone, where a workflow of its own starts it. Run it from anywhere.
set -e
# A relative target directory would resolve inside each consumer, so make
# it absolute against the caller's directory first.
case "${CARGO_TARGET_DIR:-}" in
    "" | /*) ;;
    *) CARGO_TARGET_DIR="$(pwd)/$CARGO_TARGET_DIR" ;;
esac
cd "$(dirname "$0")"
root="$(cd ../.. && pwd)"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}/consumers"
mkdir -p "$CARGO_TARGET_DIR"
log="$CARGO_TARGET_DIR/consumer.log"

# Start every consumer from the workspace's resolved versions, so a new
# upstream release cannot change what the gate builds.
for dir in */; do
    cp "$root/Cargo.lock" "$dir/Cargo.lock"
done

# The real Android tools take a while, so they pack an app beside the other
# steps, in a build directory of their own.
android="${ANDROID_HOME:-}"
lacking() {
    [ -d "$android/platforms/android-36" ] || echo 'ANDROID_HOME names no SDK with the platform 36'
    ls -d "$android"/build-tools/*/aapt2 > /dev/null 2>&1 || echo 'the SDK has no build tools'
    [ -d "${ANDROID_NDK_HOME:-}" ] || ls -d "$android"/ndk/*/ > /dev/null 2>&1 || echo 'there is no NDK'
    [ -x "${JAVA_HOME:-}/bin/javac" ] || command -v javac > /dev/null || echo 'there is no JDK'
    [ -d "$(rustc --print target-libdir --target aarch64-linux-android)" ] || echo 'rustup has no target aarch64-linux-android'
}
lack="$(lacking)"

# The numbers of a process and of everything it started.
tree() {
    echo "$1"
    for each in $(pgrep -P "$1" || :); do
        tree "$each"
    done
}
# A build beside the other steps would outlive a check that fails before it
# waits for it.
packing=
trap '[ -z "$packing" ] || kill $(tree "$packing") 2> /dev/null || :' EXIT
trap 'exit 130' HUP INT TERM
if [ -z "$lack" ]; then
    (
        export CARGO_TARGET_DIR="${CARGO_TARGET_DIR%/consumers}"
        android-parts/check/run.sh && android-ads/check/run.sh
    ) > "$CARGO_TARGET_DIR/android-parts.log" 2>&1 &
    packing=$!
fi

expect_fail() {
    expect_refusal 'smudge-text has no font source' "$@"
}

# Runs a build that must fail and say the first argument.
expect_refusal() {
    reason="$1"
    name="$2"
    shift 2
    if "$@" 2>"$log"; then
        echo "$name built, but it must fail" >&2
        exit 1
    fi
    grep -q "$reason" "$log" || {
        echo "$name failed for another reason:" >&2
        cat "$log" >&2
        exit 1
    }
}

echo 'consumer: smudge-widgets defaults provide fonts'
( cd widgets-fonts && cargo test -q )

echo 'consumer: a font from another dependency reaches the facade'
( cd fonts-from-elsewhere && cargo test -q )

echo 'consumer: the machine'"'"'s fonts alone draw text'
( cd system-fonts-only && cargo test -q )

echo 'consumer: the app'"'"'s own fonts alone draw text'
( cd app-fonts-only && cargo test -q && cargo check -q --target wasm32-unknown-unknown )

check_headless() {
    target="$1"
    shift
    headless_deps="$(cd headless && cargo tree --edges normal --prefix none "$@")"
    if printf '%s\n' "$headless_deps" | grep -Eq '^(smudge-platform|winit) v'; then
        echo "the headless consumer depends on the window stack on $target" >&2
        exit 1
    fi
}

echo 'consumer: a headless build needs no window or dock serialization dependency'
( cd headless && cargo check -q )
check_headless native
if printf '%s\n' "$headless_deps" | grep -Eq '^serde(_core|_derive)? v'; then
    echo 'the headless consumer depends on serde without opting in' >&2
    exit 1
fi

echo 'consumer: an app runs without a window from its own binary'
( cd headless-cli && cargo build -q --no-default-features && cargo build -q )
if (cd headless-cli && cargo tree --edges normal --prefix none) | grep -q '^smudge-test v'; then
    echo 'the app that runs without a window depends on smudge-test' >&2
    exit 1
fi
windowless="$CARGO_TARGET_DIR/windowless"
run_windowless() {
    rm -rf "$windowless"
    mkdir -p "$windowless"
    printf '%s' "$2" > "$windowless/script.txt"
    env -u DISPLAY -u WAYLAND_DISPLAY -u WAYLAND_SOCKET \
        SMUDGE_HEADLESS_SCRIPT="$windowless/script.txt" \
        SMUDGE_HEADLESS_SNAP="$windowless/app.png" \
        SMUDGE_HEADLESS_TREE="$windowless/tree.json" \
        "$CARGO_TARGET_DIR/debug/consumer-headless-cli" "--mode=$1" > "$windowless/said" 2>&1
}
expect_windowless() {
    run_windowless "$1" "$2" || {
        cat "$windowless/said" >&2
        exit 1
    }
    head -c 4 "$windowless/app.png" | grep -q PNG && grep -q "$3" "$windowless/tree.json" \
        && grep -qx "mode $1" "$windowless/said" || {
        echo "the app in the mode $1 did not write what its window shows" >&2
        exit 1
    }
}
expect_windowless run 'press role:button[Greet]' '"value": "Hello"'
expect_windowless view 'press role:button[Greet]' '"value": "Hello"'
expect_windowless frames '' '"value": "Changed at 2"'
grep -qx 'before 0, after 0, before 1, after 1, before 2, after 2, before 3, after 3' "$windowless/said" || {
    echo 'the frame script ran other attempts than 0 to 3' >&2
    exit 1
}
if run_windowless endless '' || ! grep -q 'within 10000 attempts' "$windowless/said"; then
    echo 'a frame script without an end must fail' >&2
    exit 1
fi

echo 'consumer: grid layout is left out unless the app names it'
for target in x86_64-unknown-linux-gnu aarch64-linux-android wasm32-unknown-unknown; do
    grid_features="$(cd headless && cargo tree --edges normal,features --prefix none --target "$target" \
        --features smudge/window,smudge/a11y,smudge/devtools,smudge/image,smudge/system-fonts)"
    if printf '%s\n' "$grid_features" | grep -Eq '^(smudge-core|smudge-widgets) feature "grid"'; then
        echo "a crate of smudge turns grid layout on by itself on $target" >&2
        exit 1
    fi
done

echo 'consumer: an app in a host program links no window system on Linux'
( cd headless && RUSTFLAGS="-D warnings" cargo check -q --features smudge/embed )
neutral=smudge/embed,smudge/a11y,smudge/gpu,smudge/devtools,smudge/hot-reload
( cd headless && RUSTFLAGS="-D warnings" cargo check -q --features "$neutral" )
embed_deps="$(cd headless && cargo tree --edges normal --prefix none --target x86_64-unknown-linux-gnu --features "$neutral")"
if printf '%s\n' "$embed_deps" | grep -E '^(arboard|softbuffer|tiny-xlib|wayland-client|winit|x11-dl|x11rb) v'; then
    echo 'the embedded consumer depends on the window stack' >&2
    exit 1
fi

echo 'consumer: dock serialization is opt-in on native and wasm'
( cd headless && cargo test -q --features serde && cargo check -q --tests --features serde --target wasm32-unknown-unknown )

echo 'consumer: an app in two languages builds on native and wasm'
( cd languages && cargo test -q && cargo check -q --target wasm32-unknown-unknown )
if (cd guide-app && cargo tree --edges normal --prefix none) | grep -q '^smudge-locale v'; then
    echo 'an app that names no languages depends on smudge-locale' >&2
    exit 1
fi

echo 'consumer: every dialog of a tool for shell scripts answers without a window'
( cd dialog && cargo test -q --features headless && cargo test -q --features headless,locale a_calendar )

echo 'consumer: pointer events are built and matched from another crate'
( cd pointer-events && cargo test -q )

echo 'consumer: a compositor draws the title bars of its windows'
if pkg-config --exists pixman-1 xkbcommon; then
    ( cd compositor && cargo test -q )
elif [ -n "${CI:-}" ]; then
    echo 'the pixman and xkbcommon development files are missing' >&2
    exit 1
else
    echo 'skipped: the pixman or xkbcommon development files are not installed'
fi

echo 'consumer: an editor of another crate works with input methods'
( cd custom-editor && cargo test -q )

echo 'consumer: a library that forwards the font choice builds on its own'
( cd library && cargo check -q && cargo check -q --target wasm32-unknown-unknown )

echo 'consumer: the facade with no font feature fails to compile'
expect_fail no-font-fails sh -c 'cd no-font-fails && cargo build -q'

echo 'consumer: devtools bring no font of their own'
expect_fail 'no-font-fails with devtools' sh -c 'cd no-font-fails && cargo build -q --features smudge/devtools'

echo 'consumer: the guide configurations build'
( cd guide-app && cargo check -q )
( cd guide-app && cargo check -q --no-default-features --features bundled-fonts )
( cd guide-app && cargo check -q --no-default-features --features a11y,system-fonts )
( cd guide-app && cargo check -q --no-default-features --features system-fonts )
( cd guide-app && cargo check -q --features system-fonts )
( cd guide-app && cargo check -q --no-default-features --features a11y,app-fonts )
( cd guide-app && cargo check -q --no-default-features --features app-fonts )
expect_fail 'guide-app without a font' sh -c 'cd guide-app && cargo check -q --no-default-features'

echo 'consumer: a static program on Linux refuses what loads a library'
if [ "$(uname -sm)" = 'Linux x86_64' ]; then
    refuses_static() {
        expect_refusal "$1" "a static guide-app with $2" env RUSTFLAGS='-Ctarget-feature=+crt-static' \
            sh -c "cd guide-app && cargo check -q --target x86_64-unknown-linux-gnu $2"
    }
    refuses_static 'the `hot-reload` feature loads each patch as a library' '--features smudge/hot-reload'
    # The graphics crates take minutes to check.
    if [ -n "${CI:-}" ]; then
        refuses_static 'the `gpu` feature needs the graphics driver' '--features smudge/gpu'
    fi
fi

echo 'consumer: the wasm font rule'
( cd guide-app && cargo check -q --target wasm32-unknown-unknown )
( cd guide-app && cargo check -q --target wasm32-unknown-unknown --no-default-features --features bundled-fonts )
( cd guide-app && cargo check -q --target wasm32-unknown-unknown --no-default-features --features app-fonts )
( cd headless && cargo check -q --target wasm32-unknown-unknown )
check_headless wasm32-unknown-unknown --target wasm32-unknown-unknown
expect_fail 'guide-app on wasm with system fonts only' sh -c 'cd guide-app && cargo check -q --target wasm32-unknown-unknown --no-default-features --features system-fonts'

echo 'consumer: an app without unsafe code checks for Android and native'
( cd android-app && RUSTFLAGS="-D warnings" cargo check -q --target aarch64-linux-android && cargo test -q )

echo 'consumer: a crate without unsafe code calls its own Java code'
( cd android-bridge && RUSTFLAGS="-D warnings" cargo check -q --tests --target aarch64-linux-android )

echo 'consumer: an app with a crate that brings Android parts checks'
( cd android-parts && cargo check -q --target aarch64-linux-android && cargo check -q )

echo 'consumer: an app with ads checks'
( cd android-ads && RUSTFLAGS="-D warnings" cargo check -q --target aarch64-linux-android && cargo check -q )

echo 'consumer: a window from another crate shows an app'
( cd platform-backend && cargo test -q )

echo 'consumer: an app uses a Wayland protocol of its own'
( cd wayland-protocols && cargo test -q )

echo 'consumer: the windows of an app on Linux load no library of a window system'
linux_tree() {
    (cd native-linux && cargo tree --edges normal,features --prefix none --target x86_64-unknown-linux-gnu "$@") | sort -u
}
refuse_crates() {
    what="$1"
    pattern="$2"
    shift 2
    if linux_tree "$@" | grep -E "$pattern"; then
        echo "$what depends on the crates above" >&2
        exit 1
    fi
}
libraries='^(accesskit_unix|accesskit_winit|arboard|smithay-[a-z-]+|softbuffer|tiny-xlib|winit|x11-dl|zbus) v'
refuse_crates 'an app on Linux' "$libraries"
refuse_crates 'an app for Wayland alone' "$libraries|^x11rb v" --no-default-features --features wayland,a11y
refuse_crates 'an app for X11 alone' "$libraries|^wayland-[a-z-]+ v" --no-default-features --features x11,a11y
# A tree lists the features that a feature passes on only when it is inverted.
wayland_library() {
    linux_tree --invert wayland-sys "$@"
}
if wayland_library | grep '^wayland-sys feature "client"'; then
    echo 'an app on Linux links the Wayland library' >&2
    exit 1
fi
if ! wayland_library --features smudge/gpu | grep -q '^wayland-sys feature "dlopen"'; then
    echo 'an app with the GPU renderer links the Wayland library instead of loading it' >&2
    exit 1
fi
if [ "$(linux_tree | sed -n 's/^x11rb v\([0-9.]*\).*/\1/p' | sort -u | wc -l)" != 1 ]; then
    echo 'an app on Linux needs exactly one version of x11rb' >&2
    exit 1
fi
( cd native-linux && cargo test -q )
for system in wayland x11; do
    ( cd native-linux && cargo test -q --no-default-features --features "$system" )
    ( cd native-linux && RUSTFLAGS="-D warnings" cargo check -q --no-default-features --features "$system" --target wasm32-unknown-unknown )
done

echo 'consumer: application code reaches the runtime and the text system through calls'
for profile in dev release; do
    # The IR goes to a path of its own, removed first, so the check reads what
    # this build emitted whatever the target, never a file left by an earlier
    # one. One codegen unit makes rustc write one file there. The pass with
    # the hot-reload feature covers a wrapped closure: its shim must be
    # compiled here, and its lookup must go through the non-generic,
    # non-inlined getter of the core. It covers a signal's registration for
    # carrying across a remount too, which must reach the core's stash
    # through the core's own non-inlined call.
    for set in "" "-hot"; do
        if [ "$set" = "-hot" ]; then
            features="--features hot-reload"
        else
            features=""
        fi
        ir="$CARGO_TARGET_DIR/runtime-entry-$profile$set.ll"
        rm -f "$ir"
        touch runtime-entry/src/lib.rs
        # shellcheck disable=SC2086
        ( cd runtime-entry && cargo rustc -q --profile "$profile" $features --lib -- -C codegen-units=1 --emit=llvm-ir="$ir" )
        [ -f "$ir" ] || {
            echo "the $profile$set build of runtime-entry emitted no IR at $ir" >&2
            exit 1
        }
        # LLVM may put attributes and a model between `thread_local` and
        # `global`, so any global declaration of a thread-local whose symbol
        # names either crate counts.
        tls='^@[^ ]*smudge_(core|text)[^ ]* = .*\bthread_local\b'
        if grep -Eq "$tls" "$ir"; then
            echo "the $profile$set IR of runtime-entry addresses a thread-local of the core or the text crate:" >&2
            grep -E "$tls" "$ir" >&2
            exit 1
        fi
        grep -q 'call.*smudge_core8reactive7runtime6notify' "$ir" || {
            echo "the $profile$set IR of runtime-entry never calls into the runtime, so it checks nothing" >&2
            exit 1
        }
        grep -q 'call.*smudge_text6system12with_current' "$ir" || {
            echo "the $profile$set IR of runtime-entry never calls into the text system, so it checks nothing" >&2
            exit 1
        }
        if [ "$set" = "-hot" ] && [ "$(uname -s)" = "Linux" ]; then
            grep -q 'call.*smudge_core3hot3imp9published' "$ir" || {
                echo "the $profile IR of runtime-entry reaches the jump table without the non-inlined published getter of the core, so a patch would read a stale copy of the table" >&2
                exit 1
            }
            grep -Eq '(call|invoke) .*smudge_core8reactive5carry15register_erased' "$ir" || {
                echo "the $profile IR of runtime-entry registers its signals for carrying without the non-inlined call into the core, so a patch could carry empty copies of the core's thread-locals" >&2
                exit 1
            }
            grep -q 'define .*smudge_core3hot3imp11shim_shared' "$ir" || {
                echo "the $profile IR of runtime-entry holds no shim of the wrapped closure, so a patch of this crate would never map it" >&2
                exit 1
            }
        fi
    done
done

if [ -n "$packing" ]; then
    echo 'consumer: the parts of a crate and the libraries for ads reach the APK'
    packed=0
    wait "$packing" || packed=$?
    packing=
    if [ "$packed" != 0 ]; then
        cat "$CARGO_TARGET_DIR/android-parts.log" >&2
        exit 1
    fi
else
    echo "consumer: skipped packing an APK, because $(printf '%s\n' "$lack" | head -n 1)"
fi

for dir in */; do
    if grep -q 'source = "git+' "$dir/Cargo.lock"; then
        echo "$dir resolved a git dependency" >&2
        exit 1
    fi
done
echo CONSUMERS_OK
