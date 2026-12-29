//! The languages of the person, and the one of them that the app shows.

use super::*;

/// The languages and the formats that the person chose in the system.
///
/// [`locale()`] returns it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Locale {
    /// The languages that the person reads, the preferred one first, as BCP 47
    /// tags such as `en-US`. It is empty when the system names none.
    pub languages: Vec<String>,
    /// The language and the region whose formats dates and numbers take, as a
    /// BCP 47 tag. It is the first language where the system has no setting of
    /// its own for formats, and `None` when the system names none.
    pub formats: Option<String>,
    /// Whether the clock counts 24 hours, or `None` where the system leaves it
    /// to the formats of the region.
    pub hours_24: Option<bool>,
}

/// Reads the languages and the formats that the person chose in the system.
///
/// A binding that reads it runs again when the person changes them. The
/// language that the app shows is [`language`], since the app may have no texts
/// in the first one here. Outside a live application, and where the system
/// tells nothing, it returns [`Locale::default`].
///
/// # Examples
///
/// ```
/// use smudge_core::window;
///
/// let clock = |hour: u32| match window::locale().hours_24 {
///     Some(false) => format!("{} o'clock", (hour + 11) % 12 + 1),
///     _ => format!("{hour}:00"),
/// };
/// assert_eq!(clock(15), "15:00");
/// ```
pub fn locale() -> Locale {
    running_book()
        .and_then(|book| book.borrow().shared.borrow().locale.clone())
        .map_or_else(Locale::default, |locale| locale.get())
}

/// Reads the language that the app shows, as the app wrote it in
/// [`App::set_languages`](crate::app::App::set_languages).
///
/// It is the first of the person's languages that the app has texts in, and
/// the first language of the app when it has none of them. A binding that reads
/// it runs again when it changes. An app that listed no languages, and code
/// outside a live application, gets `None`.
///
/// # Examples
///
/// ```
/// use smudge_core::window;
///
/// let greeting = || match window::language().as_deref() {
///     Some("ar") => "مرحبا",
///     _ => "Hello",
/// };
/// assert_eq!(greeting(), "Hello");
/// ```
pub fn language() -> Option<String> {
    running_book()
        .and_then(|book| book.borrow().shared.borrow().language.clone())
        .and_then(|language| language.get())
}

/// Returns the language of `app` that suits a person who reads `person`.
///
/// Both name the preferred language first.
pub(crate) fn choose<'a, 'b>(
    app: &'a [String],
    mut person: impl Iterator<Item = &'b String>,
) -> Option<&'a String> {
    person
        .find_map(|person| {
            let wanted = Tag::parse(person);
            app.iter()
                .map(|offered| (offered, Tag::parse(offered)))
                .filter(|(_, offered)| offered.reads_like(&wanted))
                .min_by_key(|(tag, offered)| {
                    let region = match offered.region {
                        region if region.eq_ignore_ascii_case(wanted.region) => 0,
                        _ if offered.covers(&wanted) => 1,
                        "" => 2,
                        _ => 3,
                    };
                    let variant = offered.variant.eq_ignore_ascii_case(wanted.variant);
                    (!same(tag, person), region, !variant)
                })
                .map(|(offered, _)| offered)
        })
        .or(app.first())
}

/// Returns whether two tags are the same but for their case and the character
/// between their parts.
fn same(tag: &str, other: &str) -> bool {
    let parts = |tag: &str| tag.replace('_', "-").to_ascii_lowercase();
    parts(tag) == parts(other)
}

/// Returns the direction that the language of `tag` is written in.
pub(crate) fn direction(tag: &str) -> WritingDirection {
    if Tag::parse(tag).right_to_left() {
        WritingDirection::RightToLeft
    } else {
        WritingDirection::LeftToRight
    }
}

/// The scripts that are written from right to left.
const SCRIPTS: &str = "Adlm Arab Aran Hebr Mand Mend Nkoo Rohg Samr Syrc Thaa Yezi";

/// The languages that are usually written from right to left.
const LANGUAGES: &str = "acm aeb apc ar arc ars ary arz azb bal bqi brh ckb dv fa glk he hno khw \
                         ks lad lah lki lrc luz mzn nqo pbt pnb pes ps rhg sam sd sdh skr syr ug ur \
                         uzs yi";

/// The languages that are written the other way in some regions.
const REGIONS: &str = "az-IQ az-IR ha-CM ha-SD kk-AF kk-CN kk-IR kk-MN ku-IQ ku-IR ku-LB ky-CN \
                       ms-CC pa-PK sd-IN tg-PK ug-KZ ug-MN uz-AF";

/// The old codes of languages, with the current one and the script that some of
/// them stand for.
const OLD: [(&str, &str, &str); 9] = [
    ("arb", "ar", ""),
    ("cmn", "zh", ""),
    ("in", "id", ""),
    ("iw", "he", ""),
    ("ji", "yi", ""),
    ("no", "nb", ""),
    ("prs", "fa", ""),
    ("sh", "sr", "Latn"),
    ("tl", "fil", ""),
];

