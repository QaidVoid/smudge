//! Popups of an app on an X server without a window manager, and what a program that
//! puts the windows together changes.

use x11rb::connection::Connection as _;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ClientMessageEvent, ConfigureWindowAux,
    ConnectionExt as _, CreateWindowAux, EventMask, GrabMode, GrabStatus, ImageFormat, ImageOrder,
    Window, WindowClass,
};

use crate::keys::skip_to;
use crate::linux::Check;
use crate::server::{Client, wait_for};
use crate::x11::Bare;

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "an_x11_window_shows_its_colors_again_after_another_one_covered_it",
        an_x11_window_shows_its_colors_again_after_another_one_covered_it,
    ),
    (
        "a_popup_of_an_x11_window_stays_beside_it_and_on_the_screen",
        a_popup_of_an_x11_window_stays_beside_it_and_on_the_screen,
    ),
    (
        "a_menu_of_an_x11_window_takes_the_keys_and_closes_with_a_press_elsewhere",
        a_menu_of_an_x11_window_takes_the_keys_and_closes_with_a_press_elsewhere,
    ),
    (
        "an_x11_popup_lets_the_desktop_through_where_a_program_mixes_the_windows",
        an_x11_popup_lets_the_desktop_through_where_a_program_mixes_the_windows,
    ),
    (
        "a_menu_of_an_x11_window_works_while_another_program_holds_the_pointer",
        a_menu_of_an_x11_window_works_while_another_program_holds_the_pointer,
    ),
];

/// Returns the color of the first pixel of `window` with eight bits for red, green and blue.
fn color(bare: &Bare, window: Window) -> Option<[u32; 3]> {
    let setup = bare.connection.setup();
    let kind = ImageFormat::Z_PIXMAP;
    let image = bare.connection.get_image(kind, window, 0, 0, 1, 1, !0);
    let image = image.ok()?.reply().ok()?;
    let mut depths = setup.roots[0].allowed_depths.iter();
    let visuals = &depths.find(|one| one.depth == image.depth)?.visuals;
    let visual = visuals.iter().find(|one| one.visual_id == image.visual)?;
    let mut formats = setup.pixmap_formats.iter();
    let format = formats.find(|one| one.depth == image.depth)?;
    let bytes = image.data.get(..usize::from(format.bits_per_pixel) / 8)?;
    let add = |pixel: u32, byte: &u8| pixel << 8 | u32::from(*byte);
    let pixel = if setup.image_byte_order == ImageOrder::LSB_FIRST {
        bytes.iter().rev().fold(0, add)
    } else {
        bytes.iter().fold(0, add)
    };
    let masks = [visual.red_mask, visual.green_mask, visual.blue_mask];
    Some(masks.map(|mask| {
        let value = |of: u32| of >> mask.trailing_zeros();
        value(pixel & mask) * 255 / value(mask)
    }))
}

