//! Finds a font of the machine in a static program on Linux.
//!
//! The test runs itself again with a folder of its own in the environment,
//! because the folders are read from there.

#![cfg(all(
    feature = "bundled-fonts",
    feature = "system-fonts",
    target_os = "linux",
    target_feature = "crt-static"
))]

use std::fs;
use std::process::Command;
use std::time::{Duration, Instant};

use smudge_test::MadeFont;
use smudge_text::{TextLayout, TextStyle};

/// Tells the test that it is the program that looks for the font.
const CHILD: &str = "SMUDGE_STATIC_FONTS_CHILD";

/// A character for private use, which no installed font maps.
const PRIVATE: char = '\u{10fff0}';

#[test]
fn a_static_program_finds_a_font_in_the_folder_of_the_person() {
    if std::env::var_os(CHILD).is_some() {
        let width = || {
            let layout = TextLayout::new(&PRIVATE.to_string(), &TextStyle::default(), None);
            layout.size().width / TextStyle::default().size
        };
        let end = Instant::now() + Duration::from_secs(60);
        while (width() - 3.0).abs() > 0.01 {
            assert!(Instant::now() < end, "the font is not found");
            std::thread::sleep(Duration::from_millis(5));
        }
        return;
    }
    let data = std::env::temp_dir().join(format!("smudge-static-fonts-{}", std::process::id()));
    fs::create_dir_all(data.join("fonts")).expect("the folder for temporary files is writable");
    let font = MadeFont::new("Made", &[PRIVATE]).advance(3000).file();
    fs::write(data.join("fonts/made.ttf"), font).expect("it is writable");
    let program = std::env::current_exe().expect("it runs");
    let status = Command::new(program)
        .env(CHILD, "1")
        .env("XDG_DATA_HOME", &data)
        .status();
    let _ = fs::remove_dir_all(&data);
    assert!(status.expect("it starts again").success());
}
