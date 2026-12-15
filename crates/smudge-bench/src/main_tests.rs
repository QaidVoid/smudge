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
