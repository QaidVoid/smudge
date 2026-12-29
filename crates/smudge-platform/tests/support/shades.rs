//! The round corners and the shadow of an ordinary window whose frame the app draws.

use smudge_core::geometry::{Point, Rect};
use wayland_protocols::xdg::shell::server::xdg_toplevel::State;
use wayland_server::protocol::wl_pointer::ButtonState;

use crate::layers::{PLAIN, offer, said, settle, shown, start_with};
use crate::linux::Check;
use crate::popups::button;
use crate::scripted::{Desk, Offer, Piece, Scripted};
use crate::server::Client;
use crate::toplevels::{asked, gone, start_first, wait_for_size};
use crate::touch::{down, equip};

pub(crate) const CHECKS: &[(&str, Check)] = &[
    (
        "a_shadow_surrounds_a_window_and_counts_for_nothing",
        a_shadow_surrounds_a_window_and_counts_for_nothing,
    ),
    (
        "only_the_content_changes_and_the_shadow_stays",
        only_the_content_changes_and_the_shadow_stays,
    ),
    (
        "a_new_size_takes_the_shadow_along_in_one_step",
        a_new_size_takes_the_shadow_along_in_one_step,
    ),
    (
        "a_shadow_ends_where_the_window_touches_something",
        a_shadow_ends_where_the_window_touches_something,
    ),
    (
        "a_window_that_is_not_active_has_a_weaker_shadow",
        a_window_that_is_not_active_has_a_weaker_shadow,
    ),
    (
        "a_press_in_the_shadow_resizes_the_window",
        a_press_in_the_shadow_resizes_the_window,
    ),
    (
        "a_window_of_a_fixed_size_has_a_shadow_without_grips",
        a_window_of_a_fixed_size_has_a_shadow_without_grips,
    ),
    (
        "a_hidden_window_comes_back_with_its_shadow",
        a_hidden_window_comes_back_with_its_shadow,
    ),
    (
        "a_shadow_is_drawn_for_the_scale_of_the_window",
        a_shadow_is_drawn_for_the_scale_of_the_window,
    ),
    (
        "a_shadow_comes_and_goes_with_who_draws_the_frame",
        a_shadow_comes_and_goes_with_who_draws_the_frame,
    ),
    (
        "without_stretching_a_window_is_round_and_has_no_shadow",
        without_stretching_a_window_is_round_and_has_no_shadow,
    ),
    (
        "a_frame_that_ignores_the_state_has_no_shadow_where_the_window_fills_the_screen",
        a_frame_that_ignores_the_state_has_no_shadow_where_the_window_fills_the_screen,
    ),
    (
        "a_popup_opens_beside_the_window_and_not_beside_its_shadow",
        a_popup_opens_beside_the_window_and_not_beside_its_shadow,
    ),
];

const SIZE: (i32, i32) = (300, 200);

fn undecorated() -> Offer {
    Offer {
        decorations: false,
        ..offer(&[PLAIN])
    }
}

/// Starts a window with the usual frame, and waits until it is active and rests.
fn start(name: &str, offer: Offer) -> (Scripted, Client) {
    let compositor = Scripted::start(name, offer);
    compositor.with(|desk| desk.starts = ((0, 0), vec![State::Activated]));
    let mut client = start_first(&compositor, "first-usual");
    wait_for_size(&compositor, 0, SIZE);
    settle(&compositor, &mut client);
    (compositor, client)
}

fn pieces(compositor: &Scripted) -> Vec<Piece> {
    compositor.with(|desk| desk.pieces(0))
}

/// Returns how far `pieces` reach out of the top, the right, the bottom and the left of
/// a window of `size`.
fn reach(pieces: &[Piece], size: (i32, i32)) -> [i32; 4] {
    let each = || pieces.iter().map(|piece| piece.place);
    [
        -each().map(|[_, y, ..]| y).min().unwrap_or(0),
        each()
            .map(|[x, _, width, _]| x + width)
            .max()
            .unwrap_or(size.0)
            - size.0,
        each()
            .map(|[_, y, _, height]| y + height)
            .max()
            .unwrap_or(size.1)
            - size.1,
        -each().map(|[x, ..]| x).min().unwrap_or(0),
    ]
}

