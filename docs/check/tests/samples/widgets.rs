//! Mirrors docs/guide/widgets.md: its Rust samples, held as functions.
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
fn actions() {
    use smudge::prelude::*;
    
    let saves = RwSignal::new(0_u32);
    let save = saves.clone();
    
    let actions = row()
        .gap(8.0)
        .child(button("Cancel"))
        .child(button("Save").primary().on_press(move || save.update(|n| *n += 1)));
}

#[test]
fn labels() {
    let unread = RwSignal::new(0_u32);
    let title = label("Settings").font_size(22.0);
    let status = label(move || format!("{} unread", unread.get()));
}

#[test]
fn field() {
    let name = RwSignal::new(String::new());
    
    let field = text_input(name.clone())
        .width(pct(100.0))
        .height(px(32.0))
        .padding_xy(Size::new(8.0, 6.0))
        .placeholder("Your name")
        .border(1.0)
        .border_color(ColorToken::BORDER);
}

#[test]
fn loading_a_picture() {
    use smudge::image::{LoadState, load_image};
    use smudge::prelude::*;

    let build = || {
        let avatar = load_image("assets/avatar.png");
        let status = avatar.clone();
        image(avatar)
            .width(px(96.0))
            .height(px(96.0))
            .background(move || match status.state() {
                LoadState::Failed(_) => Color::rgb(126, 42, 48).into(),
                _ => Color::rgb(48, 50, 56).into(),
            })
    };
}

#[test]
fn picture_from_encoded_bytes() {
    use smudge::image::load_image_bytes;
    use smudge::prelude::*;

    fn picture_from_bytes(bytes: Vec<u8>) -> impl IntoElement {
        image(load_image_bytes(bytes))
    }
}

#[test]
fn preview_from_encoded_bytes() {
    use smudge::image::load_image_bytes_preview;
    use smudge::prelude::*;

    fn preview_from_bytes(bytes: Vec<u8>) -> impl IntoElement {
        image(load_image_bytes_preview(bytes))
    }
}

#[test]
fn image_at_its_drawn_size() {
    use smudge::display_image;
    use smudge::image::load_image_display;
    use smudge::prelude::*;

    fn thumbnail(path: &str) -> impl IntoElement {
        display_image(load_image_display(path))
            .width(px(120.0))
            .accessible_label("Holiday photo")
    }
}

#[test]
fn svg_from_bytes() {
    use smudge::image::load_svg_bytes;

    const ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="red"/></svg>"#;

    let build = || image(load_svg_bytes(ICON, 24.0))
        .width(px(24.0))
        .height(px(24.0))
        .tint(ColorToken::ACCENT);
}

#[test]
fn scale_aware_svg() {
    use smudge::image::load_svg;
    use smudge::prelude::*;

    let build = || image(load_svg("assets/save.svg", 24.0))
        .width(px(24.0))
        .height(px(24.0));
}

#[test]
fn log() {
    let log = scroll(
        column().children((0..200).map(|line| label(format!("line {line}")))),
    )
    .height(px(300.0));
}

#[test]
fn bars_that_stay() {
    use smudge::core::stylesheet::Stylesheet;

    let sheet = Stylesheet::parse("bars.css", "scrollbar.idle { opacity: 1 !important; }");
    assert!(sheet.diagnostics().is_empty(), "{:?}", sheet.diagnostics());
}

#[test]
fn offset() {
    let long_content = panel();
    use smudge::widgets::ScrollExt;
    
    let offset = RwSignal::new(0.0_f32);
    let to_top = offset.clone();
    
    let view = scroll(long_content)
        .offset(offset.clone())
        .height(px(300.0));
    let top = button("Back to top").on_press(move || to_top.set(0.0));
}

#[test]
fn follow() {
    let output_lines = panel();
    use smudge::widgets::ScrollExt;
    
    let follow = RwSignal::new(true);
    
    let log = scroll(output_lines).follow_end(follow).height(px(300.0));
}

#[test]
fn layout_handler() {
    let tops = RwSignal::new(Vec::<f32>::new());
    
    let section = column()
        .child(label("Chapter two"))
        .on_layout(move |rect| tops.update(|tops| tops.push(rect.y0)));
}

