//! Checks the windows of an app on a real desktop of Windows or macOS, as a
//! person has them: what the screen shows, what the mouse and the keys do, and
//! what the clipboard holds.
//!
//! `consumer-desktop-windows <directory>` starts one app for each check,
//! prints how each one went and fails when one did. The directory then holds
//! what the screen showed. The checks move the pointer, type and replace the
//! clipboard, and expect a screen without scaling, so they are made for a
//! machine nobody works at.

#[cfg(not(any(windows, target_os = "macos")))]
compile_error!("this program knows the desktops of Windows and macOS only");

mod app;
mod checks;
mod desktop;
mod program;
mod shot;

use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use checks::{CHECKS, Stage};
use shot::Shot;

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["app", kind] => {
            app::run(kind)?;
            Ok(ExitCode::SUCCESS)
        }
        [directory] => check(PathBuf::from(directory)),
        _ => Err("usage: consumer-desktop-windows <directory>".into()),
    }
}

fn check(directory: PathBuf) -> Result<ExitCode, Box<dyn Error>> {
    fs::create_dir_all(&directory)?;
    let scratch = directory.join("screen.png");
    let mut failed = 0;
    for (name, check) in CHECKS {
        let started = Instant::now();
        let mut stage = Stage::new(&scratch);
        match check(&mut stage) {
            Ok(()) => println!("ok      {name} ({:.1?})", started.elapsed()),
            Err(why) => {
                failed += 1;
                println!("FAILED  {name}: {why}");
                if let Err(error) = Shot::take(&directory.join(format!("{name}.png"))) {
                    println!("        no screenshot: {error}");
                }
                stage.tell(&directory.join(format!("{name}.txt")));
            }
        }
    }
    let _ = fs::remove_file(&scratch);
    println!("{} of {} checks failed", failed, CHECKS.len());
    Ok(if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
