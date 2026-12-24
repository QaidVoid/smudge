//! Ads that cover the app: interstitial, rewarded, rewarded interstitial and app
//! open ones. Banners load through the same places.
//!
//! The app makes a place for ads with [`interstitial`], [`rewarded`],
//! [`rewarded_interstitial`] or [`app_open`], and keeps it for as long as it shows ads there.
//! The place loads an ad by itself once the app is
//! [`Ready`](crate::AdsState::Ready), and the next one after each show.
//!
//! Every place works for the whole app. What it calls runs in the app's root
//! scope, also when the page that made the place is gone.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::Duration;

use smudge_core::element::{Element, IntoElement};
use smudge_core::reactive::{Owner, Read, ReadSignal, Set, signal_local};
use smudge_core::timer;
use smudge_core::widget::{Panel, Widget, panel};

use crate::{AGAIN, Ads, AdsState, Answer, Signal};

/// How long to wait after the first load that failed. Each further one doubles
/// it.
const PAUSE: Duration = Duration::from_secs(60);

/// The longest wait after a load that failed.
const LONGEST_PAUSE: Duration = Duration::from_secs(60 * 60);

/// What an event of Java tells. The number of the ad follows, and then a text.
const LOADED: u8 = 1;
const NOT_LOADED: u8 = 2;
const OLD: u8 = 3;
const SHOWN: u8 = 4;
const CLOSED: u8 = 5;
const NOT_SHOWN: u8 = 6;
/// Has the amount, the number of the place or 0 for a reward from an earlier run,
/// the id, and then the unit and the kind, each after its length.
const REWARD: u8 = 7;
/// Says that the person left the app and is back, and is about no ad.
const RETURNED: u8 = 8;
/// Says that the banner of a place has another width, and has the number of that
/// place.
const PLACED: u8 = 9;

/// The number of bytes in the id of a reward.
const REWARD_ID: usize = 36;

/// Makes a place for ads between two parts of the app, such as two levels of a
/// game.
///
/// `unit` is the id of an ad unit at AdMob, with a `/` in it. Only an app from
/// `cargo smudge android release` asks for ads of that unit. Every other build
/// gets Google's test ads instead. A release refuses Google's test units.
///
/// The place is never ready on a system without ads, with a text that is no
/// unit, and while no app runs. Android's log says what is wrong with a unit,
/// under the tag `smudge`.
///
/// # Examples
///
/// ```no_run
/// use smudge_ads::ShowEvent;
///
/// let ad = smudge_ads::interstitial("ca-app-pub-3940256099942544/1033173712");
/// let next_level = move || {
///     let shown = ad.show(|event| match event {
///         ShowEvent::Shown => println!("pause the music"),
///         _ => println!("go on with the next level"),
///     });
///     if shown.is_err() {
///         println!("go on with the next level");
///     }
/// };
/// ```
pub fn interstitial(unit: impl Into<String>) -> Interstitial {
    Interstitial(Place::new(Format::Interstitial, unit.into(), None))
}

/// Makes a place for ads that a person chooses to watch for a reward.
///
/// `unit` works as for [`interstitial`]. `on_reward` gets each reward once it is
/// earned, whether the ad is still there or not. It gets those of the ads that
/// this place shows, also when another place has the same `unit`. A reward that was earned
/// shortly before the app ended comes at the next start, as soon as the app has
/// made a place with the same `unit`. So make the place when the app starts.
pub fn rewarded(unit: impl Into<String>, on_reward: impl FnMut(Reward) + 'static) -> Rewarded {
    let on_reward: OnReward = RefCell::new(Box::new(on_reward));
    Rewarded(Place::new(Format::Rewarded, unit.into(), Some(on_reward)))
}