#[test]
fn widget_layout_hook() {
    use smudge::core::geometry::Rect;
    use smudge::core::paint::PaintOp;
    use smudge::core::widget::{PaintCx, Widget};

    #[derive(Default)]
    struct InsetMarker {
        content: Rect,
    }

    impl Widget for InsetMarker {
        fn laid_out(&mut self, _rect: Rect, content: Rect) {
            self.content = content;
        }

        fn paint(&self, _cx: &PaintCx<'_>, out: &mut Vec<PaintOp>) {
            out.push(PaintOp::FillRect {
                rect: self.content,
                radius: Corners::ZERO,
                brush: Color::rgb(48, 99, 190).into(),
            });
        }
    }

    let marker = Element::new(InsetMarker::default()).padding(px(6.0));
}

#[test]
fn sideways() {
    use smudge::widgets::{ScrollAxis, ScrollExt};
    
    let across = RwSignal::new(0.0_f32);
    
    let timeline = scroll(row().children((0..48).map(|slot| label(format!("Slot {slot}")).width(px(80.0)))))
        .axis(ScrollAxis::Horizontal)
        .horizontal_offset(across.clone())
        .height(px(40.0));
}

#[test]
fn split_panes() {
    use smudge::prelude::*;
    
    let ratio = RwSignal::new(0.3);
    let editor = split(
        Direction::Row,
        label("Files"),
        split(Direction::Column, label("Editor"), label("Terminal")).min_second(80.0),
    )
    .ratio(ratio)
    .min_first(160.0)
    .min_second(240.0);
}

#[test]
fn rows() {
    let rows = RwSignal::new(100_000_usize);
    let count = rows.clone();
    
    let list = virtual_list(
        move || count.get(),
        28.0,
        |index| label(format!("Row {index}")).height(px(28.0)).padding(px(4.0)),
    )
    .height(px(420.0));
}

#[test]
fn keyed() {
    use std::rc::Rc;
    
    use smudge::widgets::virtual_list_keyed;
    
    let items: RwSignal<Rc<[u32]>> = RwSignal::new(Rc::from([12, 40, 8, 24]));
    let source = items.clone();
    
    let list = virtual_list_keyed(
        move || source.get(),
        |item| *item,
        24.0,
        |item| label(format!("Item {item}")),
    )
    .height(px(420.0));
}

#[test]
fn jumping_to_an_item() {
    use std::rc::Rc;

    use smudge::prelude::*;

    let items: RwSignal<Rc<[u32]>> = RwSignal::new((0..100_u32).collect());
    let reveal = RwSignal::new(None);
    let following = RwSignal::new(true);

    let list = virtual_list_keyed_revealing(
        move || items.get(),
        |item| *item,
        24.0,
        |item| label(format!("Item {item}")),
        reveal.clone(),
    )
    .follow_end(following)
    .height(px(240.0));

    let page = column()
        .child(button("Jump to item 70").on_press(move || reveal.set(Some(70))))
        .child(list);
}

#[test]
fn reading_and_seeking_the_scroll() {
    use std::rc::Rc;

    use smudge::prelude::*;
    use smudge::widgets::{ListScroll, virtual_list_keyed_with_scroll};

    let build = || {
        let items: RwSignal<Rc<[u32]>> = RwSignal::new((0..10_000_u32).collect());
        let scroll = ListScroll::new();
        let shown = scroll.clone();
        let pressed = scroll.clone();

        let list = virtual_list_keyed_with_scroll(
            move || items.get(),
            |item| *item,
            24.0,
            |item| label(format!("Item {item}")),
            None,
            &scroll,
        )
        .width(px(280.0))
        .height(px(240.0));

        let rail = canvas(move |painter| {
            let extent = shown.extent();
            let viewport = shown.viewport();
            let maximum = (extent - viewport).max(0.0);
            let fraction = if maximum > 0.0 { shown.offset() / maximum } else { 0.0 };
            let marker = if extent > 0.0 { (240.0 * viewport / extent).clamp(8.0, 240.0) } else { 240.0 };
            let top = fraction * (240.0 - marker);
            painter.fill_rect(Rect::new(0.0, 0.0, 16.0, 240.0), Corners::ZERO, Color::rgb(60, 64, 72));
            painter.fill_rect(Rect::new(0.0, top, 16.0, top + marker), Corners::ZERO, Color::rgb(80, 150, 255));
        })
        .width(px(16.0))
        .height(px(240.0))
        .on_pointer_down(move |at| pressed.seek_fraction(at.y / 240.0));

        row().child(list).child(rail)
    };
}

