//! A scene that asks a Java class to do things and tells it what it heard. The
//! class passes the words on that `check/Bridge.java` of the app says.
#![forbid(unsafe_code)]
#![cfg(target_os = "android")]

pub mod hosted;

use std::cell::Cell;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use jni::objects::JString;
use jni::{JavaVM, jni_sig, jni_str};
use smudge::android::bridge::{Bridge, Reply, bridge};
use smudge::core::channel::channel;
use smudge::core::reactive::{Owner, RenderEffect};
use smudge::core::window;
use smudge::permissions::{self, Permission};
use smudge::prelude::*;

mod files;

/// Shows nothing until the class asks for a field, and does what its events say.
pub fn scene() -> impl IntoElement + 'static {
    let echo = bridge("dev.smudge.echo.Echo");
    let asked = echo.clone();
    let cancelled = Rc::new(Cell::new(0));
    let last = echo.clone();
    Owner::on_cleanup(move || say(&last, "stopped"));
    let typing = RwSignal::new(false);
    let types = typing.clone();
    echo.on_event(move |command| match command {
        b"type" => types.set(true),
        _ => obey(&asked, &cancelled, &String::from_utf8_lossy(command)),
    });
    panel()
        .width(pct(100.0))
        .height(pct(100.0))
        .child(show(move || typing.get(), move || field(echo.clone())))
}

/// A field that tells the class what it holds, and shows how often the class
/// has answered.
fn field(echo: Bridge) -> impl IntoElement + 'static {
    let text = RwSignal::new(String::new());
    let (answers, shown) = (RwSignal::new(0), text.clone());
    let count = answers.clone();
    RenderEffect::new(move || {
        let answers = answers.clone();
        let typed = format!("typed {}", shown.get());
        echo.call("report", typed.as_bytes(), move |_| {
            answers.update(|answers| *answers += 1);
        });
    });
    column()
        .width(px(300.0))
        .child(text_input(text).height(px(300.0)))
        .child(label(move || count.get().to_string()))
}

fn obey(echo: &Bridge, cancelled: &Rc<Cell<u32>>, command: &str) {
    let (name, rest) = command.split_once(' ').unwrap_or((command, ""));
    let count = rest.parse().unwrap_or(0);
    let (told, count_cancelled) = (echo.clone(), Rc::clone(cancelled));
    let report = move |reply| {
        if reply == Reply::Cancelled {
            count_cancelled.set(count_cancelled.get() + 1);
        } else {
            report(&told, &reply);
        }
    };
    match name {
        "class" => bridge(rest).call("any", &[], report),
        "chain" => chain(echo, count),
        "watch" => watch(echo, rest),
        "close" => window::close(),
        "cancelled" => say(echo, &cancelled.get().to_string()),
        "ask" => ask(echo, rest),
        "follow" => follow(echo, rest),
        "settings" => permissions::open_settings(),
        _ if files::obey(echo, name, rest) => {}
        _ => echo.call(name, &vec![7; count], report),
    }
}

fn report(echo: &Bridge, reply: &Reply) {
    let text = match reply {
        Reply::Ok(message) => format!("ok {}", message.len()),
        Reply::Failed(reason) => format!("failed {reason}"),
        other => format!("{other:?}"),
    };
    say(echo, &text);
}

fn say(echo: &Bridge, text: &str) {
    echo.call("report", text.as_bytes(), |_| {});
}

/// Calls Java at once, in the middle of a handler, and returns what the class
/// says about the accessibility tree of the app.
pub fn ask_for_the_screen() -> String {
    let asked = JavaVM::singleton().and_then(|vm| {
        vm.attach_current_thread(|env| -> jni::errors::Result<String> {
            let class = env.find_class(jni_str!("dev/smudge/echo/Echo"))?;
            let said = env
                .call_static_method(
                    &class,
                    jni_str!("askForTheScreen"),
                    jni_sig!("()Ljava/lang/String;"),
                    &[],
                )?
                .l()?;
            let said = env.cast_local::<JString>(said)?;
            said.try_to_string(env)
        })
    });
    asked.unwrap_or_else(|error| error.to_string())
}

fn permission(name: &str) -> Permission {
    match name {
        "camera" => Permission::Camera,
        "microphone" => Permission::Microphone,
        "location" => Permission::Location,
        "notifications" => Permission::Notifications,
        "blank" => Permission::other(" "),
        _ => Permission::other("android.permission.READ_CONTACTS"),
    }
}

/// Asks for all the permissions that `names` holds in one go.
fn ask(echo: &Bridge, names: &str) {
    for name in names.split(' ') {
        let (told, asked) = (echo.clone(), String::from(name));
        permissions::request(permission(name), move |answer| {
            say(&told, &format!("{asked} got {answer:?}"));
        });
    }
}

fn follow(echo: &Bridge, name: &str) {
    let (told, followed) = (echo.clone(), String::from(name));
    let state = permissions::state(permission(name));
    RenderEffect::new(move || say(&told, &format!("{followed} is {:?}", state.get())));
}

/// Makes calls, each in the reply to the one before it.
fn chain(echo: &Bridge, calls: usize) {
    let next = echo.clone();
    echo.call("echo", &[], move |reply| {
        if calls > 1 {
            chain(&next, calls - 1);
        } else {
            report(&next, &reply);
        }
    });
}

/// Receives pictures more slowly than they come, and says how many did not.
fn watch(echo: &Bridge, count: &str) {
    let mut pictures = echo.receiver("pictures", 3);
    let told = echo.clone();
    let done = channel(move |text: String| say(&told, &text));
    thread::spawn(move || {
        let mut received = 0;
        let end = loop {
            match pictures.recv(Duration::from_secs(2)) {
                Ok(_) => received += 1,
                Err(end) => break end,
            }
            thread::sleep(Duration::from_millis(100));
        };
        let dropped = pictures.dropped();
        done.send(format!("{received} and {dropped}: {end:?}"))
    });
    echo.call("flood", count.as_bytes(), |_| {});
}
