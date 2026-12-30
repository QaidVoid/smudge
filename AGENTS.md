# Smudge agent rules

Smudge is a native Rust GUI library. It has a retained widget tree, fine-grained reactive signals, damage-tracked repainting with a CPU renderer and a GPU renderer, and targets desktop and wasm. These rules apply to every change in this repository.

## Workspace

- Crates live in `crates/<name>/`. Each crate has one clear responsibility. A new crate is justified only by a heavy dependency or a real boundary, not by tidiness.
- `smudge-core` must build without any windowing, GPU or rasterizer dependency.
- Every crate manifest inherits the workspace package fields and lints, and has a one-line `description`, which crates.io requires.
- Everything targets Rust edition 2024 on the stable toolchain the contributor has installed. No version is pinned, and the oldest supported release is the workspace's `rust-version`. The gates need rustfmt, clippy and the wasm, Android and FreeBSD targets: `rustup component add rustfmt clippy` and `rustup target add wasm32-unknown-unknown aarch64-linux-android x86_64-unknown-freebsd`. They need no Android NDK and no FreeBSD toolchain, because nothing is linked for either.

## Version control

- Check which VCS the checkout uses before the first VCS command: run `jj root`. If it succeeds, use `jj` for everything and never run `git` directly, because git commands can desync a colocated jj repository. If it fails, the checkout is plain git, so use `git` for everything.
- Never push and never open pull requests unless the user explicitly asks.
- Commit messages use the semantic format `type: imperative message` or `type(scope): imperative message`, for example `feat(core): add damage merging`. Keep the first line within 68 characters. Keep bodies short.
- Commit a change once it is a coherent unit and all validation gates pass. Do not commit work that fails a gate.
- Do not hold changes too long either. Do not let more than one task's worth of work pile up uncommitted. Split large tasks into several validated commits.
- With jj, use `jj describe -m "<message>"` to describe the working-copy change and `jj new` to start the next one. Run `jj status` and `jj diff` before describing, so the commit contains only what you intend.
- With git, stage only the files you intend with `git add <paths>`, never `git add -A` or `git add .`, then run `git commit -m "<message>"`. Run `git status` and `git diff --staged` before committing. Never amend, rebase or force anything unless the user asks.

## Releases

- Releases go through release-plz only (`.release-plz.toml` and `.github/workflows/release-plz.yml`). On every push to `main`, it opens or updates a release PR with version bumps and changelogs, and publishes to crates.io when that PR is merged. The GitHub release it creates stays a draft until `.github/workflows/release.yml` has attached the static `cargo-smudge` build and publishes it.
- Never run `cargo publish`, never bump versions by hand, and never edit `CHANGELOG.md` files by hand. release-plz derives all of them from the semantic commit messages, so write those messages with care. `feat` and `fix` commits appear in the changelog, and a `!` or a `BREAKING CHANGE:` footer marks a breaking change.
- `semver_check` is on. A breaking change to an API that has been released must be marked as breaking in its commit message. A change to an API that no release has shipped yet is not breaking, so do not mark it.
- Crates that are not meant for crates.io set `publish = false`, and release-plz skips them.
- Every crate shares one version, so there is one changelog, the root `CHANGELOG.md` of the `smudge` package. Crates keep no changelog of their own.
- When a new publishable crate is added, add it to `changelog_include` of the `smudge` package in `.release-plz.toml`.

## Dependencies

- Only crates.io dependencies. No git dependencies, no path dependencies outside this workspace, and no `[patch]` sections. This holds for transitive dependencies too.
- Add, remove and change dependencies only with `cargo add` and `cargo remove`. Never hand-edit dependency tables in a manifest. Use `cargo add --no-default-features --features ...` to keep the feature set minimal.
- Vet every dependency before adding it, and state the result in the commit body. Check that it:
  - is needed, because the standard library or an existing dependency cannot do the job in a few lines,
  - has a permissive license (MIT, Apache-2.0, BSD, Zlib, ISC or Unicode, and OFL for fonts),
  - is maintained, with a release in the last 12 months or a stable, finished scope,
  - pulls no git sources and downloads nothing at build time (inspect `build.rs` if one exists),
  - fits the MSRV and, for crates used by `smudge-core` or `smudge-cpu`, builds for `wasm32-unknown-unknown`,
  - adds no duplicate major versions (`cargo tree -d`) unless there is no alternative,
  - matches the version that our other dependencies already use when they share types (for example a font or GPU crate re-exported by another dependency).
- Prefer re-exports from a dependency over adding the same crate separately, when the types must match.

## Build tools

The Android SDK, the NDK and a JDK are build tools, not dependencies. `cargo smudge` uses the ones installed on the machine, states the versions it was tested with, downloads nothing, and fails with the name of the missing tool. The one exception is an app with ads. For it, `cargo smudge` may download the Java libraries of a fixed list from Google's Maven repository and Maven Central, and it checks each file against the SHA-256 in that list. A new tool or a Java library needs the owner's approval, a license check and a pinned version.

