//! Checks machine load readings, report completeness and publication failures.

use std::fs;
use std::io::{self, Write};

use super::{
    Args, Backend, FrameRecord, FrameStats, RendererArg, RepaintMode, RepeatRun, Scene, busy_share,
    process_ticks, publish_report, write_report,
};
use crate::process::{MachineSample, Sample};

fn machine(busy: u64, total: u64) -> MachineSample {
    MachineSample {
        load1: None,
        busy_ticks: Some(busy),
        total_ticks: Some(total),
        package_energy_uj: None,
        package_energy_range_uj: None,
    }
}

fn process(cpu_time_s: f64) -> Sample {
    Sample {
        peak_rss_kb: None,
        cpu_time_s: Some(cpu_time_s),
    }
}

#[test]
fn process_time_converts_to_the_machine_counters_unit() {
    assert_eq!(process_ticks(process(1.20), process(2.04)), Some(84));
}

#[test]
fn other_busy_share_leaves_out_the_process_own_ticks() {
    let (start, end) = (machine(1_000, 10_000), machine(2_300, 11_355));
    let whole = busy_share(start, end, 0).expect("a share");
    let others = busy_share(start, end, 84).expect("a share");
    assert!((whole - 1_300.0 / 1_355.0).abs() < 1e-12);
    assert!((others - 1_216.0 / 1_355.0).abs() < 1e-12);
}

#[test]
fn other_busy_share_never_goes_below_zero() {
    // The process counter and the machine counters are read a moment apart,
    // so the process can show a tick the machine has not counted yet.
    let share = busy_share(machine(0, 0), machine(3, 40), 4).expect("a share");
    assert_eq!(share, 0.0);
}

#[test]
fn busy_share_is_unknown_without_elapsed_ticks() {
    assert_eq!(busy_share(machine(5, 50), machine(5, 50), 0), None);
}

fn window_run(repeat: u32, frames: &[u32]) -> RepeatRun {
    RepeatRun {
        records: frames
            .iter()
            .map(|&frame| FrameRecord {
                repeat,
                frame,
                stats: FrameStats::default(),
                raster_us: 0.0,
                gpu: None,
                raster_pixels: None,
                present: None,
                latency_us: None,
                surface: (320, 200),
                allocations: 0,
            })
            .collect(),
        start: Sample::default(),
        end: Sample::default(),
        machine_start: MachineSample::default(),
        machine_end: MachineSample::default(),
        mount: None,
    }
}

fn with_previous_report(name: &str, check: impl FnOnce(&Args)) {
    let dir = std::env::temp_dir().join(format!("bench-{}-{name}", std::process::id()));
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&dir).expect("private output directory");
    let args = Args {
        scene: Scene::by_key("s2").expect("static scene"),
        mode: RepaintMode::Damage,
        backend: Backend::Window,
        renderer: RendererArg::Cpu,
        warmup: 0,
        frames: 2,
        repeats: 2,
        scale: 1.0,
        label: String::new(),
        out: dir.join("saved.jsonl"),
    };
    fs::write(&args.out, b"previous").expect("seed previous report");
    check(&args);
    fs::remove_file(&args.out).expect("report still exists");
    fs::remove_dir(dir).expect("nothing left from publication");
}

#[test]
fn report_rejects_interrupted_or_misnumbered_window_runs() {
    with_previous_report("interrupt", |args| {
        for (runs, repeat, counts) in [
            (
                vec![window_run(0, &[0]), window_run(1, &[])],
                0,
                Some((2, 1)),
            ),
            (
                vec![window_run(0, &[0, 1]), window_run(1, &[])],
                1,
                Some((2, 0)),
            ),
            (vec![window_run(0, &[0, 1])], 1, Some((2, 1))),
            (
                vec![window_run(0, &[0, 1]), window_run(1, &[0, 0])],
                1,
                None,
            ),
            (
                vec![window_run(0, &[1, 0]), window_run(1, &[0, 1])],
                0,
                None,
            ),
            (
                vec![window_run(0, &[0, 1]), window_run(0, &[0, 1])],
                1,
                None,
            ),
        ] {
            let error = publish_report(&args.out, |out| write_report(out, args, runs, None))
                .expect_err("the measurements are incomplete")
                .to_string();
            let detail = error
                .split_once(&format!("repeat {repeat}"))
                .expect("repeat index in diagnostic")
                .1;
            if let Some((expected, observed)) = counts {
                assert!(
                    detail.contains(&expected.to_string())
                        && detail.contains(&observed.to_string()),
                    "{error}"
                );
            }
            assert_eq!(fs::read(&args.out).expect("previous report"), b"previous");
        }
    });
}

