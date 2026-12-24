use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use smudge_core::element::{AnyElement, IntoElement, show};
use smudge_core::reactive::{Owner, RenderEffect, RwSignal, prelude::*};
use smudge_core::widget::panel;
use smudge_core::window::Activity;
use smudge_test::Harness;

use super::{
    AdsConfig, AdsState, AgeTreatment, Answer, BlockReason, ContentRating, Done, Hear, Java,
    PrivacyOptionsError, privacy_options_required, show_privacy_options, start, state,
};

const DEVICE: &str = "33BE2250B43518CCDA7DE426D04EE231";

/// What the app asked Java for, and has no answer to.
type Asked = Rc<RefCell<VecDeque<(String, Vec<u8>, Done)>>>;

thread_local! {
    static ASKED: Asked = Rc::default();
    pub(crate) static LOG: RefCell<Vec<String>> = RefCell::default();
    static HAS_JAVA: Cell<bool> = const { Cell::new(true) };
    static HEAR: RefCell<Option<Hear>> = RefCell::default();
}

/// Stands in for the bridge, and leaves every answer to the test. As there, an
/// answer arrives in the scope that asked.
pub(super) fn java(hear: Hear) -> Option<Java> {
    HEAR.replace(Some(hear));
    let asked = ASKED.with(Rc::clone);
    let call: Java = Box::new(move |method, message, done| {
        if method == "log" {
            let text = String::from_utf8_lossy(message).into_owned();
            return LOG.with_borrow_mut(|log| log.push(text));
        }
        let scope = Owner::current().expect("a call comes from a scope");
        let done: Done = Box::new(move |answer| scope.with(|| done(answer)));
        let call = (String::from(method), message.to_vec(), done);
        asked.borrow_mut().push_back(call);
    });
    HAS_JAVA.get().then_some(call)
}

/// An app that notes every state its ads had.
pub(crate) struct Phone {
    pub(crate) harness: Harness,
    scope: Owner,
    seen: Rc<RefCell<Vec<AdsState>>>,
    ends: Ends,
    page: Page,
}

/// Builds what the app shows, if anything.
type Page = RwSignal<Option<Rc<dyn Fn() -> AnyElement>>>;

/// How each tap on the button for privacy ended.
type Ends = Rc<RefCell<Vec<Result<(), PrivacyOptionsError>>>>;

impl Phone {
    pub(crate) fn new() -> Phone {
        let scope = Rc::new(RefCell::new(None));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let (kept, notes) = (Rc::clone(&scope), Rc::clone(&seen));
        let shown = Rc::new(RefCell::new(None));
        let shows = Rc::clone(&shown);
        let harness = Harness::new(100.0, 100.0, 1.0, move || {
            let page: Page = RwSignal::new(None);
            shows.replace(Some(page.clone()));
            kept.replace(Owner::current());
            let state = state();
            RenderEffect::new(move || notes.borrow_mut().push(state.get()));
            let built = page.clone();
            show(
                move || page.with(Option::is_some),
                move || {
                    built
                        .get()
                        .map_or_else(|| panel().into_any(), |build| build())
                },
            )
        });
        let scope = scope.take().expect("the app runs");
        Phone {
            harness,
            scope,
            seen,
            ends: Rc::default(),
            page: shown.take().expect("the app runs"),
        }
    }

    pub(crate) fn app<R>(&mut self, run: impl FnOnce() -> R) -> R {
        let result = self.scope.with(run);
        self.harness.settle();
        result
    }

    /// Has the app show what `build` makes.
    pub(crate) fn open_page(&mut self, build: impl Fn() -> AnyElement + 'static) {
        let page = self.page.clone();
        self.app(|| page.set(Some(Rc::new(build))));
        self.harness.frame();
        self.harness.settle();
    }

    pub(crate) fn start(&mut self, config: AdsConfig) {
        self.app(|| start(config));
    }

