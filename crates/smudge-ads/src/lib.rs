//! Ads from AdMob in Android apps made with the [Smudge](https://docs.rs/smudge)
//! GUI library.
//!
//! [`start`] asks the person for consent where the law wants that, and then
//! starts Google's SDK for ads. [`state`] says how far that is. No ad is asked
//! for before it is [`AdsState::Ready`].
//!
//! [`interstitial`], [`rewarded`], [`rewarded_interstitial`] and [`app_open`] make
//! a place for ads that cover the app. The place loads its ads by itself, and shows
//! one when the app says so, or when the person comes back to the app.
//!
//! [`banner`] makes an ad that stands at an edge of a page, and [`banner_view`]
//! shows it. [`collapsible_banner`] makes one that starts larger, and
//! [`inline_banner`] one that scrolls with a list. [`native_ad`] makes an ad
//! that looks like the app, and [`native_ad_view`] shows it.
//!
//! The app's id at AdMob stands in its `Cargo.toml`, as `ads-app-id` in
//! `[package.metadata.smudge.android]`. `cargo smudge android build` downloads
//! Google's libraries the first time, and packs them into the app.
//!
//! On every other system this crate builds and does nothing, so an app needs no
//! code of its own for them.
//!
//! # What the app tells Google
//!
//! The only data about the person that a function here takes is the id for the
//! app's own server in [`Rewarded::set_server_data`]. None may be added to a
//! request in another way. Never choose or ask for an ad by what the app knows
//! about someone's health.
//!
//! # Examples
//!
//! ```no_run
//! use smudge_ads::{AdsConfig, AdsState, ContentRating};
//! use smudge_core::reactive::prelude::*;
//!
//! smudge_ads::start(AdsConfig::new().max_content_rating(ContentRating::General));
//! let state = smudge_ads::state();
//! let _can_show_ads = move || state.get() == AdsState::Ready;
//! ```

#![forbid(unsafe_code)]

mod banner;
mod full_screen;
mod native;

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use smudge_core::reactive::{
    Owner, Read, ReadSignal, RenderEffect, Set, WeakOwner, WriteSignal, provide_context,
    signal_local,
};
use smudge_core::timer;
use smudge_core::window::{self, Activity};

pub use banner::{
    Banner, BannerEdge, BannerSize, banner, banner_view, collapsible_banner, inline_banner,
};
use full_screen::Places;
pub use full_screen::{
    AppOpen, Interstitial, Introduced, NotReady, Reward, Rewarded, RewardedInterstitial, ShowEvent,
    Showing, app_open, interstitial, reward_intro, rewarded, rewarded_interstitial,
};
pub use native::{NativeAd, NativeAdLayout, native_ad, native_ad_view};

/// How long to wait before a call that lost its activity is made again.
const AGAIN: Duration = Duration::from_secs(1);

/// The number of digits in the id of a test device.
const DEVICE: usize = 32;

/// What the app decides about its ads, for [`start`].
///
/// # Examples
///
/// ```
/// use smudge_ads::{AdsConfig, AgeTreatment, ContentRating};
///
/// let config = AdsConfig::new()
///     .age_treatment(AgeTreatment::Teen)
///     .max_content_rating(ContentRating::ParentalGuidance);
/// ```
#[derive(Clone, Debug, Default)]
pub struct AdsConfig {
    age: AgeTreatment,
    rating: Option<ContentRating>,
    devices: Vec<String>,
    in_eea: bool,
}

impl AdsConfig {
    /// Leaves the age and the rating to what the app has set at AdMob, and has
    /// no test device.
    pub fn new() -> AdsConfig {
        AdsConfig::default()
    }

    /// Says for whom the app is.
    #[must_use]
    pub fn age_treatment(mut self, age: AgeTreatment) -> AdsConfig {
        self.age = age;
        self
    }

    /// Allows only ads up to this rating.
    #[must_use]
    pub fn max_content_rating(mut self, rating: ContentRating) -> AdsConfig {
        self.rating = Some(rating);
        self
    }

    /// Adds a device that gets test ads, and whose person can be asked for
    /// consent as in another country.
    ///
    /// Android's log shows the `id` of a device when the app asks for consent on
    /// it. It has 32 hexadecimal digits. With any other text, [`start`] ends in
    /// [`BlockReason::Failed`]. An emulator is a test device already.
    #[must_use]
    pub fn test_device(mut self, id: impl Into<String>) -> AdsConfig {
        self.devices.push(id.into());
        self
    }