/// Makes a place for ads with a reward that the app offers by itself, between
/// two of its parts.
///
/// It works like [`rewarded`]. The person first has to see what they get and be
/// able to skip the ad, which [`reward_intro`] does.
pub fn rewarded_interstitial(
    unit: impl Into<String>,
    on_reward: impl FnMut(Reward) + 'static,
) -> RewardedInterstitial {
    let on_reward: OnReward = RefCell::new(Box::new(on_reward));
    let format = Format::RewardedInterstitial;
    RewardedInterstitial(Place::new(format, unit.into(), Some(on_reward)))
}

/// Makes a place for ads that appear by themselves when the person comes back to
/// the app. `on_event` hears how each of them goes, as [`ShowEvent`] describes.
///
/// `unit` works as for [`interstitial`]. Make one such place, when the app starts,
/// and keep it. An ad appears only at the moment of the return. When none is
/// ready then, the person goes on without one.
///
/// The end of an ad is no return, and neither is the end of anything else that
/// the app opened over itself, such as a file picker or a question for a
/// permission. The same holds for a screen that was off. While a form for
/// consent is open, no ad appears over it.
///
/// There is no ad during the first run of the app on a phone, because the person
/// should get to know the app first.
///
/// At a start of the app, an ad appears only over a loading screen. See
/// [`AppOpen::show_while_loading`].
///
/// # Examples
///
/// ```no_run
/// use smudge_ads::ShowEvent;
///
/// let ad = smudge_ads::app_open("ca-app-pub-3940256099942544/9257395921", |event| {
///     println!("mute the app: {}", event == ShowEvent::Shown);
/// });
/// ```
pub fn app_open(unit: impl Into<String>, on_event: impl FnMut(ShowEvent) + 'static) -> AppOpen {
    let place = Place::new(Format::AppOpen, unit.into(), None);
    place
        .on_event
        .replace(Some(Rc::new(RefCell::new(on_event))));
    AppOpen(place)
}

/// A place for ads that appear when the person comes back to the app, as
/// [`app_open`] makes it.
///
/// A clone is the same place. No ad appears after the last one is gone.
#[derive(Clone)]
pub struct AppOpen(Rc<Place>);

impl AppOpen {
    /// Lets an ad appear over the loading screen with which the app starts.
    ///
    /// Call it where that screen is built. It counts until the scope that is
    /// current now is gone, so an ad that loads after the content has replaced
    /// the screen does not appear, and neither does one that was just about to. Do
    /// not make the person wait for an ad, and keep the screen until the end of an
    /// ad that is there.
    ///
    /// Only the first call in a run of the app counts. A loading screen later on
    /// gets no ad. With no scope, this does nothing.
    pub fn show_while_loading(&self) {
        let Some(ads) = self.0.ads.upgrade().filter(|_| Owner::current().is_some()) else {
            return;
        };
        if ads.places.had_loading.replace(true) {
            return;
        }
        ads.places.is_loading.set(true);
        self.0.open_while_loading(&ads);
        let ads = Rc::downgrade(&ads);
        Owner::on_cleanup(move || {
            if let Some(ads) = ads.upgrade() {
                ads.places.is_loading.set(false);
                let number = ads.places.over_loading.take();
                if ads.showing(number).is_some_and(|show| !show.was_seen.get()) {
                    ads.call("drop", &number.to_le_bytes(), |_, _| {});
                }
            }
        });
    }
}

/// A place for ads between two parts of the app, as [`interstitial`] makes it.
///
/// A clone is the same place. Its ad goes away with the last one.
#[derive(Clone)]
pub struct Interstitial(Rc<Place>);

impl Interstitial {
    /// Returns whether an ad can show now, as a signal that follows it.
    pub fn is_ready(&self) -> ReadSignal<bool> {
        self.0.ready.0.clone()
    }

    /// Shows the ad over the app. `on_event` hears how that goes, as
    /// [`ShowEvent`] describes.
    ///
    /// # Errors
    ///
    /// Returns [`NotReady`] when no ad appears. `on_event` then hears nothing, so
    /// go on with the app. Do so in no other case. [`Showing::Another`] is no
    /// error, because the app goes on at the end of the ad that shows already.
    pub fn show(&self, on_event: impl FnMut(ShowEvent) + 'static) -> Result<Showing, NotReady> {
        self.0.show(Box::new(on_event))
    }
}

