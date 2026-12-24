#!/bin/sh
# Builds the guide's samples for the published release as standalone apps
# and runs them headless. That works only once the release is on crates.io, so
# the gates do not run it. They check that the docs show these samples. It
# takes the newest crates that fit, as the app of a new reader does. Pass
# --offline to use only crates that are already cached. Each app builds on
# its own, so neither gets a feature the other asks for. Run it from anywhere.
set -e
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="$(cd ../../.. && pwd)/target/release-samples"
cargo fmt --all -- --check
cargo test "$@" -p release-counter
cargo test "$@" -p release-markdown
echo RELEASE_OK
