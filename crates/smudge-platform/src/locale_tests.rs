use super::*;

/// The languages, joined with spaces, and the formats of an environment.
fn read(variables: &[(&str, &str)]) -> (String, Option<String>) {
    let locale = from_environment(|wanted| {
        let found = variables.iter().find(|(name, _)| *name == wanted);
        found.map(|(_, value)| String::from(*value))
    });
    assert_eq!(locale.hours_24, None);
    (locale.languages.join(" "), locale.formats)
}

/// The variables, and the languages and the formats that come of them.
type Case = (
    &'static [(&'static str, &'static str)],
    &'static str,
    Option<&'static str>,
);

#[test]
fn the_variables_count_in_the_order_of_the_system() {
    let cases: [Case; 16] = [
        (&[], "", None),
        (&[("LANG", "ar_EG.UTF-8")], "ar-EG", Some("ar-EG")),
        (
            &[("LANG", "es_ES.UTF-8"), ("LC_MESSAGES", "sv_SE.UTF-8")],
            "sv-SE",
            Some("es-ES"),
        ),
        (
            &[("LANG", "en_US.UTF-8"), ("LC_TIME", "de_DE.UTF-8")],
            "en-US",
            Some("de-DE"),
        ),
        (
            &[
                ("LC_ALL", "fr_FR"),
                ("LC_MESSAGES", "sv_SE"),
                ("LC_TIME", "de_DE"),
                ("LANG", "en_US"),
            ],
            "fr-FR",
            Some("fr-FR"),
        ),
        (
            &[("LC_ALL", ""), ("LC_TIME", ""), ("LANG", "he_IL")],
            "he-IL",
            Some("he-IL"),
        ),
        (
            &[("LANGUAGE", "sv:de"), ("LANG", "sv_SE.UTF-8")],
            "sv de",
            Some("sv-SE"),
        ),
        (
            &[("LANGUAGE", "ar_EG:en"), ("LC_ALL", "de_DE")],
            "ar-EG en",
            Some("de-DE"),
        ),
        (
            &[("LANGUAGE", "::"), ("LANG", "de_AT")],
            "de-AT",
            Some("de-AT"),
        ),
        (
            &[("LANGUAGE", "sv:C:de"), ("LANG", "en_US")],
            "sv",
            Some("en-US"),
        ),
        (
            &[("LANGUAGE", "sv:POSIX"), ("LANG", "en_US")],
            "sv",
            Some("en-US"),
        ),
        (
            &[("LANGUAGE", "C:de"), ("LANG", "de_DE")],
            "",
            Some("de-DE"),
        ),
        (
            &[("LANGUAGE", "german:POSIX"), ("LANG", "de_DE")],
            "",
            Some("de-DE"),
        ),
        (&[("LANGUAGE", "ar"), ("LANG", "C.UTF-8")], "", None),
        (&[("LANGUAGE", "ar")], "", None),
        (&[("LC_ALL", "POSIX"), ("LANG", "ar_EG")], "", None),
    ];
    for (variables, languages, formats) in cases {
        let expected = (String::from(languages), formats.map(String::from));
        assert_eq!(read(variables), expected, "{variables:?}");
    }
}

#[test]
fn a_name_of_the_system_becomes_a_tag() {
    let cases = [
        ("ar", Some("ar")),
        ("ckb_IQ", Some("ckb-IQ")),
        ("de_DE@euro", Some("de-DE")),
        ("sr_RS@latin", Some("sr-Latn-RS")),
        ("uz_UZ.UTF-8@cyrillic", Some("uz-Cyrl-UZ")),
        ("sd_IN@devanagari", Some("sd-Deva-IN")),
        ("ca_ES@valencia", Some("ca-ES-valencia")),
        ("zh_TW.Big5", Some("zh-TW")),
        ("en_", Some("en")),
        ("C", None),
        ("C.UTF-8", None),
        ("POSIX", None),
        ("german", None),
        ("/usr/share/i18n", None),
        ("é_FR", None),
        ("", None),
    ];
    for (name, expected) in cases {
        assert_eq!(tag(name).as_deref(), expected, "{name:?}");
    }
}
