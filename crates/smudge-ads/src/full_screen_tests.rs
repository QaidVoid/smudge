use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::geometry::Point;
use smudge_core::reactive::{Get, Owner};
use smudge_core::style::px;
use smudge_core::widget::panel;
use smudge_core::window::Activity;
use smudge_test::Harness;

use super::{
    AppOpen, CLOSED, Interstitial, LOADED, NOT_LOADED, NOT_SHOWN, NotReady, OLD, RETURNED, REWARD,
    Reward, Rewarded, SHOWN, ShowEvent, Showing, app_open, interstitial, is_unit, reward_intro,
    rewarded, rewarded_interstitial,
};
use crate::tests::{LOG, Phone, is_quiet};
use crate::{AdsConfig, AgeTreatment, Answer, start};

/// Units of nobody. No test reaches Google.
pub(crate) const UNIT: &str = "ca-app-pub-1/2";
const OTHER: &str = "ca-app-pub-1/3";

type Heard<T> = Rc<RefCell<Vec<T>>>;

pub(crate) fn ok() -> Answer {
    Answer::Ok(vec![1])
}

/// Returns a reward from an earlier run, as Java sends it.
fn reward(id: char, unit: &str) -> Vec<u8> {
    reward_of(0, id, unit)
}

/// Returns the reward for an ad that this place showed.
fn reward_of(place: u32, id: char, unit: &str) -> Vec<u8> {
    let id = String::from(id).repeat(36);
    let length = u8::try_from(unit.len()).expect("a unit is short");
    let head = [
        &[REWARD],
        &10_i32.to_le_bytes()[..],
        &place.to_le_bytes(),
        id.as_bytes(),
        &[length],
    ]
    .concat();
    [&head, unit.as_bytes(), b"\x05\0coins"].concat()
}

fn ids(rewards: &Heard<Reward>) -> String {
    let rewards = rewards.take();
    rewards.iter().map(|reward| &reward.id[..1]).collect()
}

impl Phone {
    fn interstitial(&mut self, unit: &str) -> Interstitial {
        self.app(|| interstitial(unit))
    }

    /// Makes a place for rewards, once Java has looked for old ones.
    fn rewarded(&mut self, unit: &str) -> (Rewarded, Heard<Reward>) {
        let heard: Heard<Reward> = Rc::default();
        let kept = Rc::clone(&heard);
        let place = self.app(|| rewarded(unit, move |reward| kept.borrow_mut().push(reward)));
        assert_eq!(self.answer("rewards", ok()), unit.as_bytes());
        (place, heard)
    }

    /// Answers a load, and returns the number of its ad.
    pub(crate) fn loads(&mut self) -> u32 {
        let message = self.answer("load", ok());
        u32::from_le_bytes(message[1..5].try_into().expect("four bytes"))
    }

    /// Brings the ad that a place asked for.
    pub(crate) fn brings(&mut self) -> u32 {
        let number = self.loads();
        self.event(LOADED, number, "");
        number
    }

    pub(crate) fn drops(&mut self, number: u32) {
        assert_eq!(self.answer("drop", ok()), number.to_le_bytes());
    }

    /// Shows an ad and returns what is heard of it.
    fn shows(&mut self, place: &Interstitial, number: u32) -> Heard<ShowEvent> {
        let heard = Heard::default();
        let kept = Rc::clone(&heard);
        let shown = self.app(|| place.show(move |event| kept.borrow_mut().push(event)));
        assert_eq!(shown, Ok(Showing::This));
        assert_eq!(self.answer("show", ok()), number.to_le_bytes());
        heard
    }

    pub(crate) fn waits(&mut self, seconds: u64) {
        self.harness.advance(Duration::from_secs(seconds));
        self.harness.settle();
    }
}

#[test]
fn a_place_loads_only_once_the_app_is_ready_and_in_front() {
    let mut phone = Phone::new();
    let place = phone.interstitial(UNIT);
    assert!(is_quiet());
    phone.start(AdsConfig::new());
    phone.says("consent", true, false, "");
    phone.harness.app().set_activity(Activity::Paused);
    phone.harness.settle();
    phone.answer("initialize", ok());
    assert!(is_quiet(), "nobody looks at the app");
    phone.harness.app().set_activity(Activity::Active);
    phone.harness.settle();
    let message = phone.answer("load", ok());
    assert_eq!(
        message,
        [&[0, 1, 0, 0, 0, 1, 0, 0, 0], UNIT.as_bytes()].concat()
    );
    assert!(!place.is_ready().get());
    phone.event(LOADED, 1, "");
    assert!(place.is_ready().get());
    assert!(is_quiet());
}