    /// Asks for consent on a test device as if it were in the European Economic
    /// Area. It changes nothing on any other device.
    #[must_use]
    pub fn test_in_eea(mut self) -> AdsConfig {
        self.in_eea = true;
        self
    }

    /// Returns what Java reads: the age, the rating, whether to ask as in the
    /// European Economic Area, and the ids of the test devices.
    ///
    /// # Errors
    ///
    /// Returns why no ad may be asked for.
    fn message(&self) -> Result<Vec<u8>, BlockReason> {
        let age = match self.age {
            AgeTreatment::Unspecified => 0,
            AgeTreatment::Teen => 1,
            AgeTreatment::Child => return Err(BlockReason::Children),
        };
        let rating = self.rating.map_or(0, |rating| rating as u8 + 1);
        let mut message = vec![age, rating, u8::from(self.in_eea)];
        for id in &self.devices {
            if id.len() != DEVICE || !id.bytes().all(|each| each.is_ascii_hexdigit()) {
                let text = format!("{id:?} is not the id of a test device");
                return Err(BlockReason::Failed(text));
            }
            message.extend(id.as_bytes());
        }
        Ok(message)
    }
}

/// For whom the ads of an app are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum AgeTreatment {
    /// The app says nothing about it.
    #[default]
    Unspecified,
    /// People between childhood and adult age, who can consent by themselves
    /// where they live. Google limits how it chooses ads for them. They are
    /// still asked for consent.
    Teen,
    /// Children, and everybody who is under the age of consent where they live.
    /// That age is up to 16 in the European Economic Area. Google treats both in
    /// the same way.
    ///
    /// [`start`] ends in [`BlockReason::Children`] with it, and no ad appears.
    /// Google Play allows only the SDKs on its
    /// [list for families](https://support.google.com/googleplay/android-developer/answer/12955712)
    /// in an app for children, and the one that this crate uses is not on it.
    Child,
}

/// How old a person should be to see an ad, in the way of a content rating.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ContentRating {
    /// Everybody, with families. Google calls it G.
    General,
    /// Most people, and children with their parents. Google calls it PG.
    ParentalGuidance,
    /// Teenagers and older people. Google calls it T.
    Teen,
    /// Adults only. Google calls it MA.
    Mature,
}

/// How far the ads of the app are, as [`state`] returns it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum AdsState {
    /// The app has not called [`start`].
    #[default]
    Idle,
    /// The person is asked for consent, or the SDK starts after that.
    AskingConsent,
    /// The app can ask for ads. The person has answered, or nobody had to ask
    /// them.
    ///
    /// Someone who refused consent is here too. Google's SDK reads the answer
    /// itself, and then chooses ads that use less of their data, or shows none.
    Ready,
    /// The app gets no ads.
    Blocked(BlockReason),
}

/// Why an app gets no ads.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BlockReason {
    /// This system has no ads from this crate.
    Unsupported,
    /// The app is for children. See [`AgeTreatment::Child`].
    Children,
    /// The person has to be asked and has not answered. A refusal is an answer:
    /// see [`AdsState::Ready`].
    NoAnswer,
    /// Something went wrong, such as a phone that has no network at its first
    /// start. The text is for the author of the app, and Android's log has it
    /// too, under the tag `smudge`. Call [`start`] again to try once more.
    Failed(String),
}

impl fmt::Display for BlockReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            BlockReason::Unsupported => "this system has no ads",
            BlockReason::Children => {
                "the SDK for ads is not on Google Play's list for apps for children"
            }
            BlockReason::NoAnswer => "the person has not answered whether ads may use their data",
            BlockReason::Failed(reason) => reason,
        })
    }
}

/// Asks for consent where that is needed, and starts the SDK for ads.
///
/// Call it at every start of the app, because the answer can end or be needed
/// anew. The form appears over the app, and only when the person has something
/// to decide. Without a network, an answer from an earlier start still counts.
///
/// [`state`] tells how it ends. It changes once to [`AdsState::AskingConsent`],
/// and once to [`AdsState::Ready`] or [`AdsState::Blocked`]. When the activity
/// goes while the person is asked, the next one asks again.
///
/// While it asks, and when it is ready, another call does nothing. When it is
/// blocked, another call tries again with the new `config`. While no app runs,
/// this does nothing.
///
/// A `config` with [`AgeTreatment::Child`] counts at any time. It blocks the ads
/// at once, and only another call with another `config` leads out of that. So an
/// app that learns the age of a person later can still say so here.
pub fn start(config: AdsConfig) {
    if let Some(ads) = Ads::here() {
        ads.start(&config);
    }
}

