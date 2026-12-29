# Ads

<p class="lead">The crate <code>smudge-ads</code> brings ads from Google's AdMob to an app on Android. It asks the person for consent first, and no ad is asked for before that.</p>

The crate has ads that cover the app: between two parts of it, for a reward, and when the person comes back. It also has banners, which stand at an edge of the app or scroll with a list, and native ads, which have the look of the app. On other systems it builds and does nothing, so the same code runs everywhere.

## Setup

Add the crate, in the version of `smudge` that the app uses:

```sh
cargo add smudge-ads
```

Give the app its id at AdMob in `Cargo.toml`. This one is Google's, for trying ads out:

```toml
[package.metadata.smudge.android]
id = "com.example.myapp"
ads-app-id = "ca-app-pub-3940256099942544~3347511713"
```

AdMob shows the id of your own app among its settings. It has a `~` in it. An id with a `/` names one place for ads and does not work here. `cargo smudge android release` refuses the id of Google, because its ads earn nothing.

The first build downloads Google's libraries, which are 74 files with 26 MB. [Java libraries for ads](/guide/android#java-libraries-for-ads) says where they come from, how they are checked, and which licenses the app has to show.

Start the ads at every start of the app:

```rust
use smudge::prelude::*;
use smudge_ads::{AdsConfig, AdsState, ContentRating};

fn home() -> impl IntoElement {
    smudge_ads::start(AdsConfig::new().max_content_rating(ContentRating::General));
    let ads = smudge_ads::state();
    label(move || {
        String::from(match ads.get() {
            AdsState::Ready => "Ads help to pay for this app",
            AdsState::Blocked(_) => "There are no ads right now",
            _ => "One moment",
        })
    })
}
```

`state` changes once to `AskingConsent`, and once to its end:

