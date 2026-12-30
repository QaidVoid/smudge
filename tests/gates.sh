#!/usr/bin/env bash
# Runs the validation gates from AGENTS.md and prints GATES_OK when all pass.
#
#   tests/gates.sh            every gate, over the whole workspace
#   tests/gates.sh --changed  the gates the change since the parent commit
#                             needs, as AGENTS.md describes
#
# The tests run in the workspace's target directory, while lint, docs, the
# wasm check, the Android check and the FreeBSD check run beside them, each in a target
# directory of its own, so cargo's build lock does not make them wait for the
# tests. The consumer check builds in target/consumers already. The hot reload
# suite takes longer than every other test together, so when it is needed, the
# tests are built once and the suite runs beside the others. Each log goes to
# target/gates/<step>.log, and the logs of the failed steps end the output.
set -uo pipefail

if ! root="$(cd "$(dirname "$0")/.." && pwd)" || ! cd "$root"; then
    echo "FAIL  checkout root" >&2
    exit 1
fi
target="${CARGO_TARGET_DIR:-$root/target}"
logs="$target/gates"
mkdir -p "$logs"

wasm_crates=(smudge-core smudge-cpu smudge-image smudge-platform smudge-text smudge-widgets smudge-markdown smudge-devtools smudge smudge-ads smudge-locale)
android_crates=("${wasm_crates[@]}" smudge-a11y smudge-android)

changed_files() {
    if jj root >/dev/null 2>&1; then
        jj diff --name-only -r @
    else
        git diff --name-only HEAD && git ls-files --others --exclude-standard
    fi
}

# Every workspace crate that depends on one of the crates named on standard
# input, directly or not, with those crates themselves.
with_dependents() {
    python3 -I -c '
import json, subprocess, sys
meta = json.loads(subprocess.run(
    ["cargo", "metadata", "--format-version", "1", "--no-deps"],
    capture_output=True, text=True, check=True).stdout)
names = {package["name"] for package in meta["packages"]}
users = {name: set() for name in names}
for package in meta["packages"]:
    for dependency in package["dependencies"]:
        if dependency["name"] in names:
            users[dependency["name"]].add(package["name"])
todo = [line.strip() for line in sys.stdin if line.strip() in names]
seen = set(todo)
while todo:
    for user in users[todo.pop()]:
        if user not in seen:
            seen.add(user)
            todo.append(user)
print("\n".join(sorted(seen)))
'
}

# The hot reload tests that limit how long a patch may take. They run last and
# one at a time, so no other step takes their processors.
timed=(
    patches_a_function_body
    patches_a_branching_recursive_layout_in_time
    patches_a_dense_recursive_layout_in_time
)

full=true
tests=()
hot=true
consumers=true
window=false
wasm=true
android=true
freebsd=true
frame=true
if [[ "${1:-}" == "--changed" ]]; then
    if ! files="$(changed_files)"; then
        echo "FAIL  change discovery" >&2
        exit 1
    fi
    # A change outside the crates, docs and tests, such as the workspace
    # manifest, the toolchain or this script, needs every gate.
    if ! grep -qvE '^(crates/|docs/|tests/consumers/|README\.md|CHANGELOG\.md|AGENTS\.md)' <<<"$files"; then
        full=false
    fi
    if [[ -z "$files" ]]; then
        full=false
    fi
fi

if ! $full; then
    if ! crates="$(awk -F/ '/^crates\/[^/]+/ { print $2 } /^(docs\/|README\.md)/ { print "docs-check" }' <<<"$files" | sort -u | with_dependents)"; then
        echo "FAIL  change discovery" >&2
        exit 1
    fi
    # bash's process substitution needs /dev/fd, which some systems have
    # no symlink for, so read the names through a here-string instead.
    tests=()
    while IFS= read -r crate; do
        [[ -n "$crate" ]] && tests+=("$crate")
    done <<<"$crates"
    # The hot reload suite builds a fixture app for nearly every test, so it
    # runs when the builder or the code a patch goes through changed.
    hot=false
    if grep -qE '^crates/cargo-smudge/|^crates/smudge-core/src/(hot|reactive/carry)|^crates/smudge-platform/src/hot|^crates/smudge/examples/hot' <<<"$files"; then
        hot=true
    fi
    consumers=false
    if grep -qE '(^|/)Cargo\.(toml|lock)$|^tests/consumers/|^crates/smudge-text/src/(fonts|system|lib)\.rs|^crates/smudge-text/assets/|^crates/smudge-platform/src/embed' <<<"$files"; then
        consumers=true
    elif grep -qx smudge-platform <<<"$crates"; then
        window=true
    fi
    wasm=false
    for crate in "${wasm_crates[@]}" docs-check; do
        if grep -qx "$crate" <<<"$crates"; then
            wasm=true
        fi
    done
    android=false
    for crate in "${android_crates[@]}"; do
        if grep -qx "$crate" <<<"$crates"; then
            android=true
        fi
    done
    freebsd=false
    if grep -qx smudge-platform <<<"$crates"; then
        freebsd=true
    fi
    frame=false
    if grep -qx smudge-core <<<"$crates"; then
        frame=true
    fi