thread_local! {
    /// What the signals are while no app runs, with the owner that keeps them.
    static NO_APP: (Owner, ReadSignal<AdsState>, ReadSignal<bool>) = {
        let owner = Owner::root();
        let (state, options) =
            owner.with(|| (signal_local(AdsState::Idle).0, signal_local(false).0));
        (owner, state, options)
    };
}

/// Returns how far the ads of the app are, as a signal that follows it.
///
/// While no app runs, it stays [`AdsState::Idle`].
pub fn state() -> ReadSignal<AdsState> {
    match Ads::here() {
        Some(ads) => ads.state.0.clone(),
        None => NO_APP.with(|(_, state, _)| state.clone()),
    }
}

/// Returns whether the app has to offer the person a way to change their
/// answer, as a signal that follows it.
///
/// While it is true, show a button that calls [`show_privacy_options`], for
/// example in the settings of the app. It is false until the first answer.
pub fn privacy_options_required() -> ReadSignal<bool> {
    match Ads::here() {
        Some(ads) => ads.options.0.clone(),
        None => NO_APP.with(|(_, _, options)| options.clone()),
    }
}

/// Shows the form in which the person changes their answer. The next ads follow
/// what they choose, and [`state`] stays [`AdsState::Ready`] also when they
/// refuse.
///
/// `done` hears that the person has closed the form, or why there was none, so
/// the button can say so. While [`start`] still asks or starts the SDK, the form
/// opens after that.
///
/// # Errors
///
/// `done` gets the reason why no form opened, or why it went away.
pub fn show_privacy_options(done: impl FnOnce(Result<(), PrivacyOptionsError>) + 'static) {
    match Ads::here() {
        Some(ads) => ads.show_options(Box::new(done)),
        None => done(Err(PrivacyOptionsError::NotRequired)),
    }
}

/// Why [`show_privacy_options`] did not let the person choose.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PrivacyOptionsError {
    /// There is no such form for this person, or no app runs. See
    /// [`privacy_options_required`].
    NotRequired,
    /// The form is open already, or is about to open.
    AlreadyOpen,
    /// Android ended the window of the app while the form was there. The person
    /// can open it again.
    Cancelled,
    /// The form did not open, for example because there is no network or it is
    /// still loading. The text is for the author of the app, and Android's log
    /// has it too. Let the person try again.
    Failed(String),
}

impl fmt::Display for PrivacyOptionsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            PrivacyOptionsError::NotRequired => "this person has no privacy options",
            PrivacyOptionsError::AlreadyOpen => "the form is open already",
            PrivacyOptionsError::Cancelled => "the window of the app went away",
            PrivacyOptionsError::Failed(reason) => reason,
        })
    }
}

impl std::error::Error for PrivacyOptionsError {}

/// What became of a call to Java.
#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(dead_code, reason = "Only Android has a Java side that answers.")
)]
enum Answer {
    Ok(Vec<u8>),
    Failed(String),
    /// There was no activity, or it went away.
    Cancelled,
}

type Done = Box<dyn FnOnce(Answer)>;

/// Calls a method of the Java side.
type Java = Box<dyn Fn(&str, &[u8], Done)>;

/// Hears the events of the Java side.
type Hear = Box<dyn Fn(&[u8])>;

/// Returns the Java side, which only Android has.
#[cfg(all(target_os = "android", not(test)))]
fn java(hear: Hear) -> Option<Java> {
    use smudge_android::bridge::{Reply, bridge};

    let bridge = bridge("dev.smudge.ads.Ads");
    bridge.on_event(hear);
    Some(Box::new(move |method, message, done| {
        bridge.call(method, message, |reply| {
            done(match reply {
                Reply::Ok(message) => Answer::Ok(message),
                Reply::Failed(reason) => Answer::Failed(reason),
                _ => Answer::Cancelled,
            });
        });
    }))
}

#[cfg(not(any(target_os = "android", test)))]
fn java(_: Hear) -> Option<Java> {
    None
}

#[cfg(test)]
use tests::java;

type Signal<T> = (ReadSignal<T>, WriteSignal<T>);

/// Hears how [`show_privacy_options`] ended.
type Tap = Box<dyn FnOnce(Result<(), PrivacyOptionsError>)>;

