//! Mirrors docs/guide/android.md: its Rust samples, held as modules.
//!
//! Every ```rust block of the page appears here exactly as the page
//! shows it, reindented one level inside the wrapper each block needs.
//! The page is the source of truth: change it here and there together.
//! The allows hold what page text may carry without a compiler's
//! blessing, so page edits trip this check only for real API drift.
#![allow(dead_code)]
#![allow(unreachable_pub, reason = "samples stay as the page shows them")]

mod my_app {
    use smudge::prelude::*;

    smudge::android_main!(main);

    pub fn main() -> Result<(), PlatformError> {
        run_view(
            WindowOptions::new("My app", Size::new(320.0, 160.0)),
            (),
            |_| label("Hello").into_any(),
        )
    }
}

mod life {
    use smudge::core::reactive::RenderEffect;
    use smudge::core::window::{self, Activity};
    use smudge::prelude::*;

    fn save_when_hidden(draft: RwSignal<String>, save: impl Fn(&str) + 'static) {
        RenderEffect::new(move || {
            if window::activity() == Activity::Stopped {
                draft.with(|draft| save(draft));
            }
        });
    }
}

mod process_death {
    use smudge::core::app::{on_save_state, restored_state};
    use smudge::prelude::*;

    const VERSION: u8 = 1;

    fn notes(text_of: impl Fn(u8) -> String) -> impl IntoElement {
        let id = match restored_state().as_deref() {
            Some([VERSION, id]) => *id,
            _ => 0,
        };
        on_save_state(move || vec![VERSION, id]);
        let page = column()
            .child(text_area(RwSignal::new(text_of(id))).restore_key(format!("note-{id}")));
        scroll(page).restore_key(format!("page-{id}"))
    }
}

mod late_load {
    use smudge::core::restore;
    use smudge::prelude::*;

    fn loaded(id: u8, from_disk: String, text: &RwSignal<String>) {
        if !restore::came_back(&format!("note-{id}")) {
            text.set(from_disk);
        }
    }
}

mod typing {
    use smudge::core::input::ImePurpose;
    use smudge::prelude::*;

    fn contact(email: RwSignal<String>, phone: RwSignal<String>) -> impl IntoElement {
        column()
            .child(text_input(email).purpose(ImePurpose::Email))
            .child(text_input(phone).purpose(ImePurpose::Phone))
    }
}

mod asking {
    use smudge::permissions::{self, Permission, PermissionState};
    use smudge::prelude::*;

    fn camera_page(start: impl Fn() + Clone + 'static) -> impl IntoElement {
        let camera = permissions::state(Permission::Camera);
        let settled = PermissionState::Denied { can_ask_again: false };
        let text = move || {
            let settled = camera.get() == settled;
            String::from(if settled { "Allow the camera" } else { "Take a picture" })
        };
        button(text).on_press(move || {
            let start = start.clone();
            permissions::request(Permission::Camera, move |answer| match answer {
                PermissionState::Granted => start(),
                PermissionState::Denied { can_ask_again: false } => permissions::open_settings(),
                _ => {}
            });
        })
    }
}

mod notifying {
    use smudge::notify::{self, Notification, NotifyError, Schedule};
    use smudge::permissions::{self, Permission};
    use smudge::prelude::*;

    /// What the app stores.
    #[derive(Clone, Copy)]
    struct Reminder {
        on: bool,
        hour: u8,
        minute: u8,
    }

    fn schedule(reminder: Reminder, problem: RwSignal<String>) {
        let note = Notification::new("daily", "Time to measure", "It takes two minutes.");
        let when = Schedule::Daily {
            hour: reminder.hour,
            minute: reminder.minute,
        };
        notify::schedule(note, when, move |answer| {
            let text = answer.err().as_ref().map(NotifyError::to_string);
            problem.set(text.unwrap_or_default());
        });
    }

    fn at_the_start(stored: Reminder, problem: RwSignal<String>) {
        if stored.on {
            schedule(stored, problem);
        }
    }

