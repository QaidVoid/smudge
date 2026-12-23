use super::{Listed, choose, list, own, user};

/// What `adb devices -l` writes for a phone, two emulators of one kind and
/// a device that does not trust this computer.
const DEVICES: &str = "* daemon started successfully\nList of devices attached\n\
    PHONE1        device usb:1-2 product:shiba model:Pixel_8 device:shiba transport_id:4\n\
    emulator-5560 device product:sdk model:sdk_gphone64 device:emu transport_id:5\n\
    emulator-5562 offline product:sdk model:sdk_gphone64 device:emu transport_id:6\n\
    LOCKED        unauthorized usb:1-3 transport_id:7\n\n";

/// The serial number of the device that is chosen among `devices`.
fn chosen(devices: Vec<Listed>, wanted: Option<&str>) -> Result<String, String> {
    choose(devices, wanted).map(|device| device.serial)
}

#[test]
fn a_device_is_named_by_its_model_or_its_serial_number() {
    for wanted in ["Pixel 8", "pixel_8", "PHONE1"] {
        assert_eq!(
            chosen(list(DEVICES), Some(wanted)),
            Ok(String::from("PHONE1"))
        );
    }
    assert_eq!(
        chosen(list(DEVICES), Some("emulator-5560")),
        Ok(String::from("emulator-5560"))
    );
}

#[test]
fn the_only_device_needs_no_name_and_several_need_a_choice() {
    let one = "List of devices attached\nPHONE1 device model:Pixel_8\n";
    assert_eq!(chosen(list(one), None), Ok(String::from("PHONE1")));
    let reason = chosen(list(DEVICES), None).expect_err("a device was guessed");
    for part in ["--device", "\n  Pixel 8\n", "sdk gphone64 (emulator-5560)"] {
        assert!(reason.contains(part), "{part} is not in: {reason}");
    }
    let reason = chosen(list(DEVICES), Some("sdk gphone64")).expect_err("one of two was taken");
    assert!(
        reason.contains("emulator-5562") && !reason.contains("Pixel"),
        "{reason}"
    );
}

#[test]
fn says_why_no_device_can_be_used() {
    for (devices, wanted, part) in [
        ("List of devices attached\n", None, "no device is connected"),
        (DEVICES, Some("Pixel 9"), "Pixel 8"),
        (DEVICES, Some("LOCKED"), "allow USB debugging"),
        (DEVICES, Some("emulator-5562"), "offline"),
        (
            "List of devices attached\nPHONE1  no permissions (missing udev rules? user is in \
             the plugdev group); see [http://developer.android.com/tools/device.html]\n",
            None,
            "udev rules",
        ),
    ] {
        let reason = chosen(list(devices), wanted).expect_err(part);
        assert!(reason.contains(part), "{part} is not in: {reason}");
    }
}

#[test]
fn the_log_keeps_only_the_lines_of_the_apps_own_user() {
    let packages =
        "package:com.example.app.beta uid:10300\r\npackage:com.example.app uid:10234\r\n";
    assert_eq!(user(packages, "com.example.app"), Some(10234));
    assert_eq!(user(packages, "com.example"), None);
    let process = "12-22 19:00:00.123 10234  4330 I smudge  : of another app";
    assert_eq!(own(process, 10234), None, "a process was taken for a user");
    let line =
        |user: &str| format!("12-22 19:00:00.123 {user}  4321  4330 I smudge  : 10234 it runs");
    assert_eq!(
        own(&line("10234"), 10234).as_deref(),
        Some("12-22 19:00:00.123  4321  4330 I smudge  : 10234 it runs")
    );
    for other in [" 1000", "102345", " root", ""] {
        assert_eq!(own(&line(other), 10234), None, "{other}");
    }
    assert_eq!(own("--------- beginning of main", 10234), None);
}