#[test]
fn a_show_tells_one_start_and_one_end_and_loads_the_next_ad() {
    let mut phone = Phone::ready();
    let place = phone.interstitial(UNIT);
    let number = phone.brings();
    let heard = phone.shows(&place, number);
    assert!(!place.is_ready().get());
    for kind in [SHOWN, SHOWN, CLOSED, CLOSED, SHOWN, NOT_SHOWN] {
        phone.event(kind, number, "late");
    }
    assert_eq!(heard.take(), [ShowEvent::Shown, ShowEvent::Closed]);
    assert_ne!(phone.brings(), number);
    assert!(place.is_ready().get());
    assert!(is_quiet());
}

#[test]
fn a_new_activity_cancels_no_show() {
    let mut phone = Phone::ready();
    let place = phone.interstitial(UNIT);
    let number = phone.brings();
    let heard = phone.shows(&place, number);
    phone.event(SHOWN, number, "");
    for activity in [Activity::Stopped, Activity::Active] {
        phone.harness.app().set_activity(activity);
        phone.waits(5);
    }
    assert_eq!(heard.take(), [ShowEvent::Shown]);
    phone.event(CLOSED, number, "");
    assert_eq!(heard.take(), [ShowEvent::Closed]);
}

/// Shows an ad of which Android destroys the activity while the person is
/// elsewhere. Java tells its end once the app is in front again.
fn destroyed_ad(
    phone: &mut Phone,
    place: &Interstitial,
    on_event: impl FnMut(ShowEvent) + 'static,
) {
    let number = phone.brings();
    assert_eq!(phone.app(|| place.show(on_event)), Ok(Showing::This));
    phone.answer("show", ok());
    phone.event(SHOWN, number, "");
    for activity in [Activity::Stopped, Activity::Active] {
        phone.harness.app().set_activity(activity);
        phone.harness.settle();
    }
    phone.event(CLOSED, number, "");
}

#[test]
fn an_ad_that_android_destroyed_leaves_no_app_muted() {
    let mut phone = Phone::ready();
    let place = phone.interstitial(UNIT);
    let muted = Rc::new(RefCell::new(Vec::new()));
    let kept = Rc::clone(&muted);
    destroyed_ad(&mut phone, &place, move |event| {
        kept.borrow_mut().push(event == ShowEvent::Shown);
    });
    assert_eq!(muted.take(), [true, false]);
}

#[test]
fn an_ad_that_android_destroyed_does_not_keep_the_next_one_away() {
    let mut phone = Phone::ready();
    let place = phone.interstitial(UNIT);
    destroyed_ad(&mut phone, &place, |_| {});
    let number = phone.brings();
    let heard = phone.shows(&place, number);
    phone.event(SHOWN, number, "");
    assert_eq!(heard.take(), [ShowEvent::Shown]);
}

#[test]
fn the_end_of_the_app_cancels_a_show_once() {
    let mut phone = Phone::ready();
    let place = phone.interstitial(UNIT);
    let number = phone.brings();
    let heard = phone.shows(&place, number);
    phone.event(SHOWN, number, "");
    drop(phone);
    assert_eq!(heard.take(), [ShowEvent::Shown, ShowEvent::Cancelled]);
    assert_eq!(place.show(|_| {}), Err(NotReady));
}

#[test]
fn without_an_ad_a_show_says_so_and_nothing_else() {
    let mut phone = Phone::ready();
    let place = phone.interstitial(UNIT);
    let show = |phone: &mut Phone| phone.app(|| place.show(|_| panic!("there is no ad")));
    assert_eq!(show(&mut phone), Err(NotReady));
    let number = phone.loads();
    assert_eq!(show(&mut phone), Err(NotReady));
    phone.event(LOADED, number, "");
    phone.event(OLD, number, "");
    assert_eq!(show(&mut phone), Err(NotReady));
    phone.brings();
    assert!(is_quiet());
}

