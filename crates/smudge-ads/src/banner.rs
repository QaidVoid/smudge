//! Banners: ads that stand at an edge of the app while it is used.

use std::rc::Rc;

use smudge_core::element::{AnyElement, Element, IntoElement};
use smudge_core::style::{pct, px};
use smudge_core::widget::{Widget, panel};
use smudge_core::window;

use crate::full_screen::{Format, Place};

/// How large a banner is, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum BannerSize {
    /// As wide as the layout lets it be, and as high as Google finds best for
    /// that width: between 50 and 150, and at most a fifth of the screen.
    #[default]
    Anchored,
    /// 320 wide and 50 high.
    Standard,
    /// 320 wide and 100 high.
    Large,
    /// 300 wide and 250 high.
    MediumRectangle,
    /// 468 wide and 60 high, for tablets.
    Full,
    /// 728 wide and 90 high, for tablets.
    Leaderboard,
}

impl BannerSize {
    /// Returns the width and the height, unless they follow from the layout.
    fn fixed(self) -> Option<[f32; 2]> {
        match self {
            BannerSize::Anchored => None,
            BannerSize::Standard => Some([320.0, 50.0]),
            BannerSize::Large => Some([320.0, 100.0]),
            BannerSize::MediumRectangle => Some([300.0, 250.0]),
            BannerSize::Full => Some([468.0, 60.0]),
            BannerSize::Leaderboard => Some([728.0, 90.0]),
        }
    }
}

/// The edge of the screen that a collapsible banner stands at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerEdge {
    /// It opens downwards.
    Top,
    /// It opens upwards.
    Bottom,
}

/// A banner with its ad, from [`banner`] or [`collapsible_banner`].
///
/// Its ad stays as long as someone has the banner, and a [`banner_view`] has it
/// too. Every clone is the same banner. Keep one outside of the pages of the app,
/// and the ad is still there when a page with it goes and comes back.
#[derive(Clone)]
pub struct Banner {
    size: BannerSize,
    #[cfg(all(target_os = "android", not(test)))]
    view: Option<smudge_android::bridge::HostedView>,
    #[cfg(test)]
    view: Option<String>,
    /// Comes after the view, whose scope it owns.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "The place loads as long as someone keeps it.")
    )]
    place: Rc<Place>,
}

/// Makes a banner. [`banner_view`] shows it.
///
/// `unit` is the id of an ad unit for banners at AdMob, with a `/` in it. As for
/// [`interstitial`](crate::interstitial()), only a release asks for ads of that
/// unit, and other builds get test ads.
///
/// It loads an ad once it is in the layout, and again when its width changes,
/// as when the phone turns. A size that is wider than the page gets no ad.
/// After a load that failed it waits for a minute, and for longer after each
/// further one. A new ad after some time comes when the unit has automatic
/// refresh at AdMob.
///
/// # Examples
///
/// ```no_run
/// use smudge_ads::{BannerSize, banner, banner_view};
/// use smudge_core::element::IntoElement;
/// use smudge_core::style::pct;
/// use smudge_core::widget::panel;
///
/// fn page() -> impl IntoElement {
///     let ad = banner("ca-app-pub-1234567890123456/1234567890", BannerSize::Anchored);
///     panel()
///         .column()
///         .height(pct(100.0))
///         .safe_area_padding()
///         .child(panel().grow(1.0))
///         .child(banner_view(&ad))
/// }
/// ```
pub fn banner(unit: impl Into<String>, size: BannerSize) -> Banner {
    make(unit.into(), size, 0)
}

/// Makes a banner that first shows a larger ad above the app, which the person
/// closes to the size of [`BannerSize::Anchored`].
///
/// It has to stand at `edge` of the screen, with nothing but the system's bars
/// beyond it. Elsewhere it loads no ad, and Android's log says why.
///
/// The larger ad lies above everything in the app. It goes when the person closes
/// it, or when the banner does not show anymore, such as below a dialog. Google
/// may send an ordinary ad instead, and every ad after the first one is ordinary.
pub fn collapsible_banner(unit: impl Into<String>, edge: BannerEdge) -> Banner {
    make(unit.into(), BannerSize::Anchored, edge as u8 + 1)
}

#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(unused_variables, reason = "Only Android has a view for it.")
)]
fn make(unit: String, size: BannerSize, edge: u8) -> Banner {
    let place = Place::new(Format::Banner, unit, None);
    Banner {
        size,
        #[cfg(any(target_os = "android", test))]
        view: (place.number != 0).then(|| {
            let name = format!("{} {} {edge}", place.number, size as u8);
            place.scope.with(|| host(&name))
        }),
        place,
    }
}

#[cfg(all(target_os = "android", not(test)))]
fn host(name: &str) -> smudge_android::bridge::HostedView {
    let bridge = smudge_android::bridge::bridge("dev.smudge.ads.Ads");
    bridge.view(name).hide_when_covered()
}

#[cfg(test)]
fn host(name: &str) -> String {
    String::from(name)
}

/// Shows a banner. Put it at the top or the bottom of the page, and never
/// into what scrolls.
///
/// It takes the room of its ad before that comes, so nothing moves then. While
/// the on-screen keyboard is open, it is not in the layout, so it never comes
/// between the keyboard and the field. While something covers it, such as a
/// dialog, a menu or a toast, the ad hides and its room stays.
///
/// On a system without ads, and for an invalid ad unit, it is not in the layout.
pub fn banner_view(banner: &Banner) -> AnyElement {
    #[cfg(all(target_os = "android", not(test)))]
    if let Some(view) = &banner.view {
        return sized(banner, smudge_android::bridge::hosted_view(view), true);
    }
    #[cfg(test)]
    if banner.view.is_some() {
        return sized(banner, panel().child(panel().height(px(60.0))), true);
    }
    sized(banner, panel(), false)
}

fn sized<W: Widget + 'static>(banner: &Banner, view: Element<W>, shows: bool) -> AnyElement {
    let view = view.shrink(0.0).max_width(pct(100.0));
    let view = match banner.size.fixed() {
        Some([width, height]) => view.width(px(width)).height(px(height)),
        None => view.width(pct(100.0)),
    };
    let kept = banner.clone();
    let is_hidden = move || {
        let _banner = &kept;
        !shows || window::keyboard_inset() > 0.0
    };
    view.hidden(is_hidden).into_any()
}

#[cfg(test)]
#[path = "banner_tests.rs"]
mod tests;