/// A place for ads that a person watches for a reward, as [`rewarded`] makes it.
///
/// A clone is the same place. Its ad goes away with the last one.
#[derive(Clone)]
pub struct Rewarded(Rc<Place>);

impl Rewarded {
    /// Returns whether an ad can show now, as a signal that follows it. Offer
    /// the reward only while it is true.
    pub fn is_ready(&self) -> ReadSignal<bool> {
        self.0.ready.0.clone()
    }

    /// Has Google tell the app's own server who watched an ad, for each ad that
    /// shows from now on, also one that has loaded already.
    ///
    /// The server gets `person` and `text` with a signature of Google, once the ad
    /// unit has [server-side verification](https://developers.google.com/admob/android/next-gen/ssv)
    /// at AdMob. That proves only that an ad was watched and that these texts were
    /// sent along. Whoever has the phone can change them, so `person` is an id that
    /// your server gave out for the account, and how much there is to get never
    /// comes from `text`. Google reads both, so never put a name, an
    /// email address or anything about the person into them. Two empty texts
    /// take it back, for example when the person signs out.
    ///
    /// ```no_run
    /// # use smudge_ads::Rewarded;
    /// fn signed_in(ad: &Rewarded, id_from_server: String) {
    ///     ad.set_server_data(id_from_server, "");
    /// }
    /// ```
    pub fn set_server_data(&self, person: impl Into<String>, text: impl Into<String>) {
        self.0.server_data.replace((person.into(), text.into()));
    }

    /// Shows the ad over the app, after the person chose to watch it.
    /// `on_event` hears how that goes, as [`ShowEvent`] describes. The reward
    /// goes to the function that [`rewarded`] got.
    ///
    /// # Errors
    ///
    /// Returns [`NotReady`] when no ad appears. `on_event` then hears nothing.
    pub fn show(&self, on_event: impl FnMut(ShowEvent) + 'static) -> Result<Showing, NotReady> {
        self.0.show(Box::new(on_event))
    }
}

/// A place for ads with a reward that the app offers by itself, as
/// [`rewarded_interstitial`] makes it.
///
/// A clone is the same place. Its ad goes away with the last one.
#[derive(Clone)]
pub struct RewardedInterstitial(Rc<Place>);

impl RewardedInterstitial {
    /// Returns whether an ad can show now, as a signal that follows it. Open
    /// the [`reward_intro`] only while it is true.
    pub fn is_ready(&self) -> ReadSignal<bool> {
        self.0.ready.0.clone()
    }

    /// Has Google tell the app's own server who watched an ad. See
    /// [`Rewarded::set_server_data`].
    pub fn set_server_data(&self, person: impl Into<String>, text: impl Into<String>) {
        self.0.server_data.replace((person.into(), text.into()));
    }

    /// Shows the ad over the app, after its introduction. `on_event` hears how
    /// that goes, as [`ShowEvent`] describes. The reward goes to the function
    /// that [`rewarded_interstitial`] got.
    ///
    /// Only [`reward_intro`] gives an [`Introduced`]:
    ///
    /// ```no_run
    /// # use smudge_ads::{Introduced, RewardedInterstitial};
    /// fn watch(ad: &RewardedInterstitial, introduced: Introduced) {
    ///     let _ = ad.show(introduced, |_| {});
    /// }
    /// ```
    ///
    /// Without one, the code does not compile:
    ///
    /// ```compile_fail
    /// # use smudge_ads::{Introduced, RewardedInterstitial};
    /// fn watch(ad: &RewardedInterstitial) {
    ///     let _ = ad.show(|_| {});
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`NotReady`] when no ad appears. `on_event` then hears nothing.
    pub fn show(
        &self,
        introduced: Introduced,
        on_event: impl FnMut(ShowEvent) + 'static,
    ) -> Result<Showing, NotReady> {
        let Introduced(()) = introduced;
        self.0.show(Box::new(on_event))
    }
}

