//! The app the checks look at. It prints what happens to it, one line each,
//! and does what the lines of its input ask for.

use std::cell::{Cell, RefCell};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use smudge::commands::{self, WindowHandle, WindowLevel};
use smudge::core::channel::channel;
use smudge::core::drag::{DragActions, DragPayload};
use smudge::core::image::Image;
use smudge::core::input::{ClipboardAction, Handled};
use smudge::core::reactive::Owner;
use smudge::core::window::{PopupPlace, PopupSide, SurfaceRole};
use smudge::files::{DialogResult, FileDialog};
use smudge::image::{copy_image_with_text, paste_image};
use smudge::prelude::*;

use crate::shot::Rgb;

/// The color of the first window.
pub const FIRST: Rgb = [224, 32, 176];
/// The color of the second window.
pub const SECOND: Rgb = [120, 40, 220];
/// The size of the first window.
pub const SIZE: (u16, u16) = (400, 300);
/// The size of the second window, which leaves the first one free.
pub const SECOND_SIZE: (u16, u16) = (200, 150);
/// The colors of the left and the right half of the window behind a translucent
/// one.
pub const HALVES: [Rgb; 2] = [[240, 0, 0], [0, 0, 240]];
/// The color at the top of the translucent window, and the one it changes to.
pub const TOP: [Rgb; 2] = [[0, 200, 0], [200, 200, 200]];
/// The green below that, which has half its strength.
pub const GLASS: Color = Color::rgba(0, 240, 0, 128);
/// The color of the bar at the bottom of the translucent window.
pub const BAR: Rgb = [240, 240, 0];
/// The color of the menu.
pub const MENU: Rgb = [200, 96, 32];
/// The size of the menu, of which only the top is on its window.
pub const MENU_SIZE: (u16, u16) = (220, 160);
/// The color of the submenu.
pub const SUBMENU: Rgb = [32, 120, 128];
/// The size of the submenu.
pub const SUBMENU_SIZE: (u16, u16) = (150, 90);
/// The name of the file that the kind `source` gives away.
pub const FILE: &str = "Cargo.toml";
/// The name that the line `save` proposes.
pub const SAVED: &str = "saved.txt";
/// The text the field of the kind `filled` starts with.
pub const TEXT: &str = "copied text";
/// The text that the kind `words` gives away.
pub const WORDS: &str = "dropped words ";

/// The pixels of a square picture, with straight alpha.
pub const PICTURE: [u8; 16] = [
    250, 20, 30, 255, 20, 250, 30, 255, 20, 30, 250, 255, 0, 0, 0, 0,
];
/// The text beside the picture that the kind `picture` copies.
pub const CAPTION: &str = "a small picture";

/// Shows an app of the kind `kind` until its window closes.
///
/// `plain`, `framed` and `fixed` have a window of one color, the last two with a frame
/// of the system, and `fixed` keeps its size. `empty` and `filled` hold a text field.
/// `behind` has two colors and stands behind the translucent window that the line
/// `glass` opens. `source` has a file to drag away, and `target` takes files. `words`
/// has a text to drag away. `picture` copies a picture and tells the pixels of a pasted
/// one.
pub fn run(kind: &str) -> Result<(), PlatformError> {
    let shown = Cell::new(false);
    let options = WindowOptions {
        window: match kind {
            "behind" => window((100, 100), (480, 360), FIRST),
            "target" | "words" => window((560, 100), SECOND_SIZE, SECOND),
            _ => window((100, 100), SIZE, FIRST)
                .decorations(matches!(kind, "framed" | "fixed"))
                .resizable(kind != "fixed"),
        },
        on_frame: Some(Rc::new(move |_, _| {
            if !shown.replace(true) {
                println!("shown");
            }
        })),
        ..WindowOptions::default()
    };
    let behind = kind == "behind";
    let content = match kind {
        "source" => Some(source as fn() -> Element<Panel>),
        "target" => Some(target as fn() -> Element<Panel>),
        "words" => Some(words as fn() -> Element<Panel>),
        "picture" => Some(picture as fn() -> Element<Panel>),
        _ => None,
    };
    let field = match kind {
        "empty" => Some(""),
        "filled" => Some(TEXT),
        _ => None,
    };
    smudge::window::run(options, move || {
        follow_input();
        RenderEffect::new(|| {
            let size = commands::size();
            println!("size {} {}", size.width, size.height);
        });
        RenderEffect::new(|| println!("maximized {}", smudge::core::window::maximized()));
        RenderEffect::new(|| println!("focus {}", smudge::core::window::focused()));
        RenderEffect::new(|| println!("active {}", smudge::core::window::active()));
        if let Some(content) = content {
            return content().into_any();
        }
        match field {
            Some(text) => text_field(text),
            None if behind => {
                let half = |color| pane(color).width(pct(50.0));
                let [left, right] = HALVES;
                row()
                    .width(pct(100.0))
                    .height(pct(100.0))
                    .child(half(left))
                    .child(half(right))
                    .into_any()
            }
            None => pane(FIRST).on_press(|| println!("press")).into_any(),
        }
    })
}

