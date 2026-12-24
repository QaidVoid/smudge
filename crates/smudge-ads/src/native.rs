//! Native ads: ads whose parts look like the app around them.

use std::rc::Rc;

use smudge_core::element::{AnyElement, Element, IntoElement};
use smudge_core::paint::PaintOp;
use smudge_core::reactive::{RenderEffect, RwSignal, prelude::*};
use smudge_core::style::pct;
use smudge_core::theme::{ColorToken, RadiusToken, SpaceToken};
use smudge_core::widget::{PaintCx, Widget, panel};

use crate::full_screen::{Format, Place};

/// How the parts of a native ad stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NativeAdLayout {
    /// The icon, the headline and the button in a line, without a picture.
    ///
    /// An ad with a video does not show in it and counts as a load that failed.
    /// So give it an ad unit of its own, whose media type at AdMob is only Image.
    Row,
    /// The picture or the video on top, and below it the icon, the headline, the
    /// text and the button. It needs a width of 120 logical pixels for the
    /// picture.
    Card,
}

/// An ad in the style of the app, from [`native_ad`].
///
/// It stays as long as someone has it, and a [`native_ad_view`] has it too. Every
/// clone is the same ad.
#[derive(Clone)]
pub struct NativeAd {
    label: String,
    look: RwSignal<Vec<u8>>,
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

/// Makes a native ad for `unit`, an ad unit from AdMob. As for
/// [`interstitial`](crate::interstitial()), only a release asks for ads of that
/// unit, and other builds get test ads.
///
/// It loads an ad once it is in the layout, and again when its width changes. In
/// a list, make one for each place outside of the rows, as for an
/// [`inline_banner`](crate::inline_banner()). It counts to the same five ads that
/// exist at a time.
///
/// # Examples
///
/// ```no_run
/// use smudge_ads::{NativeAdLayout, native_ad, native_ad_view};
/// use smudge_core::element::IntoElement;
///
/// fn between_two_articles() -> impl IntoElement {
///     let unit = "ca-app-pub-1234567890123456/1234567890";
///     native_ad_view(&native_ad(unit, NativeAdLayout::Card))
/// }
/// ```
pub fn native_ad(unit: impl Into<String>, layout: NativeAdLayout) -> NativeAd {
    let place = Place::new(Format::Native, unit.into(), None);
    let look = place.scope.with(|| {
        let look = RwSignal::new(Vec::new());
        let (read, shown) = (look.clone(), Rc::downgrade(&place));
        RenderEffect::new(move || {
            let look = read.get();
            if let Some(place) = shown.upgrade()
                && !look.is_empty()
            {
                place.set_look(look);
            }
        });
        look
    });
    #[cfg(not(any(target_os = "android", test)))]
    let _ = layout;
    NativeAd {
        label: String::from("Ad"),
        look,
        #[cfg(any(target_os = "android", test))]
        view: (place.number != 0).then(|| {
            let name = format!("{} {}", place.number, layout as u8);
            place.scope.with(|| crate::banner::host(&name))
        }),
        place,
    }
}

impl NativeAd {
    /// Changes the word that says that this is an ad, which is "Ad" otherwise.
    ///
    /// Use it to translate that word. Google asks for "Ad", "Advertisement" or
    /// "Sponsored" in the language of the app, and an empty `text` counts as "Ad".
    pub fn label(mut self, text: impl Into<String>) -> NativeAd {
        let text = text.into();
        self.label = match text.trim() {
            "" => String::from("Ad"),
            text => String::from(text),
        };
        self
    }
}

/// Shows a native ad. It is as wide as the layout lets it be. It has no height
/// until its first ad has loaded, and keeps that height until the next one.
///
/// The colors, the corners and the spaces are those that the stylesheet gives the
/// tokens of the theme at this place, and the texts follow the font size there.
/// When one of them changes, the ad stays and looks new. The font is the one of
/// the system.
///
/// The word "Ad" and Google's mark in the corner always show. While something
/// covers the ad, such as a dialog, a menu or a toast, it hides and its room
/// stays.
///
/// On a system without ads, and for an invalid ad unit, it is not in the layout.
pub fn native_ad_view(ad: &NativeAd) -> AnyElement {
    #[cfg(all(target_os = "android", not(test)))]
    if let Some(view) = &ad.view {
        return themed(ad, smudge_android::bridge::hosted_view(view), true);
    }
    #[cfg(test)]
    if ad.view.is_some() {
        return themed(ad, panel(), true);
    }
    themed(ad, panel(), false)
}

fn themed<W: Widget + 'static>(ad: &NativeAd, view: Element<W>, shows: bool) -> AnyElement {
    Element::new(Themed { ad: ad.clone() })
        .width(pct(100.0))
        .shrink(0.0)
        .hidden(!shows)
        .child(view.width(pct(100.0)))
        .into_any()
}

/// Tells an ad how the theme makes it look, and draws nothing itself.
struct Themed {
    ad: NativeAd,
}

impl Widget for Themed {
    fn paint(&self, cx: &PaintCx<'_>, _out: &mut Vec<PaintOp>) {
        let mut look = Vec::with_capacity(self.ad.label.len() + 40);
        for token in [
            ColorToken::SURFACE,
            ColorToken::TEXT,
            ColorToken::TEXT_MUTED,
            ColorToken::ACCENT,
            ColorToken::ACCENT_TEXT,
            ColorToken::BORDER,
        ] {
            let color = cx.theme.color(token);
            look.extend([color.b, color.g, color.r, color.a]);
        }
        for length in [
            cx.theme.radius(RadiusToken::MEDIUM),
            cx.theme.space(SpaceToken::SMALL),
            cx.theme.space(SpaceToken::MEDIUM),
            cx.text().size,
        ] {
            look.extend(length.to_le_bytes());
        }
        look.extend(self.ad.label.as_bytes());
        if self.ad.look.with(|known| *known != look) {
            self.ad.look.set(look);
        }
    }
}

#[cfg(test)]
#[path = "native_tests.rs"]
mod tests;
