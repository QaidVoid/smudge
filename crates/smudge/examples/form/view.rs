use smudge::prelude::*;

/// The form window’s initial logical size.
pub(super) const WINDOW_SIZE: Size = Size {
    width: 380.0,
    height: 455.0,
};
/// The background color behind the form.
pub(super) const CLEAR: Color = Color::rgb(16, 17, 21);

fn form_input(value: RwSignal<String>) -> Element<TextInput> {
    text_input(value)
        .height(px(32.0))
        .padding_xy(Size {
            width: 8.0,
            height: 6.0,
        })
        .border(1.0)
        .border_color(ColorToken::BORDER)
}

/// The plan the form's radio group picks.
#[derive(Clone, PartialEq)]
enum Plan {
    Free,
    Pro,
}

/// Returns the name `plan` shows.
fn plan_name(plan: &Plan) -> &'static str {
    match plan {
        Plan::Free => "Free",
        Plan::Pro => "Pro",
    }
}

#[derive(Clone)]
struct FormState {
    name: RwSignal<String>,
    email: RwSignal<String>,
    plan: RwSignal<Plan>,
    submitted: RwSignal<String>,
}

impl FormState {
    fn preview(&self) -> String {
        let name = self.name.get();
        let email = self.email.get();
        if name.is_empty() && email.is_empty() {
            String::from("Type a name and an email")
        } else {
            let chosen = self.plan.get();
            format!(
                "Preview: {name} <{email}> on the {} plan",
                plan_name(&chosen)
            )
        }
    }

    fn email_error(&self) -> String {
        self.email.with(|email| {
            if email.is_empty()
                || email.split_once('@').is_some_and(|(name, host)| {
                    !name.is_empty() && !host.is_empty() && !host.contains('@')
                })
            {
                String::new()
            } else {
                String::from("Enter an email address with @")
            }
        })
    }

    fn submit(&self) {
        let chosen = self.plan.get();
        self.submitted.set(format!(
            "Submitted {} <{}> on the {} plan",
            self.name.get(),
            self.email.get(),
            plan_name(&chosen),
        ));
    }
}

/// Builds the form with the given two-way input bindings.
pub(super) fn form(name: RwSignal<String>, email: RwSignal<String>) -> impl IntoElement {
    let state = FormState {
        name,
        email,
        plan: RwSignal::new(Plan::Free),
        submitted: RwSignal::new(String::new()),
    };
    let validate = state.clone();
    let preview = state.clone();
    let submit = state.clone();

    column()
        .padding(px(24.0))
        .gap(Size {
            width: 0.0,
            height: 12.0,
        })
        .align_items(Align::Start)
        .width(pct(100.0))
        .child(field("Name", form_input(state.name)).width(pct(100.0)))
        .child(
            field("Email", form_input(state.email))
                .hint("Use an address where we can reach you")
                .error(move || validate.email_error())
                .width(pct(100.0)),
        )
        .child(separator())
        .child(
            radio_group(state.plan)
                .option(Plan::Free, "Free")
                .option(Plan::Pro, "Pro")
                .accessible_label("Plan"),
        )
        .child(button("Submit").primary().on_press(move || submit.submit()))
        .child(label(move || preview.preview()))
        .child(label(move || match state.submitted.get().as_str() {
            "" => String::from("Nothing submitted yet"),
            text => text.to_owned(),
        }))
        .child(hyperlink("Compare the plans", || {
            // Opening a URL is a service of the platform, which
            // phones get through the platform layer. On the desktop,
            // the app asks the system's opener itself, which hands
            // back the opener process for the app to keep or reap:
            #[cfg(target_os = "linux")]
            let _ = std::process::Command::new("xdg-open")
                .arg("https://smudge.example/plans")
                .spawn();
        }))
}