fn window(place: (u16, u16), size: (u16, u16), color: Rgb) -> WindowAttributes {
    WindowAttributes::new()
        .title("Check")
        .position(Point {
            x: place.0.into(),
            y: place.1.into(),
        })
        .size(Size::new(size.0.into(), size.1.into()))
        .decorations(false)
        .clear_color(rgb(color))
}

/// Fills a window with one color and keeps it above the others.
fn pane(color: Rgb) -> Element<Panel> {
    RenderEffect::new(|| commands::set_level(WindowLevel::AlwaysOnTop));
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .background(rgb(color))
}

/// A file to drag to another app, and a number for the windows of this one.
fn source() -> Element<Panel> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(FILE);
    pane(FIRST)
        .drag_source(|| 7_u8)
        .drag_out(
            move || DragPayload::Files(vec![file.clone()]),
            DragActions::COPY,
        )
        .on_drag_action(|action| println!("taken {action:?}"))
        .on_drag_end(|taken| println!("end {taken}"))
}

/// A text to drag to another app.
fn words() -> Element<Panel> {
    pane(SECOND)
        .drag_source(|| 8_u8)
        .drag_out(|| DragPayload::Text(String::from(WORDS)), DragActions::COPY)
        .on_drag_end(|taken| println!("end {taken}"))
}

fn picture() -> Element<Panel> {
    let image = Image::from_straight_rgba(2, 2, PICTURE.to_vec()).expect("the pixels fill it");
    pane(FIRST).focusable().on_clipboard(move |action| {
        match action {
            ClipboardAction::Copy => {
                println!("copied {}", copy_image_with_text(&image, CAPTION));
            }
            ClipboardAction::Paste => paste_image(|image| match image {
                Some(image) => println!("{}", pasted(image.width(), image.pixels())),
                None => println!("pasted nothing"),
            }),
            ClipboardAction::Cut => return Handled::No,
        }
        Handled::Yes
    })
}

/// Returns what the kind `picture` prints about a pasted picture.
pub fn pasted(width: u32, pixels: &[u8]) -> String {
    format!("pasted {width} {pixels:?}")
}

fn target() -> Element<Panel> {
    pane(SECOND)
        .drop_target(|_: &u8| true, |number, _| println!("caught {number}"))
        .on_file_drop(|files, _| {
            for file in files {
                println!("dropped {}", file.name());
            }
        })
}

fn text_field(text: &str) -> AnyElement {
    let value = RwSignal::new(String::from(text));
    let read = value.clone();
    RenderEffect::new(move || println!("text {}", read.get()));
    pane(FIRST)
        .child(text_input(value).width(pct(100.0)).height(pct(100.0)))
        .into_any()
}

