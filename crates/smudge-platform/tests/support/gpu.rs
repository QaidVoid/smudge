//! The GPU renderer on windows, drawn by a software
//! Vulkan driver into memory that the scripted compositor can read.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use wayland_protocols::xdg::shell::server::xdg_toplevel::State;

use crate::layers::{PLAIN, WIDE, offer, settle, shown, start_with};
use crate::linux::Check;
use crate::locks::{covered, lock_with};
use crate::scripted::{Desk, EVERYTHING, Offer, Picture, Scripted};
use crate::server::Client;
use crate::toplevels::{gone, wait_for_size};

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "the_gpu_draws_what_the_cpu_draws",
        the_gpu_draws_what_the_cpu_draws,
    ),
    (
        "a_window_of_the_gpu_leaves_nothing_behind_when_it_goes",
        a_window_of_the_gpu_leaves_nothing_behind_when_it_goes,
    ),
    (
        "a_strip_of_the_gpu_moves_to_another_monitor",
        a_strip_of_the_gpu_moves_to_another_monitor,
    ),
    (
        "the_compositor_takes_what_the_gpu_draws",
        the_compositor_takes_what_the_gpu_draws,
    ),
    (
        "an_app_of_the_gpu_ends_with_its_compositor",
        an_app_of_the_gpu_ends_with_its_compositor,
    ),
    (
        "only_who_insists_on_the_gpu_fails_without_one",
        only_who_insists_on_the_gpu_fails_without_one,
    ),
    (
        "a_software_gpu_draws_only_for_who_insists",
        a_software_gpu_draws_only_for_who_insists,
    ),
];

/// How far a color of the two renderers may be apart.
pub(crate) const NEAR: u8 = 2;

/// The same along curves and letters, whose edges the two smooth in their own ways.
const CURVES: u8 = 90;

/// The variable that names the drivers which the Vulkan loader looks at.
const DRIVERS: &str = "VK_DRIVER_FILES";

/// Returns the description of a Vulkan driver that draws on the processor, or
/// `None` after the reason to skip a check was printed. One that the environment
/// names comes first.
pub(crate) fn software() -> Option<PathBuf> {
    if let Some(named) = env::var_os(DRIVERS) {
        return Some(named.into());
    }
    let installed = fs::read_dir("/usr/share/vulkan/icd.d")
        .into_iter()
        .flatten();
    let mesa = installed
        .filter_map(|entry| Some(entry.ok()?.path()))
        .find(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with("lvp_icd") && !name.contains("i686")
        });
    let browser = Path::new("/usr/lib/chromium/vk_swiftshader_icd.json");
    let found = mesa.or_else(|| browser.exists().then(|| browser.to_owned()));
    if found.is_none() {
        println!("skipped: no Vulkan driver that draws on the processor");
    }
    found
}

/// Makes `command` a client whose windows the `choice` of a renderer draws, with
/// no Vulkan driver but `driver`.
pub(crate) fn draws(command: &mut Command, choice: &str, driver: &Path) {
    command.env("SMUDGE_RENDERER", choice).env(DRIVERS, driver);
}

fn start(compositor: &Scripted, name: &str, choice: &str, driver: &Path) -> Client {
    start_with(compositor, name, |command| draws(command, choice, driver))
}

/// Returns whether a driver handed over every picture of the surface numbered `at`,
/// which it does without knowing what changed.
fn is_driven(compositor: &Scripted, at: usize) -> bool {
    compositor.with(move |desk| {
        let presents = &desk.surfaces[at].presents;
        presents.iter().all(|damage| *damage == [EVERYTHING])
    })
}

/// Checks that no picture outlived the surface it was for, wherever one is gone.
fn assert_clean(compositor: &Scripted) {
    let late = compositor.with(|desk| {
        let gone = desk.surfaces.iter().filter(|one| !one.alive);
        gone.map(|one| one.left).collect::<Vec<_>>()
    });
    assert!(!late.is_empty(), "every surface is there still");
    assert!(late.iter().all(|left| *left == 0), "{late:?} buffers left");
}