#[test]
fn only_one_ad_shows_at_a_time() {
    let mut phone = Phone::ready();
    let place = phone.interstitial(UNIT);
    let number = phone.brings();
    let (other, _) = phone.rewarded(OTHER);
    let second = phone.brings();
    let heard = phone.shows(&place, number);
    let show = |phone: &mut Phone| phone.app(|| other.show(|_| {}));
    assert_eq!(show(&mut phone), Ok(Showing::Another));
    assert!(other.is_ready().get());
    phone.event(CLOSED, number, "");
    assert_eq!(heard.take(), [ShowEvent::Closed]);
    phone.loads();
    assert_eq!(show(&mut phone), Ok(Showing::This));
    assert_eq!(phone.answer("show", ok()), second.to_le_bytes());
}

#[test]
fn a_show_that_fails_ends_with_the_reason_and_loads_again() {
    let failed = |reason| [ShowEvent::Failed(String::from(reason))];
    let mut phone = Phone::ready();
    let place = phone.interstitial(UNIT);
    let number = phone.brings();
    let heard = phone.shows(&place, number);
    phone.event(NOT_SHOWN, number, "no window");
    assert_eq!(heard.take(), failed("no window"));
    assert_eq!(LOG.take(), ["an ad did not show, because no window"]);

    for (answer, reason) in [
        (
            Answer::Failed(String::from("it was too old")),
            "it was too old",
        ),
        (Answer::Cancelled, "the app cannot show ads now"),
    ] {
        let number = phone.brings();
        let kept = Rc::clone(&heard);
        let shown = phone.app(|| place.show(move |event| kept.borrow_mut().push(event)));
        assert_eq!(shown, Ok(Showing::This));
        phone.event(OLD, number, "");
        phone.answer("show", answer);
        phone.drops(number);
        assert_eq!(heard.take(), failed(reason));
    }
    phone.brings();
    assert!(is_quiet());
}

#[test]
fn a_load_that_fails_waits_longer_each_time_up_to_an_hour() {
    let mut phone = Phone::ready();
    let place = phone.interstitial(UNIT);
    for minutes in [1, 2, 4, 8, 16, 32, 60, 60] {
        let number = phone.loads();
        phone.event(NOT_LOADED, number, "no ad");
        let log = format!("no ad for {UNIT}, because no ad");
        assert_eq!(LOG.take(), [log]);
        for activity in [Activity::Paused, Activity::Active] {
            phone.harness.app().set_activity(activity);
            phone.waits(1);
        }
        phone.waits(minutes * 60 - 3);
        assert!(is_quiet(), "it asked again before {minutes} minutes");
        phone.waits(2);
    }
    let number = phone.brings();
    assert!(place.is_ready().get());
    phone.event(OLD, number, "");
    let number = phone.loads();
    phone.event(NOT_LOADED, number, "no ad");
    phone.waits(61);
    phone.loads();
}

#[test]
fn a_load_that_lost_its_activity_is_asked_for_again() {
    let mut phone = Phone::ready();
    let _place = phone.interstitial(UNIT);
    phone.answer("load", Answer::Cancelled);
    assert!(is_quiet());
    phone.waits(1);
    phone.brings();
    assert_eq!(LOG.take(), [""; 0]);
}

#[test]
fn another_answer_of_the_person_throws_away_what_was_loaded_before() {
    let mut phone = Phone::ready();
    let place = phone.interstitial(UNIT);
    let first = phone.brings();
    let _other = phone.interstitial(OTHER);
    let second = phone.loads();
    phone.tap();
    phone.says("options", true, true, "");
    phone.drops(first);
    phone.drops(second);
    assert!(!place.is_ready().get());
    phone.loads();
    phone.loads();
    phone.event(LOADED, second, "");
    phone.event(LOADED, first, "");
    assert!(!place.is_ready().get());
    assert!(is_quiet());
}

