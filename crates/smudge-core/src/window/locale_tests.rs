use super::*;

fn chosen(app: &[&str], person: &[&str]) -> Option<String> {
    let owned = |tags: &[&str]| tags.iter().map(|&tag| tag.into()).collect::<Vec<String>>();
    choose(&owned(app), owned(person).iter()).cloned()
}

#[test]
fn the_app_shows_the_first_language_of_the_person_that_it_has() {
    let cases: [(&[&str], &[&str], &str); 47] = [
        (&["en", "ar"], &["ar-EG", "en-US"], "ar"),
        (&["en", "ar"], &["fr-FR", "ar-EG", "en-US"], "ar"),
        (&["en", "ar"], &["fr-FR"], "en"),
        (&["en", "ar"], &[], "en"),
        (&["en-US", "en-GB"], &["en-gb"], "en-GB"),
        (&["pt-BR", "pt"], &["pt-AO"], "pt"),
        (&["fr", "pt-BR", "pt-PT"], &["pt-AO"], "pt-PT"),
        (&["es-ES", "es", "es-419"], &["es-MX"], "es-419"),
        (&["es-419", "es-MX"], &["es-MX"], "es-MX"),
        (&["es-419", "es"], &["es-ES"], "es"),
        (&["en-US", "en-001"], &["en-NZ"], "en-001"),
        (&["en-001", "en"], &["en-US"], "en"),
        (&["en", "he"], &["iw-IL"], "he"),
        (&["en", "iw"], &["he"], "iw"),
        (&["en", "id"], &["in-ID"], "id"),
        (&["en", "nb"], &["no"], "nb"),
        (&["en", "zh-Hans", "zh-Hant"], &["zh-TW"], "zh-Hant"),
        (&["en", "zh-Hans"], &["zh-TW"], "en"),
        (&["en", "zh"], &["zh-Hans-SG"], "zh"),
        (&["en", "sr"], &["sr-Latn-RS"], "en"),
        (&["en", "uz"], &["uz-Latn-UZ"], "uz"),
        (&["en", "pa"], &["pa-PK"], "en"),
        (&["en", "es"], &["es-419-u-hc-h12"], "es"),
        (&["en", "uz"], &["uz-Cyrl"], "en"),
        (&["en", "uz-Cyrl"], &["uz"], "en"),
        (&["en", "az"], &["az-Cyrl-AZ"], "en"),
        (&["en", "sr-Cyrl"], &["sr-RS"], "sr-Cyrl"),
        (&["en", "sr", "sr-Latn"], &["sr-ME"], "sr-Latn"),
        (&["en", "hi"], &["hi-Latn"], "en"),
        (&["en", "ur"], &["ur-Arab-PK"], "ur"),
        (&["en", "de"], &["de-Latn-AT"], "de"),
        (&["de-1901", "de-1996"], &["de-1996"], "de-1996"),
        (&["de", "de_1996"], &["DE-1996"], "de_1996"),
        (&["de-1996", "de"], &["de-DE"], "de"),
        (&["ca", "ca-valencia"], &["ca-valencia"], "ca-valencia"),
        (&["ca", "ca-valencia"], &["ca-ES-valencia"], "ca-valencia"),
        (&["zh", "zh-Hans"], &["zh-Hans"], "zh-Hans"),
        (&["en", "zh-Hans", "zh-Hant"], &["zh-US"], "zh-Hant"),
        (&["en", "zh-Hant"], &["zh-Hant-CN"], "zh-Hant"),
        (&["en", "zh"], &["cmn-Hans-CN"], "zh"),
        (&["en", "bs"], &["bs-Cyrl"], "en"),
        (&["en", "kk"], &["kk-Cyrl-KZ"], "kk"),
        (&["en", "mn"], &["mn-CN"], "en"),
        (&["en", "sr", "sr-Latn"], &["sh"], "sr-Latn"),
        (&["en", "fil"], &["tl-PH"], "fil"),
        (&["en", "fa"], &["prs-AF"], "fa"),
        (&["en", "ar"], &["arb"], "ar"),
    ];
    for (app, person, expected) in cases {
        assert_eq!(
            chosen(app, person).as_deref(),
            Some(expected),
            "{app:?} for {person:?}"
        );
    }
    assert_eq!(chosen(&[], &["ar"]), None);
}

#[test]
fn the_script_and_the_region_decide_where_reading_starts() {
    let right = [
        "ar",
        "AR-eg",
        "he-IL",
        "iw",
        "ji",
        "fa_IR",
        "ur",
        "ckb-IQ",
        "dv",
        "az-Arab",
        "az-IR",
        "pa-PK",
        "ku-IQ",
        "ks",
        "pnb",
        "lah-PK",
        "arb",
        "ar-u-nu-latn",
    ];
    for tag in right {
        assert_eq!(direction(tag), WritingDirection::RightToLeft, "{tag}");
    }
    let left = [
        "",
        "-",
        "en",
        "az",
        "ku",
        "pa-IN",
        "ar-Latn",
        "ks-Deva",
        "sd-IN",
        "in",
        "en-u-nu-arab",
        "مرحبا",
    ];
    for tag in left {
        assert_eq!(direction(tag), WritingDirection::LeftToRight, "{tag}");
    }
}