/// Checks that `pieces` leave no gap around a window of `size`, and returns how far they
/// reach.
fn surrounds(pieces: &[Piece], size: (i32, i32)) -> [i32; 4] {
    let [top, right, bottom, left] = reach(pieces, size);
    for y in -top..size.1 + bottom {
        for x in -left..size.0 + right {
            let holds = |piece: &&Piece| {
                let [at, from, width, height] = piece.place;
                (at..at + width).contains(&x) && (from..from + height).contains(&y)
            };
            let count = pieces.iter().filter(holds).count();
            let is_inside = (0..size.0).contains(&x) && (0..size.1).contains(&y);
            assert!(count == 1 || is_inside && count == 0, "{count} at {x} {y}");
        }
    }
    [top, right, bottom, left]
}

fn tell(compositor: &Scripted, size: (i32, i32), states: &'static [State]) {
    compositor.with(move |desk| {
        desk.surfaces[0].shades.clear();
        desk.tell(0, size, states);
    });
    wait_for_size(compositor, 0, size);
}

fn a_shadow_surrounds_a_window_and_counts_for_nothing() -> Result<(), String> {
    let (compositor, client) = start("shade", undecorated());
    let reach = surrounds(&pieces(&compositor), SIZE);
    assert!(reach.iter().all(|far| (10..40).contains(far)), "{reach:?}");
    compositor.with(|desk| {
        let window = &desk.surfaces[0];
        let toplevel = window.toplevel.as_ref().expect("a window");
        assert_eq!(toplevel.framed, Some([0, 0, 300, 200]));
        assert_eq!(window.clickable, None, "all of the window takes clicks");
        let solid = window.opaque.as_ref().expect("the content is opaque");
        let holds = |x: i32, y: i32| {
            solid.iter().any(|[left, top, width, height]| {
                (*left..left + width).contains(&x) && (*top..top + height).contains(&y)
            })
        };
        let picture = window.picture.as_ref().expect("a picture");
        assert_eq!(picture.size, SIZE);
        for (at, pixel) in picture.pixels.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (at as i32 % SIZE.0, at as i32 / SIZE.0);
            assert!(
                pixel[3] == 255 || !holds(x, y),
                "it is not opaque at {x} {y}"
            );
        }
        for (x, y) in [(150, 0), (0, 100), (299, 100), (150, 199), (8, 8)] {
            assert!(holds(x, y), "{x} {y} hides what is behind");
        }
        for (x, y) in [(0, 0), (299, 0), (0, 199), (299, 199)] {
            assert_eq!(picture.pixels[((y * SIZE.0 + x) * 4 + 3) as usize], 0);
        }
    });
    assert!(client.finish());
    Ok(())
}

fn commits(desk: &mut Desk) -> (usize, usize) {
    let commits = desk.parts.iter().map(|part| part.commits).sum();
    (desk.parts.len(), commits)
}

fn only_the_content_changes_and_the_shadow_stays() -> Result<(), String> {
    let (compositor, mut client) = start("shade-rests", undecorated());
    let before = compositor.with(commits);
    for line in ["paint plain", "dot plain", "title plain Letters"] {
        let presents = compositor.with(|desk| desk.surfaces[0].presents.len());
        client.say(line);
        compositor.wait("another picture", move |desk| {
            (desk.surfaces[0].presents.len() > presents).then_some(())
        });
    }
    settle(&compositor, &mut client);
    assert_eq!(compositor.with(commits), before);
    let presents = compositor.with(|desk| desk.surfaces[0].presents.clone());
    let dot = presents
        .iter()
        .flatten()
        .map(|[.., width, height]| width * height);
    assert!(dot.min().is_some_and(|least| least < 1000), "{presents:?}");
    assert!(client.finish());
    Ok(())
}