struct FailingOutput<'a> {
    file: &'a mut dyn Write,
    fail_flush: bool,
}

impl Write for FailingOutput<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.fail_flush {
            self.file.write(buf)
        } else {
            Err(io::Error::other("injected write failure"))
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::other("injected flush failure"))
    }
}

#[test]
fn report_survives_write_and_final_flush_errors() {
    with_previous_report("io", |args| {
        for fail_flush in [false, true] {
            let runs = vec![window_run(0, &[0, 1]), window_run(1, &[0, 1])];
            let error = publish_report(&args.out, |file| {
                write_report(&mut FailingOutput { file, fail_flush }, args, runs, None)
            })
            .expect_err("the writer failed")
            .to_string();
            let failure = if fail_flush {
                "injected flush failure"
            } else {
                "injected write failure"
            };
            assert!(
                error.contains(failure) && error.contains("saved.jsonl"),
                "{error}"
            );
            assert_eq!(fs::read(&args.out).expect("previous report"), b"previous");
        }
    });
}

#[cfg(unix)]
#[test]
fn report_survives_failure_to_rename_a_completed_output() {
    with_previous_report("replace", |args| {
        let dir = args.out.parent().expect("output directory");
        let error = publish_report(&args.out, |out| {
            out.write_all(b"completed")?;
            out.flush()?;
            let staged = fs::read_dir(dir)?
                .map(|entry| entry.expect("directory entry").path())
                .find(|path| path != &args.out)
                .expect("new output beside the previous report");
            fs::remove_file(staged)?;
            Ok(1)
        })
        .expect_err("replacement source disappeared")
        .to_string();
        assert!(error.contains("saved.jsonl"), "{error}");
        assert_eq!(fs::read(&args.out).expect("previous report"), b"previous");
    });
}

#[test]
fn report_writers_can_finish_in_either_order_without_mixing_outputs() {
    with_previous_report("writers", |args| {
        publish_report(&args.out, |first| {
            first.write_all(b"first ")?;
            first.flush()?;
            assert_eq!(fs::read(&args.out)?, b"previous");
            publish_report(&args.out, |second| {
                second.write_all(b"second")?;
                second.flush()?;
                Ok(1)
            })
            .expect("second writer finishes");
            assert_eq!(fs::read(&args.out)?, b"second");
            first.write_all(b"finished")?;
            first.flush()?;
            Ok(1)
        })
        .expect("first writer finishes later");
        assert_eq!(fs::read(&args.out).expect("last report"), b"first finished");
    });
}

#[cfg(unix)]
#[test]
fn report_rechecks_a_destination_that_became_a_link_during_writing() {
    with_previous_report("late-link", |args| {
        let prior = args.out.with_extension("prior");
        let error = publish_report(&args.out, |out| {
            out.write_all(b"replacement")?;
            out.flush()?;
            fs::rename(&args.out, &prior)?;
            std::os::unix::fs::symlink(&prior, &args.out)?;
            Ok(1)
        })
        .expect_err("must refuse the new link")
        .to_string();
        assert!(error.contains("saved.jsonl"), "{error}");
        assert_eq!(fs::read_link(&args.out).expect("link retained"), prior);
        assert_eq!(fs::read(&prior).expect("prior retained"), b"previous");
        fs::remove_file(prior).expect("remove target");
    });
}

#[test]
fn report_refuses_another_writers_staging_name_even_on_error() {
    with_previous_report("reserved", |args| {
        let ordinary = args.out.with_file_name(".smudge-bench-local-0.tmp");
        for fail in [true, false] {
            let result = publish_report(&ordinary, |first| {
                first.write_all(b"first")?;
                let staged = fs::read_dir(ordinary.parent().expect("directory"))?
                    .map(|entry| entry.expect("directory entry").path())
                    .find(|path| path != &args.out && path != &ordinary)
                    .expect("first writer staged its report");
                let second = publish_report(&staged, |other| {
                    other.write_all(b"second")?;
                    Ok(1)
                });
                let error = second.expect_err("a live stage belongs to its writer");
                assert!(error.to_string().contains("reserved"), "{error}");
                if fail {
                    return Err(io::Error::other("first writer failed"));
                }
                Ok(1)
            });
            if fail {
                assert!(result.is_err() && !ordinary.exists());
            } else {
                result.expect("ordinary temporary name is not reserved");
                assert_eq!(fs::read(&ordinary).expect("completed report"), b"first");
                fs::remove_file(&ordinary).expect("remove completed report");
            }
        }
    });
}

