//! Mirrors docs/guide/devtools.md: its Rust samples, held as functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs,
//! and names the page leaves undefined are stubbed next to their
//! block. The page is the source of truth: change it here and there
//! together. The allows hold what page text may carry without a
//! compiler's blessing, so page edits trip this check only for real
//! API drift.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_mut)]
#![allow(unused_imports)]

mod stylesheet_file {
    use smudge::core::stylesheet::Stylesheet;
    use smudge::prelude::*;

    fn configure(app: &mut smudge::core::app::App) {
        let sheet = RwSignal::new(Stylesheet::new());
        let shown = sheet.clone();
        app.bind_stylesheet(move || shown.get());
        smudge::devtools::watch_stylesheet("theme.css", sheet).detach();
    }
}