    /// Answers the oldest call, which has to be one of `method`, and returns its
    /// message.
    pub(crate) fn answer(&mut self, method: &str, answer: Answer) -> Vec<u8> {
        let call = ASKED.with(|asked| asked.borrow_mut().pop_front());
        let (asked, message, done) = call.expect("Java was asked");
        assert_eq!(asked, method);
        done(answer);
        self.harness.settle();
        message
    }

    /// Answers a form: whether ads are allowed, whether the person can change
    /// that, and what went wrong.
    pub(crate) fn says(
        &mut self,
        method: &str,
        allowed: bool,
        changes: bool,
        reason: &str,
    ) -> Vec<u8> {
        let facts = [u8::from(allowed), u8::from(changes)];
        self.answer(method, Answer::Ok([&facts, reason.as_bytes()].concat()))
    }

    /// Has Java send an event about an ad.
    pub(crate) fn event(&mut self, kind: u8, number: u32, text: &str) {
        self.send(&[&[kind], &number.to_le_bytes()[..], text.as_bytes()].concat());
    }

    pub(crate) fn send(&mut self, message: &[u8]) {
        HEAR.with_borrow(|hear| hear.as_ref().expect("the app listens")(message));
        self.harness.settle();
    }

    /// Taps the button for privacy.
    pub(crate) fn tap(&mut self) {
        let ends = Rc::clone(&self.ends);
        self.app(|| show_privacy_options(move |end| ends.borrow_mut().push(end)));
    }

    /// Returns how the taps ended since the last call.
    fn ends(&mut self) -> Vec<Result<(), PrivacyOptionsError>> {
        self.ends.take()
    }

    /// Returns the states since the last call.
    fn seen(&mut self) -> Vec<AdsState> {
        self.seen.take()
    }

    fn offers_options(&mut self) -> bool {
        self.app(|| privacy_options_required().get())
    }

    /// Brings an app to the state in which it can load ads.
    pub(crate) fn ready() -> Phone {
        let mut phone = Phone::new();
        phone.start(AdsConfig::new());
        phone.says("consent", true, true, "");
        phone.answer("initialize", Answer::Ok(vec![1]));
        phone.seen();
        phone
    }
}

/// Returns whether nothing waits for Java.
pub(crate) fn is_quiet() -> bool {
    ASKED.with(|asked| asked.borrow().is_empty())
}

fn failed(reason: &str) -> AdsState {
    AdsState::Blocked(BlockReason::Failed(String::from(reason)))
}

#[test]
fn an_allowed_app_starts_the_sdk_after_the_consent() {
    let mut phone = Phone::new();
    assert_eq!(phone.seen(), [AdsState::Idle]);
    phone.start(AdsConfig::new());
    assert_eq!(phone.seen(), [AdsState::AskingConsent]);
    phone.says("consent", true, false, "");
    assert_eq!(phone.seen(), []);
    phone.answer("initialize", Answer::Ok(vec![1]));
    assert_eq!(phone.seen(), [AdsState::Ready]);
    assert!(is_quiet());
}

#[test]
fn without_an_answer_the_sdk_never_starts() {
    let mut phone = Phone::new();
    phone.start(AdsConfig::new());
    phone.says("consent", false, true, "");
    let blocked = AdsState::Blocked(BlockReason::NoAnswer);
    let states = [AdsState::Idle, AdsState::AskingConsent, blocked];
    assert_eq!(phone.seen(), states);
    assert!(is_quiet());
}

#[test]
fn without_a_network_only_an_earlier_answer_allows_ads() {
    let mut phone = Phone::new();
    phone.start(AdsConfig::new());
    phone.says("consent", false, false, "no network");
    let states = [
        AdsState::Idle,
        AdsState::AskingConsent,
        failed("no network"),
    ];
    assert_eq!(phone.seen(), states);
    assert!(is_quiet());

    phone.start(AdsConfig::new());
    phone.says("consent", true, false, "no network");
    phone.answer("initialize", Answer::Ok(vec![1]));
    assert_eq!(phone.seen(), [AdsState::AskingConsent, AdsState::Ready]);
}