#[test]
fn canvas_sample() {
    use smudge::core::path::{Dash, LineCap};

    let selection = RwSignal::new(Rect::new(20.0, 16.0, 120.0, 72.0));
    let shown = selection.clone();
    let view = canvas(move |painter| {
        let size = painter.size();
        for x in (0..size.width as u32).step_by(16) {
            let x = x as f32;
            painter.stroke(
                &Path::line(Point { x, y: 0.0 }, Point { x, y: size.height }),
                Stroke::new(1.0, Color::rgb(60, 64, 72)),
            );
        }
        let area = shown.get();
        painter.fill_rect(area, Corners::ZERO, Color::rgba(80, 150, 255, 40));
        painter.stroke(
            &Path::polygon([
                Point { x: area.x0, y: area.y0 },
                Point { x: area.x1, y: area.y0 },
                Point { x: area.x1, y: area.y1 },
                Point { x: area.x0, y: area.y1 },
            ]),
            Stroke::new(1.5, Color::rgb(80, 150, 255))
                .with_cap(LineCap::Square)
                .with_dash(Dash::new([6.0, 4.0])),
        );
        painter.text("selection", Point { x: area.x0, y: area.y1 + 4.0 }, 12.0, Color::WHITE);
    })
    .height(px(240.0));
}

#[test]
fn a_glow_around_a_line() {
    use smudge::core::path::LineJoin;

    let line = Path::polyline([
        Point { x: 20.0, y: 60.0 },
        Point { x: 60.0, y: 20.0 },
        Point { x: 100.0, y: 60.0 },
    ]);
    let chart = canvas(move |painter| {
        let stroke = Stroke::new(3.0, Color::rgb(80, 150, 255)).with_join(LineJoin::Round);
        painter.stroke(&line, stroke.clone().with_blur(12.0));
        painter.stroke(&line, stroke);
    })
    .height(px(80.0));
}

#[test]
fn a_line_with_a_gradient() {
    let line = Path::polyline([
        Point { x: 20.0, y: 40.0 },
        Point { x: 90.0, y: 20.0 },
        Point { x: 180.0, y: 60.0 },
    ]);
    let trail = Gradient::linear(Point { x: 20.0, y: 0.0 }, Point { x: 180.0, y: 0.0 })
        .with_stop(0.0, Color::TRANSPARENT)
        .with_stop(1.0, Color::rgb(80, 150, 255));
    let chart = canvas(move |painter| {
        let stroke = Stroke::new(3.0, trail.clone());
        painter.stroke(&line, stroke.clone().with_blur(12.0));
        painter.stroke(&line, stroke);
    })
    .height(px(80.0));
}

#[test]
fn animated_canvas() {
    use smudge::image::load_svg_bytes;
    use smudge::text::FontFamily as ShapingFamily;

    const ICON: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><circle cx="4" cy="4" r="4"/></svg>"#;

    let icon = load_svg_bytes(ICON, 16.0);
    let mark = canvas(move |painter| {
        let turn = painter.now() as f32 * std::f32::consts::TAU;
        let center = Point { x: 40.0, y: 40.0 };
        let dot = Point { x: center.x + 24.0 * turn.cos(), y: center.y + 24.0 * turn.sin() };
        let accent = painter.theme().color(ColorToken::ACCENT);
        if let Some(icon) = icon.image() {
            painter.image(&icon, Rect::new(dot.x - 8.0, dot.y - 8.0, dot.x + 8.0, dot.y + 8.0), Some(accent));
        }
        let label = TextStyle {
            family: ShapingFamily::named("Noto Sans Mono"),
            weight: FontWeight::BOLD,
            size: 13.0,
            color: ColorToken::TEXT.into(),
            ..TextStyle::default()
        };
        painter.text_styled("working", Point { x: 88.0, y: 32.0 }, &label);
    })
    .animate(true)
    .width(px(180.0))
    .height(px(80.0));
}