/// The usual script of the languages that people write in more than one, as
/// tags. One with a region goes before the one without. The direction tells the
/// scripts that run from right to left.
const USUAL: &str = "az-Cyrl-RU az-Latn be-Cyrl bs-Latn crh-Cyrl hi-Deva iu-Cans kk-Cyrl \
                     kok-Deva ku-Cyrl-AM ku-Cyrl-AZ ku-Cyrl-GE ku-Cyrl-TM ku-Latn ky-Latn-TR \
                     ky-Cyrl mn-Mong-CN mn-Cyrl mni-Beng ro-Latn sat-Olck sd-Deva shi-Tfng \
                     sr-Latn-ME sr-Latn-RO sr-Latn-TR sr-Cyrl tg-Cyrl tk-Latn tt-Cyrl ug-Cyrl \
                     uz-Cyrl-CN uz-Latn vai-Vaii yue-Hans-CN yue-Hant zgh-Tfng zh-Hant-AU \
                     zh-Hant-BN zh-Hant-GB zh-Hant-GF zh-Hant-HK zh-Hant-ID zh-Hant-MO \
                     zh-Hant-PA zh-Hant-PF zh-Hant-PH zh-Hant-SR zh-Hant-TH zh-Hant-TW \
                     zh-Hant-US zh-Hant-VN zh-Hans";

/// Returns whether `list` has a word that is `parts` joined with hyphens.
fn lists(list: &str, parts: &[&str]) -> bool {
    list.split(' ').any(|word| {
        let mut word = word.split('-');
        parts
            .iter()
            .all(|part| word.next().is_some_and(|w| w.eq_ignore_ascii_case(part)))
            && word.next().is_none()
    })
}

/// The parts of a language tag that decide how it reads.
struct Tag<'a> {
    language: &'a str,
    /// Empty when the tag names none.
    script: &'a str,
    /// Empty when the tag names none.
    region: &'a str,
    /// The first variant, such as `valencia` or `1996`. Empty when the tag
    /// names none.
    variant: &'a str,
}

impl<'a> Tag<'a> {
    /// Splits `tag`, and gives a language with an old code its current one.
    fn parse(tag: &'a str) -> Tag<'a> {
        let mut parts = tag.split(['-', '_']);
        let language = parts.next().unwrap_or_default();
        let (language, usual) = OLD
            .into_iter()
            .find(|(old, ..)| old.eq_ignore_ascii_case(language))
            .map_or((language, ""), |(_, current, script)| (current, script));
        let (mut script, mut region, mut variant) = ("", "", "");
        for part in parts.take_while(|part| part.len() > 1) {
            let letters = part.bytes().all(|byte| byte.is_ascii_alphabetic());
            match part.len() {
                4 if letters && script.is_empty() => script = part,
                2 if letters && region.is_empty() => region = part,
                3 if !letters && region.is_empty() => region = part,
                4.. if part.len() > 4 || !letters => {
                    variant = if variant.is_empty() { part } else { variant };
                }
                _ => {}
            }
        }
        Tag {
            language,
            script: if script.is_empty() { usual } else { script },
            region,
            variant,
        }
    }

    fn right_to_left(&self) -> bool {
        if !self.script.is_empty() {
            return lists(SCRIPTS, &[self.script]);
        }
        lists(LANGUAGES, &[self.language]) != lists(REGIONS, &[self.language, self.region])
    }

    /// Returns the script, which is the usual one of the language when the tag
    /// names none. It is empty where the direction tells enough.
    fn known_script(&self) -> &'a str {
        if !self.script.is_empty() || self.right_to_left() {
            return self.script;
        }
        let mut usual = USUAL.split(' ').map(Tag::parse);
        let found = usual.find(|usual| {
            usual.language.eq_ignore_ascii_case(self.language)
                && (usual.region.is_empty() || usual.region.eq_ignore_ascii_case(self.region))
        });
        found.map_or("", |usual| usual.script)
    }

    /// Returns whether the region of this one stands for a larger area with that
    /// of `other` in it, where people write the language in the same way.
    fn covers(&self, other: &Tag<'_>) -> bool {
        let lists = |regions| lists(regions, &[other.region]);
        match (
            &*self.language.to_ascii_lowercase(),
            &*self.region.to_ascii_uppercase(),
        ) {
            ("en", "001") => !other.region.is_empty() && !lists("AS BI CA GU MH MP PH PR UM US VI"),
            ("es", "419") => {
                lists("AR BO BR BZ CL CO CR CU DO EC GT HN MX NI PA PE PR PY SV US UY VE")
            }
            ("pt", "PT") => lists("AO CH CV FR GQ GW LU MO MZ ST TL"),
            _ => false,
        }
    }

    /// Returns whether a person who reads one of the two reads the other.
    fn reads_like(&self, other: &Tag<'_>) -> bool {
        let (script, wanted) = (self.known_script(), other.known_script());
        !self.language.is_empty()
            && self.language.eq_ignore_ascii_case(other.language)
            && self.right_to_left() == other.right_to_left()
            && (script.is_empty() || wanted.is_empty() || script.eq_ignore_ascii_case(wanted))
    }
}

#[cfg(test)]
#[path = "locale_tests.rs"]
mod tests;