fi

# The packages whose tests run, as cargo's arguments.
selected=()
if $full; then
    selected=(--workspace)
else
    if $hot && ! grep -qx cargo-smudge <<<"$crates"; then
        tests+=(cargo-smudge)
    fi
    if ((${#tests[@]})); then
        for crate in "${tests[@]}"; do
            selected+=(-p "$crate")
        done
    fi
fi

failed=()
step() {
    local name="$1"
    shift
    if "$@" >"$logs/$name.log" 2>&1; then
        echo "ok    $name"
    else
        echo "FAIL  $name"
        return 1
    fi
}

pids=()
names=()
begin() {
    step "$@" &
    pids+=($!)
    names+=("$1")
}

step fmt cargo fmt --all -- --check || failed+=(fmt)

# The hot reload suite builds its fixture apps offline, from lockfiles of
# their own, so their dependencies are fetched first.
fetch_fixtures() {
    local fixture
    for fixture in crates/cargo-smudge/tests/fixtures/*/Cargo.toml; do
        cargo fetch --locked --manifest-path "$fixture" || return 1
    done
}

# The arguments that select every test target of the named packages, or of the
# whole workspace, but the hot reload suite.
other_targets() {
    python3 -I -c '
import json, subprocess, sys
meta = json.loads(subprocess.run(
    ["cargo", "metadata", "--format-version", "1", "--no-deps"],
    capture_output=True, text=True, check=True).stdout)
found = set()
for package in meta["packages"]:
    if sys.argv[1:] and package["name"] not in sys.argv[1:]:
        continue
    for target in package["targets"]:
        kind = target["kind"][0]
        if not target["test"] or (kind, target["name"]) == ("test", "dev"):
            continue
        if kind in ("bin", "test", "example", "bench"):
            found.add("--%s=%s" % (kind, target["name"]))
        else:
            found.add("--lib")
print("\n".join(sorted(found)))
' "$@"
}

build_tests() {
    fetch_fixtures || return 1
    cargo test "${selected[@]}" --all-features --no-run || return 1
    if $timing; then
        cargo test "${selected[@]}" --all-features --test dev -- --list >"$logs/hot.list" || return 1
        local name
        for name in "${timed[@]}"; do
            if ! grep -qxF "$name: test" "$logs/hot.list"; then
                echo "the hot reload suite has no test $name, which this script runs alone"
                return 1
            fi
        done
    fi
}

# Runs every test, or all but the hot reload suite when that runs beside them.
run_tests() {
    if ! $hot; then
        if ((${#selected[@]})); then
            cargo test "${selected[@]}" --all-features --no-fail-fast || return 1
        fi
        return
    fi
    local found targets=() target failed=0
    if $full; then
        found="$(other_targets)" || return 1
    else
        found="$(other_targets "${tests[@]}")" || return 1
    fi
    while IFS= read -r target; do
        targets+=("$target")
    done <<<"$found"
    cargo test "${selected[@]}" --all-features --no-fail-fast "${targets[@]}" || failed=1
    if grep -qx -- --lib <<<"$found"; then
        cargo test "${selected[@]}" --all-features --no-fail-fast --doc || failed=1
    fi
    return "$failed"
}

# The suite limits how many of its tests build at once, and its other tests
# wait. The threads are given here because a test runner may set fewer in the
# environment than the suite allows.
run_hot() {
    local options=(--test-threads=8) name
    if $timing; then
        options+=(--exact)
        for name in "${timed[@]}"; do
            options+=(--skip "$name")
        done
    fi
    cargo test "${selected[@]}" --all-features --test dev -- "${options[@]}"
}

run_timed() {
    cargo test "${selected[@]}" --all-features --test dev -- --exact --test-threads=1 "${timed[@]}"
}

# Fails when a test program was built that no step ran.
check_ran() {
    local built ran program missed=0
    built="$(sed -n 's/^ *Executable .*(\(.*\))$/\1/p' "$logs/build.log")"
    ran="$(sed -n 's/^ *Running .*(\(.*\))$/\1/p' "$logs/tests.log" "$logs/hot.log")"
    if [[ -z "$built" ]]; then
        echo "the build named no test program"
        return 1
    fi
    while IFS= read -r program; do
        if ! grep -qxF -- "$program" <<<"$ran"; then
            echo "built but not run: $program"
            missed=1
        fi
    done <<<"$built"
    return "$missed"
}

run_frame() {
    cargo test --release -p smudge-core --test frame
}

# With every feature on, code that only a build for Wayland alone or for X11
# alone leaves unused looks used, so Linux lints each of the two as well, and a
# build for a bare display.
lint() {
    local system
    CARGO_TARGET_DIR="$target/gate-lint" CARGO_BUILD_JOBS=4 \
        cargo clippy --workspace --all-targets --all-features -- -D warnings || return 1
    if [[ "$(uname -s)" == Linux ]]; then
        for system in wayland x11; do
            CARGO_TARGET_DIR="$target/gate-lint" CARGO_BUILD_JOBS=4 \
                cargo clippy --all-targets --no-default-features --features "smudge/$system,smudge/gpu,smudge/a11y,smudge/embed,smudge/bundled-fonts" -p smudge-platform -p smudge -- -D warnings || return 1
        done
        for system in kms kms,smudge/a11y; do
            CARGO_TARGET_DIR="$target/gate-lint" CARGO_BUILD_JOBS=4 \
                cargo clippy --all-targets --no-default-features --features "smudge/$system,smudge/bundled-fonts" -p smudge-platform -p smudge -- -D warnings || return 1
        done
    fi
    CARGO_TARGET_DIR="$target/gate-lint" CARGO_BUILD_JOBS=4 RUSTDOCFLAGS="-D warnings" \
        cargo doc --workspace --no-deps --all-features
}

check_wasm() {
    local args=()
    for crate in "${wasm_crates[@]}"; do
        args+=(-p "$crate")
    done
    CARGO_TARGET_DIR="$target/gate-wasm" CARGO_BUILD_JOBS=4 RUSTFLAGS="-D warnings" \
        cargo check --target wasm32-unknown-unknown --features smudge/devtools,smudge/terminal,smudge/locale,smudge/image-jpeg,smudge/image-gif,smudge/image-svg,smudge/image-webp,smudge/image-ico "${args[@]}" || return 1
    CARGO_TARGET_DIR="$target/gate-wasm" CARGO_BUILD_JOBS=4 RUSTFLAGS="-D warnings" \
        cargo check --target wasm32-unknown-unknown -p docs-check --tests
}

check_android() {
    local args=()
    for crate in "${android_crates[@]}"; do
        args+=(-p "$crate")
    done
    CARGO_TARGET_DIR="$target/gate-android" CARGO_BUILD_JOBS=4 RUSTFLAGS="-D warnings" \
        cargo check --target aarch64-linux-android --features smudge/devtools,smudge/terminal,smudge/locale,smudge/image-jpeg,smudge/image-gif,smudge/image-svg,smudge/image-webp,smudge/image-ico "${args[@]}"
}

# The windows of the BSDs come from another library than those of Linux, and
# nothing else builds that code.
check_freebsd() {
    CARGO_TARGET_DIR="$target/gate-freebsd" CARGO_BUILD_JOBS=4 RUSTFLAGS="-D warnings" \
        cargo check --target x86_64-unknown-freebsd --features smudge/gpu,smudge/devtools,smudge/embed -p smudge-platform -p smudge
}

# Two consumers test the contracts of smudge-platform from outside: one shows an
# app in a window of its own, and one uses Wayland protocols of its own.
check_window() {
    local consumer
    for consumer in tests/consumers/{platform-backend,wayland-protocols}; do
        cp Cargo.lock "$consumer/Cargo.lock" || return 1
        CARGO_TARGET_DIR="$target/consumers" CARGO_BUILD_JOBS=4 \
            cargo test --manifest-path "$consumer/Cargo.toml" || return 1
    done
}

check_lockfile() {
    ! grep 'source = "git+' Cargo.lock
}

begin lint lint
if $wasm; then
    begin wasm check_wasm
fi
if $android; then
    begin android check_android
fi
if $freebsd; then
    begin freebsd check_freebsd
fi
if $consumers; then
    begin consumers env CARGO_BUILD_JOBS=4 tests/consumers/check.sh
fi
if $window; then
    begin window check_window
fi
if $frame; then
    begin frame run_frame
fi

# The hot reload suite is empty on every other system.
timing=false
if $hot && [[ "$(uname -sm)" == "Linux x86_64" ]]; then
    timing=true
fi
built=true
if $hot; then
    step build build_tests || built=false
fi
if $built; then
    begin tests run_tests
    if $hot; then
        begin hot run_hot
    fi
else
    failed+=(build)
    echo "skip  tests, hot, timed: the build step failed"
fi
for index in "${!pids[@]}"; do
    wait "${pids[index]}" || failed+=("${names[index]}")
done
if $built && $timing; then
    step timed run_timed || failed+=(timed)
fi
if $hot && ((${#failed[@]} == 0)); then
    step ran check_ran || failed+=(ran)
fi
step lockfile check_lockfile || failed+=(lockfile)
if $built; then
    grep -o 'skipped, because.*' "$logs/tests.log" | sort | uniq -c
fi

if $full; then
    echo "scope: every gate"
else
    echo "scope: tests of ${tests[*]:-nothing}; hot reload suite $hot; wasm $wasm; Android $android; consumers $consumers; window consumer $window"
fi
if ((${#failed[@]})); then
    for name in "${failed[@]}"; do
        echo
        echo "FAIL  $name, from $logs/$name.log:"
        tail -n 60 "$logs/$name.log"
    done
    exit 1
fi
echo GATES_OK