fn a_new_size_takes_the_shadow_along_in_one_step() -> Result<(), String> {
    let (compositor, mut client) = start("shade-resizes", undecorated());
    let wanted = surrounds(&pieces(&compositor), SIZE);
    let pictures = |pieces: &[Piece]| pieces.iter().map(|piece| piece.picture).collect::<Vec<_>>();
    let picture = pictures(&pieces(&compositor));
    for size in [(320, 210), (500, 400), (210, 120), (301, 199)] {
        tell(&compositor, size, &[State::Activated, State::Resizing]);
        settle(&compositor, &mut client);
        let steps = compositor.with(|desk| desk.surfaces[0].shades.clone());
        assert!(steps.iter().any(|(shown, _)| *shown == size));
        for (shown, pieces) in &steps {
            assert_eq!(
                surrounds(pieces, *shown),
                wanted,
                "at {shown:?} for {size:?}"
            );
            assert_eq!(pictures(pieces), picture, "the picture stays the same");
        }
        let framed = compositor.with(|desk| desk.surfaces[0].toplevel.as_ref()?.framed);
        assert_eq!(framed, Some([0, 0, size.0, size.1]));
    }
    assert!(client.finish());
    Ok(())
}

fn a_shadow_ends_where_the_window_touches_something() -> Result<(), String> {
    const TILED: [&[State]; 4] = [
        &[State::Activated, State::TiledTop],
        &[State::Activated, State::TiledRight],
        &[State::Activated, State::TiledBottom],
        &[State::Activated, State::TiledLeft],
    ];
    let (compositor, mut client) = start("shade-tiled", undecorated());
    let whole = surrounds(&pieces(&compositor), SIZE);
    for (side, states) in TILED.into_iter().enumerate() {
        tell(&compositor, (400, 300), states);
        settle(&compositor, &mut client);
        let mut wanted = whole;
        wanted[side] = 0;
        assert_eq!(surrounds(&pieces(&compositor), (400, 300)), wanted);
    }
    for states in [
        &[State::Activated, State::Maximized][..],
        &[State::Activated, State::Fullscreen][..],
    ] {
        tell(&compositor, (640, 480), states);
        settle(&compositor, &mut client);
        assert_eq!(pieces(&compositor), []);
        let (opaque, corner) = compositor.with(|desk| {
            let picture = desk.surfaces[0].picture.as_ref().expect("a picture");
            (picture.opaque, picture.pixels[3])
        });
        assert!(opaque && corner == 255, "nothing shows through");
        tell(&compositor, SIZE, &[State::Activated]);
        settle(&compositor, &mut client);
        assert_eq!(surrounds(&pieces(&compositor), SIZE), whole);
    }
    assert!(client.finish());
    Ok(())
}

fn a_frame_that_ignores_the_state_has_no_shadow_where_the_window_fills_the_screen()
-> Result<(), String> {
    let compositor = Scripted::start("shade-cast", undecorated());
    let mut client = start_first(&compositor, "first-cast");
    wait_for_size(&compositor, 0, SIZE);
    settle(&compositor, &mut client);
    assert!(!pieces(&compositor).is_empty());
    for states in [&[State::Maximized][..], &[State::Fullscreen][..]] {
        tell(&compositor, (640, 480), states);
        settle(&compositor, &mut client);
        assert_eq!(pieces(&compositor), []);
        tell(&compositor, SIZE, &[]);
        settle(&compositor, &mut client);
        assert!(!pieces(&compositor).is_empty());
    }
    assert!(client.finish());
    Ok(())
}

