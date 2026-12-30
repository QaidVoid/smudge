use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use smudge_core::geometry::Color;
use smudge_core::theme::ColorScheme;

use super::connection::Connection;
use super::settings::{self, Setting};
use super::wire::In;
use super::{APPEARANCE, Loop, PORTAL, PORTAL_PATH, SETTINGS, SETTINGS_RULE, Service, Wish};
use crate::color_scheme::Appearance;

#[path = "bus_tests/fake.rs"]
pub(crate) mod fake;

use fake::{Fake, Field, message, put_color, put_number, put_str};

impl Fake {
    /// Lets the thread in and takes its rule.
    fn subscribe(&mut self) {
        self.accept();
        let rule = self.call();
        assert_eq!((&*rule.member, &*rule.signature), ("AddMatch", "s"));
        assert_eq!(rule.texts(), [SETTINGS_RULE]);
        self.answer(rule.serial, "", &[], false);
    }

    /// Takes the question for `key`, and returns its number.
    fn asked(&mut self, member: &str, key: &str) -> u32 {
        let call = self.call();
        assert_eq!(
            (&*call.member, call.texts()),
            (member, vec![APPEARANCE.into(), key.into()])
        );
        assert_eq!((&*call.to, &*call.path), (PORTAL, PORTAL_PATH));
        assert_eq!((&*call.interface, &*call.signature), (SETTINGS, "ss"));
        call.serial
    }

    /// Takes the questions for the palette, and returns their numbers.
    fn asked_palette(&mut self) -> [u32; 3] {
        ["color-scheme", "accent-color", "contrast"].map(|key| self.asked("ReadOne", key))
    }

    fn number(&mut self, call: u32, value: u32) {
        let mut body = vec![];
        put_number(&mut body, value, false);
        self.answer(call, "v", &body, false);
    }

    fn color(&mut self, call: u32, rgb: [f64; 3]) {
        let mut body = vec![];
        put_color(&mut body, rgb, false);
        self.answer(call, "v", &body, false);
    }

    /// Tells everybody of a change of a number.
    fn changes(&mut self, key: &str, value: u32) {
        self.signal(
            PORTAL_PATH,
            "SettingChanged",
            "ssv",
            &changed(APPEARANCE, key, value),
            None,
        );
    }

    fn signal(&mut self, path: &str, member: &str, kind: &str, body: &[u8], to: Option<&str>) {
        let mut fields = vec![
            (1, Field::Path(path)),
            (2, Field::Str(SETTINGS)),
            (3, Field::Str(member)),
            (7, Field::Str(":1.7")),
            (8, Field::Signature(kind)),
        ];
        fields.extend(to.map(|to| (6, Field::Str(to))));
        self.write(&message(4, 5, &fields, body, false));
    }
}

fn changed(space: &str, key: &str, value: u32) -> Vec<u8> {
    let mut body = vec![];
    put_str(&mut body, space, false);
    put_str(&mut body, key, false);
    put_number(&mut body, value, false);
    body
}

/// Lets the thread serve `wishes` on a bus that does what `script` says, until that ends
/// the connection.
fn serve(wishes: impl IntoIterator<Item = Wish>, script: impl FnOnce(&mut Fake) + Send + 'static) {
    let (mut bus, socket) = Fake::pair();
    let bus = thread::spawn(move || script(&mut bus));
    let (woken, wake) = std::os::unix::net::UnixStream::pair().expect("a pair of sockets");
    woken
        .set_nonblocking(true)
        .expect("the socket does not block");
    let mut served = Loop::new(|| None, woken, Service::default());
    served.session = Connection::enter(socket, 1000);
    for wish in wishes {
        served.grant(wish);
    }
    while served.session.is_some() {
        assert!(served.session.as_mut().is_some_and(Connection::flush));
        assert!(served.sleep());
        served.hear();
    }
    served.run();
    drop(wake);
    bus.join().expect("the bus did all of it");
}

/// Returns every palette that is reported on a bus that does what `script` says.
fn palettes(script: impl FnOnce(&mut Fake) + Send + 'static) -> Vec<Appearance> {
    let (wish, reports) = palette(0);
    serve([wish], script);
    reports.try_iter().collect()
}

fn palette(id: u64) -> (Wish, Receiver<Appearance>) {
    let (tell, reports) = channel();
    let deliver = move |report| {
        let _ = tell.send(report);
    };
    (Wish::Palette(id, Box::new(deliver)), reports)
}

fn motion(id: u64) -> (Wish, Receiver<bool>) {
    let (tell, reports) = channel();
    let deliver = move |report| {
        let _ = tell.send(report);
    };
    (Wish::Motion(id, Box::new(deliver)), reports)
}

const NONE: Appearance = Appearance {
    scheme: None,
    accent: None,
    contrast: false,
};