#[test]
fn an_sdk_that_does_not_start_blocks_ads_until_the_app_tries_again() {
    let mut phone = Phone::new();
    phone.start(AdsConfig::new());
    phone.says("consent", true, false, "");
    phone.answer("initialize", Answer::Failed(String::from("no id")));
    assert_eq!(phone.seen().last(), Some(&failed("no id")));
    assert_eq!(LOG.take(), ["no ads, because no id"]);
    phone.start(AdsConfig::new());
    phone.says("consent", true, false, "");
    phone.answer("initialize", Answer::Ok(vec![1]));
    assert_eq!(phone.seen().last(), Some(&AdsState::Ready));
}

#[test]
fn another_start_changes_nothing_while_the_first_one_counts() {
    let mut phone = Phone::new();
    phone.start(AdsConfig::new());
    phone.start(AdsConfig::new());
    phone.says("consent", true, false, "");
    phone.start(AdsConfig::new());
    phone.answer("initialize", Answer::Ok(vec![1]));
    phone.start(AdsConfig::new());
    assert!(is_quiet());
    let states = [AdsState::Idle, AdsState::AskingConsent, AdsState::Ready];
    assert_eq!(phone.seen(), states);
}

#[test]
fn java_gets_the_whole_configuration_each_time() {
    let mut phone = Phone::new();
    let config = AdsConfig::new()
        .age_treatment(AgeTreatment::Teen)
        .max_content_rating(ContentRating::ParentalGuidance)
        .test_device(DEVICE)
        .test_in_eea();
    phone.start(config);
    let wanted = [&[1, 2, 1][..], DEVICE.as_bytes()].concat();
    assert_eq!(phone.says("consent", true, false, ""), wanted);
    let message = phone.answer("initialize", Answer::Ok(vec![1]));
    assert_eq!(message, wanted);

    let ratings = [
        ContentRating::General,
        ContentRating::ParentalGuidance,
        ContentRating::Teen,
        ContentRating::Mature,
    ];
    let sent = ratings.map(|rating| AdsConfig::new().max_content_rating(rating).message());
    let wanted = [1, 2, 3, 4].map(|rating| Ok(vec![0, rating, 0]));
    assert_eq!(sent, wanted);
}

#[test]
fn an_app_for_children_gets_no_ads_and_asks_nobody() {
    let mut phone = Phone::new();
    phone.start(AdsConfig::new().age_treatment(AgeTreatment::Child));
    let blocked = AdsState::Blocked(BlockReason::Children);
    assert_eq!(phone.seen(), [AdsState::Idle, blocked]);
    phone.answer("stop", Answer::Ok(Vec::new()));
    assert!(is_quiet());
}

/// Says that the app is for children, and checks that nothing but another
/// start leads out of that.
fn blocks_for_children(phone: &mut Phone, open: &[&str]) {
    phone.start(AdsConfig::new().age_treatment(AgeTreatment::Child));
    let blocked = AdsState::Blocked(BlockReason::Children);
    assert_eq!(phone.seen().last(), Some(&blocked));
    for method in open {
        phone.says(method, true, true, "");
    }
    phone.answer("stop", Answer::Ok(Vec::new()));
    phone.harness.app().set_activity(Activity::Paused);
    phone.harness.app().set_activity(Activity::Active);
    phone.harness.advance(Duration::from_secs(5));
    assert!(!phone.offers_options());
    phone.tap();
    assert_eq!(
        phone.ends().last(),
        Some(&Err(PrivacyOptionsError::NotRequired))
    );
    assert_eq!(phone.seen(), []);
    assert!(is_quiet());

    phone.start(AdsConfig::new());
    phone.says("consent", true, false, "");
    phone.answer("initialize", Answer::Ok(vec![1]));
    assert_eq!(phone.seen(), [AdsState::AskingConsent, AdsState::Ready]);
}

