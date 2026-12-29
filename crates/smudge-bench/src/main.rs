//! Measurement binary for the frame pipeline: scene suite and timing reports.
//!
//! One invocation runs one scene in one repaint mode on one backend, for a
//! fixed number of repeats of warmup and measured frames, and writes one JSON
//! Lines file with an environment header, one line per measured frame, and a
//! percentile summary per repeat and across repeats.
//!
//! See `README.md` in this crate for the scenes and the flags.

mod allocations;
mod process;
mod scenes;
mod stats;

use std::cell::RefCell;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use smudge_core::app::{App, AppConfig, FrameStats, RepaintMode};
use smudge_core::geometry::Color;
use smudge_core::theme::ColorScheme;
use smudge_core::window::WindowAttributes;
use smudge_cpu::CpuRenderer;
use smudge_platform::{
    PlatformError, PresentStats, PresentStatsHandle, RasterCoverage, RendererChoice, WindowOptions,
    run_with_frame_script,
};

use crate::process::{MachineSample, Sample, package_energy_between};
use crate::scenes::Scene;
use crate::stats::Percentiles;

/// The color the renderer fills the surface with. It must be opaque, because
/// presentation copies only the color channels. It is dark, so every run uses
/// the dark theme, whose text reads on it.
const CLEAR_COLOR: Color = Color::rgb(16, 17, 21);

/// Usage shared by `--help` and argument errors.
fn usage() -> String {
    let keys: Vec<_> = Scene::all().iter().map(|scene| scene.key).collect();
    format!(
        "usage: smudge-bench --scene {} [--mode damage|full] \
         [--backend headless|window] [--renderer cpu|gpu] \
         [--warmup 30] [--frames 300] [--repeats 3] [--scale 1.0] \
         [--label <text>] [--out <path>]",
        keys.join("|")
    )
}

/// What to measure and how.
struct Args {
    /// The scene to run.
    scene: &'static Scene,
    /// How much of the surface each frame repaints.
    mode: RepaintMode,
    /// Where the frames render.
    backend: Backend,
    /// Which renderer draws the frames.
    renderer: RendererArg,
    /// How many frames each repeat runs before the measured frames start.
    warmup: u32,
    /// How many frames each repeat records.
    frames: u32,
    /// How many times the scene runs.
    repeats: u32,
    /// The physical pixels per logical pixel of the headless surface. The
    /// window backend uses the window system's scale instead.
    scale: f32,
    /// A free-form name for the environment, recorded in the header.
    label: String,
    /// Where the report is written.
    out: PathBuf,
}

/// Which renderer a run asks for.
#[derive(Copy, Clone, PartialEq)]
enum RendererArg {
    /// The CPU renderer, the default.
    Cpu,
    /// The GPU renderer. Needs the bench's `gpu` build feature and, on the
    /// headless backend, an adapter.
    Gpu,
}

impl RendererArg {
    /// Returns the name the report records for the chosen renderer, which is
    /// also the default.
    fn name(self) -> &'static str {
        match self {
            RendererArg::Cpu => "cpu",
            RendererArg::Gpu => "gpu",
        }
    }

    /// Returns the window's renderer choice for this argument.
    fn choice(self) -> RendererChoice {
        match self {
            RendererArg::Cpu => RendererChoice::Cpu,
            RendererArg::Gpu => RendererChoice::Gpu,
        }
    }
}

/// Where the frames render.
#[derive(Copy, Clone, PartialEq)]
enum Backend {
    /// An [`App`] and a [`CpuRenderer`], with no window.
    Headless,
    /// A real window through the platform crate.
    Window,
}

impl Backend {
    /// The name the report records.
    fn name(self) -> &'static str {
        match self {
            Backend::Headless => "headless",
            Backend::Window => "window",
        }
    }
}

/// The name the report records for the repaint mode.
fn mode_name(mode: RepaintMode) -> &'static str {
    match mode {
        RepaintMode::Damage => "damage",
        RepaintMode::Full => "full",
    }
}

/// The GPU adapter that drew a run's frames, as the header records it.
///
/// A run without a GPU renderer records none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct AdapterRecord {
    /// The adapter's name, as its driver reports it.
    name: String,
    /// The graphics backend, in the backend's own lower case name.
    backend: String,
    /// The kind of device the adapter describes itself as.
    device_type: String,
}

#[cfg(feature = "gpu")]
impl From<smudge_platform::AdapterSummary> for AdapterRecord {
    fn from(summary: smudge_platform::AdapterSummary) -> AdapterRecord {
        AdapterRecord {
            name: summary.name,
            backend: String::from(summary.backend),
            device_type: String::from(summary.device_type),
        }
    }
}

/// One measured frame.
struct FrameRecord {
    /// The repeat the frame belongs to, from zero.
    repeat: u32,
    /// The frame within its repeat's measured span, from zero.
    frame: u32,
    /// The frame pipeline's timings and counts.
    stats: FrameStats,
    /// How long the renderer took, in microseconds.
    raster_us: f64,
    /// The parts of the raster time on the headless GPU renderer.
    gpu: Option<GpuTimes>,
    /// Distinct physical pixels drawn by the application renderer, if known.
    raster_pixels: Option<u64>,
    /// What the present did, on the window backend.
    present: Option<PresentStats>,
    /// The time from the scene's injection stamp to the end of rasterization
    /// when headless or presentation submission in a window, not scanout.
    latency_us: Option<f64>,
    /// The width and height of the rendered surface in physical pixels.
    surface: (u32, u32),
    /// How many allocations the frame made.
    allocations: u64,
}

