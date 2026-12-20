#!/bin/sh
# Builds the guide's samples for the published release as standalone apps
# and runs them headless, from the lockfile in this directory. The gates do
# not run it, because it may download crates. Pass --offline to use only
# crates that are already cached. Each app builds on its own, so neither
# gets a feature the other asks for. Run it from anywhere.
set -e
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="$(cd ../../.. && pwd)/target/release-samples"
cargo fmt --all -- --check
cargo test --locked "$@" -p release-counter
cargo test --locked "$@" -p release-markdown
echo RELEASE_OK