#[cfg(unix)]
#[test]
fn report_never_publishes_or_cleans_up_a_replaced_stage() {
    with_previous_report("foreign", |args| {
        for fail in [false, true] {
            let mut foreign = None;
            let result = publish_report(&args.out, |first| {
                first.write_all(b"first")?;
                let staged = fs::read_dir(args.out.parent().expect("directory"))?
                    .map(|entry| entry.expect("directory entry").path())
                    .find(|path| path != &args.out)
                    .expect("first writer staged its report");
                fs::remove_file(&staged)?;
                fs::write(&staged, b"foreign")?;
                foreign = Some(staged);
                if fail {
                    return Err(io::Error::other("first writer failed"));
                }
                Ok(1)
            });
            result.expect_err("the stage was replaced");
            let path = foreign.expect("other file exists");
            assert_eq!(fs::read(&path).expect("other file retained"), b"foreign");
            assert_eq!(fs::read(&args.out).expect("previous report"), b"previous");
            fs::remove_file(path).expect("remove foreign file");
        }
    });
}

fn scripted_window_args(scene: &'static str, frames: u32) -> Args {
    Args {
        scene: Scene::by_key(scene).expect("static benchmark scene"),
        mode: RepaintMode::Damage,
        backend: Backend::Window,
        renderer: RendererArg::Cpu,
        warmup: 0,
        frames,
        repeats: 1,
        scale: 1.0,
        label: String::new(),
        out: "unused-window-report.jsonl".into(),
    }
}

fn synthetic_present(app: &smudge_core::app::App) -> smudge_platform::PresentStats {
    let (surface_width, surface_height) = app.surface_size();
    smudge_platform::PresentStats {
        surface_width,
        surface_height,
        renderer: "cpu",
        ..smudge_platform::PresentStats::default()
    }
}

fn no_samples() -> (Sample, MachineSample) {
    (Sample::default(), MachineSample::default())
}

#[test]
fn a_one_frame_window_sample_observes_the_scene_click_not_startup() {
    let args = scripted_window_args("s9", 1);
    let (runs, _) = super::run_window_through(
        &args,
        super::allocations::count,
        no_samples,
        |options, build, mut before, mut after| {
            let mut app = smudge_core::app::App::new(super::app_config(&args), build);
            assert!(options.on_frame.is_none() && options.on_event.is_none());
            assert!(options.frame_limit.is_none());
            app.frame();
            before(0, &mut app);
            app.frame();
            assert!(after(0, app.stats(), Some(synthetic_present(&app))).is_break());
            assert!(
                app.semantics_nodes().iter().any(|node| {
                    node.role == smudge_core::semantics::Role::TextInput && node.focused
                }),
                "the scripted click focused the field"
            );
            Ok(())
        },
    )
    .expect("synthetic window run");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].records.len(), 1);
    assert!(
        runs[0].records[0].latency_us.is_some(),
        "step zero clicked the field"
    );
}

#[test]
fn only_measured_injections_report_latency_on_either_backend() {
    for (scene, has_latency) in [("s2", false), ("s5", true), ("s9", true)] {
        let mut args = scripted_window_args(scene, 2);
        args.warmup = 1;
        let (window, _) = super::run_window_through(
            &args,
            super::allocations::count,
            no_samples,
            |_, build, mut before, mut after| {
                let mut app = smudge_core::app::App::new(super::app_config(&args), build);
                app.frame();
                for step in 0..3 {
                    before(step, &mut app);
                    app.frame();
                    assert_eq!(
                        after(step, app.stats(), Some(synthetic_present(&app))).is_break(),
                        step == 2
                    );
                }
                Ok(())
            },
        )
        .expect("synthetic window run");
        args.backend = Backend::Headless;
        let (headless, _) = super::run_headless(&args, 0).expect("offscreen CPU run");
        for records in [&window[0].records, &headless.records] {
            assert_eq!(records.len(), 2);
            for (index, record) in records.iter().enumerate() {
                assert_eq!(record.frame, index as u32);
                assert_eq!(record.latency_us.is_some(), has_latency, "{scene}");
            }
        }
    }
}