## Code

- Keep it simple. Do not add abstractions, generics, traits, feature flags or configuration for cases nothing uses yet. If a change seems to need that, stop and ask first.
- Optimize only with a measurement in hand. When complexity is added for performance, say so in a doc comment or commit body together with the measurement that justified it.
- Avoid per-frame allocation in hot paths (layout, paint, damage, raster, present). Reuse buffers.
- Library code must not panic on bad input. Use `expect` only for internal invariants, and write the message as the invariant that was broken. Document every possible panic under a `# Panics` heading.
- `unsafe` needs a `// SAFETY:` comment that explains why it is sound, and a measurement or platform need that justifies it. `smudge-core` uses `#![forbid(unsafe_code)]`, with one exception: with the `hot-reload` feature on Linux, the `hot` module may use `unsafe` to call the function address a hot patch looked up, which mirrors the `hot` module of `smudge-platform`. `smudge-platform` forbids it too, except in its `hot` module, in the Windows build of its `reduced_motion` module, which reads the system's reduced-motion setting through a system call, in the BSD build of its `wayland_data_device` module, which adopts the display the windowing library owns because the compositor routes file drops and the core selection to that client, in the macOS build of its `layer_present` module, which hands frames with alpha to a layer of the window, because the presentation library drops the alpha there, in the macOS build of its `reader_view` module, which gives the view of a window to the accessibility adapter, whose constructor takes a pointer, and in its `raw_handle` module, which lends the pointer of a window's Wayland surface to the GPU renderer and to dialog libraries, because the handle type that they take can be made from a pointer only with `unsafe`, and in the Windows and macOS builds of its `popup_parent` module, which names the window that a popup belongs to, because the windowing library takes a raw handle for it. In a build without the GPU renderer the same module also lends the number of an X11 window and of its screen to dialog libraries, as handles without a pointer, which the same type makes only with `unsafe`. `smudge-android` denies it except in its `jni` module, which may use it to register native methods, to call the interface of the virtual machine on the arguments of a native method, to hand Java direct buffers over the encoded streams, and to write to Android's log.

## Comments and documentation

- Every public item has a doc comment. That includes modules, structs, enums, variants, fields, traits, functions, methods, constants and type aliases. Say what it is for and how it behaves. Cover `# Errors` and `# Panics` where they apply, and give examples for entry-point APIs.
- No narration and no obvious comments. Never restate what the code does. Write an inline comment only when the code cannot show why something is done: a non-obvious invariant, a platform quirk or a deliberate trade-off.
- Never reference other projects, frameworks or applications in code, comments, docs or commit messages. Describe the behavior itself instead of what inspired it.
- Never reference planning documents, task IDs or roadmap files in code, comments, docs or commit messages.
- Do not use em-dashes in any prose, and do not substitute them with `--`, a spaced hyphen or a semicolon. Write complete sentences.

## Tests

- Unit tests live in a sibling `<module>_tests.rs` file, never inline in the implementation file. Wire it at the bottom of the module:

  ```rust
  #[cfg(test)]
  #[path = "damage_tests.rs"]
  mod tests;
  ```

  For `foo/mod.rs` the file is `foo/mod_tests.rs`.
- Integration tests that exercise a crate through its public API across modules go in `crates/<name>/tests/`. Use them for whole-frame behavior such as layout, paint, damage and raster together. Keep shared helpers in the `smudge-test` crate, not in copied code.
- Test behavior, not implementation. A test must fail if a user-visible behavior or a documented invariant breaks. Do not write tests for getters, derives, constructors or anything the compiler already guarantees. Do not assert on private fields when the behavior is observable.
- Name each test after the behavior it checks, for example `paint_only_change_skips_layout`.
- Use property tests (`proptest`) for invariants over many inputs, such as damage repaint matching full repaint, rect algebra and text editing operations. Fix seeds when a failure is found and keep the regression file.
- Snapshot tests use `insta`. Review every snapshot change on purpose with `cargo insta review` or by reading the diff. Never accept snapshots blindly. Pixel snapshots use the CPU renderer and the bundled test fonts only.
- Tests that need a GPU adapter must skip cleanly, with a printed reason, when no adapter exists. They must never fail for that reason.
- Fuzz targets live in `fuzz/` (cargo-fuzz, nightly) and are not part of the workspace or the gates. Add one when a module parses untrusted or streamed input or applies arbitrary edit sequences, for example markdown parsing or text editing. When you change such a module, run its fuzz target for at least five minutes before committing.
- Benchmarks are not tests and do not run in the gates.

## Validation gates

