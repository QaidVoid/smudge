# Ads

<p class="lead">The crate <code>smudge-ads</code> brings ads from Google's AdMob to an app on Android. It asks the person for consent first, and no ad is asked for before that.</p>

The crate sets up ads and consent. It has no kind of ad yet. On other systems it builds and does nothing, so the same code runs everywhere.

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

## Before real ads appear

- AdMob [reviews a new app](https://support.google.com/admob/answer/10564477) once it is in a store and linked in AdMob. That takes two or three days as a rule, and there may be few ads until then.
- Put a file `app-ads.txt` at the root of the website that your store page names. AdMob [gives you its text](https://support.google.com/admob/answer/9363762). Google [limits the ads](https://support.google.com/admob/answer/15948559) of apps made after January 2025 that it cannot verify in this way.

## Data you must not use

**Never let what an app knows about someone's health decide about an ad.** That holds for a diary, a cycle, a diagnosis, a medicine, a mood, and for the fact that someone uses a certain page of a health app. Google [forbids](https://support.google.com/publisherpolicies/answer/10502938) personal ads that rest on health, and also on money problems, religion, politics, origin, sexual orientation and similar things.

The crate helps with that. None of its functions takes data about the person or words that describe a page, so nothing of this kind can reach Google through it. Do not work around that:

- Do not make a place for ads that only people with a certain illness see, and do not give one a name that says so.
- Do not put a name, an email address, a phone number or an id of your own into anything that reaches Google.

Google's SDK collects data by itself. By [its own list](https://developers.google.com/admob/android/next-gen/privacy/play-data-disclosure), that is the approximate place, how people use the app and its ads, crash logs and other diagnostics, and ids of the device such as the advertising id. It shares them for advertising, analytics and against fraud. Say so in your privacy policy and in the data safety form of the Play Console. [Java libraries for ads](/guide/android#java-libraries-for-ads) has what the Play Console asks about the advertising id.