#[test]
fn overlay_sample() {
    use smudge::core::element::Placement;

    let open = RwSignal::new(false);
    let toggle = open.clone();
    let picker = button("Colors")
        .on_press(move || toggle.update(|open| *open = !*open))
        .overlay(open, Placement::Below, || {
            column()
                .padding(px(8.0))
                .background(ColorToken::SURFACE)
                .border(1.0)
                .border_color(ColorToken::BORDER)
                .child(label("Red"))
                .child(label("Green"))
        });
}

#[test]
fn overlay_room_sample() {
    use smudge::core::element::Placement;

    let open = RwSignal::new(true);
    let picker = button("Font").overlay(open, Placement::Below, || {
        scroll(column().children((0..200).map(|size| label(format!("Size {size}")))))
            .background(ColorToken::SURFACE)
    });
}

#[test]
fn menus_sample() {
    use smudge::widgets::{
        ContextMenuExt, menu_bar, menu_check_item, menu_item, menu_separator, submenu,
    };

    let grid = RwSignal::new(true);
    let shown = grid.clone();
    let bar = menu_bar()
        .menu("File", || {
            vec![
                menu_item("Open", || println!("open")).shortcut("Ctrl+O"),
                submenu("Recent", || vec![menu_item("map.map", || {})]),
                menu_separator(),
                menu_item("Quit", || {}).disabled(true),
            ]
        })
        .menu("View", move || vec![menu_check_item("Grid", shown.clone())]);

    let canvas_area = panel()
        .grow(1.0)
        .focusable()
        .context_menu(|| vec![menu_item("Paste here", || {})]);
}

#[test]
fn dropdown_sample() {
    use smudge::widgets::{TooltipExt, dropdown};

    let brush = RwSignal::new(1_usize);
    let picker = row()
        .child(
            dropdown(
                || vec![String::from("Small"), String::from("Medium"), String::from("Large")],
                brush,
            )
            .accessible_label("Brush size"),
        )
        .child(button("Clear").tooltip_text("Clear the canvas"));
}

#[test]
fn combobox_sample() {
    use smudge::widgets::{autocomplete, combobox};

    let city = RwSignal::new(None);
    let tag = RwSignal::new(String::new());
    let form = column()
        .child(
            combobox(
                || vec![String::from("Kathmandu"), String::from("Lisbon"), String::from("Oslo")],
                city,
            )
            .placeholder("City")
            .accessible_label("City"),
        )
        .child(
            autocomplete(|| vec![String::from("draft"), String::from("done")], tag)
                .accessible_label("Tag"),
        );
}

#[test]
fn combobox_empty_text_sample() {
    use smudge::widgets::{ComboboxExt, combobox};

    let country = combobox(|| vec![String::from("Nepal"), String::from("Peru")], RwSignal::new(None))
        .empty_text(|| String::from("No such country"))
        .accessible_label("Country");
}

#[test]
fn command_palette_sample() {
    use std::rc::Rc;
    use smudge::widgets::{Command, CommandPaletteExt, command, command_palette, modal};

    let open = RwSignal::new(false);
    let recent = RwSignal::new(Vec::new());
    let commands: Rc<[Command]> = Rc::from([
        command("file.new", "New file", || println!("new")).section("File").shortcut("Ctrl+N"),
        command("file.save", "Save", || println!("save"))
            .section("File")
            .detail("Write the file to disk")
            .keywords("store"),
        command("view.zoom", "Zoom in", || println!("zoom")).section("View"),
    ]);

    let (show, close) = (open.clone(), open.clone());
    let page = column()
        .child(button("Commands").on_press(move || show.set(true)))
        .child(modal(open, move || {
            let (commands, close) = (Rc::clone(&commands), close.clone());
            command_palette(RwSignal::new(String::new()), move || Rc::clone(&commands))
                .placeholder("Run a command")
                .recent("Recent", recent.clone())
                .on_run(move |_| close.set(false))
        }));
}