#[test]
fn a_window_sample_excludes_startup_and_between_step_allocations() {
    let mut args = scripted_window_args("s2", 2);
    args.warmup = 1;
    args.repeats = 2;
    let counter = std::rc::Rc::new(std::cell::Cell::new(100u64));
    let read_count = counter.clone();
    let sample_count = counter.clone();
    let samples = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded = samples.clone();
    let (runs, _) = super::run_window_through(
        &args,
        move || read_count.get(),
        move || {
            let reading = sample_count.get();
            recorded.borrow_mut().push(reading);
            sample_count.set(reading + 7);
            (
                Sample {
                    peak_rss_kb: Some(reading),
                    ..Sample::default()
                },
                MachineSample::default(),
            )
        },
        |_, build, mut before, mut after| {
            let mut app = smudge_core::app::App::new(super::app_config(&args), build);
            app.frame();
            counter.set(counter.get() + 50);
            for step in 0..6 {
                counter.set(counter.get() + 100);
                before(step, &mut app);
                app.frame();
                counter.set(counter.get() + step + 1);
                assert_eq!(
                    after(step, app.stats(), Some(synthetic_present(&app))).is_break(),
                    step == 5
                );
            }
            Ok(())
        },
    )
    .expect("synthetic window run");
    let measured: Vec<_> = runs
        .iter()
        .flat_map(|run| &run.records)
        .map(|r| (r.repeat, r.frame, r.allocations))
        .collect();
    assert_eq!(measured, [(0, 0, 2), (0, 1, 3), (1, 0, 5), (1, 1, 6)]);
    let expected = [250, 463, 570, 792];
    assert_eq!(samples.borrow().as_slice(), &expected);
    let bounds: Vec<_> = runs
        .iter()
        .map(|run| (run.start.peak_rss_kb, run.end.peak_rss_kb))
        .collect();
    assert_eq!(bounds, [(Some(250), Some(463)), (Some(570), Some(792))]);
}

#[test]
fn each_window_repeat_resets_the_scene_at_script_step_zero() {
    let mut args = scripted_window_args("s9", 2);
    args.warmup = 1;
    args.repeats = 2;
    let (runs, _) = super::run_window_through(
        &args,
        super::allocations::count,
        no_samples,
        |_, build, mut before, mut after| {
            let mut app = smudge_core::app::App::new(super::app_config(&args), build);
            app.frame();
            let mut text = Vec::new();
            for step in 0..6 {
                before(step, &mut app);
                app.frame();
                assert_eq!(
                    after(step, app.stats(), Some(synthetic_present(&app))).is_break(),
                    step == 5
                );
                let field = app
                    .semantics_nodes()
                    .into_iter()
                    .find(|node| {
                        node.role == smudge_core::semantics::Role::TextInput && node.focused
                    })
                    .expect("the scene's input holds focus");
                text.push(field.value.expect("the scene's field exposes its text"));
            }
            assert_eq!(text, ["", "b", "bc", "", "b", "bc"]);
            Ok(())
        },
    )
    .expect("two synthetic repeats");
    assert_eq!(runs.len(), 2);
    for (repeat, run) in runs.iter().enumerate() {
        assert_eq!(run.records.len(), 2);
        for (frame, record) in run.records.iter().enumerate() {
            assert_eq!(
                (record.repeat as usize, record.frame as usize),
                (repeat, frame)
            );
            assert!(record.latency_us.is_some());
        }
    }
}

#[derive(Copy, Clone)]
enum MalformedWindow {
    NoFinalPresent,
    DuplicatePresent,
    OutOfOrder,
    EarlyClose,
    DuplicateStep,
}