fn scheme(scheme: ColorScheme) -> Appearance {
    Appearance {
        scheme: Some(scheme),
        ..NONE
    }
}

#[test]
fn the_palette_comes_together_and_then_with_every_change() {
    let reports = palettes(|bus| {
        bus.subscribe();
        let [scheme, accent, contrast] = bus.asked_palette();
        bus.number(contrast, 1);
        bus.color(accent, [0.0, 0.5, 1.0]);
        bus.number(scheme, 1);
        bus.changes("color-scheme", 0);
        bus.changes("contrast", 2);
    });
    let accent = Some(Color::rgb(0, 128, 255));
    let first = Appearance {
        scheme: Some(ColorScheme::Dark),
        accent,
        contrast: true,
    };
    let light = Appearance {
        scheme: Some(ColorScheme::Light),
        ..first
    };
    assert_eq!(
        reports,
        [
            first,
            light,
            Appearance {
                contrast: false,
                ..light
            }
        ]
    );
}

#[test]
fn the_first_portals_are_asked_in_their_way() {
    let reports = palettes(|bus| {
        bus.subscribe();
        for call in bus.asked_palette() {
            bus.refuse(call);
        }
        let scheme = bus.asked("Read", "color-scheme");
        let mut body = b"\x01v\0".to_vec();
        put_number(&mut body, 1, true);
        bus.answer(scheme, "v", &body, true);
        for key in ["accent-color", "contrast"] {
            let call = bus.asked("Read", key);
            bus.refuse(call);
        }
    });
    assert_eq!(reports, [scheme(ColorScheme::Dark)]);
}

#[test]
fn a_portal_that_answers_nothing_still_tells_of_changes() {
    let reports = palettes(|bus| {
        bus.subscribe();
        for call in bus.asked_palette() {
            bus.refuse(call);
        }
        for key in ["color-scheme", "accent-color", "contrast"] {
            let call = bus.asked("Read", key);
            bus.refuse(call);
        }
        bus.changes("color-scheme", 1);
    });
    assert_eq!(reports, [NONE, scheme(ColorScheme::Dark)]);
}

#[test]
fn a_change_during_a_read_makes_it_read_again() {
    let reports = palettes(|bus| {
        bus.subscribe();
        let [scheme, accent, contrast] = bus.asked_palette();
        bus.changes("color-scheme", 1);
        bus.number(scheme, 0);
        bus.color(accent, [1.0; 3]);
        bus.number(contrast, 0);
        let again = bus.asked("ReadOne", "color-scheme");
        bus.number(again, 0);
    });
    let accent = Some(Color::rgb(255, 255, 255));
    assert_eq!(
        reports,
        [Appearance {
            accent,
            ..scheme(ColorScheme::Light)
        }]
    );
}

#[test]
fn reads_that_all_race_a_change_leave_the_last_change() {
    let reports = palettes(|bus| {
        bus.subscribe();
        let [mut scheme, accent, contrast] = bus.asked_palette();
        bus.color(accent, [0.0; 3]);
        bus.number(contrast, 0);
        for again in [true, true, false] {
            bus.changes("color-scheme", 1);
            bus.number(scheme, 0);
            if again {
                scheme = bus.asked("ReadOne", "color-scheme");
            }
        }
    });
    let accent = Some(Color::rgb(0, 0, 0));
    assert_eq!(
        reports,
        [Appearance {
            accent,
            ..scheme(ColorScheme::Dark)
        }]
    );
}

#[test]
fn a_change_during_a_read_that_fails_is_the_value() {
    let reports = palettes(|bus| {
        bus.subscribe();
        let [scheme, accent, contrast] = bus.asked_palette();
        bus.changes("color-scheme", 1);
        bus.color(accent, [0.0; 3]);
        bus.number(contrast, 0);
        bus.refuse(scheme);
        let old = bus.asked("Read", "color-scheme");
        bus.refuse(old);
    });
    let accent = Some(Color::rgb(0, 0, 0));
    assert_eq!(
        reports,
        [Appearance {
            accent,
            ..scheme(ColorScheme::Dark)
        }]
    );
}

#[test]
fn signals_that_are_not_the_portals_change_nothing() {
    let reports = palettes(|bus| {
        bus.subscribe();
        let calls = bus.asked_palette();
        bus.number(calls[0], 1);
        bus.color(calls[1], [2.0; 3]);
        bus.number(calls[2], 0);
        let light = changed(APPEARANCE, "color-scheme", 2);
        bus.signal(PORTAL_PATH, "SettingChanged", "ssv", &light, Some(":1.42"));
        bus.signal("/elsewhere", "SettingChanged", "ssv", &light, None);
        bus.signal(PORTAL_PATH, "Told", "ssv", &light, None);
        bus.signal(PORTAL_PATH, "SettingChanged", "sss", &light, None);
        bus.signal(PORTAL_PATH, "SettingChanged", "ssv", &light[..9], None);
        let other = changed("org.example", "color-scheme", 2);
        bus.signal(PORTAL_PATH, "SettingChanged", "ssv", &other, None);
        bus.changes("accent-color", 2);
        bus.changes("reduced-motion", 1);
        bus.number(700, 2);
        bus.refuse(701);
    });
    assert_eq!(reports, [scheme(ColorScheme::Dark)]);
}

