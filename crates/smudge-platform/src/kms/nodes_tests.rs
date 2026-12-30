//! Tests for the devices of a seat, on a copy of what the kernel lists.

use super::*;

struct Copy(PathBuf);

impl Copy {
    fn new(name: &str) -> Copy {
        let folder = std::env::temp_dir().join(format!("smudge-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        Copy(folder)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().expect("it has a folder")).expect("it can be created");
        fs::write(path, text).expect("it can be written");
    }

    fn machine(&self, seat: &str) -> Machine {
        Machine {
            classes: self.0.join("class"),
            known: self.0.join("known"),
            devices: "/dev".into(),
            seat: seat.into(),
        }
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn paths(nodes: Vec<Node>) -> Vec<String> {
    let nodes = nodes.into_iter();
    nodes.map(|node| node.path.display().to_string()).collect()
}

#[test]
fn a_card_with_a_monitor_comes_before_the_first_one() {
    let copy = Copy::new("cards");
    copy.write("class/drm/card0/dev", "226:0\n");
    copy.write("class/drm/card0/device/boot_vga", "1\n");
    copy.write("class/drm/card0-DP-1/status", "disconnected\n");
    copy.write("class/drm/card1/dev", "226:1\n");
    copy.write("class/drm/card1-HDMI-A-1/status", "connected\n");
    copy.write("class/drm/card2/dev", "226:2\n");
    copy.write("class/drm/card2-DP-3/status", "connected\n");
    copy.write("class/drm/renderD128/dev", "226:128\n");
    let machine = copy.machine("seat0");
    let cards = |connector| paths(machine.cards(connector));
    let (first, second, third) = ("/dev/dri/card0", "/dev/dri/card1", "/dev/dri/card2");
    assert_eq!(cards(None), [second, third, first]);
    assert_eq!(cards(Some("DP-3")), [third, second, first]);
}

#[test]
fn a_seat_has_only_its_own_devices() {
    let copy = Copy::new("seats");
    for (number, name) in [(64, "event0"), (74, "event10"), (66, "event2")] {
        copy.write(
            &format!("class/input/{name}/dev"),
            &format!("13:{number}\n"),
        );
    }
    copy.write("known/c13:66", "I:1\nE:ID_INPUT=1\nE:ID_SEAT=seat-wall\n");
    let events = |seat| paths(copy.machine(seat).inputs());
    assert_eq!(events("seat0"), ["/dev/input/event0", "/dev/input/event10"]);
    assert_eq!(events("seat-wall"), ["/dev/input/event2"]);
}