/// The content of a translucent window: a color, half a color, nothing and a bar
/// at the bottom. In its second step it has another color, and in the third one
/// another height.
fn glass(step: &RwSignal<usize>) -> Element<Panel> {
    RenderEffect::new(|| commands::set_level(WindowLevel::AlwaysOnTop));
    let (colors, sizes) = (step.clone(), step.clone());
    RenderEffect::new(move || {
        if sizes.get() == 2 {
            commands::set_size(Size::new(240.0, 280.0));
        }
    });
    let part = |height| panel().width(pct(100.0)).height(px(height));
    column()
        .width(pct(100.0))
        .height(pct(100.0))
        .child(part(80.0).background(move || rgb(TOP[colors.get().min(1)]).into()))
        .child(part(80.0).background(GLASS))
        .child(spacer())
        .child(part(20.0).background(rgb(BAR)))
}

/// Opens a menu near the bottom of the window. A press on it opens its submenu, and
/// a press on that says so.
fn open_menu() -> WindowHandle {
    let anchor = Rect::new(20.0, 240.0, 120.0, 260.0);
    popup("menu", PopupPlace::new(anchor), MENU, MENU_SIZE, || {
        println!("press on the menu");
        let (width, _) = MENU_SIZE;
        let row = Rect::new(0.0, 20.0, width.into(), 40.0);
        let beside = PopupPlace::new(row).side(PopupSide::After);
        popup("submenu", beside, SUBMENU, SUBMENU_SIZE, || {
            println!("press on the submenu");
        });
    })
}

fn popup(
    name: &'static str,
    place: PopupPlace,
    color: Rgb,
    (width, height): (u16, u16),
    on_press: impl Fn() + 'static,
) -> WindowHandle {
    let attributes = WindowAttributes::new().role(SurfaceRole::Popup(place.grab(true)));
    commands::open(attributes, move || {
        Owner::on_cleanup(move || println!("{name} closed"));
        panel()
            .width(px(width.into()))
            .height(px(height.into()))
            .background(rgb(color))
            .on_press(on_press)
    })
}

fn picked(answer: DialogResult<PathBuf>) {
    match answer {
        DialogResult::Chosen(path) => println!("picked {}", path.display()),
        answer => println!("picked {answer:?}"),
    }
}

/// Does what each line of the input asks for.
fn follow_input() {
    let second: RefCell<Option<WindowHandle>> = RefCell::new(None);
    let step = RwSignal::new(0);
    let menu = RefCell::new(None);
    let asked = channel(move |line: String| match line.as_str() {
        "grow" => commands::set_size(Size::new(520.0, 340.0)),
        "maximize" => commands::toggle_maximize(),
        "hide" => commands::set_visible(false),
        "show" => commands::set_visible(true),
        "open" => {
            let attributes = window((560, 100), SECOND_SIZE, SECOND);
            *second.borrow_mut() = Some(commands::open(attributes, || pane(SECOND)));
        }
        "catch" => {
            let attributes = window((560, 100), SECOND_SIZE, SECOND);
            *second.borrow_mut() = Some(commands::open(attributes, target));
        }
        "glass" => {
            let attributes = window((220, 160), (240, 240), SECOND).transparent(true);
            let step = step.clone();
            *second.borrow_mut() = Some(commands::open(attributes, move || glass(&step)));
        }
        "menu" => *menu.borrow_mut() = Some(open_menu()),
        "pick" => FileDialog::new().title("Check").pick_file(picked),
        "save" => FileDialog::new()
            .title("Check")
            .start_in(env!("CARGO_MANIFEST_DIR"))
            .file_name(SAVED)
            .filter("Everything", &[])
            .filter("Texts", &["txt"])
            .save_file(picked),
        "leave" => commands::close(),
        "recolor" => step.set(1),
        "stretch" => step.set(2),
        "close" => {
            if let Some(second) = second.take() {
                second.close();
            }
        }
        other => println!("nothing is called {other}"),
    });
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if asked.send(line).is_err() {
                break;
            }
        }
    });
}

fn rgb([red, green, blue]: Rgb) -> Color {
    Color::rgb(red, green, blue)
}