    fn when_the_person_changes_it(reminder: Reminder, problem: RwSignal<String>) {
        if reminder.on {
            permissions::request(Permission::Notifications, move |_| schedule(reminder, problem));
        } else {
            notify::cancel("daily");
            problem.set(String::new());
        }
    }

    fn follow_taps(page: RwSignal<&'static str>) {
        notify::on_tap(move |id| {
            if id == "daily" {
                page.set("measure");
            }
        });
    }
}

mod insets {
    use smudge::prelude::*;

    fn screen(form: impl IntoElement) -> impl IntoElement {
        column()
            .width(pct(100.0))
            .height(pct(100.0))
            .background(ColorToken::SURFACE)
            .safe_area_padding()
            .child(scroll(form).grow(1.0))
    }
}

mod back {
    use smudge::prelude::*;

    fn details(open: RwSignal<bool>) -> impl IntoElement {
        column()
            .child(label("Details"))
            .on_back(move || open.set(false))
    }
}

mod progress {
    use smudge::core::window;
    use smudge::prelude::*;

    fn sheet(content: impl IntoElement) -> impl IntoElement {
        panel().child(content).opacity(|| {
            let pulled = window::back_progress().map_or(0.0, |back| back.progress);
            1.0 - 0.5 * pulled
        })
    }
}

mod text_size {
    use smudge::core::text::{TextRole, text_scale};

    fn axis_label_size() -> f32 {
        text_scale().scaled(11.0, TextRole::Caption)
    }
}

mod links {
    use smudge::core::window;
    use smudge::prelude::*;
    use smudge::widgets::hyperlink;

    fn guide() -> impl IntoElement {
        let failed = RwSignal::new(String::new());
        let shown = failed.clone();
        let link = hyperlink("Read the guide", move || {
            let failed = failed.clone();
            window::open_url("https://example.com/guide", move |opened| {
                if let Err(error) = opened {
                    failed.set(error.to_string());
                }
            });
        });
        column().child(link).child(label(move || shown.get()))
    }
}

mod screen {
    use std::cell::Cell;

    use smudge::core::reactive::RenderEffect;
    use smudge::core::window;
    use smudge::prelude::*;

    fn keep_on(measuring: RwSignal<bool>) {
        let awake = Cell::new(None);
        RenderEffect::new(move || awake.set(measuring.get().then(window::inhibit_idle)));
    }
}

mod effects {
    use smudge::core::window::{self, Haptic};
    use smudge::prelude::*;

    fn save(store: impl Fn() -> bool + 'static) -> impl IntoElement {
        button("Save").on_press(move || {
            let effect = if store() { Haptic::Confirm } else { Haptic::Reject };
            window::haptic(effect);
        })
    }
}

mod own_files {
    use std::error::Error;
    use std::fs::{self, File};
    use std::path::PathBuf;

    use smudge::prelude::*;

    #[cfg(target_os = "android")]
    fn folder() -> Option<PathBuf> {
        Some(smudge::android::files_dir())
    }

    #[cfg(not(target_os = "android"))]
    fn folder() -> Option<PathBuf> {
        std::env::home_dir().map(|home| home.join(".my-app"))
    }

    pub fn main() -> Result<(), Box<dyn Error>> {
        let folder = folder().ok_or("there is no home directory")?;
        fs::create_dir_all(&folder)?;
        let notes = File::options()
            .read(true)
            .append(true)
            .create(true)
            .open(folder.join("notes.txt"))?;
        run_view(
            WindowOptions::new("Notes", Size::new(320.0, 160.0)),
            notes,
            |_| label("Notes").into_any(),
        )?;
        Ok(())
    }
}

mod backup {
    use std::fs;
    use std::path::{Path, PathBuf};

    use smudge::files::{self, Export, FileError, OpenResult, SaveResult};
    use smudge::prelude::*;

    const LARGEST: u64 = 10 * 1024 * 1024;