#[test]
fn a_malformed_window_sequence_cannot_publish_a_partial_report() {
    use MalformedWindow::*;
    for (name, issue, message) in [
        (
            "no-final-present",
            NoFinalPresent,
            "repeat 0 script step 1 did not present",
        ),
        (
            "duplicate-present",
            DuplicatePresent,
            "frame attempt 0 had no scripted step",
        ),
        (
            "out-of-order-present",
            OutOfOrder,
            "expected frame attempt 0, observed 1",
        ),
        (
            "early-close",
            EarlyClose,
            "window closed after 1 of 2 scripted steps",
        ),
        (
            "duplicate-step",
            DuplicateStep,
            "unexpected script step 0; expected 0",
        ),
    ] {
        with_previous_report(name, |existing| {
            let mut args = scripted_window_args("s2", 2);
            args.out.clone_from(&existing.out);
            let run = super::run_window_through(
                &args,
                super::allocations::count,
                no_samples,
                |_, build, mut before, mut after| {
                    let mut app = smudge_core::app::App::new(super::app_config(&args), build);
                    app.frame();
                    before(0, &mut app);
                    if matches!(issue, DuplicateStep) {
                        before(0, &mut app);
                    }
                    app.frame();
                    let present = Some(synthetic_present(&app));
                    if matches!(issue, OutOfOrder | DuplicateStep) {
                        let step = if matches!(issue, OutOfOrder) { 1 } else { 0 };
                        assert!(after(step, app.stats(), present).is_break());
                    } else {
                        assert!(after(0, app.stats(), present).is_continue());
                        match issue {
                            NoFinalPresent => {
                                before(1, &mut app);
                                app.frame();
                                assert!(after(1, app.stats(), None).is_break());
                            }
                            DuplicatePresent => {
                                assert!(after(0, app.stats(), present).is_break());
                            }
                            EarlyClose => {}
                            _ => unreachable!(),
                        }
                    }
                    Ok(())
                },
            );
            let error = match run {
                Ok((runs, adapter)) => {
                    let _ = publish_report(&args.out, |out| {
                        write_report(out, &args, runs, adapter.as_ref())
                    });
                    panic!("bad window capture should fail before publication");
                }
                Err(error) => error,
            };
            assert!(error.contains(message), "{error}");
            assert_eq!(fs::read(&args.out).expect("previous report"), b"previous");
        });
    }
}

#[test]
fn an_interrupted_window_run_reports_measured_counts_for_its_actual_repeat() {
    let mut args = scripted_window_args("s2", 2);
    args.warmup = 1;
    args.repeats = 2;
    let actual = [0, 4, 5].map(|steps| {
        let result = super::run_window_through(
            &args,
            super::allocations::count,
            no_samples,
            |_, build, mut before, mut after| {
                let mut app = smudge_core::app::App::new(super::app_config(&args), build);
                app.frame();
                for step in 0..steps {
                    before(step, &mut app);
                    app.frame();
                    assert!(after(step, app.stats(), Some(synthetic_present(&app))).is_continue());
                }
                Ok(())
            },
        );
        match result {
            Ok(_) => panic!("window unexpectedly completed after {steps} steps"),
            Err(error) => error,
        }
    });
    for (error, (repeat, observed)) in actual.iter().zip([(0, 0), (1, 0), (1, 1)]) {
        assert!(
            error.contains(&format!(
                "repeat {repeat}: expected 2 frames, observed {observed}"
            )),
            "{actual:?}"
        );
    }
}

#[test]
fn a_platform_error_keeps_its_cause_and_the_interrupted_repeat_counts() {
    let mut args = scripted_window_args("s2", 2);
    args.warmup = 1;
    args.repeats = 2;
    let actual = [false, true].map(|started| {
        let result = super::run_window_through(
            &args,
            super::allocations::count,
            no_samples,
            |_, build, mut before, mut after| {
                if started {
                    let mut app = smudge_core::app::App::new(super::app_config(&args), build);
                    app.frame();
                    for step in 0..5 {
                        before(step, &mut app);
                        app.frame();
                        assert!(
                            after(step, app.stats(), Some(synthetic_present(&app))).is_continue()
                        );
                    }
                    before(5, &mut app);
                }
                Err(super::PlatformError::ClearColor)
            },
        );
        match result {
            Err(error) => error,
            Ok(_) => panic!("the synthetic platform failure cannot publish"),
        }
    });
    let cause = super::PlatformError::ClearColor.to_string();
    assert_eq!(actual[0], cause);
    assert!(actual[1].starts_with(&cause), "{actual:?}");
    assert!(
        actual[1].contains("repeat 1: expected 2 frames, observed 1"),
        "{actual:?}"
    );
}

