use smudge_core::geometry::{Point, Size};
use smudge_core::window::OutputId;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};

use super::{Monitor, Monitors};

fn monitor(name: &str, corner: (i32, i32), size: (u32, u32), scale: f64) -> Monitor {
    Monitor {
        name: Some(name.to_owned()),
        corner: corner.into(),
        size: size.into(),
        scale,
        refresh_rate: Some(59_940),
    }
}

/// Lists the monitors, which the numbers of their place stand for.
fn listed(monitors: &[Monitor]) -> Monitors<usize> {
    let mut list = Monitors::default();
    list.follow(monitors.iter().cloned().enumerate());
    list
}

fn at(x: f32, y: f32) -> Option<Point> {
    Some(Point { x, y })
}

const SMALL: LogicalSize<f64> = LogicalSize::new(400.0, 300.0);

#[test]
fn a_monitor_is_described_in_its_own_logical_pixels() {
    let list = listed(&[monitor("DP-1", (1920, 100), (3840, 2160), 2.0)]);
    let output = &list.outputs()[0];
    assert_eq!(output.name.as_deref(), Some("DP-1"));
    assert_eq!(Some(output.position), at(960.0, 50.0));
    assert_eq!(output.size, Size::new(1920.0, 1080.0));
    assert_eq!(output.scale, 2.0);
    assert_eq!(output.refresh_rate, Some(59.94));
}

#[test]
fn a_monitor_keeps_its_id_until_it_goes() {
    let left = monitor("HDMI-1", (0, 0), (1920, 1080), 1.0);
    let mut right = monitor("DP-1", (1920, 0), (1920, 1080), 1.0);
    let mut list = Monitors::default();
    let mut ids = |now: &[(u32, &Monitor)]| {
        let now = now.iter().map(|(handle, one)| (*handle, (*one).clone()));
        list.follow(now);
        let ids: Vec<OutputId> = list.outputs().iter().map(|output| output.id).collect();
        ids
    };
    let both = ids(&[(7, &left), (8, &right)]);
    right.corner.x = 0;
    right.scale = 2.0;
    assert_eq!(ids(&[(8, &right)]), [both[1]], "it moved and stayed");
    let again = ids(&[(7, &left), (8, &right)]);
    assert_eq!(again[1], both[1]);
    assert_ne!(again[0], both[0], "one that comes back is another one");
}

#[test]
fn a_monitor_counts_from_its_description_on() {
    let left = monitor("DP-1", (0, 0), (1920, 1080), 1.0);
    let mut new = monitor("DP-2", (0, 0), (0, 0), 1.0);
    new.name = None;
    let mut list = listed(&[left.clone(), new]);
    let before = list.outputs();
    assert_eq!(before.len(), 1);
    assert_eq!(list.id(&1), None);
    let new = monitor("DP-2", (1920, 0), (1920, 1080), 1.0);
    list.follow([left, new].into_iter().enumerate());
    let after = list.outputs();
    assert_eq!(after[0], before[0]);
    assert_eq!(after[1].name.as_deref(), Some("DP-2"));
}

#[test]
fn a_monitor_on_a_reused_controller_is_another_one() {
    let mut list = Monitors::default();
    list.follow([(7, monitor("HDMI-1", (0, 0), (1920, 1080), 1.0))].into_iter());
    let before = list.id(&7).unwrap();
    list.follow([(7, monitor("DP-1", (0, 0), (1920, 1080), 1.0))].into_iter());
    assert_ne!(list.id(&7), Some(before));
    assert!(list.find(before).is_none());
}