/// Shows that a person saw what a [`RewardedInterstitial`] gives them and chose
/// to watch it. It counts for one show, and only [`reward_intro`] makes it.
#[derive(Debug)]
pub struct Introduced(());

/// Creates the step before a [`RewardedInterstitial`]: what the person gets, and
/// the choice to watch the ad or to skip it.
///
/// `offer` says what the reward is, `watch` and `skip` are two buttons of the
/// app, and `on_choice` replaces what they do when they are pressed. It gets an
/// [`Introduced`] from `watch` and `None` from `skip`. Both have to be easy to
/// see and to press, because Google asks for a clear way to skip the ad.
///
/// The three stand in a column, which the app can style like any other element.
///
/// # Examples
///
/// ```no_run
/// use smudge_ads::{RewardedInterstitial, reward_intro};
/// use smudge_core::element::Element;
/// use smudge_core::widget::{Panel, panel};
///
/// fn intro(ad: RewardedInterstitial, offer: Element<Panel>) -> Element<Panel> {
///     reward_intro(offer, panel(), panel(), move |introduced| {
///         if let Some(introduced) = introduced {
///             let _ = ad.show(introduced, |_| {});
///         }
///     })
/// }
/// ```
pub fn reward_intro<W: Widget + 'static, S: Widget + 'static>(
    offer: impl IntoElement,
    watch: Element<W>,
    skip: Element<S>,
    on_choice: impl FnMut(Option<Introduced>) + 'static,
) -> Element<Panel> {
    let on_skip = Rc::new(RefCell::new(on_choice));
    let on_watch = Rc::clone(&on_skip);
    panel()
        .column()
        .child(offer)
        .child(watch.on_press(move || on_watch.borrow_mut()(Some(Introduced(())))))
        .child(skip.on_press(move || on_skip.borrow_mut()(None)))
}

/// What happens to an ad that shows.
///
/// [`Shown`](ShowEvent::Shown) comes first, and then one of the others, which is
/// the end. An ad that never appears has only an end.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ShowEvent {
    /// The ad covers the app. Mute the sound of the app now.
    Shown,
    /// The ad is gone, and the person is back in the app.
    Closed,
    /// The ad did not appear. The text is for the author of the app, and
    /// Android's log has it too, under the tag `smudge`.
    Failed(String),
    /// The app ended while the ad was there. An activity that Android makes anew
    /// is no end of the app, and cancels nothing.
    Cancelled,
}

/// Which ad covers the app after a call to show one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Showing {
    /// The one of this call, whose `on_event` hears how it goes.
    This,
    /// The one of an earlier call, in this place or in another one. That is so
    /// after a double tap. The `on_event` of this call hears nothing, and there
    /// is nothing to do. The earlier call hears the end.
    Another,
}

/// The place has no ad now. That is ordinary, because it may still load, or
/// Google has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotReady;

impl fmt::Display for NotReady {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("there is no ad to show now")
    }
}

impl std::error::Error for NotReady {}

/// What a person earned with an ad.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Reward {
    /// Names this one reward.
    ///
    /// The same reward can come once more after the app ended in the moment it
    /// was handed over. Store the id together with what the person got, and give
    /// nothing for an id that is stored already.
    pub id: String,
    /// What the reward is called at AdMob, such as `coins`.
    pub kind: String,
    /// How many of that.
    pub amount: i32,
}

/// The kind of ads in a place, in the numbers that Java reads.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Interstitial,
    Rewarded,
    RewardedInterstitial,
    AppOpen,
    Banner,
    Native,
}

type OnReward = RefCell<Box<dyn FnMut(Reward)>>;
type OnEvent = Box<dyn FnMut(ShowEvent)>;
/// Hears of one ad after the other.
type OnEvents = Rc<RefCell<dyn FnMut(ShowEvent)>>;