    fn backup(table: RwSignal<String>, folder: PathBuf) -> impl IntoElement {
        let told = RwSignal::new(String::new());
        let (saved, shared, opened) = (told.clone(), told.clone(), told.clone());
        let (to_save, to_share) = (table.clone(), table.clone());
        column()
            .hidden(|| !files::supported())
            .child(button("Export").on_press(move || {
                let told = saved.clone();
                files::save(export(&to_save), move |result| {
                    told.set(match result {
                        SaveResult::Saved => String::from("Saved"),
                        SaveResult::Failed(error) => error.to_string(),
                        _ => String::new(),
                    });
                });
            }))
            .child(button("Send").on_press(move || {
                let told = shared.clone();
                files::share(export(&to_share), move |error: FileError| {
                    told.set(error.to_string());
                });
            }))
            .child(button("Import").on_press(move || {
                let (table, told) = (table.clone(), opened.clone());
                let copy = folder.join("import.csv");
                files::open(&["text/*"], copy.clone(), LARGEST, move |result| {
                    told.set(match result {
                        OpenResult::Opened { name } => read(&copy, &table, &name),
                        OpenResult::Failed(error) => error.to_string(),
                        _ => String::new(),
                    });
                });
            }))
            .child(label(move || told.get()))
    }

    fn export(table: &RwSignal<String>) -> Export {
        Export::bytes("sleep.csv", "text/csv", table.get())
    }

    fn read(copy: &Path, table: &RwSignal<String>, name: &str) -> String {
        let text = fs::read_to_string(copy);
        let _ = fs::remove_file(copy);
        match text {
            Ok(text) => {
                table.set(text);
                format!("Opened {name}")
            }
            Err(_) => format!("{name} is no text"),
        }
    }
}

#[cfg(target_os = "android")]
mod light {
    use std::thread;
    use std::time::Duration;

    use smudge::android::bridge::{Reply, bridge};
    use smudge::core::channel::channel;
    use smudge::prelude::*;

    fn light() -> impl IntoElement {
        let text = RwSignal::new(String::from("Measuring"));
        let (failed, measured, shown) = (text.clone(), text.clone(), text);

        let light = bridge("com.example.light.Light");
        light.call("name", &[], move |reply| {
            if let Reply::Failed(reason) = reply {
                failed.set(reason);
            }
        });

        let mut samples = light.receiver("lux", 16);
        let result = channel(move |lux: f32| measured.set(format!("{lux:.0} lux")));
        thread::spawn(move || {
            let mut smooth = 0.0;
            while let Ok(sample) = samples.recv(Duration::MAX) {
                let lux = sample.try_into().map_or(0.0, f32::from_be_bytes);
                smooth += (lux - smooth) / 8.0;
                if result.send(smooth).is_err() {
                    break;
                }
            }
        });

        label(move || shown.get())
    }
}

#[cfg(target_os = "android")]
mod articles {
    use std::rc::Rc;

    use smudge::android::bridge::{HostedView, bridge, hosted_view};
    use smudge::prelude::*;

    fn articles() -> impl IntoElement {
        let pages = bridge("com.example.news.Pages");
        let articles: Rc<[HostedView]> = (1..=20)
            .map(|number| pages.view(&format!("article-{number}")))
            .collect();
        let count = articles.len();
        virtual_list(
            move || count,
            240.0,
            move |row| {
                hosted_view(&articles[row])
                    .width(pct(100.0))
                    .height(px(240.0))
            },
        )
    }
}

#[cfg(target_os = "android")]
mod banner {
    use smudge::android::bridge::{HostedView, hosted_view};
    use smudge::prelude::*;

    fn banner(ad: HostedView) -> impl IntoElement {
        hosted_view(&ad).width(px(320.0)).min_height(px(50.0))
    }
}

#[cfg(target_os = "android")]
mod covered {
    use smudge::android::bridge::{HostedView, bridge};

    fn ad() -> HostedView {
        bridge("com.example.news.Ads").view("banner").hide_when_covered()
    }
}

mod binary {
    use super::my_app;

    fn main() -> Result<(), smudge::prelude::PlatformError> {
        my_app::main()
    }
}