#[test]
fn launcher_sample() {
    use std::rc::Rc;
    use smudge::core::task::{ResourceState, resource};
    use smudge::widgets::{Command, CommandPaletteExt, command, command_palette};

    async fn search(query: String) -> Result<Vec<String>, String> {
        Ok(vec![format!("Search the web for {query}")])
    }

    let build = || {
        let apps: RwSignal<Rc<[Command]>> = RwSignal::new(Rc::from([
            command("editor", "Text editor", || println!("start the editor")),
        ]));
        let query = RwSignal::new(String::new());
        let typed = query.clone();
        let hits = resource(move || typed.get(), search);
        let found = hits.clone();
        command_palette(query, move || {
            let hits = found.latest().unwrap_or_default();
            let hits = hits.iter().map(|hit| command(hit.as_str(), hit.as_str(), || {}).always_shown());
            apps.with(|apps| apps.iter().cloned().chain(hits).collect::<Rc<[Command]>>())
        })
        .loading(move || matches!(hits.state(), ResourceState::Loading | ResourceState::Refreshing))
        .autofocus_first()
    };
}

#[test]
fn dialog_sample() {
    use smudge::widgets::modal;
    
    let open = RwSignal::new(false);
    let (ask, close) = (open.clone(), open.clone());
    
    let page = column()
        .child(button("Delete").on_press(move || ask.set(true)))
        .child(modal(open, move || {
            let close = close.clone();
            column()
                .padding(px(16.0))
                .background(ColorToken::SURFACE)
                .accessible_label("Delete the map?")
                .child(label("Delete the map?"))
                .child(button("Cancel").on_press(move || close.set(false)))
        }));
}

#[test]
fn toast_sample() {
    use smudge::widgets::{Toasts, toast_host};
    
    let toasts = Toasts::new();
    let saved = toasts.clone();
    
    let page = column()
        .child(button("Save").on_press(move || saved.show("Saved")))
        .child(toast_host(&toasts));
}

#[test]
fn toast_action_sample() {
    use smudge::widgets::{Toast, Toasts, toast_host};

    let toasts = Toasts::with_limit(6);
    let deleted = RwSignal::new(false);
    let notify = toasts.clone();

    let page = column()
        .child(button("Delete").on_press(move || {
            deleted.set(true);
            let undo = deleted.clone();
            notify.show_toast(
                Toast::new("Message deleted").action("Undo", move || undo.set(false)),
            );
        }))
        .child(toast_host(&toasts));
}

#[test]
fn separator_sample() {
    use smudge::widgets::separator;

    let form = column()
        .gap(8.0)
        .child(label("Account"))
        .child(separator())
        .child(label("Appearance"));
}

#[test]
fn sticky_header_sample() {
    let section = |name: &str, people: &[&str]| {
        let header = panel()
            .padding(px(6.0))
            .background(ColorToken::SURFACE)
            .sticky(Edge::Top)
            .child(label(name.to_owned()).font_weight(600));
        let rows = people.iter().map(|person| label(person.to_string()).padding(px(6.0)));
        column().child(header).children(rows)
    };

    let contacts = scroll(
        column()
            .child(section("A", &["Ada", "Alan", "Anita"]))
            .child(section("B", &["Barbara", "Blaise"])),
    )
    .height(px(120.0));
}

#[test]
fn hyperlink_sample() {
    use smudge::widgets::{HyperlinkExt, hyperlink};

    const GUIDE: &str = "https://smudge.example/guide";

    let link = hyperlink("Read the guide", || {
        // Opening a URL is a service of the platform, which phones get
        // through the platform layer. On the desktop, the app asks the
        // system's opener itself:
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("xdg-open").arg(GUIDE).spawn();
    })
    .destination(GUIDE);
}

#[test]
fn color_picker_sample() {
    use smudge::widgets::{color_picker, slider};

    let brush = RwSignal::new(Color::rgb(230, 150, 60));
    let opacity = RwSignal::new(0.8_f64);
    let side = column()
        .gap(10.0)
        .child(color_picker(brush).accessible_label("Brush color"))
        .child(slider(opacity, 0.0..=1.0, 0.05).accessible_label("Opacity"));
}

#[test]
fn color_panel_sample() {
    use smudge::widgets::color_panel;

    let accent = RwSignal::new(Color::rgb(230, 150, 60));
    let chooser = column()
        .gap(12.0)
        .child(label("Choose the accent color"))
        .child(color_panel(accent).accessible_label("Accent color"));
}

#[test]
fn controls_sample() {
    use smudge::widgets::{checkbox, number_field, slider, switch};

    let grid = RwSignal::new(true);
    let snap = RwSignal::new(false);
    let opacity = RwSignal::new(0.8);
    let width = RwSignal::new(12.0);
    let form = column()
        .child(checkbox("Show the grid", grid))
        .child(switch("Snap to grid", snap))
        .child(slider(opacity, 0.0..=1.0, 0.05).accessible_label("Opacity"))
        .child(number_field("Width", width, 1.0..=512.0, 1.0));
}