/// Returns how the surface numbered `at` opened and what it shows.
fn look(compositor: &Scripted, client: &mut Client, at: usize) -> (Vec<String>, Picture) {
    let mut trace = shown(compositor, at);
    settle(compositor, client);
    let attached = trace.iter().position(|said| said.starts_with("attach"));
    trace.truncate(attached.expect("it shows a picture") + 1);
    let picture = compositor.with(move |desk| desk.surfaces[at].picture.clone());
    (trace, picture.expect("it still does"))
}

/// Not every driver that draws on the processor shows what is behind a window, so
/// only the scenes that need no such driver say who drew them.
fn the_gpu_draws_what_the_cpu_draws() -> Result<(), String> {
    let Some(driver) = software() else {
        return Ok(());
    };
    let scenes = [
        ("first", "", 0, true, true),
        ("first-framed", "", 0, true, false),
        ("first-usual", "", 0, false, false),
        ("blurs-first", "", 0, false, false),
        ("strip", "", 0, true, true),
        ("glass", "", 0, false, false),
        (
            "menus",
            "open menu root below 10 4 40 20 100 60",
            1,
            false,
            false,
        ),
        ("first", "open popup plain", 1, true, true),
        ("locker", "lock", 0, true, true),
    ];
    for (name, line, at, opaque, everywhere) in scenes {
        let [cpu, gpu] = ["cpu", "gpu"].map(|choice| {
            let framed = Offer {
                decorations: everywhere,
                blurs: Some(false),
                ..offer(&[WIDE])
            };
            let compositor = Scripted::start("same", framed);
            let mut client = start(&compositor, name, choice, &driver);
            if line == "lock" {
                lock_with(&mut client);
                covered(&compositor, 1);
            } else if !line.is_empty() {
                shown(&compositor, 0);
                client.say(line);
            }
            let look = look(&compositor, &mut client, at);
            if choice == "gpu" && everywhere {
                assert!(is_driven(&compositor, at), "the processor draws {name}");
            }
            if line == "lock" {
                client.say("unlock");
            }
            assert!(client.finish(), "{name} on the {choice}");
            if choice == "gpu" && everywhere {
                assert_clean(&compositor);
            }
            look
        });
        assert_eq!(gpu.0, cpu.0, "{name} opens in another order");
        let ((_, gpu), (_, cpu)) = (gpu, cpu);
        assert_eq!(cpu.opaque, opaque, "{name}");
        let place = |one: &Picture| (one.size, one.shows, one.scale, one.opaque);
        assert_eq!(place(&gpu), place(&cpu), "{name}");
        let near = if name == "first-usual" { CURVES } else { NEAR };
        let channels = if opaque { 3 } else { 4 };
        let pairs = gpu.pixels.chunks(4).zip(cpu.pixels.chunks(4));
        let far = pairs.filter(|(one, other)| {
            let mut each = one[..channels].iter().zip(&other[..channels]);
            each.any(|(one, other)| one.abs_diff(*other) > near)
        });
        assert_eq!(far.count(), 0, "other pixels in {name}");
    }
    Ok(())
}

fn a_window_of_the_gpu_leaves_nothing_behind_when_it_goes() -> Result<(), String> {
    let Some(driver) = software() else {
        return Ok(());
    };
    let compositor = Scripted::start("gpu-hides", offer(&[PLAIN]));
    let mut client = start(&compositor, "first", "gpu", &driver);
    shown(&compositor, 0);
    compositor.with(|desk| desk.tell(0, (400, 300), &[State::Maximized]));
    wait_for_size(&compositor, 0, (400, 300));
    compositor.with(|desk| desk.tell(0, (0, 0), &[]));
    wait_for_size(&compositor, 0, (300, 200));
    for at in 0..3 {
        client.say("hide plain");
        gone(&compositor, at);
        settle(&compositor, &mut client);
        client.say("show plain");
        wait_for_size(&compositor, at + 1, (300, 200));
        assert!(is_driven(&compositor, at + 1));
    }
    client.say("open bare");
    shown(&compositor, 4);
    assert!(is_driven(&compositor, 4));
    client.say("close bare");
    gone(&compositor, 4);
    settle(&compositor, &mut client);
    assert_clean(&compositor);
    assert!(client.finish());
    Ok(())
}