#[test]
fn no_place_loads_or_keeps_an_ad_once_ads_are_blocked() {
    let child = || AdsConfig::new().age_treatment(AgeTreatment::Child);
    let mut phone = Phone::ready();
    let place = phone.interstitial(UNIT);
    let number = phone.brings();
    phone.start(child());
    phone.answer("stop", ok());
    phone.drops(number);
    phone.waits(100);
    assert!(!place.is_ready().get());
    assert!(is_quiet());

    let mut phone = Phone::ready();
    let place = phone.interstitial(UNIT);
    let number = phone.brings();
    let _other = phone.interstitial(OTHER);
    phone.says("load", false, true, "");
    phone.drops(number);
    phone.drops(number + 1);
    assert!(!place.is_ready().get());
    phone.waits(100);
    assert!(is_quiet());
}

#[test]
fn an_ad_that_shows_goes_on_when_ads_are_blocked() {
    let mut phone = Phone::ready();
    let place = phone.interstitial(UNIT);
    let number = phone.brings();
    let heard = phone.shows(&place, number);
    phone.event(SHOWN, number, "");
    phone.start(AdsConfig::new().age_treatment(AgeTreatment::Child));
    phone.answer("stop", ok());
    phone.event(CLOSED, number, "");
    assert_eq!(heard.take(), [ShowEvent::Shown, ShowEvent::Closed]);
    assert!(is_quiet());
}

#[test]
fn a_show_that_was_only_asked_for_ends_when_ads_are_blocked() {
    let mut phone = Phone::ready();
    let place = phone.interstitial(UNIT);
    let number = phone.brings();
    let heard = Heard::default();
    let kept = Rc::clone(&heard);
    let shown = phone.app(|| {
        let shown = place.show(move |event| kept.borrow_mut().push(event));
        start(AdsConfig::new().age_treatment(AgeTreatment::Child));
        shown
    });
    assert_eq!(shown, Ok(Showing::This));
    phone.answer("show", Answer::Failed(String::from("no ads anymore")));
    phone.answer("stop", ok());
    phone.drops(number);
    let failed = ShowEvent::Failed(String::from("no ads anymore"));
    assert_eq!(heard.take(), [failed]);
    assert!(is_quiet());
}

#[test]
fn a_place_that_goes_takes_its_ad_along_but_not_the_one_that_shows() {
    let mut phone = Phone::ready();
    let place = phone.interstitial(UNIT);
    let clone = place.clone();
    let number = phone.brings();
    phone.app(|| drop(place));
    assert!(is_quiet());
    phone.app(|| drop(clone));
    phone.drops(number);

    let place = phone.interstitial(UNIT);
    let number = phone.brings();
    let heard = phone.shows(&place, number);
    phone.app(|| drop(place));
    phone.event(SHOWN, number, "");
    phone.event(CLOSED, number, "");
    assert_eq!(heard.take(), [ShowEvent::Shown, ShowEvent::Closed]);
    assert!(is_quiet(), "nobody would see the next ad");

    let place = Rc::new(phone.interstitial(UNIT));
    let number = phone.brings();
    let kept = Rc::clone(&place);
    let shown = phone.app(|| place.show(move |_| drop(kept.is_ready())));
    assert_eq!(shown, Ok(Showing::This));
    phone.answer("show", ok());
    phone.app(|| drop(place));
    phone.event(CLOSED, number, "");
    assert!(is_quiet(), "only the function of the show had the place");
}

#[test]
fn a_reward_comes_once_however_late_and_often_java_tells_it() {
    let mut phone = Phone::ready();
    let (place, heard) = phone.rewarded(UNIT);
    let number = phone.brings();
    assert_eq!(phone.app(|| place.show(|_| {})), Ok(Showing::This));
    phone.answer("show", ok());
    phone.event(SHOWN, number, "");
    phone.event(CLOSED, number, "");
    phone.loads();
    phone.send(&reward('a', UNIT));
    let id = "a".repeat(36);
    let wanted = Reward {
        id: id.clone(),
        kind: String::from("coins"),
        amount: 10,
    };
    assert_eq!(heard.take(), [wanted]);
    assert_eq!(phone.answer("paid", Answer::Cancelled), id.as_bytes());
    phone.send(&reward('a', UNIT));
    phone.answer("paid", ok());
    phone.harness.app().set_activity(Activity::Paused);
    phone.harness.settle();
    phone.harness.app().set_activity(Activity::Active);
    phone.harness.settle();
    phone.answer("paid", ok());
    assert_eq!(ids(&heard), "");
    assert!(is_quiet());
}