#[test]
fn number_field_drag_sample() {
    use smudge::widgets::number_field;

    let radius = RwSignal::new(12.0);
    let size = number_field("Corner radius", radius, 0.0..=64.0, 1.0).drag_speed(0.5);
}

#[test]
fn radio_group_sample() {
    use smudge::widgets::radio_group;

    #[derive(Clone, PartialEq)]
    enum Plan {
        Free,
        Pro,
    }

    let plan = RwSignal::new(Plan::Free);
    let plans = radio_group(plan)
        .option(Plan::Free, "Free")
        .option(Plan::Pro, "Pro")
        .accessible_label("Plan");
}

#[test]
fn range_slider_sample() {
    use smudge::widgets::range_slider;

    let low = RwSignal::new(20.0);
    let high = RwSignal::new(80.0);
    let price = range_slider(low, high, 0.0..=100.0)
        .step(5.0)
        .accessible_label("Price");
}

#[test]
fn progress_sample() {
    use smudge::widgets::{progress, spinner};

    let done = RwSignal::new(Some(0.25_f32));
    let share = done.clone();

    let status = column()
        .gap(Size::new(8.0, 0.0))
        .child(progress(move || share.get()).width(px(160.0)))
        .child(spinner());
}

#[test]
fn spinner_stroke_sample() {
    use smudge::core::path::LineCap;
    use smudge::widgets::spinner;

    let loading = spinner()
        .size(Size::new(48.0, 48.0))
        .stroke_width(4.0)
        .stroke_cap(LineCap::Butt);
}

#[test]
fn tabs_sample() {
    use smudge::widgets::tabs;

    let shown = RwSignal::new(0_usize);
    let side = tabs(shown)
        .tab("Entities", || label("Every entity of the map"))
        .tab("Textures", || label("The texture browser"));

    let settings = tabs(RwSignal::new(0_usize))
        .vertical()
        .tab("General", || label("The general settings"))
        .tab("Network", || label("The network settings"));

    let page = scroll(
        tabs(RwSignal::new(0_usize))
            .scrolls(false)
            .tab("Overview", || label("A long page")),
    );
}

#[test]
fn custom_component() {
    fn stat(title: &'static str, value: RwSignal<u32>) -> Element<Panel> {
        column()
            .padding(px(12.0))
            .corner_radius(RadiusToken::MEDIUM)
            .background(ColorToken::SURFACE)
            .child(label(title).text_color(ColorToken::TEXT_MUTED))
            .child(label(move || value.get().to_string()).font_size(24.0))
    }
}

#[test]
fn tooltip_delay_sample() {
    use std::time::Duration;
    use smudge::widgets::TooltipExt;

    let undo = button("Undo")
        .tooltip_text("Take back the last stroke")
        .tooltip_delay(Duration::from_millis(200));
    let _ = undo;
}

#[test]
fn dates_and_times_sample() {
    use smudge::widgets::{CalendarExt, Date, Time, Weekday, calendar, date_field, field, time_field};

    let due = RwSignal::new(Date::new(2026, 3, 9));
    let at = RwSignal::new(Time::new(14, 30));
    let form = column()
        .child(field(
            "Due",
            date_field(due.clone())
                .today(|| Date::new(2026, 3, 12))
                .allowed(|date| date.weekday() != Weekday::Sunday),
        ))
        .child(field("At", time_field(at)))
        .child(calendar(due));

    let _ = form;
}

#[test]
fn today_sample() {
    use std::time::{SystemTime, UNIX_EPOCH};
    use smudge::widgets::Date;

    fn today(seconds_east_of_utc: i64) -> Option<Date> {
        let seconds = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        let local = i64::try_from(seconds).ok()? + seconds_east_of_utc;
        Date::from_unix_days(local.div_euclid(86_400))
    }

    assert!(today(3_600) >= Date::new(2026, 1, 1));
}