/// The ads of the app that runs, which its root scope owns.
struct Ads {
    java: Option<Java>,
    root: WeakOwner,
    state: Signal<AdsState>,
    options: Signal<bool>,
    /// What [`AdsConfig::message`] made.
    config: RefCell<Vec<u8>>,
    /// Grows when every answer that is still on its way has lost its meaning.
    round: Cell<u32>,
    /// Whether a form or the start of the SDK goes on in Java. Only one does.
    runs: Cell<bool>,
    /// Whether to ask for consent once that has ended.
    again: Cell<bool>,
    /// The method that lost its activity and has to be called again.
    lost: Cell<Option<&'static str>>,
    /// Whether the app has the attention of the person.
    active: Cell<bool>,
    /// Who wants to see the options and waits for the first question to end.
    tap: RefCell<Option<Tap>>,
    places: Places,
}

impl Ads {
    /// Returns those of the current app.
    fn here() -> Option<Rc<Ads>> {
        let (_, root) = Owner::app_scope()?;
        if let Some(ads) = root.local_context::<Rc<Ads>>() {
            return Some(ads);
        }
        Some(root.with(|| {
            let ads = Rc::new_cyclic(|ads: &Weak<Ads>| Ads {
                java: java({
                    let ads = Weak::clone(ads);
                    Box::new(move |message| {
                        if let Some(ads) = ads.upgrade() {
                            ads.event(message);
                        }
                    })
                }),
                root: root.downgrade(),
                state: signal_local(AdsState::Idle),
                options: signal_local(false),
                config: RefCell::default(),
                round: Cell::new(0),
                runs: Cell::new(false),
                again: Cell::new(false),
                lost: Cell::new(None),
                active: Cell::new(false),
                tap: RefCell::default(),
                places: Places::default(),
            });
            provide_context(Rc::clone(&ads));
            ads.cancel_at_end();
            let followed = Rc::downgrade(&ads);
            RenderEffect::new(move || {
                let active = window::activity() == Activity::Active;
                if let Some(ads) = followed.upgrade() {
                    ads.active.set(active);
                    if active {
                        ads.go_on();
                    }
                }
            });
            ads
        }))
    }

    fn is(&self, state: &AdsState) -> bool {
        self.state.0.read(|now| now == state)
    }

    fn turn(&self, state: AdsState) {
        if !self.is(&state) {
            self.state.1.set(state);
        }
    }

    fn offer(&self, options: bool) {
        if self.options.0.read(|old| *old != options) {
            self.options.1.set(options);
        }
    }

    /// Ends the question or the start of the SDK with `state`.
    fn end(self: &Rc<Self>, state: AdsState) {
        self.turn(state);
        self.go_on_places();
        let tap = self.tap.take();
        if let Some(tap) = tap {
            self.show_options(tap);
        }
    }

    /// Writes to Android's log, where the author of the app looks.
    fn log(self: &Rc<Self>, text: &str) {
        self.call("log", text.as_bytes(), |_, _| {});
    }

    fn block(self: &Rc<Self>, reason: BlockReason) {
        if let BlockReason::Failed(reason) = &reason {
            self.log(&format!("no ads, because {reason}"));
        }
        self.empty_places();
        self.end(AdsState::Blocked(reason));
    }

    /// Calls Java from the root scope, because the answer counts for the whole
    /// app and not for the page that asked.
    fn call(
        self: &Rc<Self>,
        method: &str,
        message: &[u8],
        done: impl FnOnce(&Rc<Ads>, Answer) + 'static,
    ) {
        let Some(java) = &self.java else { return };
        let ads = Rc::downgrade(self);
        let done = Box::new(move |answer| {
            if let Some(ads) = ads.upgrade() {
                done(&ads, answer);
            }
        });
        self.root.with(|| java(method, message, done));
    }

    /// Calls a method that no other one may run beside, with the whole
    /// configuration. `done` hears the answer, and whether it still counts.
    fn run(
        self: &Rc<Self>,
        method: &'static str,
        done: impl FnOnce(&Rc<Ads>, Answer, bool) + 'static,
    ) {
        let (round, config) = (self.round.get(), self.config.borrow().clone());
        self.runs.set(true);
        self.call(method, &config, move |ads, answer| {
            ads.runs.set(false);
            let again = ads.again.take();
            let counts = !again && ads.round.get() == round;
            if again {
                ads.step("consent");
            }
            done(ads, answer, counts);
        });
    }

    fn start(self: &Rc<Self>, config: &AdsConfig) {
        if self.java.is_none() {
            return self.block(BlockReason::Unsupported);
        }
        let message = config.message();
        let counts = self.is(&AdsState::AskingConsent) || self.is(&AdsState::Ready);
        if counts && message != Err(BlockReason::Children) {
            return;
        }
        match message {
            Ok(message) => {
                self.config.replace(message);
                self.turn(AdsState::AskingConsent);
                if self.runs.get() {
                    self.again.set(true);
                } else {
                    self.step("consent");
                }
            }
            Err(reason) => {
                self.forget();
                self.block(reason);
            }
        }
    }