#[test]
fn a_window_opens_in_the_middle_of_a_monitor_of_another_scale() {
    let list = listed(&[
        monitor("built-in", (0, 0), (2880, 1800), 2.0),
        monitor("outside", (1440, 0), (1920, 1080), 1.0),
        monitor("above", (-3000, -2250), (3000, 2250), 1.5),
    ]);
    let ids: Vec<_> = list.outputs().iter().map(|output| output.id).collect();
    let place = |at: usize, size| list.place(None, Some(ids[at]), size).unwrap();

    let outside = place(1, SMALL);
    assert_eq!(outside.logical, LogicalPosition::new(2200.0, 390.0));
    assert_eq!(outside.physical(), PhysicalPosition::new(2200, 390));
    let built_in = place(0, SMALL);
    assert_eq!(built_in.logical, LogicalPosition::new(520.0, 300.0));
    assert_eq!(built_in.physical(), PhysicalPosition::new(1040, 600));
    let above = place(2, SMALL);
    assert_eq!(above.physical(), PhysicalPosition::new(-1800, -1350));
    let large = place(1, LogicalSize::new(5000.0, 500.0));
    assert_eq!(large.physical(), PhysicalPosition::new(1440, 290));
}

#[test]
fn a_position_counts_only_on_the_monitor_it_comes_with() {
    let list = listed(&[
        monitor("left", (0, 0), (1920, 1080), 1.0),
        monitor("right", (1920, 0), (1920, 1080), 1.0),
    ]);
    let right = list.outputs()[1].id;
    let place = |position| list.place(position, Some(right), SMALL).unwrap().physical();
    assert_eq!(place(at(2000.0, 40.0)), PhysicalPosition::new(2000, 40));
    let middle = PhysicalPosition::new(2680, 390);
    assert_eq!(place(at(100.0, 40.0)), middle, "it is on the left one");
    assert_eq!(place(at(9000.0, 40.0)), middle, "it is on none");
    assert_eq!(place(None), middle);
}

#[test]
fn a_window_that_asks_for_a_monitor_that_is_gone_keeps_its_position() {
    let list = listed(&[monitor("left", (0, 0), (1920, 1080), 1.0)]);
    let gone = Some(OutputId::unique());
    assert_eq!(list.place(None, gone, SMALL), None);
    let kept = list.place(at(10.0, 20.0), gone, SMALL).unwrap();
    assert_eq!(kept.physical(), PhysicalPosition::new(10, 20));
}

#[test]
fn a_position_alone_needs_the_one_monitor_that_has_it() {
    let left = monitor("left", (-1600, 0), (1600, 900), 2.0);
    let main = monitor("main", (0, 0), (1920, 1080), 1.0);
    let place = |position, monitors: &[Monitor]| {
        let place = listed(monitors).place(position, None, SMALL);
        place.map(|place| place.physical())
    };
    let both = [left, main.clone()];
    let saved = at(-700.0, 120.0);
    assert_eq!(place(saved, &both), Some(PhysicalPosition::new(-1400, 240)));
    assert_eq!(place(saved, std::slice::from_ref(&main)), None);
    assert_eq!(place(at(-300.0, 600.0), &both), None);
    assert_eq!(place(at(1920.0, 100.0), &both), None);
    assert_eq!(place(at(f32::NAN, 120.0), &both), None);
    let right = monitor("right", (1920, 0), (1920, 1080), 2.0);
    let either = at(1200.0, 120.0);
    assert_eq!(place(either, &[main, right]), None, "two monitors have it");
}

#[test]
fn a_window_is_on_the_monitor_that_shows_most_of_it() {
    let list = listed(&[
        monitor("DP-1", (0, 0), (1280, 720), 1.0),
        monitor("DP-2", (1280, -200), (1920, 1080), 2.0),
    ]);
    let (left, right) = (list.id(&0), list.id(&1));
    let on = |x, y| list.under(PhysicalPosition::new(x, y), PhysicalSize::new(200, 100));
    assert_eq!(on(1820, 310), right);
    assert_eq!(on(1179, 0), left);
    assert_eq!(on(1181, 0), right);
    assert_eq!(on(1181, -199), right, "most of what shows is there");
    assert_eq!(on(-100, 700), left, "only a corner shows");
    assert_eq!(on(0, 720), None, "it is below the monitor");
    assert_eq!(on(i32::MAX, i32::MIN), None);
}