#[test]
fn calendar_locale_sample() {
    use smudge::widgets::{CalendarExt, CalendarLocale, HourCycle, Weekday, date_field};

    let german = || {
        let mut locale = CalendarLocale::default();
        locale.first_weekday = Weekday::Monday;
        locale.hour_cycle = HourCycle::Hours24;
        locale.months[2] = "März".into();
        locale.short_date = "{dd}.{mm}.{yyyy}".into();
        locale.today = "Heute".into();
        locale
    };
    let day = date_field(RwSignal::new(None)).locale(german);

    let _ = day;
}

#[test]
fn terminal_sample() {
    use smudge::widgets::terminal::{TerminalExt, TerminalIo, terminal};

    let io = TerminalIo::new();
    let title = RwSignal::new(String::new());
    let shown = title.clone();

    let view = column()
        .child(label(move || shown.get()))
        .child(
            terminal(io.clone())
                .scrollback(5_000)
                .on_title(move |new| title.set(new.into()))
                .on_open_link(|address| println!("asked to open {address}"))
                .width(px(640.0))
                .height(px(400.0)),
        );

    io.feed(b"\x1b[32mready\x1b[0m\r\n");

    let _ = view;
}

#[test]
fn terminal_program_sample() {
    use std::cell::RefCell;
    use std::io::{Read, Write};
    use std::rc::Rc;
    use std::sync::mpsc;
    use std::thread;

    use smudge::core::channel::channel;
    use smudge::widgets::terminal::TerminalIo;

    fn connect(
        io: &TerminalIo,
        mut output: impl Read + Send + 'static,
        mut input: impl Write + Send + 'static,
        resize: impl Fn(u16, u16) + 'static,
    ) {
        let size = io.clone();
        RenderEffect::new(move || {
            let (columns, rows) = size.grid();
            resize(columns, rows);
        });

        // The reader goes on once the terminal has all of its last piece.
        let (go_on, taken) = mpsc::channel();
        let waiting = Rc::new(RefCell::new(Vec::new()));
        let feed = {
            let (io, waiting) = (io.clone(), Rc::clone(&waiting));
            move || {
                let mut waiting = waiting.borrow_mut();
                if !waiting.is_empty() {
                    let count = io.feed(&waiting);
                    waiting.drain(..count);
                    if waiting.is_empty() {
                        let _ = go_on.send(());
                    }
                }
            }
        };
        let (room, again) = (io.clone(), feed.clone());
        RenderEffect::new(move || {
            if room.has_room() {
                again();
            }
        });
        let arrived = channel(move |piece: Vec<u8>| {
            *waiting.borrow_mut() = piece;
            feed();
        });
        thread::spawn(move || {
            let mut buffer = [0; 64 * 1024];
            while let Ok(count @ 1..) = output.read(&mut buffer) {
                if arrived.send(buffer[..count].to_vec()).is_err() || taken.recv().is_err() {
                    break;
                }
            }
        });

        // The next input goes out once the program has taken the last one.
        let (keys, pressed) = mpsc::channel::<Vec<u8>>();
        let writing = RwSignal::new(false);
        let program = io.clone();
        let busy = writing.clone();
        RenderEffect::new(move || {
            if !busy.get() && program.has_input() {
                let mut bytes = Vec::new();
                program.take_input(&mut bytes);
                busy.set(keys.send(bytes).is_ok());
            }
        });
        let written = channel(move |()| writing.set(false));
        thread::spawn(move || {
            for bytes in pressed {
                if input.write_all(&bytes).is_err() || written.send(()).is_err() {
                    break;
                }
            }
        });
    }

    let io = TerminalIo::new();
    let shown = io.clone();
    let printed = "0123456789".repeat(300_000) + "\x1b[2J\x1b[Hdone";
    let config = smudge::core::AppConfig {
        viewport: Size::new(640.0, 400.0),
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: smudge::core::RepaintMode::Damage,
    };
    let mut app = smudge::core::App::new(config, move || {
        connect(&shown, std::io::Cursor::new(printed), std::io::sink(), |_, _| {});
        smudge::widgets::terminal::terminal(shown)
            .width(pct(100.0))
            .height(pct(100.0))
    });
    for _ in 0..10_000 {
        app.frame();
        let nodes = app.semantics_nodes();
        let text = nodes.iter().find_map(|node| node.value.clone());
        if text.is_some_and(|text| text.trim_end() == "done") {
            return;
        }
        thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the output never arrived");
}
