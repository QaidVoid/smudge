//! Mirrors docs/guide/data-views.md: its Rust samples, held as functions.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs,
//! and names the page leaves undefined are stubbed next to their
//! block. The page is the source of truth: change it here and there
//! together. The allows hold what page text may carry without a
//! compiler's blessing, so page edits trip this check only for real
//! API drift.
#![allow(dead_code)]
#![allow(unused_variables)]
#![allow(unused_mut)]
#![allow(unused_imports)]

use smudge::prelude::*;


#[test]
fn form() {
    use smudge::core::style::Track;
    use smudge::prelude::*;
    
    let name = RwSignal::new(String::new());
    let email = RwSignal::new(String::new());
    let name_field = name.clone();
    let email_field = email.clone();
    
    let form = grid([Track::Px(110.0), Track::Fr(1.0)])
        .gap(Size::new(12.0, 8.0))
        .child(label("Name"))
        .child(text_input(name_field))
        .child(label("Email"))
        .child(text_input(email_field));
}

#[test]
fn content() {
    use smudge::core::style::{Track, TrackSize};
    
    let content = grid([
        Track::MinMax(TrackSize::Px(160.0), TrackSize::Fr(1.0)),
        Track::Fr(3.0),
    ]);
}

#[test]
fn spanned() {
    use smudge::core::style::Track;
    use smudge::prelude::*;
    
    let name = RwSignal::new(String::new());
    
    let form = grid([Track::Px(110.0), Track::Fr(1.0)])
        .child(label("Account").column_span(2))
        .child(label("Name"))
        .child(text_input(name));
}

#[test]
fn section() {
    use smudge::prelude::*;
    
    let advanced = RwSignal::new(false);
    let section = collapsible(
        advanced,
        label("Advanced"),
        || column()
            .child(label("Expert settings live here"))
            .child(label("Each section folds on its own")),
    );
}

/// The tree of `tree()`, which `tree_state()` stubs its view with.
fn file_tree() -> smudge::widgets::TreeView<u64> {
    use std::rc::Rc;
    use smudge::prelude::*;

    #[derive(Clone)]
    struct Node {
        id: u64,
        name: String,
        children: Vec<Node>,
    }

    let tree: RwSignal<Rc<[Node]>> = RwSignal::new(Rc::from(vec![Node {
        id: 1,
        name: String::from("src"),
        children: vec![Node {
            id: 2,
            name: String::from("main.rs"),
            children: Vec::new(),
        }],
    }]));

    let roots = tree.clone();
    tree_view(
        move || roots.get().clone(),
        |node| Rc::from(node.children.as_slice()),
        |node| node.id,
        24.0,
        |node, depth| label(format!("{}{}", "  ".repeat(depth), node.name)),
    )
    .height(px(320.0))
}

#[test]
fn tree() {
    use std::rc::Rc;
    use smudge::prelude::*;

    #[derive(Clone)]
    struct Node {
        id: u64,
        name: String,
        children: Vec<Node>,
    }

    let tree: RwSignal<Rc<[Node]>> = RwSignal::new(Rc::from(vec![Node {
        id: 1,
        name: String::from("src"),
        children: vec![Node {
            id: 2,
            name: String::from("main.rs"),
            children: Vec::new(),
        }],
    }]));

    let roots = tree.clone();
    let view = tree_view(
        move || roots.get().clone(),
        |node| Rc::from(node.children.as_slice()),
        |node| node.id,
        24.0,
        |node, depth| label(format!("{}{}", "  ".repeat(depth), node.name)),
    )
    .height(px(320.0));
}

#[test]
fn tree_state() {
    let view = file_tree();
    
    let opened = view.expanded();
    let picked = view.selected();
}

/// The table of `files_table()`, which `table_state()` stubs its view with.
fn file_table() -> smudge::widgets::TableView<String> {
    use std::rc::Rc;
    use smudge::prelude::*;

    #[derive(Clone)]
    struct File {
        name: String,
        size: u64,
    }

    let files: RwSignal<Rc<[File]>> = RwSignal::new(Rc::from(vec![
        File { name: String::from("main.rs"), size: 4096 },
        File { name: String::from("guide.md"), size: 512 },
    ]));

    let listed = files.clone();
    table(
        [
            Column::new("Name", 220.0, 80.0, Align::Start, true),
            Column::new("Size", 90.0, 60.0, Align::End, false),
        ],
        move || listed.get().clone(),
        |file| file.name.clone(),
        |file, column_index| {
            if column_index == 0 {
                label(file.name.clone()).max_lines(Some(1))
            } else {
                label(format!("{} kB", file.size / 1024))
            }
        },
    )
    .height(px(400.0))
}

#[test]
fn files_table() {
    use std::rc::Rc;
    use smudge::prelude::*;

    #[derive(Clone)]
    struct File {
        name: String,
        size: u64,
    }

    let files: RwSignal<Rc<[File]>> = RwSignal::new(Rc::from(vec![
        File { name: String::from("main.rs"), size: 4096 },
        File { name: String::from("guide.md"), size: 512 },
    ]));

    let listed = files.clone();
    let view = table(
        [
            Column::new("Name", 220.0, 80.0, Align::Start, true),
            Column::new("Size", 90.0, 60.0, Align::End, false),
        ],
        move || listed.get().clone(),
        |file| file.name.clone(),
        |file, column_index| {
            if column_index == 0 {
                label(file.name.clone()).max_lines(Some(1))
            } else {
                label(format!("{} kB", file.size / 1024))
            }
        },
    )
    .height(px(400.0));
}