#[test]
fn an_age_that_the_app_learns_later_blocks_ads_in_every_state() {
    let mut phone = Phone::new();
    phone.start(AdsConfig::new());
    blocks_for_children(&mut phone, &["consent"]);

    let mut phone = Phone::new();
    phone.start(AdsConfig::new());
    phone.says("consent", true, true, "");
    blocks_for_children(&mut phone, &["initialize"]);

    blocks_for_children(&mut Phone::ready(), &[]);

    let mut phone = Phone::ready();
    phone.tap();
    blocks_for_children(&mut phone, &["options"]);

    let mut phone = Phone::new();
    phone.start(AdsConfig::new());
    phone.says("consent", false, true, "no form");
    blocks_for_children(&mut phone, &[]);

    let mut phone = Phone::new();
    phone.start(AdsConfig::new());
    phone.answer("consent", Answer::Cancelled);
    blocks_for_children(&mut phone, &[]);
}

#[test]
fn a_start_waits_for_the_form_that_is_open() {
    let mut phone = Phone::new();
    phone.start(AdsConfig::new());
    phone.says("consent", false, true, "");
    phone.tap();
    phone.start(AdsConfig::new());
    let form = phone.says("options", true, true, "");
    assert_eq!(form, [0, 0, 0]);
    assert_eq!(phone.ends(), [Ok(())]);
    phone.says("consent", true, true, "");
    phone.answer("initialize", Answer::Ok(vec![1]));
    assert!(is_quiet());
    let states = [
        AdsState::Idle,
        AdsState::AskingConsent,
        AdsState::Blocked(BlockReason::NoAnswer),
        AdsState::AskingConsent,
        AdsState::Ready,
    ];
    assert_eq!(phone.seen(), states);

    phone.start(AdsConfig::new().age_treatment(AgeTreatment::Child));
    phone.start(AdsConfig::new());
    phone.start(AdsConfig::new().age_treatment(AgeTreatment::Child));
    phone.start(AdsConfig::new().age_treatment(AgeTreatment::Teen));
    phone.answer("stop", Answer::Ok(Vec::new()));
    phone.says("consent", true, true, "");
    phone.answer("stop", Answer::Ok(Vec::new()));
    let asked = phone.says("consent", true, true, "");
    assert_eq!(asked, [1, 0, 0]);
    let asked = phone.answer("initialize", Answer::Ok(vec![1]));
    assert_eq!(asked, [1, 0, 0]);
    assert!(is_quiet());
}

#[test]
fn a_text_that_is_no_device_is_named_and_not_sent() {
    let short = &DEVICE[1..];
    let long = format!("{DEVICE}0");
    let letter = format!("{short}G");
    for id in ["my phone", short, &long, &letter] {
        let mut phone = Phone::new();
        phone.start(AdsConfig::new().test_device(DEVICE).test_device(id));
        let reason = failed(&format!("{id:?} is not the id of a test device"));
        assert_eq!(phone.seen(), [AdsState::Idle, reason]);
        phone.answer("stop", Answer::Ok(Vec::new()));
        assert!(is_quiet());
    }
}

#[test]
fn a_system_without_ads_says_so() {
    HAS_JAVA.set(false);
    let mut phone = Phone::new();
    phone.start(AdsConfig::new());
    let blocked = AdsState::Blocked(BlockReason::Unsupported);
    assert_eq!(phone.seen(), [AdsState::Idle, blocked]);
    assert!(!phone.offers_options());
}