/// What all places of an app share.
#[derive(Default)]
pub(crate) struct Places {
    all: RefCell<Vec<Weak<Place>>>,
    /// The number of the newest ad. Java knows an ad only by it.
    newest: Cell<u32>,
    /// The number of the newest place.
    newest_place: Cell<u32>,
    /// The one ad that covers the app.
    showing: Rc<RefCell<Option<Rc<Show>>>>,
    /// Whether the app has shown its loading screen, and whether it still does.
    had_loading: Cell<bool>,
    is_loading: Cell<bool>,
    /// The number of the ad that was to appear over it, or 0.
    over_loading: Cell<u32>,
    /// The ids of the rewards that the app has got.
    paid: RefCell<HashSet<String>>,
    /// Those of them that Java still keeps.
    kept: RefCell<Vec<String>>,
}

/// An ad that covers the app. It keeps its place until its end.
struct Show {
    place: Rc<Place>,
    was_seen: Cell<bool>,
    on_event: RefCell<OnEvent>,
}

impl Show {
    fn tell(&self, event: ShowEvent) {
        self.on_event.borrow_mut()(event);
    }
}

/// Holds one ad at most.
///
/// It has none while `ad` is zero. Otherwise its ad covers the app, waits when
/// `ready` is true, or still loads.
pub(crate) struct Place {
    ads: Weak<Ads>,
    /// Names the place in a reward. Outside of an app it is 0.
    pub(crate) number: u32,
    format: Format,
    unit: String,
    on_reward: Option<OnReward>,
    /// The id of the person and the text that Google tells the app's server.
    server_data: RefCell<(String, String)>,
    /// How a native ad looks, as Java reads it.
    look: RefCell<Vec<u8>>,
    /// Hears of every ad in a place that shows its ads by itself.
    on_event: RefCell<Option<OnEvents>>,
    /// Whether Java still has to look for rewards from an earlier run, or to say
    /// whether there was one.
    asks: Cell<bool>,
    /// Whether this place may have ads in this run of the app.
    is_open: Cell<bool>,
    ready: Signal<bool>,
    ad: Cell<u32>,
    /// Whether it may not load yet.
    waits: Cell<bool>,
    failures: Cell<u32>,
    /// Owns the signal and the timers.
    pub(crate) scope: Owner,
}

impl Place {
    pub(crate) fn new(format: Format, unit: String, on_reward: Option<OnReward>) -> Rc<Place> {
        let ads = Ads::here().filter(|ads| {
            let is_unit = is_unit(&unit);
            if !is_unit {
                ads.log(&format!("no ads for {unit:?}, because it is no ad unit"));
            }
            is_unit
        });
        let scope = ads.as_ref().and_then(|ads| ads.root.with(Owner::new));
        let scope = scope.unwrap_or_else(Owner::root);
        let number = ads.as_ref().map_or(0, |ads| {
            let newest = &ads.places.newest_place;
            newest.set(newest.get().wrapping_add(1).max(1));
            newest.get()
        });
        let place = Rc::new(Place {
            number,
            ads: ads.as_ref().map(Rc::downgrade).unwrap_or_default(),
            format,
            unit,
            server_data: RefCell::default(),
            look: RefCell::default(),
            on_event: RefCell::default(),
            asks: Cell::new(on_reward.is_some() || format == Format::AppOpen),
            is_open: Cell::new(!matches!(
                format,
                Format::AppOpen | Format::Banner | Format::Native
            )),
            on_reward,
            ready: scope.with(|| signal_local(false)),
            ad: Cell::new(0),
            waits: Cell::new(false),
            failures: Cell::new(0),
            scope,
        });
        if let Some(ads) = ads {
            ads.places.all.borrow_mut().push(Rc::downgrade(&place));
            place.go_on(&ads);
        }
        place
    }