#[test]
fn table_of_a_dialog() {
    use std::rc::Rc;
    use smudge::prelude::*;

    #[derive(Clone)]
    struct File {
        name: String,
        size: u64,
    }

    let files: RwSignal<Rc<[File]>> = RwSignal::new(Rc::from(vec![
        File { name: String::from("main.rs"), size: 4096 },
        File { name: String::from("guide.md"), size: 512 },
    ]));

    let listed = files.clone();
    let view = table(
        [
            Column::new("Name", 220.0, 80.0, Align::Start, false).fill(),
            Column::new("Size", 90.0, 60.0, Align::End, false),
        ],
        move || listed.get().clone(),
        |file| file.name.clone(),
        |file, column_index| {
            if column_index == 0 {
                label(file.name.clone()).max_lines(Some(1))
            } else {
                label(format!("{} kB", file.size / 1024))
            }
        },
    )
    .header(false)
    .on_activate(|name| println!("opens {name}"))
    .height(px(400.0));
}

#[test]
fn table_state() {
    let view = file_table();
    
    let by = view.sort();
    let picked = view.selection();
    let widths = view.widths();
}

#[test]
fn table_focus() {
    let view = file_table();
    
    let focused = view.focused();
    focused.set(Some(String::from("guide.md")));
}

#[test]
fn table_that_is_only_read() {
    use std::rc::Rc;
    use smudge::prelude::*;

    #[derive(Clone)]
    struct Night {
        day: String,
        note: String,
        hours: u32,
    }

    let nights: RwSignal<Rc<[Night]>> = RwSignal::new(Rc::from(vec![Night {
        day: String::from("Monday"),
        note: String::from("Two breaks"),
        hours: 7,
    }]));

    let view = table(
        [
            Column::new("Day", 140.0, 80.0, Align::Start, false),
            Column::new("Slept", 90.0, 60.0, Align::End, false),
        ],
        move || nights.get().clone(),
        |night| night.day.clone(),
        |night, column_index| {
            if column_index == 0 {
                label(format!("{}\n{}", night.day, night.note)).max_lines(Some(2))
            } else {
                label(format!("{} h", night.hours))
            }
        },
    )
    .selectable(false)
    .row_height(48.0)
    .accessible_label("Nights")
    .height(px(400.0));
}

/// Stands in for the thread that measures.
fn measure(sender: smudge::core::channel::UiSender<Vec<f32>>) {
    let _ = sender.send(vec![0.0]);
}

#[test]
fn a_chart_of_bars() {
    use smudge::prelude::*;
    use smudge::widgets::chart::{Axis, Chart, ChartExt, ChartKind, Series, chart};

    fn sales() -> Element<Chart> {
        let year = RwSignal::new(vec![12.0, 19.0, 15.0]);
        chart(move || {
            vec![
                Series::new("Online", year.get()),
                Series::new("In shops", [8.0, 7.0, 11.0]),
            ]
        })
        .kind(ChartKind::Bar)
        .x_axis(Axis::new().labels(["April", "May", "June"]))
        .y_axis(Axis::new().title("Sales").format(|value| format!("{value} €")))
        .accessible_label("Sales by month")
        .height(px(280.0))
    }
}

#[test]
fn a_chart_of_points() {
    use smudge::prelude::*;
    use smudge::widgets::chart::{Axis, ChartExt, ChartKind, Scale, Series, chart};

    let trees = chart(|| {
        vec![
            Series::points("Oak", [(3.0, 1.2), (8.0, 4.5), (21.0, 9.8)]),
            Series::points("Birch", [(2.0, 1.9), (9.0, 7.1)]).color(ColorToken::SUCCESS),
        ]
    })
    .kind(ChartKind::Scatter)
    .x_axis(Axis::new().title("Age"))
    .y_axis(Axis::new().title("Height").scale(Scale::new().start(0.0).end(12.0)));
}

#[test]
fn live_chart() {
    use smudge::core::channel::channel;
    use smudge::prelude::*;
    use smudge::widgets::chart::{LiveSeries, live_line};

    fn pulse() -> Element<Panel> {
        let series = LiveSeries::new(600);
        let samples = series.clone();
        let sender = channel(move |batch: Vec<f32>| samples.extend(&batch));
        std::thread::spawn(move || measure(sender));

        let empty = series.clone();
        column()
            .child(live_line(&series).accessible_label("Pulse").height(px(160.0)))
            .child(show(move || empty.is_empty(), || label("Nothing measured yet")))
    }
}

#[test]
fn live_chart_range() {
    use smudge::widgets::chart::{LiveLineExt, LiveSeries, live_line};

    let load = LiveSeries::new(120);
    let chart = live_line(&load)
        .range(0.0..=100.0)
        .line_width(1.5)
        .height(px(80.0));
}
