//! The GPU renderer on windows of an X server without a window manager, drawn by a
//! software Vulkan driver.

use std::path::Path;

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{
    ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, ImageFormat, Window, WindowClass,
};

use crate::gpu::{NEAR, draws, software};
use crate::linux::Check;
use crate::server::{Client, wait_for};
use crate::x11::Bare;

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "the_gpu_draws_what_the_cpu_draws_in_x11_windows",
        the_gpu_draws_what_the_cpu_draws_in_x11_windows,
    ),
    (
        "an_x11_window_of_the_gpu_shows_again_what_the_server_lost",
        an_x11_window_of_the_gpu_shows_again_what_the_server_lost,
    ),
    (
        "only_who_insists_on_the_gpu_fails_without_one_on_x11",
        only_who_insists_on_the_gpu_fails_without_one_on_x11,
    ),
    (
        "an_x11_app_of_the_gpu_ends_with_its_server",
        an_x11_app_of_the_gpu_ends_with_its_server,
    ),
];

const BLUE: [u8; 3] = [255, 0, 0];

const RED: [u8; 3] = [0, 0, 255];

fn start(bare: &Bare, choice: &str, driver: &Path) -> Client {
    let mut command = bare.command("first", true);
    draws(&mut command, choice, driver);
    Client::start(command)
}

/// Returns blue, green and red of each pixel of `window`, which has this `size`.
fn pixels(bare: &Bare, window: Window, size: (u16, u16)) -> Option<Vec<[u8; 3]>> {
    let kind = ImageFormat::Z_PIXMAP;
    let connection = &bare.connection;
    let image = connection.get_image(kind, window, 0, 0, size.0, size.1, !0);
    let image = image.ok()?.reply().ok()?;
    let pixels = image.data.as_chunks::<4>().0.iter();
    Some(
        pixels
            .map(|[blue, green, red, _]| [*blue, *green, *red])
            .collect(),
    )
}

/// Waits until the only window on `bare` has this `size` and `color` everywhere, and
/// returns it.
#[track_caller]
fn shows(bare: &Bare, size: (u16, u16), color: [u8; 3]) -> Window {
    let near = |pixel: &[u8; 3]| {
        let mut each = pixel.iter().zip(color);
        each.all(|(one, other)| one.abs_diff(other) <= NEAR)
    };
    let mut other = None;
    let shown = wait_for(|| {
        let window = *bare.windows().first()?;
        let pixels = pixels(bare, window, size)?;
        other = Some(pixels.iter().filter(|pixel| !near(pixel)).count());
        (other == Some(0)).then_some(window)
    });
    shown.unwrap_or_else(|| panic!("{other:?} pixels are not {color:?} at {size:?}"))
}

fn the_gpu_draws_what_the_cpu_draws_in_x11_windows() -> Result<(), String> {
    let Some(driver) = software() else {
        return Ok(());
    };
    let bare = Bare::start("gpu-x11")?;
    for choice in ["cpu", "gpu"] {
        let mut client = start(&bare, choice, &driver);
        shows(&bare, (300, 200), BLUE);
        client.say("paint plain");
        shows(&bare, (300, 200), RED);
        client.say("size plain 330 230");
        let window = shows(&bare, (330, 230), RED);
        client.say("hide plain");
        let gone = wait_for(|| bare.windows().is_empty().then_some(()));
        assert!(gone.is_some(), "the window stays");
        client.say("show plain");
        assert_ne!(shows(&bare, (330, 230), RED), window);
        assert!(client.finish(), "the client ended with an error");
        let gone = wait_for(|| bare.windows().is_empty().then_some(()));
        assert!(gone.is_some(), "the {choice} leaves a window");
    }
    Ok(())
}

fn an_x11_window_of_the_gpu_shows_again_what_the_server_lost() -> Result<(), String> {
    let Some(driver) = software() else {
        return Ok(());
    };
    let bare = Bare::start("gpu-lost-x11")?;
    let client = start(&bare, "gpu", &driver);
    let window = shows(&bare, (300, 200), BLUE);
    let connection = &bare.connection;
    let corner = ConfigureWindowAux::new().x(0).y(0);
    let _ = connection.configure_window(window, &corner);
    let cover = connection.generate_id().expect("a number is free");
    let looks = CreateWindowAux::new()
        .override_redirect(1)
        .background_pixel(0);
    let kind = WindowClass::INPUT_OUTPUT;
    connection
        .create_window(0, cover, bare.root, 0, 0, 800, 600, 0, kind, 0, &looks)
        .expect("the server listens")
        .check()
        .expect("a window opens");
    let _ = connection.map_window(cover);
    let _ = connection.clear_area(false, window, 0, 0, 0, 0);
    connection
        .destroy_window(cover)
        .expect("the server listens")
        .check()
        .expect("the window is there");
    shows(&bare, (300, 200), BLUE);
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn only_who_insists_on_the_gpu_fails_without_one_on_x11() -> Result<(), String> {
    let nothing = Path::new("/dev/null");
    let bare = Bare::start("gpu-none-x11")?;
    let client = start(&bare, "gpu", nothing);
    let reason = "the renderer could not be set up: ";
    let (lines, last) = client.until(|line| line.starts_with(reason));
    assert!(last.is_some(), "{lines:#?}");
    let client = start(&bare, "auto", nothing);
    shows(&bare, (300, 200), BLUE);
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn an_x11_app_of_the_gpu_ends_with_its_server() -> Result<(), String> {
    let Some(driver) = software() else {
        return Ok(());
    };
    let bare = Bare::start("gpu-ends-x11")?;
    let client = start(&bare, "gpu", &driver);
    shows(&bare, (300, 200), BLUE);
    drop(bare);
    let broke = "the connection to the window system broke";
    let (lines, last) = client.until(|line| line == broke);
    assert!(last.is_some(), "{lines:#?}");
    Ok(())
}