impl FrameRecord {
    /// Returns the total CPU time of the frame's measured phases, in
    /// microseconds.
    ///
    /// The total is the sum of the recorded phases, so it counts the time the
    /// frame spent working and not the time it spent waiting. The wait for a
    /// free window buffer is recorded on its own and left out.
    fn total_us(&self) -> f64 {
        let s = &self.stats;
        let present_us = self.present.map_or(0.0, |p| us(p.present));
        us(s.flush)
            + us(s.layout)
            + us(s.paint)
            + us(s.list)
            + us(s.damage)
            + self.raster_us
            + present_us
    }
}

fn main() -> ExitCode {
    let args = match Args::parse() {
        Ok(Some(args)) => args,
        Ok(None) => return ExitCode::SUCCESS,
        Err(message) => {
            let _ = writeln!(io::stderr(), "smudge-bench: {message}");
            let _ = writeln!(io::stderr(), "{}", usage());
            return ExitCode::FAILURE;
        }
    };

    // The adapter the frames were drawn on, when the run had a GPU renderer.
    // Every repeat of a run draws on the same one, so the first is kept.
    let adapter_record: Option<AdapterRecord>;

    let repeat_runs = match args.backend {
        Backend::Headless => {
            let mut runs = Vec::with_capacity(args.repeats as usize);
            let mut adapter = None;
            for repeat in 0..args.repeats {
                match run_headless(&args, repeat) {
                    Ok((run, run_adapter)) => {
                        adapter = adapter.or(run_adapter);
                        runs.push(run);
                    }
                    Err(message) => {
                        let _ = writeln!(io::stderr(), "smudge-bench: {message}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            adapter_record = adapter;
            runs
        }
        Backend::Window => match run_window(&args) {
            Ok((runs, adapter)) => {
                adapter_record = adapter;
                runs
            }
            Err(error) => {
                let _ = writeln!(io::stderr(), "smudge-bench: the run failed: {error}");
                return ExitCode::FAILURE;
            }
        },
    };

    match publish_report(&args.out, |file| {
        write_report(file, &args, repeat_runs, adapter_record.as_ref())
    }) {
        Ok(count) => {
            let _ = writeln!(
                io::stderr(),
                "wrote {count} frames of scene {} to {}",
                args.scene.key,
                args.out.display(),
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            let _ = writeln!(io::stderr(), "smudge-bench: {error}");
            ExitCode::FAILURE
        }
    }
}

fn check_destination(path: &Path) -> io::Result<()> {
    if let Some(name) = path.file_name().and_then(|name| name.to_str())
        && let Some((pid, id)) = name
            .trim_end_matches([' ', '.'])
            .to_ascii_lowercase()
            .strip_prefix(".smudge-bench-")
            .and_then(|rest| rest.strip_suffix(".tmp"))
            .and_then(|ids| ids.split_once('-'))
        && [pid, id]
            .iter()
            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(io::Error::other("name reserved for a report in progress"));
    }

    match path.symlink_metadata() {
        Ok(meta) if !meta.is_file() => Err(io::Error::other(
            "expected a regular file, refusing links and special files",
        )),
        Ok(meta) if meta.permissions().readonly() => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the report is read-only",
        )),
        Ok(_) => OpenOptions::new().write(true).open(path).map(drop),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn check_stage(file: &File, staged: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let owned = file.metadata()?;
    let current = staged.symlink_metadata()?;
    if (owned.dev(), owned.ino()) != (current.dev(), current.ino()) {
        return Err(io::Error::other("the temporary report was replaced"));
    }
    Ok(())
}

/// Only a successful, flushed report may replace the previous directory entry.
fn publish_report(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<usize>,
) -> io::Result<usize> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let with_path = |error: io::Error| {
        io::Error::new(
            error.kind(),
            format!("cannot publish {}: {error}", path.display()),
        )
    };
    check_destination(path).map_err(with_path)?;
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
    let (staged, mut file) = loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let staged = path.with_file_name(format!(".smudge-bench-{}-{id}.tmp", std::process::id()));
        match options.open(&staged) {
            Ok(file) => break (staged, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(with_path(error)),
        }
    };
    let result = write(&mut file).and_then(|count| {
        file.sync_data()?;
        check_destination(path)?;
        Ok(count)
    });
    #[cfg(windows)]
    drop(file);
    let result = result
        .and_then(|count| {
            #[cfg(unix)]
            check_stage(&file, &staged)?;
            fs::rename(&staged, path)?;
            Ok(count)
        })
        .map_err(with_path);
    if result.is_err() {
        #[cfg(unix)]
        if check_stage(&file, &staged).is_err() {
            return result;
        }
        let _ = fs::remove_file(&staged);
    }
    result
}

fn write_report(
    file: &mut dyn Write,
    args: &Args,
    repeat_runs: Vec<RepeatRun>,
    adapter: Option<&AdapterRecord>,
) -> io::Result<usize> {
    for (repeat, run) in repeat_runs.iter().enumerate() {
        if run.records.len() != args.frames as usize {
            return Err(io::Error::other(format!(
                "repeat {repeat}: expected {} frames, observed {}",
                args.frames,
                run.records.len(),
            )));
        }
        for (frame, record) in run.records.iter().enumerate() {
            if record.repeat as usize != repeat || record.frame as usize != frame {
                return Err(io::Error::other(format!(
                    "expected repeat {repeat} frame {frame}, observed repeat {} frame {}",
                    record.repeat, record.frame,
                )));
            }
        }
    }
    let expected = args.repeats as usize;
    let observed = repeat_runs.len();
    if observed != expected {
        return Err(io::Error::other(format!(
            "repeat {}: expected {expected} repeats, observed {observed}",
            observed.min(expected),
        )));
    }
    let mut out = BufWriter::new(file);
    let surface = repeat_runs
        .iter()
        .find_map(|run| run.records.first())
        .map(|record| record.surface);
    let renderer = repeat_runs
        .iter()
        .flat_map(|run| &run.records)
        .find_map(|record| record.present.as_ref().map(|p| p.renderer))
        .unwrap_or_else(|| match args.backend {
            Backend::Headless => args.renderer.name(),
            Backend::Window => "none",
        });
    let resized = repeat_runs
        .iter()
        .flat_map(|run| &run.records)
        .any(|record| Some(record.surface) != surface);
    if resized {
        let _ = writeln!(
            io::stderr(),
            "smudge-bench: the surface changed size during the run, so its frames are not comparable"
        );
    }
    writeln!(out, "{}", env_line(args, surface, renderer, adapter))?;

    let mut all_records = Vec::with_capacity(args.repeats as usize);
    let span_frames = u64::from(args.warmup) + u64::from(args.frames);
    for (repeat, run) in repeat_runs.into_iter().enumerate() {
        let repeat = repeat as u32;
        if let Some(mount) = &run.mount {
            writeln!(out, "{}", mount_line(repeat, mount, run.start))?;
        }
        for record in &run.records {
            writeln!(out, "{}", frame_line(record))?;
        }
        let line = repeat_summary_line(
            repeat,
            &run.records,
            span_frames,
            run.start,
            run.end,
            run.machine_start,
            run.machine_end,
        );
        writeln!(out, "{line}")?;
        all_records.push(run.records);
    }

    let pooled: Vec<FrameRecord> = all_records.into_iter().flatten().collect();
    writeln!(out, "{}", pooled_summary_line(&pooled))?;
    out.flush()?;
    Ok(pooled.len())
}

impl Args {
    /// Parses the command line, or returns `None` when `--help` was asked
    /// for, or the reason the line is wrong.
    fn parse() -> Result<Option<Args>, String> {
        let mut scene = None;
        let mut mode = RepaintMode::Damage;
        let mut backend = Backend::Headless;
        let mut renderer = RendererArg::Cpu;
        let mut warmup = 30;
        let mut frames = 300;
        let mut repeats = 3;
        let mut scale: f32 = 1.0;
        let mut scale_given = false;
        let mut label = String::new();
        let mut out = None;

        let mut arguments = env::args().skip(1);
        while let Some(flag) = arguments.next() {
            let mut value = || {
                arguments
                    .next()
                    .ok_or_else(|| format!("the flag {flag} needs a value"))
            };
            match flag.as_str() {
                "--scene" => {
                    let key = value()?;
                    scene =
                        Some(Scene::by_key(&key).ok_or_else(|| format!("unknown scene {key}"))?);
                }
                "--mode" => {
                    mode = match value()?.as_str() {
                        "damage" => RepaintMode::Damage,
                        "full" => RepaintMode::Full,
                        other => return Err(format!("unknown mode {other}, want damage or full")),
                    };
                }
                "--backend" => {
                    backend = match value()?.as_str() {
                        "headless" => Backend::Headless,
                        "window" => Backend::Window,
                        other => {
                            return Err(format!(
                                "unknown backend {other}, want headless or window"
                            ));
                        }
                    };
                }
                "--renderer" => {
                    renderer = match value()?.as_str() {
                        "cpu" => RendererArg::Cpu,
                        "gpu" => RendererArg::Gpu,
                        other => {
                            return Err(format!("unknown renderer {other}, want cpu or gpu"));
                        }
                    };
                }
                "--warmup" => warmup = parse_count(&flag, &value()?)?,
                "--frames" => frames = parse_count(&flag, &value()?)?,
                "--repeats" => repeats = parse_count(&flag, &value()?)?,
                "--scale" => {
                    scale = value()?.parse().map_err(|_| {
                        "the flag --scale needs a finite positive number".to_string()
                    })?;
                    if !scale.is_finite() || scale <= 0.0 {
                        return Err("the flag --scale needs a finite positive number".to_string());
                    }
                    scale_given = true;
                }
                "--label" => label = value()?,
                "--out" => out = Some(PathBuf::from(value()?)),
                "--help" | "-h" => {
                    // The usage text is the program's documented answer to
                    // --help, which belongs on standard output.
                    #[allow(clippy::print_stdout)]
                    {
                        println!("{}", usage());
                    }
                    return Ok(None);
                }
                other => return Err(format!("unknown flag {other}")),
            }
        }

        let scene = scene.ok_or("the flag --scene is required")?;
        if frames == 0 {
            return Err("the flag --frames needs at least 1".to_string());
        }
        if repeats == 0 {
            return Err("the flag --repeats needs at least 1".to_string());
        }
        if scale_given && backend == Backend::Window {
            return Err(
                "the flag --scale applies to headless runs only, because the window \
                 system sets the window's scale"
                    .to_string(),
            );
        }
        let out = out.unwrap_or_else(|| {
            PathBuf::from(format!(
                "{}-{}-{}.jsonl",
                scene.key,
                mode_name(mode),
                backend.name()
            ))
        });
        Ok(Some(Args {
            scene,
            mode,
            backend,
            renderer,
            warmup,
            frames,
            repeats,
            scale,
            label,
            out,
        }))
    }
}

/// Parses a non-negative frame count.
fn parse_count(flag: &str, value: &str) -> Result<u32, String> {
    value
        .parse()
        .map_err(|_| format!("the flag {flag} needs a whole number, got {value:?}"))
}

/// One repeat's measured frames and the process and machine metrics around it.
struct RepeatRun {
    /// The repeat's measured frames.
    records: Vec<FrameRecord>,
    /// The process metrics just before the repeat's first warmup frame.
    start: Sample,
    /// The process metrics just after the repeat's last frame.
    end: Sample,
    /// The machine's load and processor counters next to [`RepeatRun::start`].
    machine_start: MachineSample,
    /// The machine's load and processor counters next to [`RepeatRun::end`].
    machine_end: MachineSample,
    /// The headless repeat's mount: the build and the frames drawn until one
    /// paints no node, at most [`MOUNT_FRAME_CAP`].
    mount: Option<MountRecord>,
}

/// The most frames a headless mount draws before its tree settles.
const MOUNT_FRAME_CAP: u32 = 60;

/// The cost of mounting a headless repeat's scene and drawing it until a
/// frame paints no node.
///
/// A virtual list mounts its rows in the flush after its first layout, so
/// the first frame alone would show an empty list.
struct MountRecord {
    /// The time [`App::new`] took to run the scene's build closure, in
    /// microseconds.
    build_us: f64,
    /// How many frames the mount drew.
    frames: u32,
    /// The flush, layout, paint, list, damage and raster times summed over
    /// those frames, in microseconds.
    phases_us: [f64; 6],
    /// The allocations those frames made.
    allocations: u64,
}

/// Runs one repeat of the headless backend: an [`App`] and a renderer, stepped
/// by hand.
///
/// The scene's step runs before the frame and injects its scripted events
/// through the app, exactly as the window backend does. The adapter the
/// renderer draws on is reported alongside the frames, since a run with a GPU
/// renderer drew every repeat on the same one.
///
/// The process and machine samples bracket the warmup and measured frames
/// only. Creating a GPU renderer compiles its pipelines, which cost a
/// discrete GPU's driver about a second and a half of processor time per
/// repeat, so samples taken around the setup would charge it to the frames.
fn run_headless(args: &Args, repeat: u32) -> Result<(RepeatRun, Option<AdapterRecord>), String> {
    let scene = args.scene;
    let (build, driver) = scene.mount(args.warmup);
    let build_start = Instant::now();
    let mut app = App::new(app_config(args), build);
    let build_us = us(build_start.elapsed());
    app.set_color_scheme(Some(ColorScheme::Dark));
    let (width, height) = app.surface_size();
    let (mut renderer, adapter) = headless_renderer(args, width, height)?;
    let allocations_before = allocations::count();
    // The first frame mounts and lays the tree out, so the events the scene
    // scripts land on laid out rectangles, as they do between the frames of a
    // real window. Its full repaint also fills the renderer's pixmap.
    let mut mount = MountRecord {
        build_us,
        frames: 0,
        phases_us: [0.0; 6],
        allocations: 0,
    };
    loop {
        let output = app.frame();
        let raster_start = Instant::now();
        renderer.render(&output);
        let raster_us = us(raster_start.elapsed());
        let s = app.stats();
        let phases = [s.flush, s.layout, s.paint, s.list, s.damage].map(us);
        for (sum, phase) in mount.phases_us.iter_mut().zip(phases) {
            *sum += phase;
        }
        mount.phases_us[5] += raster_us;
        mount.frames += 1;
        if s.nodes_painted == 0 || mount.frames >= MOUNT_FRAME_CAP {
            break;
        }
    }
    mount.allocations = allocations::count() - allocations_before;
    let mut coverage = RasterCoverage::default();
    let warmup = u64::from(args.warmup);
    let mut records = Vec::with_capacity(args.frames as usize);
    let start = process::sample();
    let machine_start = process::machine_sample();
    for index in 0..warmup + u64::from(args.frames) {
        let allocations_before = allocations::count();
        scene.step(&driver, &mut app, index);
        let output = app.frame();
        let raster_start = Instant::now();
        renderer.render(&output);
        let latency_us = driver
            .borrow_mut()
            .take_injection()
            .map(|injected| us(injected.elapsed()));
        let raster_us = us(raster_start.elapsed());
        let gpu = renderer.gpu_times();
        let allocations = allocations::count() - allocations_before;
        if index >= warmup {
            let raster_pixels = match &renderer {
                Headless::Cpu(renderer) => coverage.pixels(renderer.drawn()),
                #[cfg(feature = "gpu")]
                Headless::Gpu(..) => Some(u64::from(width) * u64::from(height)),
            };
            records.push(FrameRecord {
                repeat,
                frame: (index - warmup) as u32,
                stats: app.stats().clone(),
                raster_us,
                gpu,
                raster_pixels,
                present: None,
                latency_us,
                surface: (width, height),
                allocations,
            });
        }
    }
    let run = RepeatRun {
        records,
        start,
        machine_start,
        end: process::sample(),
        machine_end: process::machine_sample(),
        mount: Some(mount),
    };
    Ok((run, adapter))
}

/// Builds the renderer the headless backend draws with, and the adapter it
/// draws on when it has one.
///
/// A GPU renderer needs the bench's `gpu` build feature and an adapter to
/// draw on. A headless GPU frame is a texture the machine never shows, so any
/// adapter the environment resolves to will do, software ones included.
fn headless_renderer(
    args: &Args,
    width: u32,
    height: u32,
) -> Result<(Headless, Option<AdapterRecord>), String> {
    match args.renderer {
        RendererArg::Cpu => Ok((
            Headless::Cpu(Box::new(CpuRenderer::new(width, height))),
            None,
        )),
        #[cfg(not(feature = "gpu"))]
        RendererArg::Gpu => Err(String::from(
            "the renderer gpu needs a build with this crate's gpu feature",
        )),
        #[cfg(feature = "gpu")]
        RendererArg::Gpu => match smudge_gpu::GpuRenderer::headless(width, height) {
            Some(renderer) => {
                let adapter = AdapterRecord::from(renderer.adapter_summary());
                Ok((
                    Headless::Gpu(Box::new(renderer), GpuTimes::default()),
                    Some(adapter),
                ))
            }
            None => Err(format!(
                "could not create a headless GPU renderer for {width} by {height} pixels"
            )),
        },
    }
}

/// The parts of a headless GPU frame's raster time, in microseconds.
#[derive(Clone, Copy, Default)]
struct GpuTimes {
    /// Preparing the views that other GPU code draws.
    views_us: f64,
    /// Converting the display list into the renderer's scene.
    encode_us: f64,
    /// Preparing the scene for the device, uploading it and submitting it.
    submit_us: f64,
    /// Waiting for the device to finish.
    wait_us: f64,
}

/// What the headless backend draws with.
enum Headless {
    /// The CPU renderer, which keeps its surface between the frames and so moves
    /// what a frame scrolls.
    Cpu(Box<CpuRenderer>),
    /// The GPU renderer, and the times of the last frame.
    #[cfg(feature = "gpu")]
    Gpu(Box<smudge_gpu::GpuRenderer>, GpuTimes),
}

impl Headless {
    /// Draws a frame. On the GPU this returns once the frame has executed, so
    /// the raster time and the latency cover its work and not only its
    /// submission.
    fn render(&mut self, frame: &smudge_core::app::FrameOutput<'_>) {
        match self {
            Headless::Cpu(renderer) => renderer.render_moved(frame),
            #[cfg(feature = "gpu")]
            Headless::Gpu(renderer, times) => {
                let stages = renderer.render_timed(frame);
                let submitted = Instant::now();
                renderer.wait();
                *times = GpuTimes {
                    views_us: us(stages.views),
                    encode_us: us(stages.encode),
                    submit_us: us(stages.submit),
                    wait_us: us(submitted.elapsed()),
                };
            }
        }
    }

    /// Returns the times of the last frame, on a GPU renderer.
    fn gpu_times(&self) -> Option<GpuTimes> {
        match self {
            Headless::Cpu(_) => None,
            #[cfg(feature = "gpu")]
            Headless::Gpu(_, times) => Some(*times),
        }
    }
}

type WindowSceneBuild =
    Box<dyn FnOnce() -> smudge_core::element::Element<smudge_core::widget::Panel>>;
type BeforeWindowFrame = Box<dyn FnMut(u64, &mut App)>;
type AfterWindowFrame = Box<dyn FnMut(u64, &FrameStats, Option<PresentStats>) -> ControlFlow<()>>;
type WindowRuns = (Vec<RepeatRun>, Option<AdapterRecord>);

/// Runs every repeat in a single window, pairing each scripted step with
/// its frame attempt and presenting only completed reports.
fn run_window(args: &Args) -> Result<WindowRuns, String> {
    run_window_through(
        args,
        allocations::count,
        || (process::sample(), process::machine_sample()),
        |options, build, before, after| {
            run_with_frame_script(
                options,
                build,
                |app| app.set_color_scheme(Some(ColorScheme::Dark)),
                before,
                after,
            )
        },
    )
}

fn run_window_through(
    args: &Args,
    read_allocations: impl Fn() -> u64 + 'static,
    sample: impl Fn() -> (Sample, MachineSample) + 'static,
    launch: impl FnOnce(
        WindowOptions,
        WindowSceneBuild,
        BeforeWindowFrame,
        AfterWindowFrame,
    ) -> Result<(), PlatformError>,
) -> Result<WindowRuns, String> {
    let scene = args.scene;
    let capture = Rc::new(RefCell::new(WindowCapture::new(args)?));
    let (build, driver) = scene.mount(args.warmup);
    let read_allocations = Rc::new(read_allocations);
    let sample = Rc::new(sample);
    let stats = PresentStatsHandle::new();
    let before: BeforeWindowFrame = {
        let capture = Rc::clone(&capture);
        let driver = Rc::clone(&driver);
        let read_allocations = Rc::clone(&read_allocations);
        let sample = Rc::clone(&sample);
        let handle = stats.clone();
        Box::new(move |step, app| {
            let position = {
                let mut capture = capture.borrow_mut();
                capture.attach_present_coverage(|| handle.raster_pixels());
                capture.begin(step, &*read_allocations, &*sample)
            };
            if let Some(position) = position {
                scene.step(&driver, app, position);
            }
        })
    };
    let after: AfterWindowFrame = {
        let capture = Rc::clone(&capture);
        Box::new(move |step, stats, present| {
            let end_allocations = read_allocations();
            let latency_us = driver
                .borrow_mut()
                .take_injection()
                .map(|injected| us(injected.elapsed()));
            capture.borrow_mut().complete(
                step,
                stats,
                present,
                end_allocations,
                latency_us,
                &*sample,
            )
        })
    };

    let result = launch(
        WindowOptions {
            window: WindowAttributes::new()
                .title(format!(
                    "smudge-bench {} {} {}",
                    scene.key,
                    mode_name(args.mode),
                    args.backend.name(),
                ))
                .size(scene.viewport)
                .clear_color(CLEAR_COLOR),
            repaint: args.mode,
            renderer: args.renderer.choice(),
            stats: Some(stats.clone()),
            ..WindowOptions::default()
        },
        Box::new(build),
        before,
        after,
    );
    if let Err(error) = result {
        let reason = error.to_string();
        let capture = capture.borrow();
        return Err(
            if capture.next < capture.total && (capture.next != 0 || capture.pending.is_some()) {
                capture.interruption_message(&reason)
            } else {
                reason
            },
        );
    }

    let mut capture = Rc::try_unwrap(capture)
        .map_err(|_| "the window did not finish its scripted run".to_owned())?
        .into_inner();
    capture.attach_present_coverage(|| stats.raster_pixels());
    let runs = capture.finish()?;
    #[cfg(feature = "gpu")]
    let adapter = stats.adapter().map(AdapterRecord::from);
    #[cfg(not(feature = "gpu"))]
    let adapter = None;
    Ok((runs, adapter))
}

struct WindowCapture {
    warmup: u64,
    per_repeat: u64,
    total: u64,
    next: u64,
    pending: Option<(u64, u64)>,
    pending_coverage: Option<(usize, usize)>,
    runs: Vec<RepeatRun>,
    error: Option<String>,
}

impl WindowCapture {
    fn new(args: &Args) -> Result<Self, String> {
        let warmup = u64::from(args.warmup);
        let per_repeat = warmup + u64::from(args.frames);
        let total = per_repeat
            .checked_mul(u64::from(args.repeats))
            .ok_or("too many scripted steps")?;
        let mut runs = Vec::new();
        runs.try_reserve_exact(args.repeats as usize)
            .map_err(|_| "could not reserve benchmark repeats")?;
        for _ in 0..args.repeats {
            let mut records = Vec::new();
            records
                .try_reserve_exact(args.frames as usize)
                .map_err(|_| "could not reserve benchmark frames")?;
            runs.push(RepeatRun {
                records,
                start: Sample::default(),
                end: Sample::default(),
                machine_start: MachineSample::default(),
                machine_end: MachineSample::default(),
                mount: None,
            });
        }
        Ok(Self {
            warmup,
            per_repeat,
            total,
            next: 0,
            pending: None,
            pending_coverage: None,
            runs,
            error: None,
        })
    }

    /// Attaches the previous present's coverage before the next script step,
    /// or after the last step. The platform publishes it after the endpoint
    /// callback so its bookkeeping does not enter that callback's measures.
    fn attach_present_coverage(&mut self, area: impl FnOnce() -> Option<u64>) {
        if let Some((repeat, frame)) = self.pending_coverage.take() {
            self.runs[repeat].records[frame].raster_pixels = area();
        }
    }

    fn begin(
        &mut self,
        step: u64,
        allocations: impl FnOnce() -> u64,
        sample: impl FnOnce() -> (Sample, MachineSample),
    ) -> Option<u64> {
        if self.error.is_some() {
            return None;
        }
        if step != self.next || step >= self.total || self.pending.is_some() {
            self.error = Some(format!(
                "unexpected script step {step}; expected {}",
                self.next
            ));
            return None;
        }
        let position = step % self.per_repeat;
        if position == 0 {
            let run = &mut self.runs[(step / self.per_repeat) as usize];
            (run.start, run.machine_start) = sample();
        }
        self.pending = Some((step, allocations()));
        Some(position)
    }

    fn complete(
        &mut self,
        step: u64,
        stats: &FrameStats,
        present: Option<PresentStats>,
        allocations: u64,
        latency_us: Option<f64>,
        sample: impl FnOnce() -> (Sample, MachineSample),
    ) -> ControlFlow<()> {
        if self.error.is_some() {
            return ControlFlow::Break(());
        }
        let Some((expected, before)) = self.pending.take() else {
            self.error = Some(format!("frame attempt {step} had no scripted step"));
            return ControlFlow::Break(());
        };
        if step != expected {
            self.error = Some(format!(
                "expected frame attempt {expected}, observed {step}"
            ));
            return ControlFlow::Break(());
        }
        let repeat = step / self.per_repeat;
        let position = step % self.per_repeat;
        let Some(present) = present else {
            self.error = Some(format!(
                "repeat {repeat} script step {position} did not present"
            ));
            return ControlFlow::Break(());
        };
        let run = &mut self.runs[repeat as usize];
        if position + 1 == self.per_repeat {
            (run.end, run.machine_end) = sample();
        }
        if position >= self.warmup {
            let frame = (position - self.warmup) as u32;
            self.pending_coverage = Some((repeat as usize, frame as usize));
            run.records.push(FrameRecord {
                repeat: repeat as u32,
                frame,
                stats: stats.clone(),
                raster_us: us(present.raster),
                gpu: None,
                raster_pixels: None,
                present: Some(present),
                latency_us,
                surface: (present.surface_width, present.surface_height),
                allocations: allocations.wrapping_sub(before),
            });
        }
        self.next += 1;
        if self.next == self.total {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }

    fn interruption_message(&self, reason: &str) -> String {
        let repeat = (self.next / self.per_repeat) as usize;
        let expected = self.per_repeat - self.warmup;
        let observed = self.runs[repeat].records.len();
        format!("{reason}; repeat {repeat}: expected {expected} frames, observed {observed}")
    }

    fn finish(mut self) -> Result<Vec<RepeatRun>, String> {
        if self.next == self.total {
            return self.error.map_or(Ok(self.runs), Err);
        }
        let reason = self.error.take().unwrap_or_else(|| {
            format!(
                "window closed after {} of {} scripted steps",
                self.next, self.total
            )
        });
        Err(self.interruption_message(&reason))
    }
}

/// Builds the app settings of a run.
fn app_config(args: &Args) -> AppConfig {
    AppConfig {
        viewport: args.scene.viewport,
        scale: args.scale,
        clear_color: CLEAR_COLOR.into(),
        repaint: args.mode,
    }
}

/// Builds the environment header line.
///
/// `surface` is the size of the surface the first measured frame rendered,
/// or `None` when no frame was measured. The scale is `null` on the window
/// backend, because the window system chooses it. `renderer` names the
/// renderer that drew the frames: the choice asked for on the headless
/// backend, and the presenter the window actually used on the window backend,
/// which is how a GPU run proves it did not fall back to the CPU. `adapter`
/// names the GPU adapter the frames were drawn on, and is `None` for a run
/// whose frames the CPU renderer drew.
fn env_line(
    args: &Args,
    surface: Option<(u32, u32)>,
    renderer: &str,
    adapter: Option<&AdapterRecord>,
) -> String {
    let scale = match args.backend {
        Backend::Headless => format!("{:.3}", args.scale),
        Backend::Window => String::from("null"),
    };
    let name = adapter.map(|adapter| adapter.name.clone());
    let backend = adapter.map(|adapter| adapter.backend.clone());
    let device_type = adapter.map(|adapter| adapter.device_type.clone());
    format!(
        concat!(
            r#"{{"type":"env","label":{},"scene":{},"mode":{},"backend":{},"renderer":{},"#,
            r#""scale":{},"surface_width":{},"surface_height":{},"#,
            r#""cpu_model":{},"kernel":{},"rustc":{},"#,
            r#""adapter_name":{},"adapter_backend":{},"adapter_type":{},"#,
            r#""wayland_display":{},"display":{},"timestamp":{}}}"#
        ),
        json_string(&args.label),
        json_string(args.scene.key),
        json_string(mode_name(args.mode)),
        json_string(args.backend.name()),
        json_string(renderer),
        scale,
        json_opt_u64(surface.map(|(width, _)| u64::from(width))),
        json_opt_u64(surface.map(|(_, height)| u64::from(height))),
        json_opt_string(&process::cpu_model()),
        json_opt_string(&process::kernel_release()),
        json_opt_string(&rustc_version()),
        json_opt_string(&name),
        json_opt_string(&backend),
        json_opt_string(&device_type),
        env::var_os("WAYLAND_DISPLAY").is_some(),
        env::var_os("DISPLAY").is_some(),
        json_string(&utc_timestamp()),
    )
}

/// Builds one measured frame's line.
fn frame_line(record: &FrameRecord) -> String {
    let s = &record.stats;
    let present_us = record.present.map(|p| us(p.present));
    let acquire_us = record.present.map(|p| us(p.acquire));
    let bytes_copied = record.present.map(|p| p.bytes_copied);
    let buffer_age = record.present.map(|p| u64::from(p.buffer_age));
    format!(
        concat!(
            r#"{{"type":"frame","repeat":{},"frame":{},"#,
            r#""flush_us":{:.3},"layout_us":{:.3},"paint_us":{:.3},"list_us":{:.3},"#,
            r#""damage_us":{:.3},"raster_us":{:.3},"gpu_views_us":{},"gpu_encode_us":{},"gpu_submit_us":{},"gpu_wait_us":{},"acquire_us":{},"present_us":{},"frame_total_us":{:.3},"#,
            r#""latency_us":{},"layout_ran":{},"nodes_painted":{},"flush_rounds":{},"#,
            r#""damage_rects":{},"damage_pixels":{},"damage_pixels_before_merge":{},"#,
            r#""raster_pixels":{},"bytes_copied":{},"allocations":{},"buffer_age":{}}}"#
        ),
        record.repeat,
        record.frame,
        us(s.flush),
        us(s.layout),
        us(s.paint),
        us(s.list),
        us(s.damage),
        record.raster_us,
        json_opt_f64(record.gpu.map(|gpu| gpu.views_us)),
        json_opt_f64(record.gpu.map(|gpu| gpu.encode_us)),
        json_opt_f64(record.gpu.map(|gpu| gpu.submit_us)),
        json_opt_f64(record.gpu.map(|gpu| gpu.wait_us)),
        json_opt_f64(acquire_us),
        json_opt_f64(present_us),
        record.total_us(),
        json_opt_f64(record.latency_us),
        s.layout_ran,
        s.nodes_painted,
        s.flush_rounds,
        s.damage_rects,
        s.damage_pixels,
        s.damage_pixels_before_merge,
        json_opt_u64(record.raster_pixels),
        json_opt_u64(bytes_copied),
        record.allocations,
        json_opt_u64(buffer_age),
    )
}

/// Builds one headless repeat's mount line: the build, the phases summed
/// over the frames the mount drew, and the peak resident memory sampled
/// right after them.
fn mount_line(repeat: u32, mount: &MountRecord, after: Sample) -> String {
    let [flush, layout, paint, list, damage, raster] = mount.phases_us;
    format!(
        concat!(
            r#"{{"type":"mount","repeat":{},"build_us":{:.3},"frames":{},"#,
            r#""flush_us":{:.3},"layout_us":{:.3},"paint_us":{:.3},"list_us":{:.3},"#,
            r#""damage_us":{:.3},"raster_us":{:.3},"mount_total_us":{:.3},"#,
            r#""allocations":{},"peak_rss_kb":{}}}"#
        ),
        repeat,
        mount.build_us,
        mount.frames,
        flush,
        layout,
        paint,
        list,
        damage,
        raster,
        mount.build_us + mount.phases_us.iter().sum::<f64>(),
        mount.allocations,
        json_opt_u64(after.peak_rss_kb),
    )
}

/// Builds one repeat's summary line.
///
/// Besides the process metrics, the line carries the one-minute load average
/// at the repeat's boundaries, the share of the repeat the whole machine
/// spent busy, and the share it spent busy on everything but this process.
/// The last is what a contaminated repeat shows in: the bench's own threads,
/// a software rasterizer's included, count only in the first share. The
/// package energy read at the same two boundaries gives the energy of the
/// span and, over the frames it covers, the energy per frame.
fn repeat_summary_line(
    repeat: u32,
    records: &[FrameRecord],
    span_frames: u64,
    start: Sample,
    end: Sample,
    machine_start: MachineSample,
    machine_end: MachineSample,
) -> String {
    let energy = package_energy_between(
        machine_start.package_energy_uj,
        machine_end.package_energy_uj,
        machine_start
            .package_energy_range_uj
            .or(machine_end.package_energy_range_uj),
    );
    let energy_per_frame = energy
        .filter(|_| span_frames > 0)
        .map(|energy| energy as f64 / span_frames as f64);
    format!(
        concat!(
            r#"{{"type":"repeat_summary","repeat":{},"frames":{},"#,
            r#""peak_rss_kb_start":{},"peak_rss_kb_end":{},"#,
            r#""cpu_time_s_start":{},"cpu_time_s_end":{},"#,
            r#""load1_start":{},"load1_end":{},"busy_share":{},"other_busy_share":{},"#,
            r#""package_energy_uj":{},"energy_per_frame_uj":{},{}}}"#
        ),
        repeat,
        records.len(),
        json_opt_u64(start.peak_rss_kb),
        json_opt_u64(end.peak_rss_kb),
        json_opt_f64(start.cpu_time_s),
        json_opt_f64(end.cpu_time_s),
        json_opt_f64(machine_start.load1),
        json_opt_f64(machine_end.load1),
        json_opt_f64(busy_share(machine_start, machine_end, 0)),
        json_opt_f64(process_ticks(start, end).and_then(|ticks| busy_share(
            machine_start,
            machine_end,
            ticks
        ))),
        json_opt_u64(energy),
        json_opt_f64(energy_per_frame),
        percentile_columns(records),
    )
}

/// Returns the machine's busy share across one repeat, from the counters at
/// its boundaries, less `excluded` busy ticks.
fn busy_share(start: MachineSample, end: MachineSample, excluded: u64) -> Option<f64> {
    let busy = end
        .busy_ticks?
        .checked_sub(start.busy_ticks?)?
        .saturating_sub(excluded);
    let total = end.total_ticks?.checked_sub(start.total_ticks?)?;
    (total > 0).then_some(busy as f64 / total as f64)
}

/// Returns the processor ticks this process used between two samples, in the
/// same unit as the machine's counters.
fn process_ticks(start: Sample, end: Sample) -> Option<u64> {
    let seconds = end.cpu_time_s? - start.cpu_time_s?;
    Some((seconds * process::TICKS_PER_SECOND).round().max(0.0) as u64)
}

/// Builds the summary line across all repeats.
fn pooled_summary_line(records: &[FrameRecord]) -> String {
    format!(
        r#"{{"type":"summary","frames":{},{}}}"#,
        records.len(),
        percentile_columns(records),
    )
}

/// Returns one part of the raster time of every frame that has it.
fn gpu_values(records: &[FrameRecord], part: impl Fn(GpuTimes) -> f64) -> Vec<f64> {
    records.iter().filter_map(|r| r.gpu.map(&part)).collect()
}

/// Builds the percentile columns that both summary lines share.
fn percentile_columns(records: &[FrameRecord]) -> String {
    let totals: Vec<f64> = records.iter().map(FrameRecord::total_us).collect();
    let mut columns: Vec<(&str, Vec<f64>)> = vec![
        ("frame_total_us", totals),
        ("flush_us", phase_values(records, |s| us(s.flush))),
        ("layout_us", phase_values(records, |s| us(s.layout))),
        ("paint_us", phase_values(records, |s| us(s.paint))),
        ("list_us", phase_values(records, |s| us(s.list))),
        ("damage_us", phase_values(records, |s| us(s.damage))),
        ("raster_us", record_values(records, |r| r.raster_us)),
        ("gpu_views_us", gpu_values(records, |gpu| gpu.views_us)),
        ("gpu_encode_us", gpu_values(records, |gpu| gpu.encode_us)),
        ("gpu_submit_us", gpu_values(records, |gpu| gpu.submit_us)),
        ("gpu_wait_us", gpu_values(records, |gpu| gpu.wait_us)),
    ];
    let with_present = records
        .first()
        .is_some_and(|record| record.present.is_some());
    if with_present {
        columns.push((
            "acquire_us",
            record_values(records, |r| r.present.map_or(0.0, |p| us(p.acquire))),
        ));
        columns.push((
            "present_us",
            record_values(records, |r| r.present.map_or(0.0, |p| us(p.present))),
        ));
    } else {
        columns.push(("acquire_us", Vec::new()));
        columns.push(("present_us", Vec::new()));
    }
    columns.push((
        "latency_us",
        records
            .iter()
            .filter_map(|record| record.latency_us)
            .collect(),
    ));

    columns
        .iter()
        .map(|(name, values)| {
            let values_json = if values.is_empty() {
                String::from("null")
            } else {
                percentiles_object(values)
            };
            format!(r#""{name}":{values_json}"#)
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Collects one frame-pipeline phase of every record, in microseconds.
fn phase_values(records: &[FrameRecord], get: impl Fn(&FrameStats) -> f64) -> Vec<f64> {
    records.iter().map(|record| get(&record.stats)).collect()
}

/// Collects one value of every record.
fn record_values(records: &[FrameRecord], get: impl Fn(&FrameRecord) -> f64) -> Vec<f64> {
    records.iter().map(get).collect()
}

/// Formats one quantity's percentiles.
fn percentiles_object(values: &[f64]) -> String {
    let p = Percentiles::of(values);
    format!(
        r#"{{"median":{:.3},"p95":{:.3},"p99":{:.3}}}"#,
        p.median, p.p95, p.p99,
    )
}

/// Returns the version line of the compiler that is on the path.
fn rustc_version() -> Option<String> {
    let output = std::process::Command::new("rustc")
        .arg("-V")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let version = String::from_utf8(output.stdout).ok()?;
    let version = version.trim();
    (!version.is_empty()).then(|| version.to_string())
}

/// Formats a string as a JSON string, escaping what JSON reserves.
fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            control if (control as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", control as u32));
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Formats an optional string as a JSON string or `null`.
fn json_opt_string(value: &Option<String>) -> String {
    value
        .as_deref()
        .map_or_else(|| "null".to_string(), json_string)
}

/// Formats a whole number or `null`.
fn json_opt_u64(value: Option<u64>) -> String {
    value.map_or_else(|| "null".to_string(), |v| v.to_string())
}

/// Formats a number or `null`.
fn json_opt_f64(value: Option<f64>) -> String {
    value.map_or_else(|| "null".to_string(), |v| format!("{v:.3}"))
}

/// Returns the current time as an ISO 8601 timestamp in UTC.
fn utc_timestamp() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    let (hour, minute, second) = (rest / 3_600, rest % 3_600 / 60, rest % 60);

    // The civil date comes from days since the epoch by the standard
    // days-to-year-month-day conversion.
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_pointer = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_pointer + 2) / 5 + 1;
    let month = if month_pointer < 10 {
        month_pointer + 3
    } else {
        month_pointer - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Converts a duration to microseconds.
fn us(duration: Duration) -> f64 {
    duration.as_nanos() as f64 / 1000.0
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