#[test]
fn a_reward_waits_for_a_place_with_its_unit() {
    let mut phone = Phone::new();
    let (_place, heard) = phone.rewarded(UNIT);
    let _same_unit = phone.interstitial(OTHER);
    phone.send(&reward('a', OTHER));
    assert_eq!(ids(&heard), "");
    assert!(is_quiet(), "a reward that nobody got has to stay");
    let (_other, others) = phone.rewarded(OTHER);
    phone.send(&reward('a', OTHER));
    phone.send(&reward('b', UNIT));
    assert_eq!((ids(&heard), ids(&others)), ("b".into(), "a".into()));
    phone.answer("paid", ok());
    phone.answer("paid", ok());
    for cut in 0..reward('c', UNIT).len() {
        phone.send(&reward('c', UNIT)[..cut]);
    }
    assert_eq!(ids(&heard), "");
}

#[test]
fn a_reward_goes_to_the_place_that_showed_the_ad() {
    let mut phone = Phone::ready();
    let (_first, firsts) = phone.rewarded(UNIT);
    phone.brings();
    let (second, seconds) = phone.rewarded(UNIT);
    let message = phone.answer("load", ok());
    let place = u32::from_le_bytes(message[5..9].try_into().expect("four bytes"));
    phone.send(&reward_of(place, 'a', UNIT));
    phone.answer("paid", ok());
    assert_eq!((ids(&firsts), ids(&seconds)), ("".into(), "a".into()));

    phone.app(|| drop(second));
    phone.answer("drop", ok());
    phone.send(&reward_of(place, 'b', UNIT));
    assert!(is_quiet(), "a reward that nobody got has to stay");
    let (_third, thirds) = phone.rewarded(UNIT);
    phone.loads();
    assert_eq!((ids(&firsts), ids(&thirds)), ("".into(), "".into()));
}

#[test]
fn java_looks_for_old_rewards_again_when_it_could_not() {
    let mut phone = Phone::new();
    let _place = phone.app(|| rewarded(UNIT, |_| {}));
    phone.answer("rewards", Answer::Cancelled);
    phone.harness.app().set_activity(Activity::Paused);
    phone.harness.settle();
    assert!(is_quiet());
    phone.harness.app().set_activity(Activity::Active);
    phone.harness.settle();
    phone.answer("rewards", ok());
    assert!(is_quiet());
}

#[test]
fn a_text_that_is_no_unit_loads_nothing_and_is_named() {
    let mut phone = Phone::ready();
    let app = "ca-app-pub-3940256099942544~3347511713";
    let place = phone.interstitial(app);
    assert!(is_quiet());
    let log = format!("no ads for {app:?}, because it is no ad unit");
    assert_eq!(LOG.take(), [log]);
    let shown = phone.app(|| place.show(|_| {}));
    assert_eq!(shown, Err(NotReady));
    for text in [
        "",
        "ca-app-pub-/2",
        "ca-app-pub-1/",
        "1/2",
        "ca-app-pub-1/2/3",
    ] {
        assert!(!is_unit(text), "{text}");
    }
    assert!(is_unit("ca-app-pub-3940256099942544/1033173712"));
}

#[test]
fn outside_of_an_app_a_place_is_never_ready() {
    let place = interstitial(UNIT);
    assert!(!place.is_ready().get());
    assert_eq!(place.show(|_| {}), Err(NotReady));
}

/// Makes a place for ads at a return, in an app that has run before or not.
fn app_open_place(phone: &mut Phone, ran_before: bool) -> (AppOpen, Heard<ShowEvent>) {
    let heard = Heard::default();
    let kept = Rc::clone(&heard);
    let place = phone.app(|| app_open(UNIT, move |event| kept.borrow_mut().push(event)));
    phone.answer("ran before", Answer::Ok(vec![u8::from(ran_before)]));
    (place, heard)
}

