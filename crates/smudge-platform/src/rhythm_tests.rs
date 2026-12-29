use super::*;

const SECOND: Duration = Duration::from_secs(1);

/// Draws frames that take `drawing` each for ten seconds, as soon as `tells` and the
/// rhythm let the next one start, and returns when each started, from the first one on.
/// `tells` gets the end of a frame.
fn frames(
    rate: Option<u32>,
    drawing: Duration,
    tells: impl Fn(Duration) -> Duration,
) -> Vec<Duration> {
    let rhythm = Rhythm::default();
    let start = Instant::now();
    let mut at = Duration::ZERO;
    let mut all = Vec::new();
    while at < 10 * SECOND {
        assert!(!rhythm.is_early(start + at));
        all.push(at);
        rhythm.begin(start + at);
        let end = at + drawing;
        rhythm.follow(rate, start + end);
        let due = rhythm.due().expect("a frame was drawn") - start;
        at = tells(end).max(due);
    }
    all
}

#[test]
fn a_window_system_that_never_waits_gets_the_frames_of_the_monitor() {
    for (rate, wanted) in [(Some(60_000), 600), (Some(144_000), 1440), (None, 600)] {
        let count = frames(rate, SECOND / 1000, |end| end).len();
        assert!(
            (wanted..=wanted * 102 / 100).contains(&count),
            "{count} at {rate:?}"
        );
    }
}

#[test]
fn every_refresh_of_a_monitor_gets_its_frame() {
    for rate in [59_940, 60_000, 120_000, 144_000] {
        for (off, first) in [(0.995, 0), (1.0, 3), (1.005, 6)] {
            let refresh = Duration::from_secs_f64(1000.0 / f64::from(rate) * off);
            // The word of a refresh comes up to a third of one late, or not at all late.
            let late = |count: u32| refresh * (count * 7919 % 100) / 300;
            let first = refresh * first / 10;
            let told = |end: Duration| {
                let count = (end + first).div_duration_f64(refresh) as u32 + 1;
                refresh * count - first + late(count)
            };
            let all = frames(Some(rate), SECOND / 1000, told);
            let on = |at: &Duration| (*at + first).div_duration_f64(refresh) as u32;
            for pair in all.windows(2) {
                assert_eq!(on(&pair[1]), on(&pair[0]) + 1, "{rate}, {off}: {pair:?}");
            }
            // Once the rhythm has found the refreshes, it holds no frame back.
            for pair in all[300..].windows(2) {
                assert_eq!(pair[1], told(pair[0] + SECOND / 1000), "{rate}, {off}");
            }
        }
    }
}

#[test]
fn a_frame_that_takes_longer_than_a_refresh_is_followed_at_once() {
    let drawing = SECOND / 20;
    let all = frames(Some(60_000), drawing, |end| end);
    assert!(all.windows(2).all(|pair| pair[1] - pair[0] == drawing));
}

#[test]
fn the_frame_after_a_rest_comes_at_once_and_the_next_a_refresh_later() {
    let rhythm = Rhythm::default();
    let start = Instant::now();
    rhythm.follow(Some(60_000), start);
    assert!(rhythm.is_early(start + SECOND / 100));
    let later = start + 3 * SECOND;
    assert!(!rhythm.is_early(later));
    rhythm.begin(later);
    rhythm.follow(Some(60_000), later);
    assert!(rhythm.is_early(later + SECOND / 62));
    assert!(!rhythm.is_early(later + SECOND / 60));
}

#[test]
fn a_rate_that_no_monitor_has_counts_as_unknown() {
    for rate in [0, 1, 9_999, 1_000_001, u32::MAX] {
        let rhythm = Rhythm::default();
        let start = Instant::now();
        rhythm.follow(Some(rate), start);
        assert!(rhythm.is_early(start + SECOND / 62), "{rate}");
        assert!(!rhythm.is_early(start + SECOND / 60), "{rate}");
    }
}
