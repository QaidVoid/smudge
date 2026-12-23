use super::{Format, LASTS, ReleaseKey, closed, days, read, seconds};

/// The 23rd of December 2026.
const NOW: i64 = 1_797_984_000;

/// What `keytool` writes for a key.
const KEY: &str = "Alias name: my key
Creation date: Dec 23, 2026
Entry type: PrivateKeyEntry
Certificate chain length: 2
Certificate[1]:
Owner: CN=Me, O=Mine
Issuer: CN=Android Debug
Serial number: 71daaa1e866079ac
Valid from: Tue Dec 22 15:26:01 UTC 2026 until: Sun May 10 15:26:01 UTC 2054
Certificate fingerprints:
\t SHA1: 03:83
\t SHA256: 8F:89:FB
Signature algorithm name: SHA384withRSA
Subject Public Key Algorithm: 4096-bit RSA key
Certificate[2]:
Owner: CN=Android Debug
Valid from: Wed Dec 23 15:26:01 UTC 2020 until: Sun May 10 15:26:01 UTC 2021
\t SHA256: AA:BB
Subject Public Key Algorithm: 1024-bit RSA key (weak)
";
const OTHERS: &str = "Alias name: ca\nEntry type: trustedCertEntry\n\nOwner: CN=Android Debug\n";

fn refused(list: &str, format: Format) -> String {
    read(list, format, NOW).expect_err(list)
}

#[test]
fn takes_the_one_key_of_a_file_by_its_own_certificate() {
    let list = format!("Keystore type: PKCS12\n\n{OTHERS}{KEY}");
    let key = (String::from("my key"), String::from("8f89fb"));
    for list in [list.clone(), list.replace('\n', "\r\n")] {
        assert_eq!(read(&list, Format::Bundle, NOW).as_ref(), Ok(&key));
    }
    let named = KEY.replace("CN=Me", "CN=Android Debugging Tools");
    assert_eq!(read(&named, Format::Bundle, NOW).as_ref(), Ok(&key));
}

#[test]
fn refuses_a_file_without_a_key_with_two_or_with_a_debug_key() {
    let secret = "Alias name: b\nEntry type: SecretKeyEntry\n";
    for (list, reason) in [
        (String::new(), "no key that signs"),
        (String::from(OTHERS), "no key that signs"),
        (String::from(secret), "no key that signs"),
        (KEY.repeat(2), "holds 2 keys"),
        (format!("{KEY}{secret}"), "holds 2 keys"),
        (KEY.replace("CN=Me", "CN=Android Debug"), "debug key"),
        (
            KEY.replace("CN=Me, O=Mine", "O=Mine, CN=Android Debug"),
            "debug key",
        ),
        (KEY.replace("CN=Me", "CN=Smudge debug"), "debug key"),
        (KEY.replace("SHA256: 8F", "SHA512: 8F"), "the fingerprint"),
        (KEY.replace("UTC 2054", "NPT 2054"), "not readable"),
    ] {
        for format in [Format::Bundle, Format::Apk] {
            let error = refused(&list, format);
            assert!(error.contains(reason), "{error}");
        }
    }
}

#[test]
fn a_key_that_has_ended_signs_nothing() {
    let end = NOW - 1;
    let over = KEY.replace(
        "Sun May 10 15:26:01 UTC 2054",
        "Tue Dec 22 23:59:59 UTC 2026",
    );
    assert_eq!(seconds("Tue Dec 22 23:59:59 UTC 2026"), Some(end));
    for format in [Format::Bundle, Format::Apk] {
        let error = refused(&over, format);
        assert!(error.contains("which is over"), "{error}");
        assert!(read(&over, Format::Apk, end - 1).is_ok());
    }
}

#[test]
fn a_key_that_has_not_begun_signs_nothing() {
    let start = seconds("Tue Dec 22 15:26:01 UTC 2026").expect("a date");
    for format in [Format::Bundle, Format::Apk] {
        assert!(read(KEY, format, start).is_ok());
        let error = read(KEY, format, start - 1).expect_err("too early");
        assert!(
            error.contains("Tue Dec 22 15:26:01 UTC 2026, which is still to come"),
            "{error}"
        );
    }
}