#[test]
fn a_return_to_the_app_shows_one_ad_and_loads_the_next() {
    let mut phone = Phone::ready();
    let (_place, heard) = app_open_place(&mut phone, true);
    let number = phone.brings();
    assert!(is_quiet(), "nobody came back");
    phone.event(RETURNED, 0, "");
    assert_eq!(phone.answer("show", ok()), number.to_le_bytes());
    phone.event(SHOWN, number, "");
    phone.event(CLOSED, number, "");
    assert_eq!(heard.take(), [ShowEvent::Shown, ShowEvent::Closed]);
    let number = phone.brings();
    assert!(is_quiet());
    phone.event(RETURNED, 0, "");
    assert_eq!(phone.answer("show", ok()), number.to_le_bytes());
}

#[test]
fn a_return_without_an_ad_shows_none_later() {
    let mut phone = Phone::ready();
    let (_place, heard) = app_open_place(&mut phone, true);
    let number = phone.loads();
    phone.event(RETURNED, 0, "");
    phone.event(LOADED, number, "");
    phone.event(OLD, number, "");
    phone.event(RETURNED, 0, "");
    phone.brings();
    assert!(is_quiet());
    assert_eq!(heard.take(), []);
}

#[test]
fn the_first_run_of_an_app_neither_loads_nor_shows_an_ad_at_a_return() {
    let mut phone = Phone::ready();
    let (place, heard) = app_open_place(&mut phone, false);
    phone.app(|| place.show_while_loading());
    phone.event(RETURNED, 0, "");
    phone.waits(100);
    assert!(is_quiet());
    assert_eq!(heard.take(), []);
}

#[test]
fn an_app_that_could_not_ask_about_its_first_run_asks_again() {
    let mut phone = Phone::ready();
    let _place = phone.app(|| app_open(UNIT, |_| {}));
    phone.answer("ran before", Answer::Cancelled);
    phone.harness.app().set_activity(Activity::Paused);
    phone.harness.settle();
    phone.harness.app().set_activity(Activity::Active);
    phone.harness.settle();
    phone.answer("ran before", ok());
    assert_eq!(phone.answer("load", ok())[0], 3);
}

#[test]
fn the_return_from_an_ad_or_to_a_form_for_consent_shows_no_ad() {
    let mut phone = Phone::ready();
    let (_place, heard) = app_open_place(&mut phone, true);
    let waiting = phone.brings();
    let other = phone.interstitial(OTHER);
    let number = phone.brings();
    let shown = phone.shows(&other, number);
    phone.event(SHOWN, number, "");
    phone.event(RETURNED, 0, "");
    assert!(is_quiet());
    phone.event(CLOSED, number, "");
    assert_eq!(shown.take(), [ShowEvent::Shown, ShowEvent::Closed]);
    phone.brings();

    phone.tap();
    phone.event(RETURNED, 0, "");
    phone.answer("options", Answer::Cancelled);
    phone.drops(waiting);
    assert_eq!(heard.take(), []);
}

#[test]
fn a_loading_screen_gets_one_ad_as_long_as_it_is_there() {
    let mut phone = Phone::ready();
    let (place, heard) = app_open_place(&mut phone, true);
    let screen = phone.app(Owner::new);
    phone.app(|| screen.with(|| place.show_while_loading()));
    let number = phone.brings();
    phone.answer("show", ok());
    phone.event(CLOSED, number, "");
    assert_eq!(heard.take(), [ShowEvent::Closed]);
    phone.brings();
    assert!(is_quiet(), "one ad is enough");

    let later = phone.app(Owner::new);
    phone.app(|| later.with(|| place.show_while_loading()));
    assert!(is_quiet(), "only the start of the app has a loading screen");
}

#[test]
fn an_ad_that_has_not_opened_goes_with_the_loading_screen() {
    let mut phone = Phone::ready();
    let (place, heard) = app_open_place(&mut phone, true);
    let screen = phone.app(Owner::new);
    phone.app(|| screen.with(|| place.show_while_loading()));
    let number = phone.brings();
    phone.app(|| screen.cleanup());
    let gone = Answer::Failed(String::from("it is gone"));
    assert_eq!(phone.answer("show", gone), number.to_le_bytes());
    phone.drops(number);
    phone.drops(number);
    let failed = ShowEvent::Failed(String::from("it is gone"));
    assert_eq!(heard.take(), [failed]);
    phone.loads();

    let mut phone = Phone::ready();
    let (place, heard) = app_open_place(&mut phone, true);
    let screen = phone.app(Owner::new);
    phone.app(|| screen.with(|| place.show_while_loading()));
    let number = phone.brings();
    phone.answer("show", ok());
    phone.event(SHOWN, number, "");
    phone.app(|| screen.cleanup());
    assert!(is_quiet(), "an ad that is there stays");
    phone.event(CLOSED, number, "");
    assert_eq!(heard.take(), [ShowEvent::Shown, ShowEvent::Closed]);
}