| State | What it means |
|---|---|
| `Idle` | The app has not called `start`. |
| `AskingConsent` | The person is asked, or the SDK starts after that. |
| `Ready` | The app can ask for ads. The person has answered, or nobody had to ask them. Someone who refused is here too. |
| `Blocked(Unsupported)` | This system has no ads. |
| `Blocked(Children)` | The app is for children. See [Children and teenagers](#children-and-teenagers). |
| `Blocked(NoAnswer)` | The person has to be asked and has not answered. |
| `Blocked(Failed(reason))` | Something went wrong. The text is for you and not for the person. Android's log has it too, under the tag `smudge`. |

An app has to work without ads, because each of these can happen on any phone. After `Blocked`, another `start` tries again. A good time is when the person comes back to a page with ads, and not in a loop.

## Consent

In the European Economic Area, the United Kingdom and Switzerland, people have to be asked before an app shows ads. Google's form does that.

**Publish the form before the app.** Write its text under "Privacy & messaging" in AdMob, and publish it for your app. Without it, Google's library finds nothing to ask. Then nobody sees a form, `state` still becomes `Ready`, and the app asks for ads without consent.

`start` asks Google at each start of the app whether the form is needed, and shows it over the app. In most places nothing appears. Without a network, the answer from an earlier start counts.

**A refusal does not stop the ads.** Google's SDK reads the answer itself. It then chooses [ads that use less of their data, or none of it](https://support.google.com/admob/answer/9760862), and sometimes there is no ad.

A person can change the answer later, and the app has to offer that where the law wants it. Show a button while `privacy_options_required` is true:

```rust
use smudge::prelude::*;
use smudge_ads::PrivacyOptionsError;

fn privacy_settings() -> impl IntoElement {
    let required = smudge_ads::privacy_options_required();
    let problem = RwSignal::new("");
    let shown = problem.clone();
    let open = move || {
        let problem = problem.clone();
        smudge_ads::show_privacy_options(move |end| {
            problem.set(match end {
                Ok(()) | Err(PrivacyOptionsError::AlreadyOpen) => "",
                Err(_) => "This did not open. Check the network and try again.",
            });
        });
    };
    column()
        .child(show(
            move || required.get(),
            move || button("Privacy choices for ads").on_press(open.clone()),
        ))
        .child(label(move || String::from(shown.get())))
}
```

The next ads follow what the person chooses there. `state` stays `Ready`. A tap while `start` is still busy opens the form afterwards. Without a network, or while Google's library still loads the form, it may not open, so tell the person when that happens.

**Some states of the USA need a message of their own.** Create the one for [US state regulations](https://support.google.com/admob/answer/10862202) under "Privacy & messaging" too. It does not appear at the start of the app. It appears [when the person opens the privacy options](https://support.google.com/admob/answer/10114020), so an app without that button never shows it.

### Try the form

An emulator is a test device. A phone becomes one with its id, which Android's log shows when the app asks for consent on it. `test_in_eea` then shows the form wherever you are:

```rust
use smudge_ads::AdsConfig;

fn config() -> AdsConfig {
    AdsConfig::new()
        .test_device("33BE2250B43518CCDA7DE426D04EE231")
        .test_in_eea()
}
```

Take both out before you release the app. They change nothing for other people, and Android's log of a release says that they are still there. Never tap on real ads in your own app, because Google can close the account for it. A test device gets test ads.

### Children and teenagers

`AgeTreatment::Teen` tells Google that an ad is for a teenager. They still see the form for consent. Use it only for people who can consent by themselves where they live.

Use `AgeTreatment::Child` for children, and for everybody under the age of consent. In the European Economic Area, that age is between 13 and 16. Google [treats both in the same way](https://developers.google.com/admob/android/next-gen/targeting). `start` then ends in `Blocked(Children)`, whatever the state was before, and nobody is asked anything. An app that learns the age later calls `start` again with it. An app for children can only use the SDKs on [Google Play's list for families](https://support.google.com/googleplay/android-developer/answer/12955712). As of December 2026, the one that this crate uses is not on it. Which value fits your app is a question of law, so ask someone who knows it.

## Full-screen ads

These ads cover the whole app until the person closes them. There are three kinds:

| Kind | When it shows |
|---|---|
| `interstitial` | Between two parts of the app, such as two levels of a game. |
| `rewarded` | After the person chose to watch an ad for a reward. |
| `rewarded_interstitial` | Between two parts of the app, for a reward that the app offers by itself. |

Make a place for each kind when the app starts, keep it, and hand it to the pages that show its ads. The place loads its ad by itself, and the next one after each show. It loads nothing before `state` is `Ready`:

```rust
use smudge::prelude::*;
use smudge_ads::{Interstitial, ShowEvent};

/// Runs once, when the app starts.
fn ad_between_levels() -> Interstitial {
    smudge_ads::interstitial("ca-app-pub-3940256099942544/1033173712")
}

fn level_done(
    ad: Interstitial,
    level: u32,
    set_muted: WriteSignal<bool>,
    next_level: impl Fn() + Clone + 'static,
) -> impl IntoElement {
    button("Next level").on_press(move || {
        if !level.is_multiple_of(3) {
            return next_level();
        }
        let (set_muted, go_on) = (set_muted.clone(), next_level.clone());
        let shown = ad.show(move |event| match event {
            ShowEvent::Shown => set_muted.set(true),
            _ => {
                set_muted.set(false);
                go_on();
            }
        });
        if shown.is_err() {
            next_level();
        }
    })
}
```

**An app has to go on without an ad.** `show` returns `Err(NotReady)` when there is none, which is ordinary. Only then go on at once. `Ok(Showing::Another)` means that an ad from an earlier call shows already, for example after a double tap. Do nothing then, because the app goes on at the end of that ad. After `Ok(Showing::This)`, the function hears `Shown` once and then one end:

| Event | What it means |
|---|---|
| `Shown` | The ad covers the app. Mute the sound of the app now. |
| `Closed` | The person is back in the app. |
| `Failed(reason)` | The ad did not appear, so `Shown` did not come. The text is for you, and Android's log has it. |
| `Cancelled` | The app ended while the ad was there. |

Android can end the activity of the app while an ad covers it, and makes a new one afterwards. That cancels nothing.

`is_ready` is a signal that says whether an ad waits. A place lets go of an ad after one hour, and when the person changes their consent, and then loads another. After a load that failed, it waits a minute, and longer each further time, up to an hour.

### Test ads and your own

Give each place the id of an ad unit from AdMob, which has a `/` in it. Only an app from `cargo smudge android release` asks for ads of your units. Every other build gets Google's test ads, whichever unit you name, so you cannot tap on a real ad while you work on the app. A release refuses the units of Google, because their ads earn nothing, and says so in Android's log.

A release on your own phone shows real ads, too. Make that phone a [test device](#try-the-form) first, and AdMob sends it test ads for your own units.

### Rewards

The function that `rewarded` gets hears of each reward. Offer the ad only while one is ready, and say what the person gets:

```rust
use smudge::prelude::*;
use smudge_ads::Rewarded;

/// Runs once, when the app starts.
fn ad_for_coins(coins: RwSignal<i32>) -> Rewarded {
    smudge_ads::rewarded("ca-app-pub-3940256099942544/5224354917", move |reward| {
        coins.update(|coins| *coins += reward.amount);
    })
}

fn more_coins(ad: Rewarded) -> impl IntoElement {
    let ready = ad.is_ready();
    show(
        move || ready.get(),
        move || {
            let ad = ad.clone();
            button("Watch an ad for 10 coins").on_press(move || {
                let _ = ad.show(|_| {});
            })
        },
    )
}
```

`reward.amount` and `reward.kind` are what you set for the unit at AdMob. A person who closes the ad early gets no reward, so give it only in this function and never on `Closed`. When two places have the same unit, the reward goes to the one that showed the ad.

**No reward gets lost when the app ends.** The crate keeps it on the phone until your function has returned. If the app ends before that, the reward comes at the next start, as soon as the app makes a place with the same unit. So make all places at the start, and not only on the page that shows them. A minute after the start, the crate deletes every reward that is older than 30 days and whose unit the app has not named by then. Android's log names the unit. Android's backup leaves these rewards out, so none is paid again on another phone.

**A reward can come twice in one rare case**, which is when the app ends after your function began and before the crate has noted it. When that matters, store `reward.id` together with the new balance, and give nothing for an id that is stored already.

**A reward is never money.** Google [forbids](https://support.google.com/admob/answer/7313578) cash, cryptocurrency, gift cards and everything else that pays for things. A reward may only be of use in your own app or on your own website, and only to the person who earned it. So nobody may be able to sell it, exchange it for money or give it to someone else. No check by a server changes that.

**The owner of a phone can forge a reward.** They can change everything on it, also a balance. For a hint in a game that does no harm. When a reward stands for something that you pay for, only a server of yours can keep the balance, and it counts only what Google confirms to it.

### Rewards that your server counts

Google tells your server about each reward, with a signature, when the ad unit has [server-side verification](https://developers.google.com/admob/android/next-gen/ssv) at AdMob. `set_server_data` says who watched the ad:

```rust
use smudge_ads::Rewarded;

/// `id` comes from the server, which made it for the account that signed in.
fn signed_in(ad: &Rewarded, id: String) {
    ad.set_server_data(id, "");
}

fn signed_out(ad: &Rewarded) {
    ad.set_server_data("", "");
}
```

The first text is an id that your server gave out for the account that is signed in. The second one is a note of yours, such as the level where the ad showed. Both count for every ad that shows from then on, also for one that has loaded already.

- **Google reads both.** Never put an email address, a name or anything about the person into them. A random text that only your server can turn into an account is right.
- **Check the signature on the server,** and give nothing twice for one `transaction_id`. Without the check, anybody can send such a message.
- **Do not trust the two texts.** They come from the phone, and whoever has the phone can change them. The signature proves only that they were sent along. So give a reward only for an id that your server made itself, and take the amount from the ad unit or the reward in the signed message, never from your text.
- **It proves that an ad was watched, and nothing else.** What AdMob [forbids as a reward](https://support.google.com/admob/answer/7313578) stays forbidden, such as money, and things that people can sell or give away.
- **The message can take a while.** The app still gets the reward itself. Show it there at once if you like, and let the balance on the server decide.

### Rewards between two parts of the app

A `rewarded_interstitial` needs no request from the person. Google therefore [asks for a step before it](https://support.google.com/admob/answer/9884467) that says what the reward is and lets the person skip the ad. `reward_intro` is that step. It puts your text and your two buttons in a column, and gives the `Introduced` that `show` wants:

```rust
use smudge::prelude::*;
use smudge_ads::{RewardedInterstitial, reward_intro};

fn bonus(ad: RewardedInterstitial, go_on: impl Fn() + Clone + 'static) -> impl IntoElement {
    let offer = label("Watch a short ad and start the next level with 10 coins more?");
    reward_intro(offer, button("Watch the ad"), button("No, thanks"), move |choice| {
        let ended = go_on.clone();
        let shows = choice.is_some_and(|introduced| {
            let hear = move |event| {
                if event != smudge_ads::ShowEvent::Shown {
                    ended();
                }
            };
            ad.show(introduced, hear).is_ok()
        });
        if !shows {
            go_on();
        }
    })
    .gap(px(8.0))
}
```

Open it only while `is_ready` of the place is true. Both buttons have to be easy to see and to press.

### Where these ads may appear

Google [does not allow](https://support.google.com/admob/answer/6201362) them everywhere, and can close an account for it:

- Not when the app starts and not when the person leaves it.
- Not by surprise, such as while someone types, plays or is about to press something.
- Not after every step. One ad for every two things that the person does is the most, so an ad after each level of a game is too often.

**Never ask for a tap on an ad, and never reward one.** Google counts [every text that encourages it](https://support.google.com/admob/answer/3342054) as invalid traffic. A reward is only for watching.

Show one where the person has just finished something, and before the next part begins.

## App open ads

An `app_open` ad appears by itself when the person comes back to the app. Make one place for it when the app starts, and keep it. Its function hears of every ad:

```rust
use smudge::prelude::*;
use smudge_ads::{AppOpen, ShowEvent};

fn ads_at_return(set_muted: WriteSignal<bool>) -> AppOpen {
    smudge_ads::app_open("ca-app-pub-3940256099942544/9257395921", move |event| {
        set_muted.set(event == ShowEvent::Shown);
    })
}
```

The ad comes in the moment of the return or not at all, so it never covers something that the person has begun to use. None appears in these cases:

- No ad is ready. The place lets go of one after four hours.
- Something that lay over the app has ended, such as another ad, a file picker, or a question for a permission.
- The screen was off, or a form for consent is open.
- The app runs for the first time on this phone. Try it from the second start on.

Otherwise there is one at every return, which can be many for an app that people open often. Set a limit for the unit at AdMob, under [frequency capping](https://support.google.com/admob/answer/6244508).

**A link that the app opens in the browser or in another app is a real leaving,** and so is a call. An ad can appear afterwards, also in the middle of something, such as a purchase on a website. To keep it away, drop the `AppOpen` before the person leaves, and make the place again once they are done. The new place loads an ad for the next return.

### At the start of the app

At a start, Google [allows this ad only over a loading screen](https://developers.google.com/admob/android/next-gen/app-open). Say where yours is with `show_while_loading`:

```rust
use smudge::prelude::*;
use smudge_ads::AppOpen;

fn loading(ad: &AppOpen) -> impl IntoElement {
    ad.show_while_loading();
    label("One moment")
}
```

It counts until that part of the page is gone. When your content is ready first, take the loading screen away, and no ad appears, not even one that was about to. Never make people wait for an ad. When an ad is there already, keep the loading screen until the function above hears its end. Only the first loading screen of a run counts.

An app without a loading screen leaves this out. Its ads then appear only when people come back.

Google wants no other ad directly before or after this one, and none under it. So do not show an `interstitial` right after `Closed`. The crate hides its own [banners](#banners) while the ad shows.

## Banners

A banner stands at the top or the bottom of a page while the person uses it. Make it where the app builds its pages and show it with `banner_view`:

```rust
use smudge::prelude::*;
use smudge_ads::{BannerSize, banner, banner_view};

fn page(content: impl IntoElement) -> impl IntoElement {
    let ad = banner("ca-app-pub-3940256099942544/9214589741", BannerSize::Anchored);
    column()
        .width(pct(100.0))
        .height(pct(100.0))
        .safe_area_padding()
        .child(scroll(content).grow(1.0))
        .child(banner_view(&ad))
}
```

`Anchored` is as wide as the page and as high as Google finds best for that width. That is between 50 and 150 pixels, and at most a fifth of the screen. The other sizes are fixed, such as `Standard` with 320 by 50. A fixed size that is wider than the page gets no ad, and Android's log says so.

**The page does not jump when the ad comes.** The banner takes the room of its ad before that, and keeps it when there is none. A fixed size has its room at once. For `Anchored`, Android has to say how high the ad will be on this screen, so the room is missing in the very first picture of a page and is there right after it. Give the element around it the background that people see until then.

**When it loads.** It asks for an ad once it is in the layout. When the phone turns or the window gets another width, it lets go of the ad and asks for one of the new width. After a load that failed, it tries again after a minute, and later after each further failure. A new ad every now and then comes from the automatic refresh, which you set for the unit at AdMob.

**How long it lasts.** The ad stays as long as a page shows it or the app keeps the `Banner`. An app with several pages makes one outside of them and shows it on each, so a new page does not ask for a new ad. It shows in one place at a time.

**The keyboard.** While the on-screen keyboard is open, the banner is not in the layout. So it never lies between the keyboard and the field, and the page has more room.

**What lies over it.** Google does not allow an app to cover an ad. While a dialog, a menu or a toast lies over a part of the banner, the ad hides, its room stays, and it comes back afterwards. A thin line, such as the bar of a scroll area, does not hide it.

### Collapsible banners

A `collapsible_banner` first shows a larger ad above the page, with a button that closes it to the size of the banner:

```rust
use smudge_ads::{Banner, BannerEdge, collapsible_banner};

fn bottom_ad() -> Banner {
    collapsible_banner("ca-app-pub-3940256099942544/9214589741", BannerEdge::Bottom)
}
```

It has to touch the edge that you name, with only the system's bars beyond it. Anywhere else it loads no ad, and Android's log says why. Google may send an ordinary ad instead. Every ad after the first one is ordinary too, as with [Google's own refresh](https://developers.google.com/admob/android/next-gen/banner/collapsible), so nobody has to close a larger one again and again. Make a new banner for another one.

**The larger ad lies above everything in the app.** It opens as soon as it has loaded. It goes when the person closes it, when the page with the banner goes, and when something covers the banner, as a dialog does. A menu that opens beside the banner lies below the larger ad, though, and nobody sees it. So give this banner to a page that opens nothing by itself in its first moments, and not to one where people type.

### Ads in lists

An `inline_banner` scrolls with the content, such as between the rows of a list. It takes the greatest height that its ad may have:

```rust
use std::rc::Rc;

use smudge::prelude::*;
use smudge::widgets::virtual_list_keyed;
use smudge_ads::{Banner, banner_view, inline_banner};

fn news(titles: RwSignal<Vec<String>>) -> impl IntoElement {
    let ads: Rc<[Banner]> = (0..10)
        .map(|_| inline_banner("ca-app-pub-3940256099942544/9214589741", 250))
        .collect();
    virtual_list_keyed(
        move || (0..titles.read(Vec::len)).collect(),
        |row| *row,
        60.0,
        move |row| match ads.get(row / 20) {
            Some(ad) if row % 20 == 10 => banner_view(ad),
            _ => label(format!("Row {row}")).into_any(),
        },
    )
}
```

**Make the banners outside of the rows,** one for each place with an ad. A list takes away the rows that are out of sight. The ad of a banner from outside is still there when its row comes back, and a banner that its row makes loads anew each time.

**Its height.** An ad between rows has no fixed height, so the row is empty until the ad has loaded, and then it grows once. A list mounts its rows a little before they show, so that mostly happens out of sight. Use a list that measures its rows, such as `virtual_list_keyed`, and not one whose rows all have the same height.

**At most five ads in lists exist at a time,** because each one is a web page of its own. The one that has been out of sight for the longest time goes when a further one is needed, and its banner gets a new ad when it shows again. Leave enough rows between two ads that no more than one shows on a phone.

### Where a banner may be

Google has [rules for banners](https://support.google.com/admob/answer/6275345), because people press them by accident:

- Not right beside something that people press, such as a button, the bar with the pages of the app, or a chat field. Leave clear room between them.
- Not over the content, and not in what scrolls. Only a banner for lists may scroll, and only as a part of the content.
- Not on a page where people press all the time, such as a game.

## Native ads

A native ad comes in parts, such as a headline, an icon, a picture and a button. `native_ad_view` shows them in the colors of your app:

```rust
use smudge::prelude::*;
use smudge_ads::{NativeAdLayout, native_ad, native_ad_view};

fn between_two_articles() -> impl IntoElement {
    let unit = "ca-app-pub-3940256099942544/2247696110";
    let ad = native_ad(unit, NativeAdLayout::Card).label("Ad");
    native_ad_view(&ad)
}
```

It loads and lives as an `inline_banner` does, so in a list, make the ads outside of the rows. Both count to the same five ads.

**Two layouts.** `Row` has the icon, the headline and the button. `Card` adds the picture or the video, the name of the advertiser and the text. An ad with a video does not show in a `Row`, because Google wants its video to be seen. **So give a `Row` an ad unit of its own, and choose Image as its [media type](https://support.google.com/admob/answer/7187428) at AdMob.** With videos in the unit, each one costs a load: the place stays empty, waits for a minute, and for longer after each further one. Android's log names the setting then. A `Card` needs 120 logical pixels for its picture. A part that an ad does not have leaves no gap.

**Its looks** come from the [tokens of the theme](/guide/styling) at that place: `surface`, `text`, `text-muted`, `accent`, `accent-text` and `border`, with `radius-medium`, `space-small` and `space-medium`. The texts follow the font size there, and with it the setting of the person. A change of the theme reaches the ad that shows. The font is always the one of the system, because the parts are views of Android. No text is cut, so an ad can be higher with a large font.

**What always shows.** Google asks for a word that says that this is an ad, and for its own mark in the corner. No setting takes them away. `label` translates the word, [from a message](./localization#the-word-on-an-ad) if you like, and Google allows "Ad", "Advertisement" and "Sponsored" in the language of the app.

**A tap** on a part of the ad belongs to Google, and one beside the parts does nothing. Do not put a handler of your own around the ad. The ad has to [look different from your content](https://support.google.com/admob/answer/6329638), so do not make it look like one of your articles.

## Before real ads appear

- AdMob [reviews a new app](https://support.google.com/admob/answer/10564477) once it is in a store and linked in AdMob. That takes two or three days as a rule, and there may be few ads until then.
- Put a file `app-ads.txt` at the root of the website that your store page names. AdMob [gives you its text](https://support.google.com/admob/answer/9363762). Google [limits the ads](https://support.google.com/admob/answer/15948559) of apps made after January 2025 that it cannot verify in this way.

## Data you must not use

**Never let what an app knows about someone's health decide about an ad.** That holds for a diary, a cycle, a diagnosis, a medicine, a mood, and for the fact that someone uses a certain page of a health app. Google [forbids](https://support.google.com/publisherpolicies/answer/10502938) personal ads that rest on health, and also on money problems, religion, politics, origin, sexual orientation and similar things.

The crate helps with that. None of its functions takes words that describe a page. Two texts reach Google through it: the id of an ad unit, and what you set [for your own server](#rewards-that-your-server-counts). Do not work around that:

- Do not make a place for ads that only people with a certain illness see, and do not give one a name that says so.
- Do not put a name, an email address or a phone number into anything that reaches Google, and an id of your own only into `set_server_data`.

Google's SDK collects data by itself. By [its own list](https://developers.google.com/admob/android/next-gen/privacy/play-data-disclosure), that is the approximate place, how people use the app and its ads, crash logs and other diagnostics, and ids of the device such as the advertising id. It shares them for advertising, analytics and against fraud. Say so in your privacy policy and in the data safety form of the Play Console. [Java libraries for ads](/guide/android#java-libraries-for-ads) has what the Play Console asks about the advertising id.