#[test]
fn a_bundle_needs_a_key_that_google_play_takes() {
    let small = "2047-bit RSA key";
    let curve = "256-bit EC (secp256r1) key";
    let short = "Sat Oct 22 23:59:59 UTC 2033";
    for (list, reason) in [
        (KEY.replace("4096-bit RSA key", small), small),
        (KEY.replace("4096-bit RSA key", curve), curve),
        (KEY.replace("Sun May 10 15:26:01 UTC 2054", short), short),
    ] {
        let error = refused(&list, Format::Bundle);
        assert!(error.contains(reason), "{error}");
        assert!(read(&list, Format::Apk, NOW).is_ok(), "{reason}");
    }
    let enough = KEY.replace("4096-bit", "2048-bit").replace(
        "Sun May 10 15:26:01 UTC 2054",
        "Sun Oct 23 00:00:00 UTC 2033",
    );
    assert!(read(&enough, Format::Bundle, NOW).is_ok());
}

#[test]
fn reads_the_dates_of_java() {
    assert_eq!(days(1970, 1, 1), 0);
    assert_eq!(days(2000, 3, 1) - days(2000, 2, 28), 2);
    assert_eq!(days(2100, 3, 1) - days(2100, 2, 28), 1);
    assert_eq!(seconds("Sun May 10 15:26:01 UTC 2054"), Some(2_662_039_561));
    assert_eq!(seconds("Sun Oct 23 00:00:00 UTC 2033"), Some(LASTS));
    for date in [
        "",
        "Sun May 10 15:26:01 NPT 2054",
        "Sun Mai 10 15:26:01 UTC 2054",
    ] {
        assert_eq!(seconds(date), None, "{date}");
    }
}

#[test]
fn says_why_a_file_did_not_open_without_the_places_in_java() {
    let trace = "\njava.io.IOException: x\n\tat java.base/sun.security.X(X.java:1)\n";
    let wrong = "Enter keystore password:  keytool error: java.io.IOException: Keystore was \
                 tampered with, or password was incorrect";
    assert_eq!(closed(&format!("{wrong}{trace}")), "the password is wrong");
    let other = "keytool error: java.security.KeyStoreException: Unrecognized keystore format";
    assert_eq!(
        closed(&format!("keytool failed:\n{other}{trace}")),
        "java.security.KeyStoreException: Unrecognized keystore format"
    );
}

#[test]
fn a_release_has_the_signature_of_its_key_and_no_other() {
    let key = ReleaseKey {
        path: "release.p12".into(),
        alias: String::from("release"),
        password: String::new(),
        certificate: String::from("8f89fb"),
    };
    let bundle = |print: &str| {
        format!("Signer #1:\n\nCertificate #1:\nOwner: CN=SHA256: 8F:89:FB\n\t SHA256: {print}\n")
    };
    let apk = |print: &str| {
        format!(
            "Signer #1 certificate DN: CN=Me\nSigner #1 certificate SHA-256 digest: {print}\n\
             Signer #1 certificate SHA-1 digest: 0383\n"
        )
    };
    for (found, is_own) in [
        (bundle("8F:89:FB"), true),
        (
            bundle("8F:89:FB") + "Certificate #2:\n\t SHA256: AA:BB\n",
            true,
        ),
        (
            bundle("AA:BB") + "Certificate #2:\n\t SHA256: 8F:89:FB\n",
            false,
        ),
        (bundle("AA:BB"), false),
        (bundle("8F:89:FB") + &bundle("AA:BB"), false),
        (apk("8f89fb"), true),
        (apk("aabb"), false),
        (apk("8f89fb") + &apk("aabb"), false),
        (String::from("Not a signed jar file"), false),
        (String::new(), false),
    ] {
        assert_eq!(key.made(&found).is_ok(), is_own, "{found}");
    }
}
