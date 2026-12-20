use smudge::core::channel::channel;
use smudge::prelude::*;
use smudge::widgets::progress;

fn export_report(
    cancelled: Arc<AtomicBool>,
    share: RwSignal<Option<f32>>,
    busy: RwSignal<bool>,
    status: RwSignal<String>,
) -> UiSender<Export> {
    channel(move |event: Export| {
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        match event {
            Export::Progress(chunk) => share.set(Some(chunk)),
            Export::Done(message) => {
                share.set(Some(1.0));
                busy.set(false);
                status.set(message);
            }
        }
    })
}

fn export_view(path: String) -> Element<Panel> {
    let share = RwSignal::new(None::<f32>);
    let busy = RwSignal::new(true);
    let status = RwSignal::new(format!("Exporting {path}"));
    let cancelled = Arc::new(AtomicBool::new(false));

    let report = export_report(cancelled.clone(), share.clone(), busy.clone(), status.clone());
    spawn_export(path, report, cancelled.clone());

    let halt = cancelled.clone();
    let cancelled_status = status.clone();
    let cancelled_share = share.clone();
    let cancelled_busy = busy.clone();
    column()
        .gap(12.0)
        .child(progress(move || share.get()).accessible_label("Export progress"))
        .child(label(move || status.get()))
        .child(
            button("Cancel")
                .disabled(move || !busy.get())
                .on_press(move || {
                    halt.store(true, Ordering::Relaxed);
                    cancelled_share.update(|share| *share = share.or(Some(0.0)));
                    cancelled_busy.set(false);
                    cancelled_status.set(String::from("Cancelled"));
                }),
        )
}
