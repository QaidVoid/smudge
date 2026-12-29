use super::*;

const REFRESH: Duration = Duration::from_nanos(16_666_667);

/// How a server answers a question about a refresh that is asked during the refresh
/// `now`: with which one, and at the start of which one, or at once.
type Server = fn(asked: u64, now: u64) -> (u64, Option<u64>);

/// Waits for the refresh, and for the next one if it is there already.
fn plain(asked: u64, now: u64) -> (u64, Option<u64>) {
    let at = asked.max(now + 1);
    (at, Some(at))
}

/// Tells of each refresh when the one before starts.
fn ahead(asked: u64, now: u64) -> (u64, Option<u64>) {
    let at = asked.max(now + 1) - 1;
    (at, (at > now).then_some(at))
}

/// Draws a frame whenever one can start during `count` refreshes, and returns the
/// refresh of each.
fn drawn(server: Server, first: u64, count: u64) -> Vec<u64> {
    let start = Instant::now();
    let pace = Pace::default();
    let on = |refresh: u64| start + REFRESH * (refresh - first) as u32;
    let drawing = REFRESH / 10;
    let (mut now, mut at) = (first, start);
    let mut all = Vec::new();
    while now < first + count {
        all.push(now);
        pace.rhythm.begin(at);
        let end = at + drawing;
        pace.rhythm.follow(None, end);
        let asked = pace.ask(end).expect("the last question has its answer");
        let (refresh, when) = server(asked, now);
        let told = when.map_or(end, on);
        pace.hear(refresh, told);
        at = told.max(pace.due().expect("a frame was drawn"));
        assert!(!pace.is_early(at));
        now = first + (at - start).div_duration_f64(REFRESH) as u64;
    }
    all
}

#[test]
fn every_refresh_gets_its_frame_whichever_way_the_server_counts() {
    for server in [plain, ahead] {
        let all = drawn(server, 1000, 600);
        let mut pairs = all.windows(2);
        assert!(pairs.all(|pair| pair[1] <= pair[0] + 1), "{all:?}");
        assert!((600..610).contains(&all.len()), "{}", all.len());
    }
}

#[test]
fn a_server_that_tells_ahead_is_asked_for_the_refresh_after_the_next() {
    let pace = Pace::default();
    let now = Instant::now();
    assert_eq!(pace.ask(now), Some(0));
    assert_eq!(pace.ask(now), None, "the answer is still to come");
    pace.hear(7, now);
    assert_eq!(pace.ask(now), Some(8));
    pace.hear(7, now);
    assert_eq!(pace.ask(now), Some(9));
    pace.hear(8, now);
    assert_eq!(pace.ask(now), Some(10));
    pace.hear(10, now);
    assert_eq!(pace.ask(now), Some(11), "it does not count ahead after all");
}

#[test]
fn a_silent_server_holds_only_one_frame_back() {
    let pace = Pace::default();
    let now = Instant::now();
    pace.rhythm.follow(None, now);
    pace.ask(now);
    assert!(pace.is_early(now + PATIENCE - REFRESH));
    let later = now + PATIENCE;
    assert_eq!(pace.due(), Some(later));
    assert!(!pace.is_early(later));
    pace.rhythm.follow(None, later);
    assert_eq!(pace.ask(later), None);
    assert!(pace.is_early(later + REFRESH / 2));
    assert!(!pace.is_early(later + REFRESH));
}

#[test]
fn a_server_is_waited_for_again_once_it_answers_in_time() {
    let pace = Pace::default();
    let now = Instant::now();
    pace.ask(now);
    let late = now + 2 * PATIENCE;
    assert!(!pace.is_early(late));
    pace.hear(5, late);
    pace.ask(late);
    assert!(!pace.is_early(late), "the last answer took too long");
    pace.hear(6, late + REFRESH);
    pace.ask(late + REFRESH);
    assert!(pace.is_early(late + REFRESH));
}
