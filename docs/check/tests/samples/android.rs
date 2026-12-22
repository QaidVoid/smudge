//! Mirrors docs/guide/android.md: its Rust samples, held as modules.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs.
//! The page is the source of truth: change it here and there together.
//! The allows hold what page text may carry without a compiler's
//! blessing, so page edits trip this check only for real API drift.
#![allow(dead_code)]
#![allow(unreachable_pub, reason = "samples stay as the page shows them")]


mod my_app {
    use smudge::prelude::*;

    smudge::android_main!(main);

    pub fn main() -> Result<(), PlatformError> {
        run_view(
            WindowOptions::new("My app", Size::new(320.0, 160.0)),
            (),
            |_| label("Hello").into_any(),
        )
    }
}

mod life {
    use smudge::core::reactive::RenderEffect;
    use smudge::core::window::{self, Activity};
    use smudge::prelude::*;

    fn save_when_hidden(draft: RwSignal<String>, save: impl Fn(&str) + 'static) {
        RenderEffect::new(move || {
            if window::activity() == Activity::Stopped {
                draft.with(|draft| save(draft));
            }
        });
    }
}

mod binary {
    use super::my_app;

    fn main() -> Result<(), smudge::prelude::PlatformError> {
        my_app::main()
    }
}