    /// Lets nothing from before count anymore: no setting, no answer, no form and
    /// no ad that is about to open, and no button.
    fn forget(self: &Rc<Self>) {
        self.round.set(self.round.get().wrapping_add(1));
        self.config.take();
        self.again.set(false);
        self.lost.set(None);
        self.offer(false);
        self.call("stop", &[], |_, _| {});
    }

    /// Asks for consent or starts the SDK, whichever `method` says.
    fn step(self: &Rc<Self>, method: &'static str) {
        self.run(method, move |ads, answer, counts| match answer {
            _ if !counts => {}
            Answer::Ok(message) if method == "initialize" && message == [1] => {
                ads.end(AdsState::Ready);
            }
            Answer::Ok(message) => ads.hear(&message),
            Answer::Failed(reason) => ads.block(BlockReason::Failed(reason)),
            Answer::Cancelled => {
                ads.lost.set(Some(method));
                let ads = Rc::downgrade(ads);
                timer::after(AGAIN, move || {
                    if window::activity() == Activity::Active
                        && let Some(ads) = ads.upgrade()
                    {
                        ads.go_on();
                    }
                });
            }
        });
    }

    /// Makes the call again that lost its activity, and has the places go on.
    fn go_on(self: &Rc<Self>) {
        if let Some(method) = self.lost.take() {
            self.step(method);
        }
        self.go_on_places();
    }

    /// Takes what Google's library says: whether the app can ask for ads,
    /// whether the person can change their answer, and what went wrong.
    fn hear(self: &Rc<Self>, message: &[u8]) {
        let Some((&[allowed, changes], reason)) = message.split_first_chunk() else {
            return self.block(BlockReason::Failed(String::from("an answer was too short")));
        };
        self.offer(changes != 0);
        if allowed == 0 {
            self.block(if reason.is_empty() {
                BlockReason::NoAnswer
            } else {
                BlockReason::Failed(String::from_utf8_lossy(reason).into_owned())
            });
        } else if !self.is(&AdsState::Ready) {
            self.turn(AdsState::AskingConsent);
            self.step("initialize");
        }
    }

    fn show_options(self: &Rc<Self>, done: Tap) {
        if !self.options.0.read(|offered| *offered) {
            done(Err(PrivacyOptionsError::NotRequired));
        } else if self.is(&AdsState::AskingConsent) && self.tap.borrow().is_none() {
            self.tap.replace(Some(done));
        } else if self.is(&AdsState::AskingConsent) || self.runs.get() {
            done(Err(PrivacyOptionsError::AlreadyOpen));
        } else {
            self.open_options(done);
        }
    }

    fn open_options(self: &Rc<Self>, done: Tap) {
        self.run("options", |ads, answer, counts| {
            let end = match &answer {
                Answer::Ok(message) if message.len() == 2 => Ok(()),
                Answer::Ok(message) => Err(PrivacyOptionsError::Failed(
                    String::from_utf8_lossy(message.get(2..).unwrap_or_default()).into_owned(),
                )),
                Answer::Failed(reason) => Err(PrivacyOptionsError::Failed(reason.clone())),
                Answer::Cancelled => Err(PrivacyOptionsError::Cancelled),
            };
            ads.empty_places();
            if let Answer::Ok(message) = answer
                && counts
            {
                ads.hear(&message);
            }
            ads.go_on_places();
            if let Err(PrivacyOptionsError::Failed(reason)) = &end {
                ads.log(&format!("no privacy options, because {reason}"));
            }
            done(end);
        });
    }

    /// Calls a method that needs the consent of the person, and so every one that
    /// loads or shows an ad. Java asks Google's library once more, and when that
    /// says no, the state follows it.
    ///
    /// `done` hears [`Answer::Cancelled`] when Java did nothing. That is so
    /// before [`AdsState::Ready`], after a no, and without an activity.
    fn request(
        self: &Rc<Self>,
        method: &str,
        message: &[u8],
        done: impl FnOnce(&Rc<Ads>, Answer) + 'static,
    ) {
        if !self.is(&AdsState::Ready) {
            return done(self, Answer::Cancelled);
        }
        let round = self.round.get();
        self.call(method, message, move |ads, answer| {
            let answer = match answer {
                Answer::Ok(message) if message.first() != Some(&1) => {
                    if ads.round.get() == round && ads.is(&AdsState::Ready) {
                        ads.hear(&message);
                    }
                    Answer::Cancelled
                }
                answer => answer,
            };
            done(ads, answer);
        });
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
