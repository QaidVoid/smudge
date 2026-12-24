//! A page with an area, a list and bytes of its own, which Android has to give
//! back after it ended the process. `check/restores.sh` reads whether it did,
//! and puts a file there for more text than Android's bundle takes. A file in
//! the app's own folder is there again too, before the app opens.

use std::fs;
use std::time::Duration;

use smudge::core::app::{on_save_state, restored_state};
use smudge::core::timer;
use smudge::prelude::*;
use smudge::text::CaretRange;

const FOLDER: &str = "/data/data/dev.smudge.consumer/cache";
const PAGE: &[u8] = b"page 4";
const OFFSET: f32 = 500.0;

/// Reads the file that an earlier start wrote, or writes it, and opens the page.
pub(crate) fn run_page(options: WindowOptions) -> Result<(), PlatformError> {
    let file = smudge::android::files_dir().join("kept");
    let kept = fs::read(&file).is_ok_and(|kept| kept == PAGE);
    let is_new = !kept && !file.exists() && fs::write(&file, PAGE).is_ok();
    run(options, move || view(kept, is_new))
}

/// Shows the page as Android gives it back, or fills it at a fresh start. Then
/// the file of the app `is_new`, and otherwise it is `kept` from before.
fn view(kept: bool, is_new: bool) -> impl IntoElement + 'static {
    let lines = if fs::exists(format!("{FOLDER}/large")).unwrap_or(false) {
        5000
    } else {
        20
    };
    let whole = "A line of the draft.\n".repeat(lines);
    let caret = CaretRange::new(whole.len(), whole.len() - 7);
    let text = RwSignal::new(String::new());
    let selection = RwSignal::new(CaretRange::at(0));
    let offset = RwSignal::new(0.0);
    let area = text_area(text.clone())
        .selection(selection.clone())
        .restore_key("draft")
        .width(pct(100.0))
        .height(px(200.0))
        .shrink(0.0);
    let row = |number| {
        panel()
            .height(px(60.0))
            .shrink(0.0)
            .background(Color::rgb(number * 4, 60, 160))
    };
    let list = scroll(column().children((0..60_u8).map(row)))
        .offset(offset.clone())
        .restore_key("list")
        .width(pct(100.0))
        .grow(1.0);
    on_save_state(|| PAGE.to_vec());
    let page = restored_state();
    let started = page.is_none();
    timer::after(Duration::from_millis(500), move || {
        let is = |wanted: &str, range: CaretRange, at: f32| {
            text.with(|text| text == wanted) && selection.get() == range && offset.get() == at
        };
        let told = if !kept && !is_new {
            "fail"
        } else if started {
            let empty = is("", CaretRange::at(0), 0.0);
            text.set(whole.clone());
            selection.set(caret);
            offset.set(OFFSET);
            if empty { "fresh" } else { "fail" }
        } else if kept && page.as_deref() == Some(PAGE) && is(&whole, caret, OFFSET) {
            "pass"
        } else {
            "fail"
        };
        let _ = fs::write(format!("{FOLDER}/told"), format!("restore-check: {told}"));
    });
    column()
        .width(pct(100.0))
        .height(pct(100.0))
        .safe_area_padding()
        .background(ColorToken::SURFACE)
        .child(area)
        .child(list)
}