    /// Asks for what the place has not got yet.
    fn go_on(self: &Rc<Self>, ads: &Rc<Ads>) {
        if self.asks.take() {
            let method = match self.format {
                Format::AppOpen => "ran before",
                _ => "rewards",
            };
            let place = Rc::downgrade(self);
            ads.call(method, self.unit.as_bytes(), move |ads, answer| {
                let Some(place) = place.upgrade() else { return };
                match answer {
                    Answer::Cancelled => place.asks.set(true),
                    Answer::Ok(message) if method == "ran before" && message == [1] => {
                        place.is_open.set(true);
                        place.fill(ads);
                    }
                    _ => {}
                }
            });
        }
        self.fill(ads);
    }

    /// Loads an ad if the place has none and may have one.
    fn fill(self: &Rc<Self>, ads: &Rc<Ads>) {
        let can_load = self.is_open.get() && self.ad.get() == 0 && !self.waits.get();
        if !can_load || !ads.active.get() || !ads.is(&AdsState::Ready) {
            return;
        }
        let number = ads.places.newest.get().wrapping_add(1);
        ads.places.newest.set(number);
        self.ad.set(number);
        let mut message = vec![self.format as u8];
        message.extend(number.to_le_bytes());
        message.extend(self.number.to_le_bytes());
        if self.format == Format::Native {
            let look = self.look.borrow();
            message.extend((look.len() as u32).to_le_bytes());
            message.extend(&*look);
        }
        message.extend(self.unit.as_bytes());
        let place = Rc::downgrade(self);
        ads.request("load", &message, move |ads, answer| {
            let Some(place) = place.upgrade().filter(|place| place.ad.get() == number) else {
                return;
            };
            match answer {
                Answer::Ok(_) => {}
                Answer::Failed(reason) => place.fail(ads, &reason),
                Answer::Cancelled => {
                    place.ad.set(0);
                    place.wait(AGAIN);
                }
            }
        });
    }

    /// Loads nothing for a while, and longer after each failure in a row.
    fn fail(self: &Rc<Self>, ads: &Rc<Ads>, reason: &str) {
        ads.log(&format!("no ad for {}, because {reason}", self.unit));
        self.ad.set(0);
        let failures = self.failures.get();
        self.failures.set(failures.saturating_add(1));
        let pause = PAUSE.saturating_mul(2_u32.saturating_pow(failures));
        self.wait(pause.min(LONGEST_PAUSE));
    }

    fn wait(self: &Rc<Self>, pause: Duration) {
        self.waits.set(true);
        let place = Rc::downgrade(self);
        self.scope.with(|| {
            timer::after(pause, move || {
                if let Some(place) = place.upgrade() {
                    place.waits.set(false);
                    if let Some(ads) = place.ads.upgrade() {
                        place.fill(&ads);
                    }
                }
            });
        });
    }

    fn offer(&self, ready: bool) {
        if self.ready.0.read(|old| *old != ready) {
            self.ready.1.set(ready);
        }
    }

    /// Shows an ad that the app did not ask for, if there is one and nothing else
    /// covers the app. A loading screen gets no other one after it.
    fn open(self: &Rc<Self>, ads: &Rc<Ads>) {
        let on_event = self.on_event.borrow().clone();
        if let Some(on_event) = on_event
            && !ads.runs.get()
        {
            let shown = self.show(Box::new(move |event| on_event.borrow_mut()(event)));
            if shown == Ok(Showing::This) {
                ads.places.is_loading.set(false);
            }
        }
    }

    fn open_while_loading(self: &Rc<Self>, ads: &Rc<Ads>) {
        if ads.places.is_loading.get() && ads.active.get() {
            self.open(ads);
            if !ads.places.is_loading.get() {
                ads.places.over_loading.set(self.ad.get());
            }
        }
    }

    /// Changes how the ad looks, also the one that shows.
    pub(crate) fn set_look(&self, look: Vec<u8>) {
        if self.ad.get() != 0
            && let Some(ads) = self.ads.upgrade()
        {
            let message = [&self.number.to_le_bytes()[..], &look].concat();
            ads.call("look", &message, |_, _| {});
        }
        self.look.replace(look);
    }