fn a_window_that_is_not_active_has_a_weaker_shadow() -> Result<(), String> {
    let (compositor, mut client) = start("shade-focus", undecorated());
    let dark = |compositor: &Scripted| pieces(compositor)[0].dark;
    compositor.with(|desk| {
        desk.type_at(0, |keyboard, surface| {
            keyboard.enter(1, surface, Vec::new())
        });
    });
    settle(&compositor, &mut client);
    let active = dark(&compositor);
    compositor.with(|desk| {
        desk.type_at(0, |keyboard, surface| keyboard.leave(2, surface));
    });
    let heard = said(&compositor, &mut client);
    assert!(
        heard.contains(&String::from("plain focused false")),
        "{heard:?}"
    );
    assert_eq!(dark(&compositor), active, "the compositor still says so");
    tell(&compositor, SIZE, &[]);
    settle(&compositor, &mut client);
    let idle = dark(&compositor);
    assert!(idle > 0 && idle < active, "{idle} after {active}");
    assert!(client.finish());
    Ok(())
}

fn a_press_in_the_shadow_resizes_the_window() -> Result<(), String> {
    let (compositor, mut client) = start("shade-grips", undecorated());
    equip(&compositor, true);
    for (x, y, edge) in [
        (-9, 100, "Left"),
        (-9, -9, "TopLeft"),
        (150, -9, "Top"),
        (308, 100, "Right"),
        (308, 208, "BottomRight"),
        (150, 208, "Bottom"),
    ] {
        for touches in [false, true] {
            compositor.with(move |desk| {
                desk.surfaces[0].trace.clear();
                let (part, x, y) = desk.part_at(0, x, y).expect("a grip");
                if touches {
                    desk.touch(0, |touch, _| down(31, 0, x, y)(touch, &part));
                    return;
                }
                desk.point(0, |pointer, _| pointer.enter(20, &part, x, y));
                desk.point(0, button(21, ButtonState::Pressed));
            });
            let serial = if touches { 31 } else { 21 };
            let wanted = format!("resize 0 {serial} {edge}");
            assert_eq!(asked(&compositor, 0, "resize"), wanted, "{x} {y}");
            compositor.with(move |desk| {
                if touches {
                    return desk.touch(0, |touch, _| touch.cancel());
                }
                desk.point(0, button(22, ButtonState::Released));
                desk.point(0, |pointer, surface| pointer.leave(23, surface));
            });
        }
    }
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        for (x, y) in [(-11, 100), (150, -11), (311, 100), (150, 211), (-11, -11)] {
            assert!(desk.part_at(0, x, y).is_none(), "{x} {y} belongs to others");
        }
    });
    let over = |x: i32| {
        move |desk: &mut Desk| {
            let (part, x, y) = desk.part_at(0, x, 100).expect("a grip");
            desk.point(0, |pointer, _| pointer.enter(40, &part, x, y));
        }
    };
    compositor.with(over(303));
    client.say("size plain 350 220");
    wait_for_size(&compositor, 0, (350, 220));
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        desk.surfaces[0].trace.clear();
        desk.point(0, |pointer, _| pointer.motion(1, 4.0, 60.0));
        desk.point(0, button(41, ButtonState::Pressed));
    });
    assert_eq!(asked(&compositor, 0, "resize"), "resize 0 41 Right");
    client.say("clicks plain 0,0,50,50");
    compositor.wait("the shadow takes clicks", |desk| {
        desk.part_at(0, -5, 100).is_none().then_some(())
    });
    assert!(client.finish());
    Ok(())
}

fn a_window_of_a_fixed_size_has_a_shadow_without_grips() -> Result<(), String> {
    let compositor = Scripted::start("shade-fixed", undecorated());
    let mut client = start_with(&compositor, "opens-usual", |_| {});
    shown(&compositor, 0);
    client.say("open fixed");
    wait_for_size(&compositor, 1, SIZE);
    settle(&compositor, &mut client);
    compositor.with(|desk| {
        assert_eq!(desk.pieces(0), [], "a strip has no frame");
        let pieces = desk.pieces(1);
        surrounds(&pieces, SIZE);
        assert!(pieces.iter().all(|piece| piece.clickable.is_empty()));
    });
    assert!(client.finish());
    Ok(())
}