#[test]
fn a_single_scripted_window_frame_has_a_nonempty_energy_span() {
    let args = scripted_window_args("s9", 1);
    let mut run = window_run(0, &[0]);
    run.machine_start.package_energy_uj = Some(25);
    run.machine_start.package_energy_range_uj = Some(1_000);
    run.machine_end.package_energy_uj = Some(100);
    let mut bytes = Vec::new();
    write_report(&mut bytes, &args, vec![run], None).expect("report");
    let report = String::from_utf8(bytes).expect("UTF-8 report");
    assert!(report.contains(r#""energy_per_frame_uj":75"#), "{report}");
}

#[test]
fn unknown_raster_area_is_not_serialized_as_application_damage() {
    let mut run = window_run(0, &[0]);
    let record = &mut run.records[0];
    record.stats.damage_pixels = 1_920;
    let line = super::frame_line(record);
    assert!(line.contains(r#""damage_pixels":1920"#), "{line}");
    assert!(line.contains(r#""raster_pixels":null"#), "{line}");
}

#[test]
fn a_full_gpu_report_keeps_raster_area_separate_from_damage_and_copy() {
    let mut run = window_run(0, &[0]);
    let frame = &mut run.records[0];
    frame.stats.damage_pixels = 1_920;
    frame.raster_pixels = Some(2_073_600);
    frame.surface = (1920, 1080);
    frame.present = Some(smudge_platform::PresentStats {
        surface_width: 1920,
        surface_height: 1080,
        renderer: "gpu",
        ..smudge_platform::PresentStats::default()
    });
    let line = super::frame_line(frame);
    assert!(line.contains(r#""damage_pixels":1920"#), "{line}");
    assert!(
        line.contains(r#""raster_pixels":2073600,"bytes_copied":0"#),
        "{line}"
    );
}

#[test]
fn delayed_coverage_stays_with_the_same_frame_including_the_last() {
    let mut args = scripted_window_args("s2", 2);
    args.warmup = 1;
    args.repeats = 2;
    let mut capture = super::WindowCapture::new(&args).expect("capture");
    let metrics = FrameStats::default();
    let present = smudge_platform::PresentStats::default();
    let areas = [Some(99), Some(6), Some(48), Some(999), Some(0), Some(17)];
    let mut published = Some(192);
    let mut allocations = 100;

    for (step, area) in areas.into_iter().enumerate() {
        capture.attach_present_coverage(|| published);
        assert_eq!(
            capture.begin(step as u64, || allocations, no_samples),
            Some((step % 3) as u64)
        );
        allocations += 7;
        assert_eq!(
            capture
                .complete(
                    step as u64,
                    &metrics,
                    Some(present),
                    allocations,
                    Some(10.0),
                    no_samples,
                )
                .is_break(),
            step == 5
        );
        published = area;
        allocations += 3;
    }
    capture.attach_present_coverage(|| published);
    let actual: Vec<_> = capture
        .finish()
        .expect("complete run")
        .into_iter()
        .flat_map(|run| run.records)
        .map(|record| {
            (
                record.repeat,
                record.frame,
                record.raster_pixels,
                record.allocations,
            )
        })
        .collect();
    assert_eq!(
        actual,
        [
            (0, 0, Some(6), 7),
            (0, 1, Some(48), 7),
            (1, 0, Some(0), 7),
            (1, 1, Some(17), 7)
        ]
    );
}

#[cfg(feature = "gpu")]
#[test]
fn a_headless_gpu_frame_reports_the_parts_of_its_raster_time() {
    let mut args = scripted_window_args("s30", 3);
    args.backend = Backend::Headless;
    args.renderer = RendererArg::Gpu;
    let run = match super::run_headless(&args, 0) {
        Ok((run, _)) => run,
        Err(reason) => {
            eprintln!("skipping: {reason}");
            return;
        }
    };
    assert_eq!(run.records.len(), 3);
    for record in &run.records {
        let gpu = record.gpu.expect("the parts");
        assert!(gpu.encode_us > 0.0 && gpu.submit_us > 0.0 && gpu.wait_us > 0.0);
        let parts = gpu.views_us + gpu.encode_us + gpu.submit_us + gpu.wait_us;
        assert!(parts <= record.raster_us, "{parts} {}", record.raster_us);
    }
}

#[test]
fn a_cpu_frame_reports_no_parts_of_a_gpu_frame() {
    let mut args = scripted_window_args("s30", 1);
    args.backend = Backend::Headless;
    args.renderer = RendererArg::Cpu;
    let (run, _) = super::run_headless(&args, 0).expect("a run");
    let line = super::frame_line(&run.records[0]);
    for part in ["views", "encode", "submit", "wait"] {
        assert!(line.contains(&format!(r#""gpu_{part}_us":null"#)), "{line}");
    }
}
