use std::time::{Duration, Instant};

use smudge::core::app::{AppConfig, RepaintMode};
use smudge::core::timer::VirtualClock;

use super::*;

fn config() -> AppConfig {
    AppConfig {
        viewport: Size::new(320.0, 320.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Damage,
    }
}

#[test]
fn the_rows_go_on_where_they_were_after_a_pause() {
    let way = Way::new();
    let offset = way.offset.clone();
    let clock = VirtualClock::new(Instant::now());
    let shown = way.clone();
    let mut app = App::with_clock(config(), clock.clone().into(), move || list(shown));
    way.drive(&mut app);
    let frame = |app: &mut App, milliseconds| {
        clock.advance(Duration::from_millis(milliseconds));
        app.frame();
        offset.get().round()
    };
    assert_eq!(frame(&mut app, 0), 0.0);
    assert_eq!(frame(&mut app, 100), 90.0);
    app.set_activity(Activity::Paused);
    assert_eq!(frame(&mut app, 2500), 90.0);
    app.set_activity(Activity::Stopped);
    assert_eq!(frame(&mut app, 2500), 90.0);
    app.set_activity(Activity::Active);
    assert_eq!(frame(&mut app, 10), 90.0);
    assert_eq!(frame(&mut app, 10), 99.0);
}

#[test]
fn the_rows_move_and_rest_in_turn() {
    let clock = VirtualClock::new(Instant::now());
    let mut app = App::with_clock(config(), clock.clone().into(), moving_and_resting);
    for moves in [true, false, true, false] {
        app.frame();
        app.frame();
        assert_eq!(app.is_animating(), moves);
        assert!(moves || !app.needs_frame());
        clock.advance(Duration::from_secs(5));
    }
}