    /// Lets go of the ad, whether it waits or still loads.
    fn release(&self, ads: &Rc<Ads>) {
        self.offer(false);
        let number = self.ad.take();
        if number != 0 {
            ads.call("drop", &number.to_le_bytes(), |_, _| {});
        }
    }

    fn show(self: &Rc<Self>, on_event: OnEvent) -> Result<Showing, NotReady> {
        let ads = self.ads.upgrade().ok_or(NotReady)?;
        if ads.places.showing.borrow().is_some() {
            return Ok(Showing::Another);
        }
        if !self.ready.0.read(|ready| *ready) {
            return Err(NotReady);
        }
        ads.places.showing.replace(Some(Rc::new(Show {
            place: Rc::clone(self),
            was_seen: Cell::new(false),
            on_event: RefCell::new(on_event),
        })));
        self.offer(false);
        let number = self.ad.get();
        let mut message = number.to_le_bytes().to_vec();
        let (person, text) = &*self.server_data.borrow();
        if !person.is_empty() || !text.is_empty() {
            message.extend((person.len() as u32).to_le_bytes());
            message.extend(person.as_bytes());
            message.extend(text.as_bytes());
        }
        ads.request("show", &message, move |ads, answer| {
            let reason = match answer {
                Answer::Ok(_) => return,
                Answer::Failed(reason) => reason,
                Answer::Cancelled => String::from("the app cannot show ads now"),
            };
            if let Some(show) = ads.showing(number) {
                show.place.release(ads);
                ads.end_show(show, ShowEvent::Failed(reason));
            }
        });
        Ok(Showing::This)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Some(ads) = self.ads.upgrade() {
            self.release(&ads);
        }
    }
}

impl Ads {
    /// Tells whoever waits for the end of an ad that the app ends, once the
    /// current scope is cleaned up.
    pub(crate) fn cancel_at_end(&self) {
        let showing = Rc::clone(&self.places.showing);
        Owner::on_cleanup(move || {
            let show = showing.take();
            if let Some(show) = show {
                show.tell(ShowEvent::Cancelled);
            }
        });
    }

    /// Returns the places that the app still has.
    fn places(&self) -> Vec<Rc<Place>> {
        let mut all = self.places.all.borrow_mut();
        all.retain(|place| place.strong_count() > 0);
        all.iter().filter_map(Weak::upgrade).collect()
    }

    /// Returns the show of the ad with this number, while it goes on.
    fn showing(&self, number: u32) -> Option<Rc<Show>> {
        let showing = self.places.showing.borrow();
        showing
            .as_ref()
            .filter(|show| show.place.ad.get() == number)
            .cloned()
    }

    /// Has every place ask for what it lacks, and Java forget the rewards that
    /// the app has got.
    pub(crate) fn go_on_places(self: &Rc<Self>) {
        for place in self.places() {
            place.go_on(self);
        }
        for id in self.places.kept.take() {
            self.forget_reward(id);
        }
    }

    /// Lets go of every ad that nobody sees yet, because it was chosen by an
    /// answer that may not count anymore.
    pub(crate) fn empty_places(self: &Rc<Self>) {
        for place in self.places() {
            if self.showing(place.ad.get()).is_none() {
                place.release(self);
            }
        }
    }

    /// Takes an event of Java.
    pub(crate) fn event(self: &Rc<Self>, message: &[u8]) {
        let Some((&kind, message)) = message.split_first() else {
            return;
        };
        if kind == REWARD {
            self.pay(message);
            return;
        }
        if kind == RETURNED {
            for place in self.places() {
                place.open(self);
            }
            return;
        }
        let Some((number, reason)) = message.split_first_chunk() else {
            return;
        };
        let number = u32::from_le_bytes(*number);
        if kind == PLACED {
            let places = self.places();
            if let Some(place) = places.iter().find(|place| place.number == number) {
                place.is_open.set(true);
                place.release(self);
                place.fill(self);
            }
            return;
        }
        let reason = || String::from_utf8_lossy(reason).into_owned();
        if let Some(show) = self.showing(number) {
            match kind {
                SHOWN if !show.was_seen.replace(true) => show.tell(ShowEvent::Shown),
                CLOSED => self.end_show(show, ShowEvent::Closed),
                NOT_SHOWN => self.end_show(show, ShowEvent::Failed(reason())),
                _ => {}
            }
            return;
        }
        let places = self.places();
        let Some(place) = places.iter().find(|place| place.ad.get() == number) else {
            return;
        };
        match kind {
            LOADED => {
                place.failures.set(0);
                place.offer(true);
                place.open_while_loading(self);
            }
            NOT_LOADED => place.fail(self, &reason()),
            OLD => {
                place.ad.set(0);
                place.offer(false);
                place.fill(self);
            }
            _ => {}
        }
    }

