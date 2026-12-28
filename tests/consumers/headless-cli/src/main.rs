//! An app that takes exactly one argument of its own and rejects every other,
//! so a run without a window can pass it nothing on the command line.

use std::cell::RefCell;
use std::error::Error;
use std::ops::ControlFlow;
use std::rc::Rc;

use smudge::prelude::*;

fn window() -> WindowAttributes {
    WindowAttributes::new()
        .title("Headless")
        .size(Size::new(240.0, 120.0))
}

fn view(greeting: &RwSignal<String>) -> AnyElement {
    let (shown, press) = (greeting.clone(), greeting.clone());
    column()
        .child(label(move || shown.get()))
        .child(button("Greet").on_press(move || press.set("Hello".into())))
        .into_any()
}

fn frames(last: Option<u64>) -> Result<(), PlatformError> {
    let greeting = RwSignal::new(String::from("Nothing yet"));
    let words = greeting.clone();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (began, ended) = (Rc::clone(&seen), Rc::clone(&seen));
    let ran = smudge::window::run_with_frame_script(
        window(),
        move || view(&greeting),
        |_| {},
        move |attempt, _| {
            began.borrow_mut().push(format!("before {attempt}"));
            if attempt == 2 {
                words.set("Changed at 2".into());
            }
        },
        move |attempt, _, _| {
            ended.borrow_mut().push(format!("after {attempt}"));
            if last == Some(attempt) {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        },
    );
    if last.is_some() {
        println!("{}", seen.borrow().join(", "));
    }
    ran
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let mode = arguments.next().ok_or("expected --mode=MODE")?;
    if let Some(unknown) = arguments.next() {
        return Err(format!("unknown argument {unknown}").into());
    }
    let mode = mode.strip_prefix("--mode=").ok_or("expected --mode=MODE")?;
    println!("mode {mode}");
    let greeting = RwSignal::new(String::from("Nothing yet"));
    match mode {
        "run" => run_with(window(), move || view(&greeting), |_| {})?,
        "view" => run_view_with(window(), greeting, view, |_| {})?,
        "frames" => frames(Some(3))?,
        "endless" => frames(None)?,
        _ => return Err(format!("unknown mode {mode}").into()),
    }
    Ok(())
}