#[test]
fn an_app_can_keep_the_ad_of_one_return_away() {
    let mut phone = Phone::ready();
    let (place, _) = app_open_place(&mut phone, true);
    let number = phone.brings();
    phone.app(|| drop(place));
    phone.drops(number);
    phone.event(RETURNED, 0, "");
    assert!(is_quiet());
    let (_place, _) = app_open_place(&mut phone, true);
    let number = phone.brings();
    phone.event(RETURNED, 0, "");
    assert_eq!(phone.answer("show", ok()), number.to_le_bytes());
}

#[test]
fn an_ad_that_is_there_before_the_loading_screen_shows_at_once() {
    let mut phone = Phone::ready();
    let (place, _) = app_open_place(&mut phone, true);
    phone.brings();
    phone.app(|| place.show_while_loading());
    phone.answer("show", ok());
}

#[test]
fn a_loading_screen_under_a_dialog_gets_no_ad() {
    let mut phone = Phone::ready();
    let (place, _) = app_open_place(&mut phone, true);
    phone.app(|| place.show_while_loading());
    let number = phone.loads();
    phone.harness.app().set_activity(Activity::Paused);
    phone.harness.settle();
    phone.event(LOADED, number, "");
    assert!(is_quiet());
}

#[test]
fn content_that_is_ready_first_gets_no_ad_over_it() {
    let mut phone = Phone::ready();
    let (place, heard) = app_open_place(&mut phone, true);
    let screen = phone.app(Owner::new);
    phone.app(|| screen.with(|| place.show_while_loading()));
    let number = phone.loads();
    phone.app(|| screen.cleanup());
    phone.event(LOADED, number, "");
    assert!(is_quiet());
    assert_eq!(heard.take(), []);
}

#[test]
fn the_newest_data_for_the_server_goes_with_an_ad_that_has_loaded() {
    let mut phone = Phone::ready();
    let (place, _) = phone.rewarded(UNIT);
    place.set_server_data("7", "blue");
    let number = phone.brings();
    place.set_server_data("me", "red");
    assert_eq!(phone.app(|| place.show(|_| {})), Ok(Showing::This));
    let message = [&number.to_le_bytes()[..], b"\x02\0\0\0mered"].concat();
    assert_eq!(phone.answer("show", ok()), message);
    phone.event(CLOSED, number, "");

    let number = phone.brings();
    place.set_server_data("", "");
    assert_eq!(phone.app(|| place.show(|_| {})), Ok(Showing::This));
    assert_eq!(phone.answer("show", ok()), number.to_le_bytes());
}

#[test]
fn an_introduction_offers_the_ad_and_a_way_around_it() {
    let choices = Heard::default();
    let kept = Rc::clone(&choices);
    let mut harness = Harness::new(100.0, 90.0, 1.0, move || {
        let kept = Rc::clone(&kept);
        let part = || panel().width(px(100.0)).height(px(30.0));
        reward_intro(part(), part(), part(), move |choice| {
            kept.borrow_mut().push(choice);
        })
    });
    harness.settle();
    for (y, watches) in [(45.0, Some(true)), (75.0, Some(false)), (15.0, None)] {
        harness.click(Point { x: 50.0, y });
        harness.settle();
        let choice = choices.take();
        let choice = choice.first().map(Option::is_some);
        assert_eq!(choice, watches);
    }
}

#[test]
fn a_rewarded_interstitial_asks_for_its_own_format() {
    let mut phone = Phone::ready();
    let _place = phone.app(|| rewarded_interstitial(UNIT, |_| {}));
    phone.answer("rewards", ok());
    assert_eq!(phone.answer("load", ok())[0], 2);
    let _place = phone.rewarded(OTHER);
    assert_eq!(phone.answer("load", ok())[0], 1);
}