`tests/gates.sh` runs the gates and prints `GATES_OK` when they all pass. It runs the tests in the workspace's target directory, and lint, docs, the wasm check, the Android check, the FreeBSD check and the consumer check beside them, each in a target directory of its own, so they do not wait on each other. Each step's log goes to `target/gates/<step>.log`.

- **Before every commit**, run `tests/gates.sh --changed`. It checks the format, lints and documents the whole workspace, and tests the crates the change touches and every workspace crate that depends on them. A change to the docs tests `docs-check` and checks its samples for wasm. It runs the hot reload suite (`crates/cargo-smudge/tests/dev.rs`) only when the change touches `cargo-smudge`, the hot module or the carry of `smudge-core`, the hot module of `smudge-platform` or the `hot` example; the consumer check only when a manifest, the lockfile, the consumers, the bundled fonts and their registration, or the font source check change; the tests of the `platform-backend` consumer alone when `smudge-platform` is tested and the consumer check does not run; the wasm check and the Android check only when a crate in their lists is tested; the FreeBSD check only when `smudge-platform` is; and the release `frame` test only when `smudge-core` is. A change to anything outside the crates, the docs and the consumers, such as the workspace manifest, the toolchain or the script itself, runs every gate.
- **At the end of every story, and before anything is pushed**, run `tests/gates.sh` with no argument, which runs every gate over the whole workspace.

The gates are these commands:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo clippy --all-targets --no-default-features --features smudge/wayland,smudge/gpu,smudge/a11y,smudge/embed,smudge/bundled-fonts -p smudge-platform -p smudge -- -D warnings
cargo clippy --all-targets --no-default-features --features smudge/x11,smudge/gpu,smudge/a11y,smudge/embed,smudge/bundled-fonts -p smudge-platform -p smudge -- -D warnings
cargo test --workspace --all-features --no-fail-fast
cargo test --release -p smudge-core --test frame
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
! grep -q 'source = "git+' Cargo.lock
RUSTFLAGS="-D warnings" cargo check --target wasm32-unknown-unknown --features smudge/devtools,smudge/terminal,smudge/locale,smudge/image-jpeg,smudge/image-gif,smudge/image-svg,smudge/image-webp,smudge/image-ico -p smudge-core -p smudge-cpu -p smudge-image -p smudge-platform -p smudge-text -p smudge-widgets -p smudge-markdown -p smudge-devtools -p smudge -p smudge-locale
RUSTFLAGS="-D warnings" cargo check --target wasm32-unknown-unknown -p docs-check --tests
RUSTFLAGS="-D warnings" cargo check --target aarch64-linux-android --features smudge/devtools,smudge/terminal,smudge/locale,smudge/image-jpeg,smudge/image-gif,smudge/image-svg,smudge/image-webp,smudge/image-ico -p smudge-core -p smudge-cpu -p smudge-image -p smudge-platform -p smudge-text -p smudge-widgets -p smudge-markdown -p smudge-devtools -p smudge -p smudge-locale -p smudge-a11y -p smudge-android
RUSTFLAGS="-D warnings" cargo check --target x86_64-unknown-freebsd --features smudge/gpu,smudge/devtools,smudge/embed -p smudge-platform -p smudge
tests/consumers/check.sh
```

The two `cargo clippy` commands for a single window system run on Linux only. They catch code that a build for Wayland alone or for X11 alone leaves unused, which the build with every feature hides.

The consumer check builds the crates under `tests/consumers` outside the workspace, from the workspace's lockfile. They pin down the feature unification the font and accessibility features rely on: a direct `smudge-widgets` consumer finds a font, a font from another dependency reaches the facade, a library that forwards the font choice builds on native and wasm, the machine's fonts alone draw text, the app's own fonts alone draw text and build on wasm, a headless build needs no window, an app in a host program links no window system, also with `a11y`, `gpu`, `devtools` and `hot-reload`, every configuration the small-binary guide documents builds on native, the bundled-font and app-font configurations build on wasm, wasm with system fonts alone fails, an Android app without unsafe code of its own checks for Android, a window from another crate shows an app through public items only, an app with a Wayland protocol of its own lists the windows of other apps, the windows of an app on Linux load no library of a window system, also in a build for Wayland alone and in one for X11 alone, a static program on Linux refuses the features that load a library, and a build with no font source fails to compile.

Add each crate to the wasm check's list, in the command above and in `tests/gates.sh`, once it is expected to build for wasm. The Android check's list is the same with the crates that only native builds use, and a new crate joins it the same way. It leaves out `smudge-gpu`, because an Android window draws through the system's canvas.

- Never claim work is done, fixed or passing without running the gates and reading their output. If a gate fails, fix it or report the failure exactly as it appeared. Never silence a lint with `allow` to pass a gate unless the lint is wrong for that spot, and then write the reason next to the `allow`.
- Verify behavior, not only compilation. Run the relevant example or test and check the result.