fn an_x11_window_shows_its_colors_again_after_another_one_covered_it() -> Result<(), String> {
    let bare = Bare::start("colors-x11")?;
    let (mut client, window) = start(&bare);
    client.say("open menu root below 10 4 40 20 100 60");
    let popup = wait_for(|| bare.windows().into_iter().find(|one| *one != window));
    let popup = popup.expect("the popup shows");
    let colors = [(window, [255; 3]), (popup, [0, 0, 255])];
    let show = || {
        let same = |(window, wanted): &(Window, [u32; 3])| color(&bare, *window) == Some(*wanted);
        wait_for(|| colors.iter().all(same).then_some(())).is_some()
    };
    assert!(show(), "the colors are others");
    let connection = &bare.connection;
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
    let _ = connection.clear_area(false, window, 0, 0, 50, 50);
    connection
        .destroy_window(cover)
        .expect("the server listens")
        .check()
        .expect("the window is there");
    assert!(show(), "what was covered stays empty");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

const MENU: &str = "open menu root below 10 4 40 20 100 60 grab";
const MORE: &str = "open more menu after 0 0 100 20 80 40 grab";

/// Starts the client and returns it with its window, once that shows.
fn start(bare: &Bare) -> (Client, Window) {
    let client = Client::start(bare.command("window-menus"));
    let window = wait_for(|| bare.windows().first().copied());
    (client, window.expect("the window shows"))
}

fn place(bare: &Bare, window: Window) -> Option<[i32; 4]> {
    let place = bare.connection.get_geometry(window).ok()?.reply().ok()?;
    let size = [place.width.into(), place.height.into()];
    Some([place.x.into(), place.y.into(), size[0], size[1]])
}

fn move_to(bare: &Bare, window: Window, x: i32, y: i32) {
    let place = ConfigureWindowAux::new().x(x).y(y);
    let moved = bare.connection.configure_window(window, &place);
    moved
        .expect("the server listens")
        .check()
        .expect("the window is there");
}

/// Waits until the windows beside `own` are at `wanted`, the lowest one first.
#[track_caller]
fn assert_popups(bare: &Bare, own: Window, wanted: &[[i32; 4]]) -> Vec<Window> {
    let mut last = Vec::new();
    let found = wait_for(|| {
        let popups: Vec<_> = bare
            .windows()
            .into_iter()
            .filter(|one| *one != own)
            .collect();
        last = popups.iter().map(|one| place(bare, *one)).collect();
        let is_same = last.iter().copied().eq(wanted.iter().copied().map(Some));
        is_same.then_some(popups)
    });
    found.unwrap_or_else(|| panic!("the popups are at {last:?} and not at {wanted:?}"))
}

fn a_popup_of_an_x11_window_stays_beside_it_and_on_the_screen() -> Result<(), String> {
    let bare = Bare::start("popups-x11")?;
    let (mut client, window) = start(&bare);
    move_to(&bare, window, 100, 50);
    client.say("open menu root below 10 4 40 20 300 160");
    let popups = assert_popups(&bare, window, &[[110, 70, 300, 160]]);
    let looks = bare.connection.get_window_attributes(popups[0]);
    let looks = looks.expect("the server listens").reply();
    assert!(looks.expect("the popup is there").override_redirect);
    client.say("open more menu after 0 0 300 20 80 40");
    assert_popups(&bare, window, &[[110, 70, 300, 160], [410, 70, 80, 40]]);
    move_to(&bare, window, 450, 480);
    assert_popups(&bare, window, &[[460, 324, 300, 160], [380, 324, 80, 40]]);
    client.say("size menu 200 30");
    assert_popups(&bare, window, &[[460, 500, 200, 30], [380, 500, 80, 40]]);
    client.say("size menu 5000 5000");
    assert_popups(&bare, window, &[[0, 0, 800, 600], [300, 0, 80, 40]]);
    client.say("close menu");
    skip_to(&client, "more is Closed");
    assert_popups(&bare, window, &[]);

    client.say("open menu root shaded below 10 4 40 20 100 60");
    let popups = wait_for(|| {
        let popups = bare.windows();
        (popups.len() == 2).then_some(popups)
    });
    let popup = popups
        .expect("the popup shows")
        .pop()
        .expect("there are two");
    let parts = |kind| {
        let parts = bare.connection.shape_get_rectangles(popup, kind);
        let parts = parts.expect("the server listens").reply();
        parts.expect("the popup is there").rectangles
    };
    let [_, _, width, height] = place(&bare, popup).expect("the popup is there");
    for kind in [shape::SK::INPUT, shape::SK::BOUNDING] {
        let parts = parts(kind);
        let [frame] = parts[..] else {
            panic!("{kind:?} is {parts:?}");
        };
        assert!(i32::from(frame.width) < width && i32::from(frame.height) < height);
    }
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn a_menu_of_an_x11_window_takes_the_keys_and_closes_with_a_press_elsewhere() -> Result<(), String>
{
    const A: u32 = 30;
    const ESCAPE: u32 = 1;
    let bare = Bare::start("menus-x11")?;
    let (mut client, window) = start(&bare);
    bare.focus(window);
    skip_to(&client, "root focused true");
    let menu = |client: &mut Client| {
        client.say(&format!("on up {MENU}"));
        client.say("ready");
        skip_to(client, "ready");
        bare.point(30, 12);
        bare.click(1);
        skip_to(client, "menu focused true");
        bare.key(A);
        skip_to(client, "menu key 'a'");
    };
    let end = |client: &Client| {
        skip_to(client, "menu is Closed");
        skip_to(client, "root focused true");
        bare.key(A);
        skip_to(client, "root key 'a'");
    };

    menu(&mut client);
    bare.key(ESCAPE);
    end(&client);

    menu(&mut client);
    client.say(&format!("on up {MORE}"));
    client.say("ready");
    skip_to(&client, "ready");
    bare.point(60, 60);
    bare.click(1);
    skip_to(&client, "more focused true");
    bare.key(A);
    skip_to(&client, "more key 'a'");
    bare.key(ESCAPE);
    skip_to(&client, "more is Closed");
    skip_to(&client, "menu focused true");
    bare.key(ESCAPE);
    end(&client);

    // A press on the window closes the menu and counts there, too.
    menu(&mut client);
    bare.point(150, 20);
    bare.click(1);
    skip_to(&client, "root down, open ");
    end(&client);

    // One on another program closes all menus, and the app hears of nothing else.
    menu(&mut client);
    client.say(MORE);
    skip_to(&client, "more focused true");
    bare.point(600, 400);
    bare.click(1);
    let (before, last) = client.until(|line| line == "menu is Closed");
    assert!(last.is_some(), "the menu stays: {before:?}");
    assert!(before.iter().any(|line| line == "more is Closed"));
    assert!(!before.iter().any(|line| line.contains("down")));
    skip_to(&client, "root focused true");

    // The pointer is free again.
    let own = bare.connection.generate_id().expect("a number is free");
    let hears = EventMask::BUTTON_PRESS | EventMask::FOCUS_CHANGE;
    let looks = CreateWindowAux::new()
        .override_redirect(1)
        .event_mask(hears);
    let kind = WindowClass::INPUT_OUTPUT;
    bare.connection
        .create_window(0, own, bare.root, 500, 300, 200, 200, 0, kind, 0, &looks)
        .expect("the server listens")
        .check()
        .expect("a window opens");
    let _ = bare.connection.map_window(own);
    let hears_press = || {
        bare.click(1);
        while let Some(event) = bare.connection.poll_for_event().expect("the server lives") {
            if event.response_type() & 0x7f == BUTTON_PRESS_EVENT {
                return Some(());
            }
        }
        None
    };
    assert!(wait_for(hears_press).is_some(), "the pointer stays grabbed");
    menu(&mut client);
    bare.point(600, 400);
    bare.fake(BUTTON_PRESS_EVENT, 1, (0, 0));
    skip_to(&client, "menu is Closed");
    bare.fake(BUTTON_RELEASE_EVENT, 1, (0, 0));

    // The person goes on in another program.
    skip_to(&client, "root focused true");
    menu(&mut client);
    bare.focus(own);
    skip_to(&client, "menu is Closed");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn an_x11_popup_lets_the_desktop_through_where_a_program_mixes_the_windows() -> Result<(), String> {
    let bare = Bare::start("mixes-x11")?;
    let (mut client, window) = start(&bare);
    skip_to(&client, "clear false");
    let connection = &bare.connection;
    let mixer = connection.generate_id().expect("a number is free");
    let kind = WindowClass::INPUT_ONLY;
    let looks = CreateWindowAux::new();
    connection
        .create_window(0, mixer, bare.root, 0, 0, 1, 1, 0, kind, 0, &looks)
        .expect("the server listens")
        .check()
        .expect("a window opens");
    let atom = |name: &[u8]| {
        let atom = connection.intern_atom(false, name);
        let atom = atom.expect("the server listens").reply();
        atom.expect("the server has names").atom
    };
    let (selection, manager) = (atom(b"_NET_WM_CM_S0"), atom(b"MANAGER"));
    let popup = |client: &mut Client| {
        client.say("open menu root shaded below 10 4 40 20 100 60");
        let popup = wait_for(|| bare.windows().into_iter().find(|one| *one != window));
        popup.expect("the popup shows")
    };
    let depth = |window: Window| {
        let place = connection.get_geometry(window);
        let place = place.expect("the server listens").reply();
        place.expect("the window is there").depth
    };
    assert_eq!(depth(popup(&mut client)), 24);
    client.say("close menu");
    skip_to(&client, "menu is Closed");

    connection
        .set_selection_owner(mixer, selection, x11rb::CURRENT_TIME)
        .expect("the server listens")
        .check()
        .expect("nobody else has it");
    let data = [x11rb::CURRENT_TIME, selection, mixer, 0, 0];
    let event = ClientMessageEvent::new(32, bare.root, manager, data);
    connection
        .send_event(false, bare.root, EventMask::STRUCTURE_NOTIFY, event)
        .expect("the server listens")
        .check()
        .expect("the root window is there");
    skip_to(&client, "clear true");
    let shown = popup(&mut client);
    assert_eq!(depth(shown), 32);
    let pixel = |window: Window, (x, y): (i16, i16)| {
        let kind = ImageFormat::Z_PIXMAP;
        let image = connection.get_image(kind, window, x, y, 1, 1, !0);
        let data = image.ok()?.reply().ok()?.data;
        data.first_chunk::<4>().copied()
    };
    let first = |window: Window| pixel(window, (0, 0));
    let [_, _, width, height] = place(&bare, shown).expect("the popup is there");
    let middle = (width as i16 / 2, height as i16 / 2);
    let covers = || (pixel(shown, middle) == Some([255, 0, 0, 255])).then_some(());
    assert!(
        wait_for(covers).is_some(),
        "the blue popup is {:?} and lets something through",
        pixel(shown, middle)
    );
    assert_eq!(depth(window), 24);
    assert_eq!(first(window).map(|pixel| pixel[0]), Some(255));
    let later = Client::start(bare.command("window-menus"));
    skip_to(&later, "clear true");
    let clear = wait_for(|| {
        let mut windows = bare.windows().into_iter();
        windows.find(|one| ![window, shown].contains(one) && first(*one) == Some([0; 4]))
    });
    assert_eq!(depth(clear.expect("the later window shows nothing")), 32);
    assert!(later.finish(), "the later client ended with an error");

    connection
        .destroy_window(mixer)
        .expect("the server listens")
        .check()
        .expect("the window is there");
    skip_to(&client, "clear false");
    client.say("close menu");
    skip_to(&client, "menu is Closed");
    assert_eq!(depth(popup(&mut client)), 24);
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}

fn a_menu_of_an_x11_window_works_while_another_program_holds_the_pointer() -> Result<(), String> {
    const A: u32 = 30;
    const ESCAPE: u32 = 1;
    let bare = Bare::start("menu-refused-x11")?;
    let errors = bare.session.temporary().join("errors");
    let mut command = bare.command("window-menus");
    command.stderr(std::fs::File::create(&errors).map_err(|error| error.to_string())?);
    let mut client = Client::start(command);
    let window = wait_for(|| bare.windows().into_iter().next()).expect("the window shows");
    bare.focus(window);
    skip_to(&client, "root focused true");
    let grab = bare.connection.grab_pointer(
        false,
        bare.root,
        EventMask::NO_EVENT,
        GrabMode::ASYNC,
        GrabMode::ASYNC,
        x11rb::NONE,
        x11rb::NONE,
        x11rb::CURRENT_TIME,
    );
    let grab = grab.expect("the server listens").reply();
    let status = grab.expect("the server has a pointer").status;
    assert_eq!(status, GrabStatus::SUCCESS);
    client.say(&format!("on key {MENU}"));
    client.say("ready");
    skip_to(&client, "ready");
    bare.key(A);
    skip_to(&client, "root focused false");
    bare.key(A);
    skip_to(&client, "menu key 'a'");
    bare.key(ESCAPE);
    let (before, last) = client.until(|line| line == "root focused true");
    assert!(last.is_some(), "the keys do not come back: {before:?}");
    let closed = before.iter().filter(|line| *line == "menu is Closed");
    assert_eq!(closed.count(), 1);
    let told = std::fs::read_to_string(&errors).unwrap_or_default();
    assert_eq!(told.matches("the pointer is taken").count(), 1, "{told}");
    assert!(client.finish(), "the client ended with an error");
    Ok(())
}
