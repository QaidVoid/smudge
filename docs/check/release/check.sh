#!/bin/sh
# Builds the guide's samples for the published release as standalone apps
# and runs them headless, from the lockfile in this directory. The gates do
# not run it, because it may download crates. Pass --offline to use only
# crates that are already cached. Run it from anywhere.
set -e
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="$(cd ../../.. && pwd)/target/release-samples"
cargo fmt --all -- --check
cargo test --locked "$@" -p release-counter
echo RELEASE_OK