#[test]
fn a_bus_that_ends_or_breaks_leaves_what_it_told() {
    let ended = palettes(|bus| {
        bus.subscribe();
        let calls = bus.asked_palette();
        bus.number(calls[0], 1);
    });
    assert_eq!(ended, [scheme(ColorScheme::Dark)]);
    let broken = palettes(|bus| {
        bus.subscribe();
        bus.asked_palette();
        bus.write(b"nothing of the protocol");
        bus.ends();
    });
    assert_eq!(broken, [NONE]);
}

#[test]
fn without_a_bus_the_palette_is_reported_at_once() {
    let (woken, _wake) = std::os::unix::net::UnixStream::pair().expect("a pair of sockets");
    let mut served = Loop::new(|| None, woken, Service::default());
    let ((palette, palettes), (motion, motions)) = (palette(0), motion(1));
    served.grant(palette);
    served.grant(motion);
    assert_eq!(palettes.try_iter().collect::<Vec<_>>(), [NONE]);
    assert!(motions.try_iter().next().is_none());
}

#[test]
fn a_thread_without_a_bus_ends_and_says_so() {
    let (wish, reports) = palette(0);
    let service = Service::start(|| None, wish).expect("the thread starts");
    let wait = Duration::from_secs(10);
    assert_eq!(reports.recv_timeout(wait), Ok(NONE));
    let ended = std::sync::mpsc::RecvTimeoutError::Disconnected;
    assert_eq!(reports.recv_timeout(wait), Err(ended));
    assert!(service.post(motion(1).0).is_err());
}

#[test]
fn motion_and_palette_share_a_connection_and_nothing_else() {
    let ((palette, palettes), (motion, motions)) = (palette(0), motion(1));
    serve([motion, palette], |bus| {
        bus.subscribe();
        let motion = bus.asked("ReadOne", "reduced-motion");
        let palette = bus.asked_palette();
        bus.number(motion, 1);
        for call in palette {
            bus.number(call, 1);
        }
        let accent = bus.asked("Read", "accent-color");
        bus.refuse(accent);
        bus.changes("reduced-motion", 2);
        bus.changes("reduced-motion", 1);
    });
    assert_eq!(motions.try_iter().collect::<Vec<_>>(), [true, false, true]);
    let all = Appearance {
        contrast: true,
        ..scheme(ColorScheme::Dark)
    };
    assert_eq!(palettes.try_iter().collect::<Vec<_>>(), [all]);
}

#[test]
fn a_watch_that_ended_drops_what_it_reports_to() {
    let ((palette, palettes), (motion, motions)) = (palette(3), motion(4));
    let wishes = [palette, motion, Wish::End(3), Wish::End(4)];
    serve(wishes, |bus| {
        bus.subscribe();
        bus.asked_palette();
        bus.asked("ReadOne", "reduced-motion");
        bus.changes("reduced-motion", 1);
    });
    let wait = Duration::ZERO;
    let ended = std::sync::mpsc::RecvTimeoutError::Disconnected;
    assert_eq!(palettes.recv_timeout(wait), Err(ended));
    assert_eq!(motions.recv_timeout(wait), Err(ended));
}

#[test]
fn an_accent_reads_in_both_ways_and_only_whole() {
    for (big, wrapped) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut body = if wrapped { b"\x01v\0".to_vec() } else { vec![] };
        put_color(&mut body, [0.0, 0.5, 1.0], big);
        let read = |bytes: &[u8], key: &str| settings::reply(In::new(bytes, big), key, wrapped);
        let accent = Setting::Accent(Some(Color::rgb(0, 128, 255)));
        assert_eq!(read(&body, "accent-color"), Some(accent));
        for end in 0..body.len() {
            assert_eq!(
                read(&body[..end], "accent-color"),
                None,
                "cut at byte {end}"
            );
        }
        assert_eq!(read(&body, "contrast"), None);
        body.push(0);
        assert_eq!(read(&body, "accent-color"), None);
    }
}

#[test]
fn an_accent_out_of_range_is_none() {
    for bad in [-0.01, 1.01, f64::INFINITY, f64::NAN] {
        for at in 0..3 {
            let mut rgb = [0.5; 3];
            rgb[at] = bad;
            let mut body = vec![];
            put_color(&mut body, rgb, false);
            let read = settings::reply(In::new(&body, false), "accent-color", false);
            assert_eq!(read, Some(Setting::Accent(None)));
        }
    }
}