fn a_hidden_window_comes_back_with_its_shadow() -> Result<(), String> {
    let (compositor, mut client) = start("shade-hides", undecorated());
    let before = pieces(&compositor);
    client.say("hide plain");
    gone(&compositor, 0);
    settle(&compositor, &mut client);
    assert_eq!(pieces(&compositor), []);
    client.say("show plain");
    wait_for_size(&compositor, 1, SIZE);
    settle(&compositor, &mut client);
    assert_eq!(compositor.with(|desk| desk.pieces(1)), before);
    assert!(client.finish());
    Ok(())
}

fn a_shadow_is_drawn_for_the_scale_of_the_window() -> Result<(), String> {
    let (compositor, mut client) = start("shade-scale", undecorated());
    let plain = pieces(&compositor);
    compositor.with(|desk| desk.rescale(0, 180));
    wait_for_size(&compositor, 0, (450, 300));
    settle(&compositor, &mut client);
    let scaled = pieces(&compositor);
    assert_eq!(scaled.len(), plain.len());
    for (scaled, plain) in scaled.iter().zip(&plain) {
        assert_eq!(scaled.place, plain.place);
        assert_eq!(scaled.source, plain.source.map(|length| length * 1.5));
        let larger = |length: i32| (length * 3 + 1) / 2;
        let wanted = (larger(plain.picture.0), larger(plain.picture.1));
        assert_eq!(scaled.picture, wanted);
    }
    assert!(client.finish());
    Ok(())
}

fn a_shadow_comes_and_goes_with_who_draws_the_frame() -> Result<(), String> {
    let compositor = Scripted::start("shade-leaves", offer(&[PLAIN]));
    let mut client = start_first(&compositor, "first-usual");
    wait_for_size(&compositor, 0, SIZE);
    settle(&compositor, &mut client);
    let plain = |desk: &mut Desk| {
        let window = &desk.surfaces[0];
        let framed = window.toplevel.as_ref().expect("a window").framed;
        let opaque = window.picture.as_ref().expect("a picture").opaque;
        (desk.parts.len(), framed, opaque)
    };
    assert_eq!(
        compositor.with(plain),
        (0, None, true),
        "it has no frame of ours"
    );
    for is_left in [true, false, true] {
        compositor.with(move |desk| desk.leave_frame(0, is_left));
        compositor.wait("the frame changes hands", move |desk| {
            let picture = desk.surfaces[0].picture.as_ref()?;
            (picture.opaque != is_left).then_some(())
        });
        settle(&compositor, &mut client);
        assert_eq!(!pieces(&compositor).is_empty(), is_left);
    }
    assert!(client.finish());
    Ok(())
}

fn without_stretching_a_window_is_round_and_has_no_shadow() -> Result<(), String> {
    let offer = Offer {
        fractions: false,
        ..undecorated()
    };
    let (compositor, client) = start("shade-none", offer);
    let (parts, alpha) = compositor.with(|desk| {
        let picture = desk.surfaces[0].picture.as_ref().expect("a picture");
        (desk.parts.len(), picture.pixels[3])
    });
    assert_eq!((parts, alpha), (0, 0));
    assert!(client.finish());
    Ok(())
}

fn a_popup_opens_beside_the_window_and_not_beside_its_shadow() -> Result<(), String> {
    let (compositor, mut client) = start("shade-popup", undecorated());
    client.say("open popup plain");
    let anchor = compositor.wait("no popup", |desk| {
        let popup = desk.popups().next()?;
        popup.picture.as_ref()?;
        Some(popup.popup.as_ref()?.rules.anchor)
    });
    let wanted = Rect::from_origin_size(
        Point { x: 10.0, y: 10.0 },
        smudge_core::geometry::Size::new(20.0, 20.0),
    );
    let wanted = [wanted.x0, wanted.y0, wanted.width(), wanted.height()];
    assert_eq!(anchor.map(|length| length as f32), wanted);
    assert!(client.finish());
    Ok(())
}