fn a_strip_of_the_gpu_moves_to_another_monitor() -> Result<(), String> {
    let Some(driver) = software() else {
        return Ok(());
    };
    let compositor = Scripted::start("gpu-moves", offer(&[PLAIN, WIDE]));
    let mut client = start(&compositor, "strip", "gpu", &driver);
    shown(&compositor, 0);
    client.say("move WIDE-1");
    shown(&compositor, 1);
    settle(&compositor, &mut client);
    let on = |desk: &mut Desk| desk.surfaces[1].role.as_ref().and_then(|role| role.screen);
    assert_eq!(compositor.with(on), Some("WIDE-1"));
    assert!(is_driven(&compositor, 1));
    assert_clean(&compositor);
    assert!(client.finish());
    Ok(())
}

fn the_compositor_takes_what_the_gpu_draws() -> Result<(), String> {
    let Some(driver) = software() else {
        return Ok(());
    };
    let compositor = Scripted::start("gpu-taken", offer(&[WIDE]));
    let mut client = start(&compositor, "first", "gpu", &driver);
    shown(&compositor, 0);
    client.say("open popup plain");
    shown(&compositor, 1);
    compositor.with(|desk| desk.dismiss(1));
    gone(&compositor, 1);
    settle(&compositor, &mut client);
    client.say("open popup plain");
    shown(&compositor, 2);
    assert!(is_driven(&compositor, 2));
    client.say("hide plain");
    gone(&compositor, 0);
    gone(&compositor, 2);
    settle(&compositor, &mut client);
    client.say("show plain");
    shown(&compositor, 3);
    compositor.with(|desk| desk.ask_to_close(3));
    gone(&compositor, 3);
    assert_clean(&compositor);
    assert!(client.finish());

    let mut client = start(&compositor, "strip", "gpu", &driver);
    shown(&compositor, 4);
    settle(&compositor, &mut client);
    compositor.with(|desk| desk.close(4));
    gone(&compositor, 4);
    assert_clean(&compositor);
    assert!(client.finish());
    Ok(())
}

fn an_app_of_the_gpu_ends_with_its_compositor() -> Result<(), String> {
    let Some(driver) = software() else {
        return Ok(());
    };
    for name in ["first", "strip"] {
        let compositor = Scripted::start("gpu-ends", offer(&[PLAIN]));
        let client = start(&compositor, name, "gpu", &driver);
        shown(&compositor, 0);
        drop(compositor);
        let broke = "the connection to the window system broke";
        let (lines, last) = client.until(|line| line == broke);
        assert!(last.is_some(), "{name}: {lines:#?}");
    }
    Ok(())
}

fn only_who_insists_on_the_gpu_fails_without_one() -> Result<(), String> {
    let nothing = Path::new("/dev/null");
    for name in ["first", "strip"] {
        let compositor = Scripted::start("gpu-none", offer(&[PLAIN]));
        let client = start(&compositor, name, "gpu", nothing);
        let reason = "the renderer could not be set up: ";
        let (lines, last) = client.until(|line| line.starts_with(reason));
        assert!(last.is_some(), "{name}: {lines:#?}");
        let client = start(&compositor, name, "auto", nothing);
        shown(&compositor, 1);
        assert!(!is_driven(&compositor, 1));
        assert!(client.finish());
    }
    Ok(())
}

fn a_software_gpu_draws_only_for_who_insists() -> Result<(), String> {
    let Some(driver) = software() else {
        return Ok(());
    };
    for (choice, driven) in [("auto", false), ("gpu", true)] {
        let compositor = Scripted::start("gpu-software", offer(&[PLAIN]));
        let client = start(&compositor, "strip", choice, &driver);
        shown(&compositor, 0);
        assert_eq!(is_driven(&compositor, 0), driven, "{choice}");
        assert!(client.finish());
    }
    Ok(())
}