#[test]
fn the_person_can_change_the_answer_later() {
    let mut phone = Phone::ready();
    assert!(phone.offers_options());
    phone.tap();
    phone.tap();
    phone.says("options", false, true, "");
    assert!(is_quiet(), "the form showed twice");
    assert_eq!(
        phone.ends(),
        [Err(PrivacyOptionsError::AlreadyOpen), Ok(())]
    );
    assert_eq!(phone.seen(), [AdsState::Blocked(BlockReason::NoAnswer)]);

    phone.tap();
    phone.says("options", true, false, "");
    phone.answer("initialize", Answer::Ok(vec![1]));
    assert_eq!(phone.seen(), [AdsState::AskingConsent, AdsState::Ready]);
    assert!(!phone.offers_options());
    phone.tap();
    assert!(is_quiet(), "there is no form to show");
    assert_eq!(
        phone.ends(),
        [Ok(()), Err(PrivacyOptionsError::NotRequired)]
    );
}

#[test]
fn a_tap_while_the_sdk_starts_opens_the_form_afterwards() {
    for (answer, state) in [
        (Answer::Ok(vec![1]), AdsState::Ready),
        (Answer::Failed(String::from("no id")), failed("no id")),
    ] {
        let mut phone = Phone::new();
        phone.start(AdsConfig::new());
        phone.says("consent", true, true, "");
        phone.tap();
        phone.tap();
        assert_eq!(phone.ends(), [Err(PrivacyOptionsError::AlreadyOpen)]);
        phone.answer("initialize", answer);
        assert_eq!(phone.seen().last(), Some(&state));
        assert_eq!(phone.ends(), []);
        phone.answer("options", Answer::Cancelled);
        assert_eq!(phone.ends(), [Err(PrivacyOptionsError::Cancelled)]);
        assert!(is_quiet());
    }
}

#[test]
fn a_form_that_changes_nothing_leaves_the_app_ready() {
    let mut phone = Phone::ready();
    for answer in [
        Answer::Ok(vec![1, 1]),
        Answer::Ok(b"\x01\x01no network".to_vec()),
        Answer::Failed(String::from("no form")),
        Answer::Cancelled,
    ] {
        phone.tap();
        phone.answer("options", answer);
    }
    let failed = |reason| Err(PrivacyOptionsError::Failed(String::from(reason)));
    let cancelled = Err(PrivacyOptionsError::Cancelled);
    let ends = [Ok(()), failed("no network"), failed("no form"), cancelled];
    assert_eq!(phone.ends(), ends);
    let log = [
        "no privacy options, because no network",
        "no privacy options, because no form",
    ];
    assert_eq!(LOG.take(), log);
    assert_eq!(phone.seen(), []);
    assert!(is_quiet());
}

#[test]
fn a_question_that_lost_its_activity_is_asked_again_when_the_app_is_back() {
    let mut phone = Phone::new();
    phone.start(AdsConfig::new());
    phone.harness.app().set_activity(Activity::Stopped);
    phone.answer("consent", Answer::Cancelled);
    phone.harness.advance(Duration::from_secs(5));
    phone.harness.app().set_activity(Activity::Paused);
    phone.harness.settle();
    assert!(is_quiet(), "nobody can see the form");
    phone.harness.app().set_activity(Activity::Active);
    phone.harness.settle();
    phone.says("consent", true, false, "");
    phone.answer("initialize", Answer::Cancelled);
    assert!(is_quiet(), "it has to wait for a new activity");
    phone.harness.advance(Duration::from_secs(1));
    phone.answer("initialize", Answer::Ok(vec![1]));
    for activity in [Activity::Paused, Activity::Active] {
        phone.harness.app().set_activity(activity);
        phone.harness.advance(Duration::from_secs(5));
    }
    assert!(is_quiet());
    let states = [AdsState::Idle, AdsState::AskingConsent, AdsState::Ready];
    assert_eq!(phone.seen(), states);
}

#[test]
fn outside_of_an_app_there_are_no_ads() {
    start(AdsConfig::new());
    assert_eq!(state().get(), AdsState::Idle);
    assert!(!privacy_options_required().get());
    let ends: Ends = Rc::default();
    let heard = Rc::clone(&ends);
    show_privacy_options(move |end| heard.borrow_mut().push(end));
    assert_eq!(ends.take(), [Err(PrivacyOptionsError::NotRequired)]);
}