    /// Ends the show, and has its place load the next ad if the app still has
    /// the place.
    fn end_show(self: &Rc<Self>, show: Rc<Show>, event: ShowEvent) {
        self.places.showing.take();
        if let ShowEvent::Failed(reason) = &event {
            self.log(&format!("an ad did not show, because {reason}"));
        }
        show.place.ad.set(0);
        show.tell(event);
        let place = Rc::downgrade(&show.place);
        drop(show);
        if let Some(place) = place.upgrade() {
            place.fill(self);
        }
    }

    /// Gives a reward to the place that showed the ad, and one from an earlier
    /// run to a place with its unit. While there is none, Java keeps it, and it
    /// comes again when the app makes a place with that unit.
    fn pay(self: &Rc<Self>, message: &[u8]) {
        let Some((number, unit, reward)) = read_reward(message) else {
            return;
        };
        if self.places.paid.borrow().contains(&reward.id) {
            self.forget_reward(reward.id);
            return;
        }
        let places = self.places();
        let on_reward = places
            .iter()
            .filter(|place| match number {
                0 => place.unit == unit,
                _ => place.number == number,
            })
            .find_map(|place| place.on_reward.as_ref());
        if let Some(on_reward) = on_reward {
            let id = reward.id.clone();
            self.places.paid.borrow_mut().insert(id.clone());
            on_reward.borrow_mut()(reward);
            self.forget_reward(id);
        }
    }

    /// Has Java delete a reward that the app has got.
    fn forget_reward(self: &Rc<Self>, id: String) {
        let message = id.clone().into_bytes();
        self.call("paid", &message, move |ads, answer| {
            if matches!(answer, Answer::Cancelled) {
                ads.places.kept.borrow_mut().push(id);
            }
        });
    }
}

/// Returns the number of the place that earned a reward, its unit and the reward.
fn read_reward(message: &[u8]) -> Option<(u32, &str, Reward)> {
    let (amount, message) = message.split_first_chunk()?;
    let (place, message) = message.split_first_chunk()?;
    let (id, message) = message.split_at_checked(REWARD_ID)?;
    let (&length, message) = message.split_first()?;
    let (unit, message) = message.split_at_checked(usize::from(length))?;
    let (length, message) = message.split_first_chunk()?;
    let kind = message.get(..usize::from(u16::from_le_bytes(*length)))?;
    let reward = Reward {
        id: String::from_utf8_lossy(id).into_owned(),
        kind: String::from_utf8_lossy(kind).into_owned(),
        amount: i32::from_le_bytes(*amount),
    };
    let place = u32::from_le_bytes(*place);
    Some((place, str::from_utf8(unit).ok()?, reward))
}

/// Returns whether a text looks like `ca-app-pub-123/456`. The id of an app has
/// a `~` instead, which is easy to mix up.
fn is_unit(text: &str) -> bool {
    let is_number = |part: &str| {
        (1..=20).contains(&part.len()) && part.bytes().all(|each| each.is_ascii_digit())
    };
    text.strip_prefix("ca-app-pub-")
        .and_then(|numbers| numbers.split_once('/'))
        .is_some_and(|(publisher, unit)| is_number(publisher) && is_number(unit))
}

#[cfg(test)]
#[path = "full_screen_tests.rs"]
pub(crate) mod tests;
