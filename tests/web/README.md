# Browser smoke tests

The standalone test crate mounts the form example in a real browser. It checks
that the primary button paints and that DOM pointer and keyboard input update
the bound name and repaint the field. It also dispatches synthetic clipboard
events to check copy, cut and paste without using the system clipboard. A
separate fixture drops a synthetic browser File into a canvas zone, reads its bytes and checks that drops outside a zone do not navigate. It also
moves the page's focus from inside the drop handler and checks that the app
hears it. One copies and pastes an image and drops a text and links, with a clipboard
of the page in place of that of the system. Another fixture checks the first dark frame and a live preference change to
light by reading the canvas, and one does the same for the languages of the
browser. The last one compares the formats of the languages with those of the
browser. The workspace gates do not run these tests.

Install the `wasm32-unknown-unknown` Rust target and the `wasm-bindgen` tools
matching the version in this crate's lockfile. Run from the repository root,
with only your chosen driver configured and `NO_HEADLESS` unset:

```sh
unset GECKODRIVER CHROMEDRIVER GECKODRIVER_REMOTE CHROMEDRIVER_REMOTE NO_HEADLESS
export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner
export GECKODRIVER=/path/to/geckodriver # Firefox
# Or: export CHROMEDRIVER=/path/to/chromedriver
cargo test --locked --manifest-path tests/web/Cargo.toml --target wasm32-unknown-unknown --test form --test theme --test files --test exchange --test cascade --test language --test locale
```

If the driver cannot locate the browser, set
`WASM_BINDGEN_TEST_WEBDRIVER_JSON` to a JSON file specifying the binary under
`moz:firefoxOptions.binary` or `goog:chromeOptions.binary`. Use a ChromeDriver
whose version matches the installed browser.

CI pins both browsers and drivers. It also measures the gzipped release Wasm
of `web_boxes` after binding generation and size optimization with
`wasm-opt --all-features -Oz --reorder-functions-by-name`. With Rust 1.100.1,
`wasm-bindgen` 0.2.129, Binaryen 123 and `gzip -n -9` it has 2,319,421 bytes,
and 2,395,137 without `--reorder-functions-by-name`. The web job sets a
2,460,000-byte ceiling. The commands and the ceiling are in
`.github/workflows/ci.yml`. When updating the workspace's
`wasm-bindgen` version, update this crate's matching bindings, test runner and
lockfile together.
