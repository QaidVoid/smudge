//! Parity between the CPU and the GPU renderer over the shared feature
//! subset.
//!
//! Every scene is mounted in an app, and one frame of it is rendered through
//! both renderers at scale factors 1 and 2. The CPU surface is unpremultiplied
//! so both images are straight alpha, and each channel is compared by its mean
//! and maximum absolute difference and by the fraction of channel values that
//! differ by more than 8. The two rasterizers anti-alias differently, so byte
//! equality is not the goal. The tolerances are based on measured differences.
//!
//! The tests skip with a printed reason if adapter or device setup fails. On a
//! parity violation the scene comparison writes both images and their
//! difference under `target/smudge-test-failures/parity/`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use smudge_core::app::{App, AppConfig, RepaintMode};
use smudge_core::element::Element;
use smudge_core::filter::Filter;
use smudge_core::geometry::{Color, Corners, Point, Size};
use smudge_core::renderer::Renderer;
use smudge_core::style::{Align, Edges, FontFamily, Length, Shadow, px};
use smudge_core::transform::Transform;
use smudge_core::widget::{Panel, panel};
use smudge_cpu::CpuRenderer;
use smudge_gpu::wgpu::{Device, Queue};
use smudge_gpu::{GpuRenderer, device_features, device_limits, instance, wgpu};
use smudge_text::{TextSystem, label};
use smudge_widgets::{ImageExt, image};

/// The viewport every scene mounts in, in logical pixels.
const VIEWPORT: Size = Size {
    width: 200.0,
    height: 150.0,
};

/// The scale factors the scenes run at.
const SCALES: [f32; 2] = [1.0, 2.0];

/// The boxes of the grid scene, which wraps them to the viewport width.
const GRID_BOXES: usize = 24;

/// The seed of the grid scene's box colors, fixed so a run is reproducible.
const GRID_SEED: u64 = 0x5EED_0001;

/// The mean, maximum and over-8 fraction one scene and scale may reach.
///
/// The values are the calibration ceiling of the scene and scale they belong
/// to, about 1.5 times the largest value the recorded calibration runs showed.
#[derive(Clone, Copy)]
struct Tolerance {
    /// The scene the tolerance was calibrated on.
    scene: &'static str,
    /// The scale factor the tolerance was calibrated at.
    scale: f32,
    /// The largest mean absolute difference any channel may show.
    mean: f64,
    /// The largest single channel difference any pixel may show.
    max: u32,
    /// The largest fraction of channel values differing by more than 8.
    over_eight: f64,
}

/// The calibrated tolerance of every scene and scale.
///
/// A scene added to the suite needs an entry here, calibrated the same way:
/// run once, read the printed metrics, and record about 1.5 times the observed
/// values, rounded up.
const TOLERANCES: &[Tolerance] = &[
    Tolerance {
        scene: "inner shadows",
        scale: 1.0,
        mean: 0.301,
        max: 81,
        over_eight: 0.0117,
    },
    Tolerance {
        scene: "inner shadows",
        scale: 2.0,
        mean: 0.199,
        max: 86,
        over_eight: 0.0055,
    },
    Tolerance {
        scene: "turned inner shadows",
        scale: 1.0,
        mean: 0.729,
        max: 95,
        over_eight: 0.0261,
    },
    Tolerance {
        scene: "turned inner shadows",
        scale: 2.0,
        mean: 0.420,
        max: 150,
        over_eight: 0.0132,
    },
    Tolerance {
        scene: "plain rects",
        scale: 1.0,
        mean: 0.0,
        max: 0,
        over_eight: 0.0,
    },
    Tolerance {
        scene: "plain rects",
        scale: 2.0,
        mean: 0.0,
        max: 0,
        over_eight: 0.0,
    },
    Tolerance {
        scene: "rounded rects",
        scale: 1.0,
        mean: 0.3929,
        max: 87,
        over_eight: 0.0161,
    },
    Tolerance {
        scene: "rounded rects",
        scale: 2.0,
        mean: 0.1754,
        max: 75,
        over_eight: 0.00707,
    },
    Tolerance {
        scene: "shadows",
        scale: 1.0,
        mean: 0.1723,
        max: 41,
        over_eight: 0.00540,
    },
    Tolerance {
        scene: "shadows",
        scale: 2.0,
        mean: 0.1215,
        max: 57,
        over_eight: 0.00263,
    },
    Tolerance {
        scene: "borders",
        scale: 1.0,
        mean: 0.1968,
        max: 57,
        over_eight: 0.0086,
    },
    Tolerance {
        scene: "borders",
        scale: 2.0,
        mean: 0.1071,
        max: 87,
        over_eight: 0.0047,
    },
    Tolerance {
        scene: "border sides",
        scale: 1.0,
        mean: 0.31,
        max: 99,
        over_eight: 0.0129,
    },
    Tolerance {
        scene: "border sides",
        scale: 2.0,
        mean: 0.168,
        max: 96,
        over_eight: 0.0063,
    },
    Tolerance {
        scene: "corner radii",
        scale: 1.0,
        mean: 0.37,
        max: 93,
        over_eight: 0.0138,
    },
    Tolerance {
        scene: "corner radii",
        scale: 2.0,
        mean: 0.19,
        max: 114,
        over_eight: 0.0065,
    },
    Tolerance {
        scene: "nested clips",
        scale: 1.0,
        mean: 0.0,
        max: 0,
        over_eight: 0.0,
    },
    Tolerance {
        scene: "nested clips",
        scale: 2.0,
        mean: 0.0,
        max: 0,
        over_eight: 0.0,
    },
    Tolerance {
        scene: "rounded clips",
        scale: 1.0,
        mean: 0.31,
        max: 83,
        over_eight: 0.0107,
    },
    Tolerance {
        scene: "rounded clips",
        scale: 2.0,
        mean: 0.17,
        max: 90,
        over_eight: 0.0058,
    },
    Tolerance {
        scene: "text",
        scale: 1.0,
        mean: 3.584,
        max: 243,
        over_eight: 0.07545,
    },
    Tolerance {
        scene: "text",
        scale: 2.0,
        mean: 1.0266,
        max: 171,
        over_eight: 0.0335,
    },
    Tolerance {
        scene: "box grid",
        scale: 1.0,
        mean: 1.0134,
        max: 56,
        over_eight: 0.04391,
    },
    Tolerance {
        scene: "box grid",
        scale: 2.0,
        mean: 0.7136,
        max: 93,
        over_eight: 0.02633,
    },
    Tolerance {
        scene: "images",
        scale: 1.0,
        mean: 0.1571,
        max: 78,
        over_eight: 0.0035,
    },
    Tolerance {
        scene: "images",
        scale: 2.0,
        mean: 0.0984,
        max: 75,
        over_eight: 0.00206,
    },
    Tolerance {
        scene: "tinted images",
        scale: 1.0,
        mean: 0.2469,
        max: 69,
        over_eight: 0.00330,
    },
    Tolerance {
        scene: "tinted images",
        scale: 2.0,
        mean: 0.2199,
        max: 80,
        over_eight: 0.00188,
    },
    Tolerance {
        scene: "groups",
        scale: 1.0,
        mean: 0.005,
        max: 17,
        over_eight: 0.00026,
    },
    Tolerance {
        scene: "groups",
        scale: 2.0,
        mean: 0.0035,
        max: 18,
        over_eight: 0.00023,
    },
    Tolerance {
        scene: "variable text",
        scale: 1.0,
        mean: 3.8,
        max: 195,
        over_eight: 0.0939,
    },
    Tolerance {
        scene: "variable text",
        scale: 2.0,
        mean: 2.52,
        max: 212,
        over_eight: 0.0527,
    },
    Tolerance {
        scene: "paths",
        scale: 1.0,
        mean: 0.97,
        max: 206,
        over_eight: 0.039,
    },
    Tolerance {
        scene: "paths",
        scale: 2.0,
        mean: 0.55,
        max: 152,
        over_eight: 0.017,
    },
    Tolerance {
        scene: "glows",
        scale: 1.0,
        mean: 0.26,
        max: 32,
        over_eight: 0.005,
    },
    Tolerance {
        scene: "glows",
        scale: 2.0,
        mean: 0.24,
        max: 47,
        over_eight: 0.0043,
    },
    Tolerance {
        scene: "gradients",
        scale: 1.0,
        mean: 0.21,
        max: 84,
        over_eight: 0.0055,
    },
    Tolerance {
        scene: "gradients",
        scale: 2.0,
        mean: 0.12,
        max: 83,
        over_eight: 0.002,
    },
    Tolerance {
        scene: "gradients in boxes",
        scale: 1.0,
        mean: 1.003,
        max: 74,
        over_eight: 0.0388,
    },
    Tolerance {
        scene: "gradients in boxes",
        scale: 2.0,
        mean: 0.544,
        max: 81,
        over_eight: 0.0201,
    },
    Tolerance {
        scene: "gradients in text",
        scale: 1.0,
        mean: 5.665,
        max: 243,
        over_eight: 0.1215,
    },
    Tolerance {
        scene: "gradients in text",
        scale: 2.0,
        mean: 1.424,
        max: 171,
        over_eight: 0.0511,
    },
    Tolerance {
        scene: "colr emoji",
        scale: 1.0,
        mean: 1.8799,
        max: 206,
        over_eight: 0.05475,
    },
    Tolerance {
        scene: "colr emoji",
        scale: 2.0,
        mean: 1.3867,
        max: 224,
        over_eight: 0.03247,
    },
    Tolerance {
        scene: "colr sweep",
        scale: 1.0,
        mean: 1.1710,
        max: 255,
        over_eight: 0.01890,
    },
    Tolerance {
        scene: "colr sweep",
        scale: 2.0,
        mean: 0.2169,
        max: 140,
        over_eight: 0.00529,
    },
    Tolerance {
        scene: "cbdt emoji",
        scale: 1.0,
        mean: 1.7370,
        max: 231,
        over_eight: 0.0396,
    },
    Tolerance {
        scene: "cbdt emoji",
        scale: 2.0,
        mean: 0.9376,
        max: 224,
        over_eight: 0.0239,
    },
    Tolerance {
        scene: "turned cbdt emoji",
        scale: 1.0,
        mean: 1.723,
        max: 194,
        over_eight: 0.048,
    },
    Tolerance {
        scene: "turned cbdt emoji",
        scale: 2.0,
        mean: 0.665,
        max: 224,
        over_eight: 0.0219,
    },
    Tolerance {
        scene: "turned glows",
        scale: 1.0,
        mean: 0.304,
        max: 104,
        over_eight: 0.0076,
    },
    Tolerance {
        scene: "turned glows",
        scale: 2.0,
        mean: 0.178,
        max: 51,
        over_eight: 0.0033,
    },
    Tolerance {
        scene: "turned gradients",
        scale: 1.0,
        mean: 0.498,
        max: 66,
        over_eight: 0.0139,
    },
    Tolerance {
        scene: "turned gradients",
        scale: 2.0,
        mean: 0.272,
        max: 95,
        over_eight: 0.0067,
    },
    Tolerance {
        scene: "turned borders",
        scale: 1.0,
        mean: 0.266,
        max: 119,
        over_eight: 0.0074,
    },
    Tolerance {
        scene: "turned borders",
        scale: 2.0,
        mean: 0.131,
        max: 168,
        over_eight: 0.0035,
    },
    Tolerance {
        scene: "turned shadows",
        scale: 1.0,
        mean: 0.165,
        max: 63,
        over_eight: 0.0046,
    },
    Tolerance {
        scene: "turned shadows",
        scale: 2.0,
        mean: 0.114,
        max: 93,
        over_eight: 0.0024,
    },
    Tolerance {
        scene: "turned rounded clips",
        scale: 1.0,
        mean: 0.325,
        max: 161,
        over_eight: 0.0089,
    },
    Tolerance {
        scene: "turned rounded clips",
        scale: 2.0,
        mean: 0.133,
        max: 114,
        over_eight: 0.0044,
    },
    Tolerance {
        scene: "turned groups",
        scale: 1.0,
        mean: 0.041,
        max: 24,
        over_eight: 0.0006,
    },
    Tolerance {
        scene: "turned groups",
        scale: 2.0,
        mean: 0.021,
        max: 41,
        over_eight: 0.0003,
    },
    Tolerance {
        scene: "turned images",
        scale: 1.0,
        mean: 0.125,
        max: 86,
        over_eight: 0.0035,
    },
    Tolerance {
        scene: "turned images",
        scale: 2.0,
        mean: 0.071,
        max: 69,
        over_eight: 0.0016,
    },
    Tolerance {
        scene: "turned paths",
        scale: 1.0,
        mean: 0.945,
        max: 177,
        over_eight: 0.0346,
    },
    Tolerance {
        scene: "turned paths",
        scale: 2.0,
        mean: 0.413,
        max: 150,
        over_eight: 0.016,
    },
    Tolerance {
        scene: "turned gradients in boxes",
        scale: 1.0,
        mean: 0.957,
        max: 126,
        over_eight: 0.0324,
    },
    Tolerance {
        scene: "turned gradients in boxes",
        scale: 2.0,
        mean: 0.538,
        max: 158,
        over_eight: 0.0164,
    },
    Tolerance {
        scene: "turned text",
        scale: 1.0,
        mean: 0.652,
        max: 86,
        over_eight: 0.0272,
    },
    Tolerance {
        scene: "turned text",
        scale: 2.0,
        mean: 0.321,
        max: 117,
        over_eight: 0.0128,
    },
    Tolerance {
        scene: "turned gradients in text",
        scale: 1.0,
        mean: 1.003,
        max: 90,
        over_eight: 0.0413,
    },
    Tolerance {
        scene: "turned gradients in text",
        scale: 2.0,
        mean: 0.5,
        max: 117,
        over_eight: 0.0199,
    },
    Tolerance {
        scene: "turned colr emoji",
        scale: 1.0,
        mean: 0.599,
        max: 96,
        over_eight: 0.0218,
    },
    Tolerance {
        scene: "turned colr emoji",
        scale: 2.0,
        mean: 0.312,
        max: 114,
        over_eight: 0.0095,
    },
    Tolerance {
        scene: "twice turned box grid",
        scale: 1.0,
        mean: 2.0,
        max: 191,
        over_eight: 0.05,
    },
    Tolerance {
        scene: "twice turned box grid",
        scale: 2.0,
        mean: 2.0,
        max: 101,
        over_eight: 0.0215,
    },
    Tolerance {
        scene: "grayscale",
        scale: 1.0,
        mean: 0.1002,
        max: 50,
        over_eight: 0.00251,
    },
    Tolerance {
        scene: "grayscale",
        scale: 2.0,
        mean: 0.0566,
        max: 59,
        over_eight: 0.00112,
    },
    Tolerance {
        scene: "brightness",
        scale: 1.0,
        mean: 0.0988,
        max: 66,
        over_eight: 0.00176,
    },
    Tolerance {
        scene: "brightness",
        scale: 2.0,
        mean: 0.0583,
        max: 68,
        over_eight: 0.00084,
    },
    Tolerance {
        scene: "contrast",
        scale: 1.0,
        mean: 0.1182,
        max: 81,
        over_eight: 0.00226,
    },
    Tolerance {
        scene: "contrast",
        scale: 2.0,
        mean: 0.0665,
        max: 80,
        over_eight: 0.00107,
    },
    Tolerance {
        scene: "saturate",
        scale: 1.0,
        mean: 0.1145,
        max: 81,
        over_eight: 0.00221,
    },
    Tolerance {
        scene: "saturate",
        scale: 2.0,
        mean: 0.0699,
        max: 80,
        over_eight: 0.00109,
    },
    Tolerance {
        scene: "faint blur",
        scale: 1.0,
        mean: 0.0835,
        max: 45,
        over_eight: 0.00200,
    },
    Tolerance {
        scene: "faint blur",
        scale: 2.0,
        mean: 0.0466,
        max: 15,
        over_eight: 0.00017,
    },
    Tolerance {
        scene: "small blur",
        scale: 1.0,
        mean: 0.0716,
        max: 9,
        over_eight: 0.0,
    },
    Tolerance {
        scene: "small blur",
        scale: 2.0,
        mean: 0.0469,
        max: 6,
        over_eight: 0.0,
    },
    Tolerance {
        scene: "large blur",
        scale: 1.0,
        mean: 0.1392,
        max: 3,
        over_eight: 0.0,
    },
    Tolerance {
        scene: "large blur",
        scale: 2.0,
        mean: 0.079,
        max: 5,
        over_eight: 0.0,
    },
    Tolerance {
        scene: "nested filters",
        scale: 1.0,
        mean: 0.4754,
        max: 3,
        over_eight: 0.0,
    },
    Tolerance {
        scene: "nested filters",
        scale: 2.0,
        mean: 0.4943,
        max: 3,
        over_eight: 0.0,
    },
    Tolerance {
        scene: "turned filters",
        scale: 1.0,
        mean: 0.3983,
        max: 9,
        over_eight: 0.0,
    },
    Tolerance {
        scene: "turned filters",
        scale: 2.0,
        mean: 0.3843,
        max: 9,
        over_eight: 0.0,
    },
    Tolerance {
        scene: "filtered text",
        scale: 1.0,
        mean: 1.1214,
        max: 41,
        over_eight: 0.04020,
    },
    Tolerance {
        scene: "filtered text",
        scale: 2.0,
        mean: 0.3405,
        max: 14,
        over_eight: 0.00005,
    },
    Tolerance {
        scene: "backdrops",
        scale: 1.0,
        mean: 0.6885,
        max: 159,
        over_eight: 0.01586,
    },
    Tolerance {
        scene: "backdrops",
        scale: 2.0,
        mean: 0.2583,
        max: 141,
        over_eight: 0.00642,
    },
    Tolerance {
        scene: "backdrops over filters",
        scale: 1.0,
        mean: 0.2952,
        max: 36,
        over_eight: 0.00170,
    },
    Tolerance {
        scene: "backdrops over filters",
        scale: 2.0,
        mean: 0.2772,
        max: 39,
        over_eight: 0.00054,
    },
    Tolerance {
        scene: "turned backdrops",
        scale: 1.0,
        mean: 0.1565,
        max: 45,
        over_eight: 0.00305,
    },
    Tolerance {
        scene: "turned backdrops",
        scale: 2.0,
        mean: 0.0801,
        max: 56,
        over_eight: 0.00094,
    },
    Tolerance {
        scene: "transparent window",
        scale: 1.0,
        mean: 0.1581,
        max: 89,
        over_eight: 0.00380,
    },
    Tolerance {
        scene: "transparent window",
        scale: 2.0,
        mean: 0.0700,
        max: 81,
        over_eight: 0.00210,
    },
];

/// The mean, maximum and over-8 difference of one channel over one image.
#[derive(Clone, Copy)]
struct Metrics {
    /// The absolute differences averaged over all pixels.
    mean: f64,
    /// The largest single difference.
    max: u32,
    /// The fraction of channel values differing by more than 8.
    over_eight: f64,
}

/// One scene: its name and how to mount it.
type Scene = (&'static str, fn() -> Element<Panel>);

#[test]
fn both_renderers_draw_the_feature_subset_within_the_calibrated_tolerances() {
    let Some((device, queue, adapter)) = headless_device() else {
        return;
    };
    eprintln!("parity adapter: {adapter}");
    TextSystem::bundled_only().install();
    TextSystem::with(|system| system.register_font(smudge_test::VARIABLE_FONT))
        .expect("the test font is a font");
    for font in [smudge_test::COLR_FONT, smudge_test::CBDT_FONT] {
        TextSystem::with(|system| system.register_font(font)).expect("the test font is a font");
    }

    let mut gpu_renderers: HashMap<(u32, u32), GpuRenderer> = HashMap::new();
    let mut violations = Vec::new();
    for (name, build) in scenes() {
        for scale in SCALES {
            let mut app = App::new(
                AppConfig {
                    viewport: VIEWPORT,
                    scale,
                    clear_color: Color::WHITE.into(),
                    repaint: RepaintMode::Full,
                },
                build,
            );
            let (width, height) = app.surface_size();
            let frame = app.frame();
            let mut cpu = CpuRenderer::new(width, height);
            cpu.render(&frame);
            let gpu = gpu_renderers.entry((width, height)).or_insert_with(|| {
                GpuRenderer::new(device.clone(), queue.clone(), width, height)
                    .expect("the test extent is valid")
            });
            gpu.render(&frame);

            let mut cpu_pixels = cpu.pixels().to_vec();
            unpremultiply(&mut cpu_pixels);
            let gpu_pixels = gpu.read_pixels().expect("GPU readback succeeded");
            let metrics = compare(&cpu_pixels, &gpu_pixels);
            print_metrics(name, scale, &metrics);

            let tolerance = TOLERANCES
                .iter()
                .find(|tolerance| tolerance.scene == *name && tolerance.scale == scale);
            let Some(tolerance) = tolerance else {
                violations.push(format!("{name} at scale {scale} has no recorded tolerance"));
                continue;
            };
            if let Some(report) = exceed(&metrics, tolerance) {
                write_failure_images(name, scale, width, height, &cpu_pixels, &gpu_pixels);
                violations.push(format!("{name} at scale {scale} {report}"));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "the renderers disagree past the calibrated tolerances:\n{}",
        violations.join("\n")
    );
}

/// Both have the colors multiplied by their alpha, as a window shows them.
#[test]
fn a_transparent_window_looks_the_same_with_both_renderers() {
    const NAME: &str = "transparent window";
    let Some((device, queue, adapter)) = headless_device() else {
        return;
    };
    eprintln!("parity adapter: {adapter}");
    let tolerance = |scale: f32| {
        let mut each = TOLERANCES.iter();
        each.find(|one| one.scene == NAME && one.scale == scale)
            .expect("every scale has one")
    };
    for (card, shadow) in [
        (Color::rgb(250, 250, 252), Color::rgba(0, 0, 0, 90)),
        (Color::rgb(36, 38, 44), Color::rgba(0, 0, 0, 170)),
    ] {
        for scale in SCALES {
            let config = AppConfig {
                viewport: VIEWPORT,
                scale,
                clear_color: Color::TRANSPARENT.into(),
                repaint: RepaintMode::Full,
            };
            let mut app = App::new(config, move || {
                let offset = Point { x: 0.0, y: 3.0 };
                let shadow = Shadow::new(offset, 9.0, shadow);
                panel().child(
                    at(40.0, 30.0, 120.0, 80.0)
                        .corner_radius(12.0)
                        .background(card)
                        .shadows(Rc::<[Shadow]>::from([shadow])),
                )
            });
            let (width, height) = app.surface_size();
            let frame = app.frame();
            let mut cpu = CpuRenderer::new(width, height);
            cpu.render(&frame);
            let mut gpu = GpuRenderer::new(device.clone(), queue.clone(), width, height)
                .expect("the test extent is valid");
            gpu.render(&frame);
            let mut shown = gpu.read_pixels().expect("GPU readback succeeded");
            for pixel in shown.as_chunks_mut::<4>().0 {
                let alpha = u32::from(pixel[3]);
                for channel in &mut pixel[..3] {
                    *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
                }
            }
            assert_eq!(shown[3], 0, "nothing is in the corner of the window");
            let metrics = compare(cpu.pixels(), &shown);
            print_metrics(NAME, scale, &metrics);
            assert_eq!(exceed(&metrics, tolerance(scale)), None, "at {scale}");
        }
    }
}

#[test]
fn small_blur_shadows_sample_pixel_centers_at_each_scale() {
    use smudge_core::app::FrameOutput;
    use smudge_core::geometry::{PixelRect, Rect};
    use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};

    let Some((device, queue, adapter)) = headless_device() else {
        return;
    };
    eprintln!("parity adapter: {adapter}");

    let mut list = DisplayList::new();
    for (rect, offset) in [
        (Rect::new(16.0, 16.0, 44.0, 38.0), Point::default()),
        (
            Rect::new(72.0, 17.0, 101.5, 38.5),
            Point { x: 0.25, y: 0.75 },
        ),
    ] {
        list.push_offset(offset);
        list.push_op(PaintOp::Shadow {
            rect,
            radius: 0.0,
            blur: 1.0,
            color: Color::BLACK,
        });
        list.pop_offset();
    }
    list.finish();
    let mut violations = Vec::new();
    for scale in SCALES {
        let width = (VIEWPORT.width * scale) as u32;
        let height = (VIEWPORT.height * scale) as u32;
        let damage = [PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        }];
        let frame = FrameOutput {
            list: &list,
            externals: &ExternalTable::default(),
            damage: &damage,
            full: true,
            clear_color: Color::WHITE,
            scale,
        };
        let mut cpu = CpuRenderer::new(width, height);
        cpu.render(&frame);
        let mut gpu = GpuRenderer::new(device.clone(), queue.clone(), width, height)
            .expect("the test extent is valid");
        gpu.render(&frame);
        let metrics = compare(
            cpu.pixels(),
            &gpu.read_pixels().expect("GPU readback succeeded"),
        );
        print_metrics("small blur shadows", scale, &metrics);
        for (channel, metric) in ["r", "g", "b", "a"].iter().zip(metrics) {
            if metric.max > 1 || metric.mean > 0.01 {
                violations.push(format!(
                    "scale {scale}, channel {channel}: mean {:.4}, max {}",
                    metric.mean, metric.max
                ));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "small-blur shadow edges must sample the same pixel centers:\n{}",
        violations.join("\n")
    );
}

#[test]
fn invalid_or_zero_blur_shadows_match_rounded_fills() {
    use smudge_core::app::FrameOutput;
    use smudge_core::geometry::Rect;
    use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};

    let Some((device, queue, adapter)) = headless_device() else {
        return;
    };
    eprintln!("parity adapter: {adapter}");

    let mut shadows = DisplayList::new();
    let mut fills = DisplayList::new();
    for list in [&mut shadows, &mut fills] {
        list.push_offset(Point { x: 3.25, y: 4.5 });
        list.push_clip(Rect::new(8.0, 8.0, 185.0, 130.0));
    }
    for (index, blur) in [0.0, -4.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY]
        .into_iter()
        .enumerate()
    {
        let left = 10.5 + index as f32 * 35.0;
        let rect = Rect::new(left, 12.25, left + 30.0, 39.75);
        let radius = if index % 2 == 0 { 80.0 } else { 0.0 };
        let color = Color::rgba(35, 75, 140, 180);
        shadows.push_op(PaintOp::Shadow {
            rect,
            radius,
            blur,
            color,
        });
        fills.push_op(PaintOp::FillRect {
            rect,
            radius: Corners::all(radius.min(rect.width().min(rect.height()) / 2.0)),
            brush: color.into(),
        });
    }
    for list in [&mut shadows, &mut fills] {
        list.pop_clip();
        list.pop_offset();
        list.finish();
    }
    for scale in SCALES {
        let width = (VIEWPORT.width * scale) as u32;
        let height = (VIEWPORT.height * scale) as u32;
        let mut gpu = GpuRenderer::new(device.clone(), queue.clone(), width, height)
            .expect("the test extent is valid");
        let mut frame = FrameOutput {
            list: &fills,
            externals: &ExternalTable::default(),
            damage: &[],
            full: true,
            clear_color: Color::WHITE,
            scale,
        };
        gpu.render(&frame);
        let expected = gpu.read_pixels().expect("GPU readback succeeded");
        frame.list = &shadows;
        gpu.render(&frame);
        let actual = gpu.read_pixels().expect("GPU readback succeeded");
        assert!(
            actual == expected,
            "invalid and zero blur draw ordinary fitted rounded fills at scale {scale}"
        );
    }
}

#[test]
fn rounded_images_apply_edge_coverage_once_and_keep_their_samples() {
    use smudge_core::app::FrameOutput;
    use smudge_core::geometry::{PixelRect, Rect};
    use smudge_core::image::Image;
    use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};

    let pattern = Image::from_straight_rgba(
        2,
        2,
        vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ],
    )
    .expect("four pixels fill the buffer");
    let translucent = Image::from_straight_rgba(1, 1, vec![255, 255, 255, 128])
        .expect("one pixel fills the buffer");
    let rect = Rect::new(0.5, 0.0, 16.5, 16.0);
    let radius = Corners::all(2.0);
    let tint = Color::rgba(255, 0, 0, 128);
    let mut list = DisplayList::new();
    for (x, image, corners, tint, clipped) in [
        (0.0, &pattern, radius, None, false),
        (20.0, &pattern, Corners::ZERO, None, false),
        (40.0, &translucent, radius, None, false),
        (60.0, &translucent, radius, Some(tint), false),
        (80.0, &pattern, radius, None, true),
    ] {
        list.push_offset(Point { x, y: 0.0 });
        if clipped {
            list.push_clip(rect);
        }
        list.push_op(PaintOp::Image {
            rect,
            radius: corners,
            image: image.clone(),
            tint,
        });
        if clipped {
            list.pop_clip();
        }
        list.pop_offset();
    }
    list.finish();
    let frame = FrameOutput {
        list: &list,
        externals: &ExternalTable::default(),
        damage: &[PixelRect {
            x: 0,
            y: 0,
            width: 100,
            height: 16,
        }],
        full: true,
        clear_color: Color::TRANSPARENT,
        scale: 1.0,
    };
    let check = |backend: &str, pixels: &[u8]| {
        let at = |x: usize, y: usize| pixels.as_chunks::<4>().0[y * 100 + x];
        let rounded = at(0, 8)[3];
        let square = at(20, 8)[3];
        eprintln!("{backend} straight-edge alpha: rounded {rounded}, square {square}");
        assert!(rounded.abs_diff(square) <= 1);
        assert!(at(0, 0)[3] < at(20, 0)[3]);
        for (x, expected) in [(0, 128), (20, 128), (40, 64), (60, 32), (68, 64), (80, 64)] {
            let alpha = at(x, 8)[3];
            assert!(
                alpha.abs_diff(expected) <= 1,
                "{backend} at ({x},8): {alpha}"
            );
        }
        assert_eq!(at(3, 3), [255, 0, 0, 255]);
        assert_eq!(at(13, 3), [0, 255, 0, 255]);
        assert_eq!(at(3, 13), [0, 0, 255, 255]);
        for y in 2..14 {
            for x in 2..15 {
                assert_eq!(at(x, y), at(20 + x, y), "{backend} sample at ({x},{y})");
            }
        }
    };
    let mut cpu = CpuRenderer::new(100, 16);
    cpu.render(&frame);
    check("CPU", cpu.pixels());
    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    let mut gpu = GpuRenderer::new(device, queue, 100, 16).expect("the test extent is valid");
    gpu.render(&frame);
    check("GPU", &gpu.read_pixels().expect("GPU readback succeeded"));
}

#[test]
fn empty_fills_and_clips_preserve_the_visible_sibling() {
    use smudge_core::app::FrameOutput;
    use smudge_core::geometry::{PixelRect, Rect};
    use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};

    let side = 48;
    let mut cpu = CpuRenderer::new(side, side);
    let mut gpu = headless_device().map(|(device, queue, _)| {
        GpuRenderer::new(device, queue, side, side).expect("the test extent is valid")
    });
    let fill = |rect, radius, color: Color| PaintOp::FillRect {
        rect,
        radius,
        brush: color.into(),
    };
    let mut list = DisplayList::new();
    let outer = Rect::new(0.0, 0.0, 24.0, 16.0);
    let empty_rects = [
        Rect::new(12.0, 2.0, 2.0, 12.0),
        Rect::new(2.0, 12.0, 12.0, 2.0),
        Rect::new(2.5, 2.0, 2.5, 12.0),
        Rect::new(2.0, 2.5, 12.0, 2.5),
        Rect::new(f32::NAN, 2.0, 12.0, 12.0),
        Rect::new(2.0, 2.0, 12.0, f32::NAN),
    ];
    for rect in empty_rects {
        for radius in [Corners::ZERO, Corners::all(2.0)] {
            list.push_op(fill(rect, radius, Color::BLACK));
        }
    }
    list.push_offset(Point { x: 2.0, y: 2.0 });
    list.push_clip(outer);
    list.push_group(0.5);
    for rect in empty_rects {
        for rounded in [false, true] {
            if rounded {
                list.push_rounded_clip(rect, Corners::all(2.0));
            } else {
                list.push_clip(rect);
            }
            list.push_group(0.5);
            list.push_clip(outer);
            list.push_op(fill(outer, Corners::ZERO, Color::BLACK));
            list.pop_clip();
            list.pop_group();
            list.push_op(fill(outer, Corners::ZERO, Color::BLACK));
            list.pop_clip();
        }
    }
    list.push_op(fill(
        Rect::new(18.0, 2.0, 28.0, 8.0),
        Corners::ZERO,
        Color::rgb(255, 0, 0),
    ));
    list.pop_group();
    list.pop_clip();
    list.pop_offset();
    list.push_clip(Rect::new(28.0, 5.25, 32.0, 5.75));
    list.push_op(fill(
        Rect::new(30.25, 4.0, 30.75, 8.0),
        Corners::ZERO,
        Color::BLACK,
    ));
    list.pop_clip();
    list.finish();

    for scale in [1.0, 1.5] {
        let frame = FrameOutput {
            list: &list,
            externals: &ExternalTable::default(),
            damage: &[PixelRect {
                x: 0,
                y: 0,
                width: side,
                height: side,
            }],
            full: true,
            clear_color: Color::WHITE,
            scale,
        };
        cpu.render(&frame);
        let physical = |v: f32| (v * scale) as usize;
        let pixel = |x, y| {
            let start = 4 * (physical(y) * side as usize + physical(x));
            &cpu.pixels()[start..start + 4]
        };
        assert_eq!(pixel(7.0, 7.0), [255; 4]);
        assert_eq!(pixel(27.0, 6.0), [255; 4]);
        let sibling = pixel(21.0, 6.0);
        assert_eq!(sibling[0], 255);
        assert!(sibling[1].abs_diff(128) <= 1 && sibling[2] == sibling[1]);
        assert!(pixel(30.5, 5.5)[0] < 255);
        if let Some(gpu) = &mut gpu {
            gpu.render(&frame);
            let readback = gpu.read_pixels().expect("GPU readback succeeded");
            let actual = readback.as_chunks::<4>().0;
            let expected = cpu.pixels().as_chunks::<4>().0;
            for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
                if *expected == [255; 4] {
                    assert_eq!(actual, expected, "scale {scale}, pixel {index}");
                } else {
                    assert!(
                        actual
                            .iter()
                            .zip(expected)
                            .all(|(a, b)| a.abs_diff(*b) <= 1),
                        "scale {scale}, pixel {index}: GPU {actual:?}, CPU {expected:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn borders_without_an_inner_area_fill_only_their_outer_bounds() {
    use smudge_core::app::FrameOutput;
    use smudge_core::geometry::{PixelRect, Rect};
    use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};

    let mut list = DisplayList::new();
    for (left, right) in [(12.0, 2.0), (16.0, 26.0)] {
        list.push_op(PaintOp::StrokeRect {
            rect: Rect::new(left, 2.0, right, 12.0),
            radius: Corners::ZERO,
            width: 5.0,
            brush: Color::BLACK.into(),
        });
        list.push_op(PaintOp::StrokeSides {
            rect: Rect::new(left, 14.0, right, 24.0),
            radius: Corners::ZERO,
            widths: Edges::xy(5.0, 1.0),
            brush: Color::BLACK.into(),
        });
    }
    list.finish();

    let mut cpu = CpuRenderer::new(48, 40);
    let mut gpu = headless_device().map(|(device, queue, _)| {
        GpuRenderer::new(device, queue, 48, 40).expect("the test extent is valid")
    });
    for scale in [1.0, 1.5] {
        let frame = FrameOutput {
            list: &list,
            externals: &ExternalTable::default(),
            damage: &[PixelRect {
                x: 0,
                y: 0,
                width: 48,
                height: 40,
            }],
            full: true,
            clear_color: Color::WHITE,
            scale,
        };
        cpu.render(&frame);
        let physical = |v: f32| (v * scale) as usize;
        let check = |backend: &str, pixels: &[u8]| {
            for (index, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                let x = index % 48;
                let y = index / 48;
                let filled = (physical(16.0)..physical(26.0)).contains(&x)
                    && ((physical(2.0)..physical(12.0)).contains(&y)
                        || (physical(14.0)..physical(24.0)).contains(&y));
                let expected = if filled { [0, 0, 0, 255] } else { [255; 4] };
                assert_eq!(
                    *pixel, expected,
                    "{backend} scale {scale}, pixel ({x}, {y})"
                );
            }
        };
        check("CPU", cpu.pixels());
        if let Some(gpu) = &mut gpu {
            gpu.render(&frame);
            check("GPU", &gpu.read_pixels().expect("GPU readback succeeded"));
        }
    }
}

#[test]
fn opacity_groups_apply_each_fractional_clip_once() {
    use smudge_core::app::FrameOutput;
    use smudge_core::geometry::{PixelRect, Rect};
    use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};

    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    let side = 48;
    let mut gpu = GpuRenderer::new(device, queue, side, side).expect("the test extent is valid");
    let mut cpu = CpuRenderer::new(side, side);
    let fill = |rect| PaintOp::FillRect {
        rect,
        radius: Corners::ZERO,
        brush: Color::WHITE.into(),
    };
    for (scale, offset, left, edge) in [(1.0, 0.0, 0.5, 0), (1.5, 1.0, 0.0, 1)] {
        let clip = Rect::new(left, 0.0, 16.0, 16.0);
        let mut list = DisplayList::new();
        list.push_offset(Point { x: offset, y: 0.0 });
        list.push_clip(clip);
        list.push_group(0.5);
        list.push_op(fill(Rect::new(-1.0, 0.0, 24.0, 10.0)));
        list.push_op(fill(Rect::new(4.0, 0.0, 12.0, 10.0)));
        list.push_clip(clip);
        list.push_group(0.5);
        list.push_op(fill(Rect::new(-1.0, 10.0, 24.0, 14.0)));
        list.pop_group();
        list.pop_clip();
        list.push_op(fill(Rect::new(-1.0, 14.0, 24.0, 16.0)));
        list.pop_group();
        list.pop_clip();
        list.pop_offset();
        list.push_clip(Rect::new(0.0, 20.0, 5.0, 24.0));
        list.push_clip(Rect::new(6.0, 20.0, 12.0, 24.0));
        list.push_group(0.5);
        list.push_op(fill(Rect::new(0.0, 20.0, 12.0, 24.0)));
        list.pop_group();
        list.pop_clip();
        list.pop_clip();
        list.push_op(fill(Rect::new(8.0, 26.0, 12.0, 30.0)));
        list.finish();

        let frame = FrameOutput {
            list: &list,
            externals: &ExternalTable::default(),
            damage: &[PixelRect {
                x: 0,
                y: 0,
                width: side,
                height: side,
            }],
            full: true,
            clear_color: Color::TRANSPARENT,
            scale,
        };
        cpu.render(&frame);
        gpu.render(&frame);
        let readback = gpu.read_pixels().expect("GPU readback succeeded");
        for (backend, pixels) in [("CPU", cpu.pixels()), ("GPU", &readback[..])] {
            let physical = |logical: u32| (logical as f32 * scale) as u32;
            for (x, y, expected) in [
                (edge, physical(8), 64),
                (physical(8), physical(8), 128),
                (physical(20), physical(8), 0),
                (edge, physical(12), 16),
                (physical(8), physical(12), 64),
                (edge, physical(15), 64),
                (physical(8), physical(15), 128),
                (physical(2), physical(22), 0),
                (physical(8), physical(22), 0),
                (physical(10), physical(28), 255),
            ] {
                let alpha = pixels[((y * side + x) * 4 + 3) as usize];
                assert!(
                    alpha.abs_diff(expected) <= 1,
                    "{backend} at scale {scale}, ({x},{y}): expected {expected}, got {alpha}"
                );
            }
        }
    }
}

/// The gradients are longer than their ramp has colors, so each color of the
/// ramp shows, and a renderer that rounds another way puts an edge beside the
/// pixel of the other one.
#[test]
fn a_hard_edge_of_a_gradient_lies_on_the_same_pixel_on_both_renderers() {
    use smudge_core::app::FrameOutput;
    use smudge_core::brush::{Extend, Gradient};
    use smudge_core::geometry::{Corners, PixelRect, Point, Rect};
    use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};

    let (width, height) = (1300, 340);
    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    let (red, blue) = (Color::rgb(255, 0, 0), Color::rgb(0, 0, 255));
    let fading = Color::rgba(0, 0, 255, 0);
    let kinds = [
        Gradient::linear(Point { x: 5.0, y: 0.0 }, Point { x: 628.0, y: 40.0 }),
        Gradient::radial(Point { x: 20.0, y: 30.0 }, 611.0),
        Gradient::conic(Point { x: 640.0, y: 150.0 }, 0.4),
    ];
    let mut list = DisplayList::new();
    let mut gpu = GpuRenderer::new(device, queue, width, height).expect("the extent is valid");
    let mut cpu = CpuRenderer::new(width, height);
    for kind in kinds {
        for extend in [Extend::Pad, Extend::Repeat, Extend::Reflect] {
            let gradient = kind
                .clone()
                .with_stop(0.0, red)
                .with_stop(0.37, blue)
                .with_stop(0.37, red)
                .with_stop(0.61, fading)
                .with_stop(0.61, blue)
                .with_stop(1.0, red)
                .with_extend(extend);
            list.clear();
            list.push_op(PaintOp::FillRect {
                rect: Rect::new(0.0, 0.0, width as f32, height as f32),
                radius: Corners::ZERO,
                brush: gradient.into(),
            });
            list.finish();
            let frame = FrameOutput {
                list: &list,
                externals: &ExternalTable::default(),
                damage: &[PixelRect {
                    x: 0,
                    y: 0,
                    width,
                    height,
                }],
                full: true,
                clear_color: Color::WHITE,
                scale: 1.0,
            };
            cpu.render(&frame);
            gpu.render(&frame);
            let drawn = gpu.read_pixels().expect("GPU readback succeeded");
            let pairs = cpu.pixels().chunks(4).zip(drawn.chunks(4));
            let far = pairs.filter(|(one, other)| {
                let mut channels = one.iter().zip(*other);
                channels.any(|(one, other)| one.abs_diff(*other) > 2)
            });
            let far = far.count();
            eprintln!("{extend:?}: {far} pixels differ");
            assert!(far <= 60, "{far} pixels of {kind:?} {extend:?}");
        }
    }
}

/// A scene of square clips whose edges fall inside pixels at scales 1.25
/// and 1.5, drawn through both renderers.
///
/// Both rasterizers compute the same pixel areas against the same straight
/// edges, so their bytes may differ only where coverage rounds to a byte,
/// once per clip layer, twice for the nested clip. The partly covered row
/// must be a blend on both, which fails while the CPU rounds clip edges
/// outward.
#[test]
fn a_fractional_clip_edge_blends_the_same_way_on_both_renderers() {
    use smudge_core::app::FrameOutput;
    use smudge_core::geometry::{PixelRect, Rect};
    use smudge_core::paint::{DisplayList, ExternalTable, PaintOp};

    let Some((device, queue, adapter)) = headless_device() else {
        return;
    };
    eprintln!("parity adapter: {adapter}");

    let fill = |rect: Rect, color: Color| PaintOp::FillRect {
        rect,
        radius: Corners::ZERO,
        brush: color.into(),
    };
    let mut list = DisplayList::new();
    list.push_clip(Rect::new(0.0, 0.0, 200.0, 4.6));
    list.push_op(fill(
        Rect::new(0.0, 0.0, 200.0, 20.0),
        Color::rgb(220, 60, 40),
    ));
    list.push_op(fill(
        Rect::new(50.0, 0.0, 200.0, 20.0),
        Color::rgb(40, 80, 200),
    ));
    list.push_clip(Rect::new(8.0, 0.0, 120.0, 2.2));
    list.push_op(fill(
        Rect::new(0.0, 0.0, 200.0, 20.0),
        Color::rgb(30, 160, 90),
    ));
    list.pop_clip();
    list.pop_clip();
    list.push_offset(Point { x: 0.4, y: 1.2 });
    list.push_clip(Rect::new(0.0, 7.0, 60.0, 10.2));
    list.push_op(fill(
        Rect::new(-10.0, -10.0, 200.0, 40.0),
        Color::rgb(240, 180, 40),
    ));
    list.pop_clip();
    list.pop_offset();
    list.finish();

    for scale in [1.25, 1.5] {
        let width = (VIEWPORT.width * scale) as u32;
        let height = (VIEWPORT.height * scale) as u32;
        let damage = [PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        }];
        let frame = FrameOutput {
            list: &list,
            externals: &ExternalTable::default(),
            damage: &damage,
            full: true,
            clear_color: Color::WHITE,
            scale,
        };
        let mut cpu = CpuRenderer::new(width, height);
        cpu.render(&frame);
        let mut gpu = GpuRenderer::new(device.clone(), queue.clone(), width, height)
            .expect("the test extent is valid");
        gpu.render(&frame);
        let cpu_pixels = cpu.pixels().to_vec();
        let gpu_pixels = gpu.read_pixels().expect("GPU readback succeeded");

        let at = |pixels: &[u8], x: u32, y: u32| {
            let start = (y * width + x) as usize * 4;
            [
                pixels[start],
                pixels[start + 1],
                pixels[start + 2],
                pixels[start + 3],
            ]
        };
        let row = (4.6 * scale) as u32;
        for (name, edge) in [
            ("CPU", at(&cpu_pixels, 100, row)),
            ("GPU", at(&gpu_pixels, 100, row)),
        ] {
            assert_ne!(
                edge,
                [40, 80, 200, 255],
                "{name} draws the partly covered row whole"
            );
            assert_ne!(edge, [255; 4], "{name} empties the partly covered row");
        }

        let metrics = compare(&cpu_pixels, &gpu_pixels);
        print_metrics("fractional clips", scale, &metrics);
        for (channel, metrics) in ["r", "g", "b", "a"].iter().zip(metrics) {
            let max = if scale == 1.5 { 3 } else { 2 };
            assert!(
                metrics.max <= max,
                "scale {scale}, channel {channel}: max {}",
                metrics.max
            );
            assert!(
                metrics.mean <= 0.05,
                "scale {scale}, channel {channel}: mean {:.4}",
                metrics.mean
            );
        }
    }
}

#[test]
fn a_place_draws_like_coordinates_that_hold_it() {
    use smudge_core::app::FrameOutput;
    use smudge_core::geometry::PixelRect;
    use smudge_core::paint::ExternalTable;
    use smudge_test::places::{placed_rows, without_places};
    use smudge_text::{TextLayout, TextStyle};

    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    TextSystem::bundled_only().install();
    let runs = TextLayout::new("Row gy", &TextStyle::default(), None).paint_runs();
    let text =
        smudge_test::drawn::glyph_ops(runs, Point { x: 5.0, y: 4.0 }, Color::BLACK).remove(0);
    for scale in SCALES {
        let (width, height) = ((130.0 * scale) as u32, (90.0 * scale) as u32);
        for scroll in [0.0, 7.5, 40.75] {
            let list = placed_rows(&text, Point { x: 0.0, y: scroll });
            let [placed, flat] = [&list, &without_places(&list)].map(|list| {
                let mut gpu = GpuRenderer::new(device.clone(), queue.clone(), width, height)
                    .expect("the test extent is valid");
                gpu.render(&FrameOutput {
                    list,
                    externals: &ExternalTable::default(),
                    damage: &[PixelRect {
                        x: 0,
                        y: 0,
                        width,
                        height,
                    }],
                    full: true,
                    clear_color: Color::WHITE,
                    scale,
                });
                gpu.read_pixels().expect("GPU readback succeeded")
            });
            assert!(placed.iter().any(|byte| *byte < 200), "the rows show");
            for metric in compare(&placed, &flat) {
                assert!(
                    metric.max <= 1,
                    "scale {scale}, scrolled by {scroll}: up to {}",
                    metric.max
                );
            }
        }
    }
}

#[test]
fn a_row_at_a_far_place_draws_where_the_scroll_brings_it() {
    use smudge_core::app::FrameOutput;
    use smudge_core::geometry::PixelRect;
    use smudge_core::paint::ExternalTable;

    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    let (width, height) = (60, 12);
    let [near, far] = [0.0, 16_777_216.0].map(|place| {
        let mut gpu = GpuRenderer::new(device.clone(), queue.clone(), width, height)
            .expect("the test extent is valid");
        gpu.render(&FrameOutput {
            list: &smudge_test::places::line_at(place),
            externals: &ExternalTable::default(),
            damage: &[PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            }],
            full: true,
            clear_color: Color::WHITE,
            scale: 1.0,
        });
        gpu.read_pixels().expect("GPU readback succeeded")
    });
    assert!(near.iter().any(|byte| *byte < 200), "the line shows");
    assert!(near == far);
}

#[test]
fn an_evicted_image_uploads_again_and_renders_identically() {
    let Some((device, queue, adapter)) = headless_device() else {
        return;
    };
    eprintln!("parity adapter: {adapter}");

    // One frame with the images, then three frames that draw other images
    // of the same sizes, which drops the cached brushes at the start of the
    // third frame after the images' last use, then the first images again.
    // The same `Image` values come back, so their ids are the ones the cache
    // dropped: the re-rendered frame must match the first byte for byte, and
    // must not show the stand-ins that filled the frames between. A fresh
    // renderer's cold upload of the same frame must match both.
    let config = || AppConfig {
        viewport: VIEWPORT,
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Full,
    };
    let (width, height) = (VIEWPORT.width as u32, VIEWPORT.height as u32);
    let mut gpu = GpuRenderer::new(device.clone(), queue.clone(), width, height)
        .expect("the test extent is valid");
    let sources = image_sources(0);
    let stand_ins = image_sources(97);

    let mut app = App::new(config(), {
        let sources = sources.clone();
        move || images_of(sources)
    });
    let frame = app.frame();
    gpu.render(&frame);
    let first = gpu.read_pixels().expect("GPU readback succeeded");

    let mut between = Vec::new();
    for _ in 0..3 {
        let mut idle = App::new(config(), {
            let stand_ins = stand_ins.clone();
            move || images_of(stand_ins)
        });
        gpu.render(&idle.frame());
        between = gpu.read_pixels().expect("GPU readback succeeded");
    }
    assert_ne!(first, between, "the stand-ins draw different pixels");

    let mut app = App::new(config(), move || images_of(sources));
    let frame = app.frame();
    gpu.render(&frame);
    let again = gpu.read_pixels().expect("GPU readback succeeded");
    assert_eq!(
        first, again,
        "an image that outlived its cache entry renders the same bytes"
    );

    let mut fresh =
        GpuRenderer::new(device, queue, width, height).expect("the test extent is valid");
    fresh.render(&frame);
    assert_eq!(
        fresh.read_pixels().expect("GPU readback succeeded"),
        again,
        "the re-upload matches a cold upload"
    );
}

#[test]
fn text_that_returns_after_its_font_was_released_renders_identically() {
    let Some((device, queue, adapter)) = headless_device() else {
        return;
    };
    eprintln!("parity adapter: {adapter}");
    TextSystem::bundled_only().install();
    let config = || AppConfig {
        viewport: VIEWPORT,
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Full,
    };
    let (width, height) = (VIEWPORT.width as u32, VIEWPORT.height as u32);
    let mut gpu = GpuRenderer::new(device, queue, width, height).expect("the test extent is valid");
    let mut text = App::new(config(), text_lines);
    let mut idle = App::new(config(), plain_rects);

    gpu.render(&text.frame());
    let first = gpu.read_pixels().expect("GPU readback succeeded");
    let frame = idle.frame();
    for _ in 0..65 {
        gpu.render(&frame);
    }
    assert_ne!(first, gpu.read_pixels().expect("GPU readback succeeded"));
    let mut text = App::new(config(), text_lines);
    gpu.render(&text.frame());
    assert_eq!(first, gpu.read_pixels().expect("GPU readback succeeded"));
}

/// Counts the pixels with one channel at least 80 above another, and the
/// pixels that are not white.
fn colored_and_inked(pixels: &[u8]) -> (usize, usize) {
    let pixels = pixels.as_chunks::<4>().0;
    let colored = pixels
        .iter()
        .filter(|&&[r, g, b, _]| r.max(g).max(b) - r.min(g).min(b) >= 80)
        .count();
    let inked = pixels.iter().filter(|&&pixel| pixel != [255; 4]).count();
    (colored, inked)
}

#[test]
fn corrupt_color_tables_draw_outlines_on_both_renderers() {
    use smudge_core::app::FrameOutput;
    use smudge_core::geometry::{PixelRect, Rect};
    use smudge_core::paint::PositionedGlyph;
    use smudge_core::paint::{DisplayList, ExternalTable, FontBlob, GlyphRun, PaintOp};

    let Some((device, queue, adapter)) = headless_device() else {
        return;
    };
    eprintln!("parity adapter: {adapter}");
    let colr = smudge_test::table(smudge_test::COLR_FONT, b"COLR").expect("the font has COLR");
    let layers = u32::from_be_bytes(colr[18..22].try_into().expect("four bytes")) as usize;
    // Each case: the font, the glyphs drawn and whether they leave ink. The
    // star (glyph 3) has an outline, the emoji have none, and the heart
    // (glyph 2) is left out of the broken layers because its COLRv0 record
    // still draws there on the CPU.
    let cases = [
        (
            smudge_test::flip_table_bytes(smudge_test::COLR_FONT, b"CPAL", 8, usize::MAX),
            vec![1, 2, 3],
            true,
        ),
        (
            smudge_test::flip_table_bytes(smudge_test::COLR_FONT, b"COLR", layers + 4, 1),
            vec![1],
            false,
        ),
        (
            smudge_test::break_cbdt_images(smudge_test::CBDT_FONT),
            vec![1, 2],
            false,
        ),
    ];
    let (width, height) = (400, 150);
    let mut gpu = GpuRenderer::new(device, queue, width, height).expect("the test extent is valid");
    for (index, (font, ids, outlines)) in cases.into_iter().enumerate() {
        let font = font.expect("the font has the table");
        let mut list = DisplayList::new();
        list.push_op(PaintOp::Glyphs {
            origin: Point::default(),
            brush: Color::BLACK.into(),
            run: Arc::new(GlyphRun {
                font: FontBlob {
                    id: u64::MAX - index as u64,
                    data: Arc::new(font),
                    index: 0,
                },
                size: 60.0,
                glyphs: ids
                    .into_iter()
                    .zip(0..)
                    .map(|(id, slot)| PositionedGlyph {
                        id,
                        x: 10.0 + slot as f32 * 80.0,
                        y: 90.0,
                    })
                    .collect(),
                embolden: 0.0,
                skew: 0.0,
                coords: Vec::new(),
                ink_bounds: Rect::new(0.0, 0.0, width as f32, height as f32),
            }),
        });
        list.finish();
        let frame = FrameOutput {
            list: &list,
            externals: &ExternalTable::default(),
            damage: &[PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            }],
            full: true,
            clear_color: Color::WHITE,
            scale: 1.0,
        };
        gpu.render(&frame);
        let mut cpu = CpuRenderer::new(width, height);
        cpu.render(&frame);
        for (name, pixels) in [
            ("GPU", gpu.read_pixels().expect("GPU readback succeeded")),
            ("CPU", cpu.pixels().to_vec()),
        ] {
            let (colored, inked) = colored_and_inked(&pixels);
            assert_eq!(colored, 0, "case {index} on the {name} draws no color");
            assert_eq!(
                inked > 500,
                outlines,
                "case {index} on the {name} draws the outlines the font has"
            );
        }
    }
}

#[test]
fn an_image_wider_than_the_gpu_atlas_draws_downscaled() {
    let Some((device, queue, adapter)) = headless_device() else {
        return;
    };
    eprintln!("parity adapter: {adapter}");

    // 9000 pixels is past the largest side vello's image atlas can hold,
    // so the GPU renderer must draw a downscaled copy. The left half is red
    // and the right half blue, so the copy must keep the picture, not only
    // cover the rectangle.
    let (source_width, source_height) = (9000u32, 400u32);
    let mut pixels = Vec::with_capacity(source_width as usize * source_height as usize * 4);
    for _ in 0..source_height {
        for x in 0..source_width {
            let color = if x < source_width / 2 {
                [220, 30, 30, 255]
            } else {
                [30, 30, 220, 255]
            };
            pixels.extend_from_slice(&color);
        }
    }
    let wide =
        smudge_core::image::Image::from_premultiplied_rgba(source_width, source_height, pixels)
            .expect("the halves fill the buffer");
    let config = AppConfig {
        viewport: VIEWPORT,
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Full,
    };
    let mut app = App::new(config, move || {
        panel().child(
            image(Some(wide))
                .absolute()
                .width(px(180.0))
                .height(px(8.0))
                .inset(Edges {
                    left: Length::px(10.0),
                    top: Length::px(10.0),
                    right: Length::auto(),
                    bottom: Length::auto(),
                }),
        )
    });
    let (width, height) = app.surface_size();
    let frame = app.frame();
    let mut gpu = GpuRenderer::new(device, queue, width, height).expect("the test extent is valid");
    gpu.render(&frame);
    let gpu_pixels = gpu.read_pixels().expect("GPU readback succeeded");
    let mut cpu = CpuRenderer::new(width, height);
    cpu.render(&frame);
    let mut cpu_pixels = cpu.pixels().to_vec();
    unpremultiply(&mut cpu_pixels);

    let at = |pixels: &[u8], x: u32, y: u32| {
        let start = (y * width + x) as usize * 4;
        [
            pixels[start],
            pixels[start + 1],
            pixels[start + 2],
            pixels[start + 3],
        ]
    };
    assert_eq!(at(&gpu_pixels, 50, 14), [220, 30, 30, 255], "the red half");
    assert_eq!(
        at(&gpu_pixels, 150, 14),
        [30, 30, 220, 255],
        "the blue half"
    );
    let metrics = compare(&cpu_pixels, &gpu_pixels);
    for (channel, metrics) in ["r", "g", "b", "a"].iter().zip(metrics) {
        assert!(
            metrics.mean < 0.1,
            "channel {channel} differs from the CPU by {:.4} on average",
            metrics.mean
        );
    }
}

#[test]
fn a_gallery_of_camera_photos_draws_every_photo() {
    let Some((device, queue, adapter)) = headless_device() else {
        return;
    };
    eprintln!("parity adapter: {adapter}");

    // Five photos of 4032 by 3024 pixels hold about 61 million pixels, and
    // one 8192 by 8192 image atlas packs only four of them, so the GPU
    // renderer must hand each over at the size it is drawn at.
    let photos: Vec<_> = (0..5u8)
        .map(|index| solid_image(4032, 3024, 30 + index * 40))
        .collect();
    let places: Vec<(f32, f32)> = (0..5)
        .map(|index| (4.0 + index as f32 * 39.0, 10.0))
        .collect();
    let scene = {
        let photos = photos.clone();
        let places = places.clone();
        move || {
            photos
                .into_iter()
                .zip(places)
                .fold(panel(), |gallery, (photo, (left, top))| {
                    gallery.child(sized_image(photo, left, top, 36.0, 27.0))
                })
        }
    };
    assert_images_drawn(device, queue, scene, &photos, &places, (36.0, 27.0));
}

#[test]
fn thumbnails_clipped_out_of_view_leave_the_visible_ones_drawn() {
    let Some((device, queue, adapter)) = headless_device() else {
        return;
    };
    eprintln!("parity adapter: {adapter}");

    // Eighteen sources of 2048 by 2048 pixels are more than the sixteen one
    // image atlas holds. They are drawn at full size in a row scrolled to
    // its end, so only the last two show through the clip, and they come
    // last in paint order, where an overflowing atlas drops images first.
    let count = 18u8;
    let sources: Vec<_> = (0..count)
        .map(|index| solid_image(2048, 2048, 20 + index * 12))
        .collect();
    let side = 70.0;
    let left_of = move |index: u8| 10.0 + (f32::from(index) - f32::from(count - 2)) * (side + 4.0);
    let scene = {
        let sources = sources.clone();
        move || {
            let row = sources.into_iter().enumerate().fold(
                at(10.0, 10.0, 160.0, 80.0).clip(true),
                |row, (index, source)| {
                    let index = u8::try_from(index).expect("eighteen sources");
                    row.child(sized_image(source, left_of(index), 4.0, side, side))
                },
            );
            panel().child(row)
        }
    };
    let visible = &sources[usize::from(count - 2)..];
    let places: Vec<(f32, f32)> = (count - 2..count)
        .map(|index| (10.0 + left_of(index), 14.0))
        .collect();
    assert_images_drawn(device, queue, scene, visible, &places, (side, side));
}

/// Renders one frame of `scene` through both renderers and checks that each
/// of `images`, drawn at its place in `places` with `size`, shows its color
/// at its center on both.
fn assert_images_drawn<E: smudge_core::element::IntoElement + 'static>(
    device: Device,
    queue: Queue,
    scene: impl FnOnce() -> E + 'static,
    images: &[smudge_core::image::Image],
    places: &[(f32, f32)],
    (width, height): (f32, f32),
) {
    let config = AppConfig {
        viewport: VIEWPORT,
        scale: 1.0,
        clear_color: Color::WHITE.into(),
        repaint: RepaintMode::Full,
    };
    let mut app = App::new(config, scene);
    let (surface_width, surface_height) = app.surface_size();
    let frame = app.frame();
    let mut gpu = GpuRenderer::new(device, queue, surface_width, surface_height)
        .expect("the test extent is valid");
    gpu.render(&frame);
    let gpu_pixels = gpu.read_pixels().expect("GPU readback succeeded");
    let mut cpu = CpuRenderer::new(surface_width, surface_height);
    cpu.render(&frame);
    let mut cpu_pixels = cpu.pixels().to_vec();
    unpremultiply(&mut cpu_pixels);

    let at = |pixels: &[u8], x: u32, y: u32| {
        let start = (y * surface_width + x) as usize * 4;
        [
            pixels[start],
            pixels[start + 1],
            pixels[start + 2],
            pixels[start + 3],
        ]
    };
    for (index, (image, (left, top))) in images.iter().zip(places).enumerate() {
        let (x, y) = ((left + width / 2.0) as u32, (top + height / 2.0) as u32);
        let expected = &image.pixels()[..4];
        assert_eq!(
            at(&cpu_pixels, x, y),
            expected,
            "the CPU draws image {index}"
        );
        assert_eq!(
            at(&gpu_pixels, x, y),
            expected,
            "the GPU draws image {index}"
        );
    }
}

/// An image of `width` by `height` pixels of one opaque gray, `shade`.
fn solid_image(width: u32, height: u32, shade: u8) -> smudge_core::image::Image {
    let pixels = [shade, shade, shade, 255].repeat(width as usize * height as usize);
    smudge_core::image::Image::from_premultiplied_rgba(width, height, pixels)
        .expect("the shade fills the buffer")
}

/// `source` drawn at `left`, `top` with `width` and `height`, out of the
/// flow.
fn sized_image(
    source: smudge_core::image::Image,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
) -> Element<smudge_widgets::ImageView> {
    image(Some(source))
        .absolute()
        .width(px(width))
        .height(px(height))
        .inset(Edges {
            left: Length::px(left),
            top: Length::px(top),
            right: Length::auto(),
            bottom: Length::auto(),
        })
}

/// The device that all tests of this file draw with, or none without a GPU.
///
/// It lives until the process ends. Vulkan's validation layer, which debug builds
/// load where it is installed, crashes when one thread destroys a device while
/// another thread uses a different one.
fn headless_device() -> Option<(Device, Queue, String)> {
    static SHARED: OnceLock<Option<(Device, Queue, String)>> = OnceLock::new();
    SHARED.get_or_init(open_device).clone()
}

fn open_device() -> Option<(Device, Queue, String)> {
    use futures_executor::block_on;

    let adapter = block_on(instance().request_adapter(&wgpu::RequestAdapterOptions::default()))
        .inspect_err(|error| {
            eprintln!("skipping: could not request a headless GPU adapter: {error}")
        })
        .ok()?;
    let info = adapter.get_info();
    let name = format!("{} on {:?}", info.name, info.backend);
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: device_limits(&adapter),
        required_features: device_features(&adapter) & !wgpu::Features::PIPELINE_CACHE,
        ..Default::default()
    }))
    .inspect_err(|error| eprintln!("skipping: could not request a headless GPU device: {error}"))
    .ok()?;
    Some((device, queue, name))
}

/// Converts premultiplied RGBA8 pixels to straight alpha in place.
fn unpremultiply(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha == 0 {
            pixel[..3].fill(0);
        } else if alpha != 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha) as u8;
            }
        }
    }
}

/// Compares both images per channel, which must be straight alpha throughout.
fn compare(cpu: &[u8], gpu: &[u8]) -> [Metrics; 4] {
    let pixels = (cpu.len() / 4) as f64;
    let mut sums = [0u64; 4];
    let mut maxs = [0u32; 4];
    let mut over_eight = [0u64; 4];
    for (cpu, gpu) in cpu.as_chunks::<4>().0.iter().zip(gpu.as_chunks::<4>().0) {
        for channel in 0..4 {
            let difference = u8::abs_diff(cpu[channel], gpu[channel]);
            sums[channel] += u64::from(difference);
            maxs[channel] = maxs[channel].max(u32::from(difference));
            if difference > 8 {
                over_eight[channel] += 1;
            }
        }
    }
    std::array::from_fn(|channel| Metrics {
        mean: sums[channel] as f64 / pixels,
        max: maxs[channel],
        over_eight: over_eight[channel] as f64 / pixels,
    })
}

/// Prints one line per channel with the three metrics of the scene and scale.
fn print_metrics(name: &str, scale: f32, metrics: &[Metrics; 4]) {
    let channels = ["r", "g", "b", "a"];
    let columns: Vec<String> = metrics
        .iter()
        .zip(channels)
        .map(|(metrics, channel)| {
            format!(
                "{channel} mean {:.8} max {} over8 {:.8}",
                metrics.mean, metrics.max, metrics.over_eight
            )
        })
        .collect();
    eprintln!("{name} s{}: {}", scale, columns.join("  "));
}

/// Returns a report of every metric past its tolerance, or `None` when all
/// four channels stay within them.
fn exceed(metrics: &[Metrics; 4], tolerance: &Tolerance) -> Option<String> {
    let channels = ["r", "g", "b", "a"];
    let mut reports = Vec::new();
    for (metrics, channel) in metrics.iter().zip(channels) {
        if metrics.mean > tolerance.mean {
            reports.push(format!(
                "{channel} mean {:.4} past {:.4}",
                metrics.mean, tolerance.mean
            ));
        }
        if metrics.max > tolerance.max {
            reports.push(format!(
                "{channel} max {} past {}",
                metrics.max, tolerance.max
            ));
        }
        if metrics.over_eight > tolerance.over_eight {
            reports.push(format!(
                "{channel} over8 {:.5} past {:.5}",
                metrics.over_eight, tolerance.over_eight
            ));
        }
    }
    if reports.is_empty() {
        None
    } else {
        Some(reports.join(", "))
    }
}

/// Writes the CPU and GPU images and their per-channel difference under
/// `target/smudge-test-failures/parity/`, named after the scene and scale.
fn write_failure_images(name: &str, scale: f32, width: u32, height: u32, cpu: &[u8], gpu: &[u8]) {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("smudge-test-failures")
        .join("parity");
    if let Err(error) = std::fs::create_dir_all(&directory) {
        eprintln!("could not create {}: {error}", directory.display());
        return;
    }
    let tag = format!("{}-s{}", name.replace(' ', "-"), scale);
    let mut difference = Vec::with_capacity(cpu.len());
    for (cpu, gpu) in cpu.as_chunks::<4>().0.iter().zip(gpu.as_chunks::<4>().0) {
        difference.extend([
            u8::abs_diff(cpu[0], gpu[0]),
            u8::abs_diff(cpu[1], gpu[1]),
            u8::abs_diff(cpu[2], gpu[2]),
            255,
        ]);
    }
    for (suffix, pixels) in [
        ("cpu.png", cpu),
        ("gpu.png", gpu),
        ("diff.png", &difference),
    ] {
        let path = directory.join(format!("{tag}-{suffix}"));
        match png(pixels, width, height) {
            Some(bytes) => {
                if let Err(error) = std::fs::write(&path, bytes) {
                    eprintln!("could not write {}: {error}", path.display());
                }
            }
            None => eprintln!("could not encode {}", path.display()),
        }
    }
}

/// Encodes straight-alpha RGBA8 pixels as a PNG image.
fn png(pixels: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    let data = pixmap.data_mut();
    for (pixel, source) in data
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(pixels.as_chunks::<4>().0)
    {
        let alpha = u32::from(source[3]);
        for (target, channel) in pixel[..3].iter_mut().zip(source[..3].iter()) {
            *target = ((u32::from(*channel) * alpha + 127) / 255) as u8;
        }
        pixel[3] = source[3];
    }
    pixmap.encode_png().ok()
}

/// A fixed length at `left`, `top` with `width` and `height`, out of the flow.
fn at(left: f32, top: f32, width: f32, height: f32) -> Element<Panel> {
    panel()
        .absolute()
        .width(px(width))
        .height(px(height))
        .inset(Edges {
            left: Length::px(left),
            top: Length::px(top),
            right: Length::auto(),
            bottom: Length::auto(),
        })
}

/// Opaque rectangles over one another, one translucent, one past each surface
/// edge and one with no coverage at all.
fn plain_rects() -> Element<Panel> {
    panel()
        .child(at(8.0, 8.0, 60.0, 40.0).background(Color::rgb(40, 60, 180)))
        .child(at(40.0, 30.0, 80.0, 50.0).background(Color::rgba(200, 40, 40, 128)))
        .child(at(150.0, 100.0, 80.0, 60.0).background(Color::rgb(30, 140, 60)))
        .child(at(-12.0, 60.0, 30.0, 30.0).background(Color::rgb(230, 200, 40)))
        .child(at(120.0, 20.0, 40.0, 30.0).background(Color::rgba(90, 90, 90, 0)))
}

/// Rounded rectangles at rising radii, one past the fittable radius, and one
/// translucent over an opaque one.
fn rounded_rects() -> Element<Panel> {
    panel()
        .child(
            at(6.0, 10.0, 50.0, 40.0)
                .corner_radius(2.0)
                .background(Color::rgb(150, 40, 90)),
        )
        .child(
            at(70.0, 10.0, 50.0, 40.0)
                .corner_radius(6.0)
                .background(Color::rgb(40, 120, 150)),
        )
        .child(
            at(134.0, 10.0, 50.0, 40.0)
                .corner_radius(20.0)
                .background(Color::rgb(120, 150, 30)),
        )
        .child(
            at(20.0, 70.0, 50.0, 40.0)
                .corner_radius(30.0)
                .background(Color::rgb(90, 60, 160)),
        )
        .child(
            at(60.0, 90.0, 90.0, 50.0)
                .corner_radius(10.0)
                .background(Color::rgba(30, 30, 140, 140)),
        )
}

/// Shadows inside of a card with a border, a pill and a box with corners of its
/// own: blurred, sharp, spread, layered and around a hole that is gone.
fn inner_shadows() -> Element<Panel> {
    let layer =
        |x, y, blur, spread, color| Shadow::new(Point { x, y }, blur, color).with_spread(spread);
    let dark = Color::rgba(35, 50, 90, 180);
    panel()
        .child(at(0.0, 0.0, 200.0, 150.0).background(Color::rgb(235, 239, 245)))
        .child(
            at(12.25, 10.5, 80.5, 50.0)
                .corner_radius(9.0)
                .border(2.0)
                .border_color(Color::rgb(120, 70, 30))
                .background(Color::rgb(250, 220, 170))
                .inner_shadows(Rc::<[Shadow]>::from([
                    layer(0.0, 4.0, 10.0, 0.0, dark),
                    layer(0.0, -1.0, 0.0, 0.0, Color::rgba(255, 255, 255, 200)),
                ])),
        )
        .child(
            at(108.0, 14.0, 78.0, 30.0)
                .corner_radius(40.0)
                .background(Color::rgb(215, 195, 235))
                .inner_shadows(Rc::<[Shadow]>::from([layer(3.0, 3.0, 6.0, 1.0, dark)])),
        )
        .child(
            at(14.0, 80.5, 90.0, 52.25)
                .corner_radii(Corners {
                    top_left: 20.0,
                    top_right: 0.0,
                    bottom_right: 11.0,
                    bottom_left: 4.0,
                })
                .background(Color::rgb(190, 230, 190))
                .inner_shadows(Rc::<[Shadow]>::from([layer(0.0, 0.0, 14.0, 4.0, dark)])),
        )
        .child(
            at(124.5, 84.0, 50.0, 40.0)
                .corner_radius(6.0)
                .background(Color::rgb(180, 220, 235))
                .inner_shadows(Rc::<[Shadow]>::from([layer(0.0, 0.0, 3.0, 30.0, dark)])),
        )
}

/// Soft square, rounded and pill shadows, layered with opposing offsets and
/// spreads, plus an unblurred shadow and a fractional child clipped by its
/// offset parent.
fn shadows() -> Element<Panel> {
    let one = |offset, blur, color, spread| {
        Rc::<[Shadow]>::from([Shadow::new(offset, blur, color).with_spread(spread)])
    };
    panel()
        .child(at(0.0, 0.0, 200.0, 150.0).background(Color::rgb(235, 239, 245)))
        .child(
            at(13.25, 12.5, 44.5, 28.25)
                .background(Color::rgb(250, 220, 170))
                .shadows(one(
                    Point { x: 3.5, y: 5.25 },
                    8.0,
                    Color::rgba(35, 50, 90, 180),
                    0.0,
                )),
        )
        .child(
            at(78.5, 13.25, 43.0, 29.5)
                .corner_radius(8.0)
                .background(Color::rgb(180, 220, 235))
                .shadows(Rc::<[Shadow]>::from([
                    Shadow::new(
                        Point { x: 4.0, y: 5.0 },
                        12.0,
                        Color::rgba(30, 50, 100, 150),
                    )
                    .with_spread(3.0),
                    Shadow::new(
                        Point { x: -3.0, y: -2.0 },
                        4.0,
                        Color::rgba(170, 35, 70, 180),
                    )
                    .with_spread(-2.0),
                ])),
        )
        .child(
            at(147.25, 14.5, 33.0, 25.5)
                .corner_radius(40.0)
                .background(Color::rgb(215, 195, 235))
                .shadows(one(
                    Point { x: 0.5, y: 6.25 },
                    6.0,
                    Color::rgba(80, 30, 110, 190),
                    -3.0,
                )),
        )
        .child(
            at(14.5, 84.25, 43.5, 29.0)
                .corner_radius(7.0)
                .background(Color::rgb(190, 230, 190))
                .shadows(one(
                    Point { x: 6.25, y: 7.5 },
                    0.0,
                    Color::rgba(25, 85, 40, 180),
                    2.0,
                )),
        )
        .child(
            at(92.0, 77.0, 86.0, 53.0)
                .clip(true)
                .background(Color::rgb(220, 225, 235))
                .child(
                    at(49.5, 22.25, 34.5, 24.5)
                        .corner_radius(6.5)
                        .background(Color::rgb(245, 190, 150))
                        .shadows(one(
                            Point { x: 4.5, y: 5.25 },
                            10.0,
                            Color::rgba(100, 45, 20, 210),
                            1.5,
                        )),
                ),
        )
}

/// Groups at partial opacity over an opaque backdrop: one holding two
/// overlapping boxes, which must not show through each other, and a group
/// nested inside another, whose opacities multiply.
fn groups() -> Element<Panel> {
    panel()
        .child(at(0.0, 0.0, 240.0, 180.0).background(Color::rgb(40, 120, 200)))
        .child(
            at(10.0, 10.0, 120.0, 90.0)
                .opacity(0.5)
                .child(at(0.0, 0.0, 70.0, 60.0).background(Color::rgb(230, 60, 60)))
                .child(at(40.0, 20.0, 70.0, 60.0).background(Color::rgb(250, 220, 60))),
        )
        .child(
            at(130.0, 90.0, 100.0, 80.0)
                .opacity(0.8)
                .background(Color::rgb(40, 40, 40))
                .child(
                    at(20.0, 15.0, 60.0, 50.0)
                        .opacity(0.5)
                        .corner_radius(8.0)
                        .background(Color::rgb(60, 200, 120)),
                ),
        )
}

/// Borders of rising widths, a rounded border, a translucent border and a
/// border thicker than its box, which fills it whole.
fn borders() -> Element<Panel> {
    panel()
        .child(
            at(8.0, 10.0, 50.0, 40.0)
                .border(1.0)
                .border_color(Color::rgb(180, 30, 30)),
        )
        .child(
            at(74.0, 10.0, 50.0, 40.0)
                .border(2.0)
                .border_color(Color::rgb(30, 130, 60))
                .background(Color::rgb(240, 240, 220)),
        )
        .child(
            at(140.0, 10.0, 50.0, 40.0)
                .border(8.0)
                .border_color(Color::rgb(60, 60, 190)),
        )
        .child(
            at(20.0, 70.0, 44.0, 36.0)
                .corner_radius(8.0)
                .border(3.0)
                .border_color(Color::rgb(150, 80, 20))
                .background(Color::rgb(250, 210, 120)),
        )
        .child(
            at(90.0, 70.0, 10.0, 10.0)
                .border(8.0)
                .border_color(Color::rgb(20, 20, 20)),
        )
        .child(
            at(120.0, 70.0, 60.0, 44.0)
                .corner_radius(12.0)
                .border(6.0)
                .border_color(Color::rgba(120, 20, 150, 160)),
        )
}

/// Borders with a width of their own on each side: a bottom border alone,
/// four different widths, four different widths inside rounded corners over
/// a background, translucent sides inside rounder corners, a pill whose
/// bottom border alone leaves its top corners empty, and a pill whose bottom
/// border is wider than the pill less its radius.
fn border_sides() -> Element<Panel> {
    let sides = |top: f32, right: f32, bottom: f32, left: f32| Edges {
        top,
        right,
        bottom,
        left,
    };
    panel()
        .child(
            at(8.0, 10.0, 60.0, 30.0)
                .border_edges(sides(0.0, 0.0, 2.0, 0.0))
                .border_color(Color::rgb(40, 40, 40)),
        )
        .child(
            at(84.0, 10.0, 60.0, 40.0)
                .border_edges(sides(1.0, 3.0, 5.0, 7.0))
                .border_color(Color::rgb(30, 130, 60)),
        )
        .child(
            at(20.0, 64.0, 70.0, 48.0)
                .corner_radius(12.0)
                .border_edges(sides(2.0, 4.0, 8.0, 10.0))
                .border_color(Color::rgb(150, 80, 20))
                .background(Color::rgb(250, 210, 120)),
        )
        .child(
            at(110.0, 64.0, 70.0, 48.0)
                .corner_radius(16.0)
                .border_edges(sides(0.0, 6.0, 0.0, 6.0))
                .border_color(Color::rgba(120, 20, 150, 160)),
        )
        .child(
            at(150.0, 10.0, 40.0, 20.0)
                .corner_radius(10.0)
                .border_edges(sides(0.0, 0.0, 4.0, 0.0))
                .border_color(Color::rgb(20, 20, 20)),
        )
        .child(
            at(150.0, 120.0, 40.0, 20.0)
                .corner_radius(10.0)
                .border_edges(sides(0.0, 0.0, 15.0, 0.0))
                .border_color(Color::rgb(20, 20, 20)),
        )
}

/// Panels rounded by a radius of their own at each corner: a card rounded
/// only at the bottom with a border, a tab rounded only at the top, and
/// four different radii over a background with a border of unequal sides.
fn corner_radii() -> Element<Panel> {
    let radii = |top_left: f32, top_right: f32, bottom_right: f32, bottom_left: f32| Corners {
        top_left,
        top_right,
        bottom_right,
        bottom_left,
    };
    panel()
        .child(
            at(8.0, 10.0, 70.0, 50.0)
                .background(Color::rgb(60, 110, 200))
                .border(2.0)
                .border_color(Color::rgb(20, 30, 60))
                .corner_radii(radii(0.0, 0.0, 14.0, 14.0)),
        )
        .child(
            at(100.0, 10.0, 60.0, 30.0)
                .background(Color::rgb(220, 120, 60))
                .corner_radii(radii(10.0, 10.0, 0.0, 0.0)),
        )
        .child(
            at(30.0, 76.0, 120.0, 60.0)
                .background(Color::rgb(240, 230, 200))
                .border_edges(Edges {
                    top: 1.0,
                    right: 3.0,
                    bottom: 5.0,
                    left: 2.0,
                })
                .border_color(Color::rgb(90, 40, 120))
                .corner_radii(radii(4.0, 12.0, 20.0, 28.0)),
        )
}

/// Clips nested two deep, with content that overflows every clip edge.
fn nested_clips() -> Element<Panel> {
    panel().child(
        at(10.0, 10.0, 120.0, 90.0)
            .clip(true)
            .background(Color::rgb(225, 230, 240))
            .child(
                at(60.0, 30.0, 100.0, 80.0)
                    .clip(true)
                    .background(Color::rgb(200, 220, 200))
                    .child(at(70.0, 40.0, 80.0, 80.0).background(Color::rgb(200, 80, 30))),
            )
            .child(at(-20.0, 50.0, 40.0, 30.0).background(Color::rgb(120, 40, 160))),
    )
}

/// Rounded clipping nodes: a bordered card with a full-bleed child, a
/// rounded clip nested in it, and a scrolled view with its own corners.
fn rounded_clips() -> Element<Panel> {
    panel()
        .child(
            at(8.0, 8.0, 110.0, 80.0)
                .clip(true)
                .corner_radius(18.0)
                .border(3.0)
                .border_color(Color::rgb(30, 40, 60))
                .background(Color::rgb(250, 240, 200))
                .child(at(-10.0, -10.0, 130.0, 100.0).background(Color::rgb(40, 90, 170)))
                .child(
                    at(50.0, 30.0, 70.0, 60.0)
                        .clip(true)
                        .corner_radius(12.0)
                        .child(at(-5.0, -5.0, 80.0, 70.0).background(Color::rgb(200, 80, 30))),
                ),
        )
        .child(
            at(130.0, 20.0, 60.0, 110.0)
                .clip(true)
                .corner_radii(Corners {
                    top_left: 20.0,
                    top_right: 4.0,
                    bottom_right: 14.0,
                    bottom_left: 0.0,
                })
                .scroll_offset(Point { x: 0.0, y: 23.5 })
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(70.0))
                        .background(Color::rgb(120, 40, 160)),
                )
                .child(
                    panel()
                        .width(px(60.0))
                        .height(px(90.0))
                        .background(Color::rgb(40, 160, 90)),
                ),
        )
}

/// Three lines in three faces and three colors, so a wrong glyph color, a
/// wrong face or a font blob mixed up with another diverges per channel.
fn text_lines() -> Element<Panel> {
    panel()
        .column()
        .padding(px(14.0))
        .gap(Size {
            width: 0.0,
            height: 10.0,
        })
        .child(
            label("Parity smudge 12")
                .font_size(16.0)
                .text_color(Color::rgb(20, 60, 200)),
        )
        .child(
            label("mono {glyphs} 07")
                .font_size(13.0)
                .font_family(FontFamily::Monospace)
                .text_color(Color::rgb(160, 30, 30)),
        )
        .child(
            label("Bold parity")
                .font_size(14.0)
                .font_weight(700)
                .text_color(Color::rgb(10, 110, 70)),
        )
}

/// The test variable font at its lightest, middle and heaviest weights,
/// which only a renderer that draws its variation coordinates tells apart.
fn variable_text() -> Element<Panel> {
    let line = |weight: u16| {
        label("Variable weight")
            .font_size(18.0)
            .font_family(FontFamily::named(smudge_test::VARIABLE_FAMILY))
            .font_weight(weight)
            .text_color(Color::rgb(20, 20, 20))
    };
    panel()
        .column()
        .padding(px(14.0))
        .gap(Size {
            width: 0.0,
            height: 8.0,
        })
        .child(line(100))
        .child(line(500))
        .child(line(900))
}

/// Emoji of the test font `family` at two sizes, and when the font has it
/// the star whose first layer takes the text color, in red.
fn emoji(family: &'static str, star: bool) -> Element<Panel> {
    let line = |text: &'static str, size: f32| {
        label(text)
            .font_size(size)
            .font_family(FontFamily::named(family))
            .text_color(Color::rgb(200, 30, 40))
    };
    let mut column = panel()
        .column()
        .padding(px(10.0))
        .gap(Size {
            width: 0.0,
            height: 6.0,
        })
        .child(line("\u{1F600}\u{2764}\u{1F600}", 18.0))
        .child(line("\u{1F600}\u{2764}", 40.0));
    if star {
        column = column.child(line("\u{2B50}\u{2B50}", 28.0));
    }
    column
}

/// COLRv1 emoji and a COLRv0 star from the COLR test font.
fn colr_emoji() -> Element<Panel> {
    emoji(smudge_test::COLR_FAMILY, true)
}

/// The COLRv1 sweep gradient square of the COLR test font, at two sizes.
///
/// The gradient orientation must agree, not just the square's footprint.
fn colr_sweep() -> Element<Panel> {
    let line = |size: f32| {
        label("\u{E000}")
            .font_size(size)
            .font_family(FontFamily::named(smudge_test::COLR_FAMILY))
    };
    panel()
        .row()
        .padding(px(10.0))
        .gap(Size {
            width: 10.0,
            height: 0.0,
        })
        .child(line(24.0))
        .child(line(64.0))
}

/// Bitmap emoji from the CBDT test font.
fn cbdt_emoji() -> Element<Panel> {
    emoji(smudge_test::CBDT_FAMILY, false)
}

/// The box grid of the benchmark's first scene at the test viewport: rounded,
/// bordered boxes wrapping over the width, each an opaque color from a fixed
/// seed.
fn box_grid() -> Element<Panel> {
    let mut colors = Rng::new(GRID_SEED);
    let mut grid = panel()
        .row()
        .wrap(true)
        .width(px(VIEWPORT.width))
        .gap(Size {
            width: 2.0,
            height: 2.0,
        });
    for _ in 0..GRID_BOXES {
        grid = grid.child(
            panel()
                .width(px(38.0))
                .height(px(38.0))
                .corner_radius(8.0)
                .border(2.0)
                .border_color(Color::rgb(70, 74, 88))
                .background(colors.color()),
        );
    }
    panel().align_items(Align::Start).child(grid)
}

/// A gradient image stretched over rounded rects: one at a fractional
/// position, one translucent, one stretched from a small source, and one
/// clipped by a big radius, so sampling, blending and clipping all differ
/// between the rasterizers.
fn images() -> Element<Panel> {
    images_of(image_sources(0))
}

/// One source reused with opaque, translucent, transparent and absent tints,
/// rounded corners, fractional offsets, and a clipped opacity group.
fn tinted_images() -> Element<Panel> {
    let mut pixels = Vec::new();
    for y in 0..12 {
        for x in 0..16 {
            let alpha = [0, 64, 128, 255][x / 4];
            pixels.extend_from_slice(&[(x * 15) as u8, (y * 20) as u8, 180, alpha]);
        }
    }
    let source = smudge_core::image::Image::from_straight_rgba(16, 12, pixels)
        .expect("the alpha bands fill the buffer");
    let positioned = |left, top, width, height, tint: Option<Color>, radius| {
        let image = image(Some(source.clone()));
        let image = if let Some(tint) = tint {
            image.tint(tint)
        } else {
            image
        };
        image
            .absolute()
            .width(px(width))
            .height(px(height))
            .corner_radius(radius)
            .inset(Edges {
                left: Length::px(left),
                top: Length::px(top),
                right: Length::auto(),
                bottom: Length::auto(),
            })
    };
    panel()
        .background(Color::rgb(225, 230, 240))
        .child(positioned(
            6.25,
            8.5,
            72.0,
            48.0,
            Some(Color::rgb(210, 35, 65)),
            10.0,
        ))
        .child(positioned(
            100.5,
            11.25,
            76.0,
            44.0,
            Some(Color::rgba(25, 160, 70, 140)),
            15.0,
        ))
        .child(positioned(
            8.0,
            78.0,
            48.0,
            48.0,
            Some(Color::rgba(30, 60, 230, 0)),
            8.0,
        ))
        .child(positioned(64.0, 80.0, 48.0, 48.0, None, 6.0))
        .child(
            at(122.25, 70.5, 64.0, 64.0)
                .clip(true)
                .opacity(0.65)
                .background(Color::rgb(245, 210, 150))
                .child(positioned(
                    -8.5,
                    9.25,
                    80.0,
                    48.0,
                    Some(Color::rgba(35, 65, 220, 190)),
                    14.0,
                )),
        )
}

/// The four sources of [`images`], their seeds shifted by `shift`, so two
/// sets of the same sizes can draw different pixels.
fn image_sources(shift: u8) -> [smudge_core::image::Image; 4] {
    [
        gradient_image(24, 16, 10u8.wrapping_add(shift)),
        gradient_image(8, 8, 140u8.wrapping_add(shift)),
        gradient_image(3, 3, 90u8.wrapping_add(shift)),
        gradient_image(24, 16, 30u8.wrapping_add(shift)),
    ]
}

/// The scene of [`images`], drawing `sources` in its four places.
fn images_of(sources: [smudge_core::image::Image; 4]) -> Element<Panel> {
    let positioned = |left: f32, top: f32, source: smudge_core::image::Image, radius: f32| {
        let width = source.width();
        let height = source.height();
        image(Some(source))
            .absolute()
            .width(px(width as f32 * 2.0))
            .height(px(height as f32 * 2.0))
            .corner_radius(radius)
            .inset(Edges {
                left: Length::px(left),
                top: Length::px(top),
                right: Length::auto(),
                bottom: Length::auto(),
            })
    };
    let [first, second, third, fourth] = sources;
    panel()
        .child(positioned(6.5, 10.0, first, 5.0))
        .child(positioned(80.0, 12.0, second, 8.0))
        .child(positioned(120.0, 8.0, third, 0.0))
        .child(positioned(20.0, 80.0, fourth, 12.0))
}

/// A `width` by `height` gradient image seeded by `seed`, with a translucent
/// band so blending has something to interpolate.
///
/// Each straight channel stays within 0 to 255 before it is multiplied by
/// the alpha, so every pixel is valid premultiplied data.
fn gradient_image(width: u32, height: u32, seed: u8) -> smudge_core::image::Image {
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    let seed = u32::from(seed);
    for y in 0..height {
        for x in 0..width {
            let alpha: u32 = if (x + y) % 3 == 0 { 150 } else { 255 };
            pixels.push(((seed + x * 9) % 256) as u8);
            pixels.push(((seed * 3 + y * 11) % 256) as u8);
            pixels.push(((seed * 7 + 40) % 256) as u8);
            pixels.push(alpha as u8);
        }
    }
    smudge_core::image::Image::from_straight_rgba(width, height, pixels)
        .expect("the gradient fills the buffer")
}

/// The scenes of the subset, in the order they run.
fn scenes() -> &'static [Scene] {
    &[
        ("plain rects", plain_rects),
        ("rounded rects", rounded_rects),
        ("shadows", shadows),
        ("inner shadows", inner_shadows),
        ("borders", borders),
        ("border sides", border_sides),
        ("corner radii", corner_radii),
        ("nested clips", nested_clips),
        ("rounded clips", rounded_clips),
        ("text", text_lines),
        ("box grid", box_grid),
        ("images", images),
        ("tinted images", tinted_images),
        ("groups", groups),
        ("variable text", variable_text),
        ("colr emoji", colr_emoji),
        ("colr sweep", colr_sweep),
        ("cbdt emoji", cbdt_emoji),
        ("turned cbdt emoji", || turned(cbdt_emoji())),
        ("paths", paths),
        ("glows", glows),
        ("turned glows", || turned(glows())),
        ("gradients", gradients),
        ("turned gradients", || turned(gradients())),
        ("gradients in boxes", gradients_in_boxes),
        ("gradients in text", gradients_in_text),
        ("turned borders", || turned(borders())),
        ("turned shadows", || turned(shadows())),
        ("turned inner shadows", || turned(inner_shadows())),
        ("turned rounded clips", || turned(rounded_clips())),
        ("turned groups", || turned(groups())),
        ("turned images", || turned(images())),
        ("turned paths", || turned(paths())),
        ("turned gradients in boxes", || turned(gradients_in_boxes())),
        ("turned text", || turned(text_lines())),
        ("turned gradients in text", || turned(gradients_in_text())),
        ("turned colr emoji", || turned(colr_emoji())),
        ("twice turned box grid", || turned(turned(box_grid()))),
        ("grayscale", || filtered(Filter::new().grayscale(0.8))),
        ("brightness", || filtered(Filter::new().brightness(1.4))),
        ("contrast", || filtered(Filter::new().contrast(1.6))),
        ("saturate", || filtered(Filter::new().saturate(2.0))),
        ("faint blur", || filtered(Filter::new().blur(0.6))),
        ("small blur", || filtered(Filter::new().blur(2.0))),
        ("large blur", || filtered(Filter::new().blur(9.0))),
        ("nested filters", nested_filters),
        ("turned filters", || turned(nested_filters())),
        ("backdrops", || backdrops(text_lines())),
        ("backdrops over filters", || backdrops(nested_filters())),
        ("turned backdrops", || turned(backdrops(images()))),
        ("filtered text", || {
            let filter = Filter::new().blur(1.5).brightness(1.2);
            panel().child(text_lines().filter(filter))
        }),
    ]
}

/// Translucent boxes and images under `filter`, partly outside of the window
/// and of a clip.
fn filtered(filter: Filter) -> Element<Panel> {
    panel()
        .child(at(0.0, 0.0, 240.0, 180.0).background(Color::rgb(230, 236, 244)))
        .child(
            at(-10.0, -10.0, 130.0, 110.0)
                .filter(filter)
                .child(at(0.0, 0.0, 70.0, 60.0).background(Color::rgb(230, 60, 60)))
                .child(at(40.0, 20.0, 70.0, 60.0).background(Color::rgba(250, 220, 60, 160))),
        )
        .child(
            at(110.0, 40.0, 70.0, 90.0)
                .clip(true)
                .child(images().filter(filter)),
        )
}

/// Glass boxes that overlap each other and the sides of the window, one of them
/// in a translucent group, over `behind`.
fn backdrops(behind: Element<Panel>) -> Element<Panel> {
    let glass = |left: f32, top: f32, width: f32, height: f32, filter: Filter| {
        at(left, top, width, height)
            .corner_radius(12.0)
            .background(Color::rgba(255, 255, 255, 90))
            .backdrop_filter(filter)
    };
    panel()
        .child(at(0.0, 0.0, 90.0, 180.0).background(Color::rgb(70, 130, 210)))
        .child(at(0.0, 0.0, 200.0, 150.0).child(behind))
        .child(glass(
            20.0,
            10.0,
            100.0,
            70.0,
            Filter::new().blur(4.0).saturate(1.6),
        ))
        .child(at(60.0, 40.0, 30.0, 30.0).background(Color::rgb(230, 160, 40)))
        .child(glass(70.0, 30.0, 160.0, 60.0, Filter::new().blur(9.0)))
        .child(at(0.0, 0.0, 200.0, 150.0).opacity(0.6).child(glass(
            10.0,
            95.0,
            120.0,
            40.0,
            Filter::new().blur(1.5).brightness(0.7),
        )))
}

/// A filtered group in a translucent filtered group.
fn nested_filters() -> Element<Panel> {
    panel()
        .child(at(0.0, 0.0, 240.0, 180.0).background(Color::rgb(40, 120, 200)))
        .child(
            at(20.0, 15.0, 150.0, 110.0)
                .opacity(0.7)
                .filter(Filter::new().blur(3.0).grayscale(0.5))
                .background(Color::rgb(240, 240, 230))
                .child(
                    at(20.0, 15.0, 80.0, 60.0)
                        .filter(Filter::new().blur(1.0).saturate(1.8))
                        .corner_radius(8.0)
                        .background(Color::rgb(220, 80, 120)),
                ),
        )
}

/// Returns `scene` rotated and skewed around the middle of the window.
fn turned(scene: Element<Panel>) -> Element<Panel> {
    let tilt = Transform::new().rotate(17.0).skew(9.0, 0.0).scale(0.9);
    let scene = scene.width(px(VIEWPORT.width)).height(px(VIEWPORT.height));
    panel().child(scene.transform(tilt))
}

/// A canvas that fills by both rules, strokes with every join and cap, and
/// draws a dashed circle, an arc and curves.
fn paths() -> Element<Panel> {
    use smudge_core::geometry::Point;
    use smudge_core::path::{Dash, FillRule, LineCap, LineJoin, Path, PathPaint, Stroke};

    let point = |x: f32, y: f32| Point { x, y };
    let canvas = smudge_widgets::canvas(move |painter| {
        let star = |cx: f32, cy: f32| {
            Path::polygon((0..5).map(|index| {
                let angle =
                    -std::f32::consts::FRAC_PI_2 + index as f32 * 4.0 * std::f32::consts::PI / 5.0;
                point(cx + 26.0 * angle.cos(), cy + 26.0 * angle.sin())
            }))
        };
        painter.fill(&star(34.0, 34.0), Color::rgb(230, 160, 40));
        painter.draw(
            PathPaint::filled(star(96.0, 34.0), Color::rgb(60, 140, 220))
                .with_fill_rule(FillRule::EvenOdd)
                .with_stroke(Stroke::new(2.0, Color::rgb(20, 40, 80))),
        );
        let joins = [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel];
        for (index, join) in joins.into_iter().enumerate() {
            let x = 128.0 + index as f32 * 22.0;
            let zigzag =
                Path::polyline([point(x, 60.0), point(x + 8.0, 12.0), point(x + 16.0, 60.0)]);
            painter.stroke(
                &zigzag,
                Stroke::new(6.0, Color::rgb(40, 40, 40)).with_join(join),
            );
        }
        let caps = [LineCap::Butt, LineCap::Round, LineCap::Square];
        for (index, cap) in caps.into_iter().enumerate() {
            let y = 84.0 + index as f32 * 14.0;
            let line = Path::line(point(12.0, y), point(60.0, y));
            painter.stroke(
                &line,
                Stroke::new(8.0, Color::rgb(200, 60, 60)).with_cap(cap),
            );
        }
        let dashed = Stroke::new(3.0, Color::rgb(40, 150, 90)).with_dash(Dash::new([10.0, 5.0]));
        painter.stroke(&Path::circle(point(100.0, 104.0), 22.0), dashed);
        let arc = Path::new().arc(point(160.0, 104.0), point(24.0, 18.0), 0.0, 4.0);
        let rounded = Stroke::new(4.0, Color::rgb(130, 70, 190)).with_cap(LineCap::Round);
        painter.stroke(&arc, rounded);
        let curve = Path::new()
            .move_to(point(6.0, 142.0))
            .quad_to(point(50.0, 120.0), point(96.0, 142.0))
            .cubic_to(
                point(126.0, 160.0),
                point(160.0, 120.0),
                point(194.0, 142.0),
            );
        painter.stroke(&curve, Stroke::new(3.0, Color::rgb(30, 110, 200)));
    });
    panel().child(at(0.0, 0.0, 200.0, 150.0).child(canvas.width(px(200.0)).height(px(150.0))))
}

/// A canvas with lines and rings under blurs from a pixel to a wide one.
fn glows() -> Element<Panel> {
    use smudge_core::geometry::Point;
    use smudge_core::path::{LineCap, LineJoin, Path, PathPaint, Stroke};

    let canvas = smudge_widgets::canvas(move |painter| {
        let point = |x: f32, y: f32| Point { x, y };
        for (index, blur) in [2.0, 5.0, 12.0, 30.0].into_iter().enumerate() {
            let x = 50.0 * index as f32;
            let beat = [
                (8.0, 40.0),
                (18.0, 40.0),
                (24.0, 12.0),
                (30.0, 60.0),
                (42.0, 40.0),
            ];
            let glow = Stroke::new(4.0, Color::rgb(40, 110, 230))
                .with_join(LineJoin::Round)
                .with_cap(LineCap::Round)
                .with_blur(blur);
            painter.stroke(
                &Path::polyline(beat.map(|(across, y)| point(x + across, y))),
                glow,
            );
            let circle = Path::circle(point(x + 25.0, 105.0), 13.0);
            let ring = Stroke::new(5.0, Color::rgba(220, 70, 40, 200)).with_blur(blur);
            painter.draw(PathPaint::filled(circle, Color::rgb(250, 210, 90)).with_stroke(ring));
        }
    });
    panel().child(at(0.0, 0.0, 200.0, 150.0).child(canvas.width(px(200.0)).height(px(150.0))))
}

/// The gradients that every renderer draws alike.
fn gradients() -> Element<Panel> {
    let canvas = smudge_widgets::canvas(move |painter| {
        for paint in smudge_test::gradients::gradients() {
            painter.draw(paint);
        }
    });
    panel().child(at(0.0, 0.0, 200.0, 150.0).child(canvas.width(px(200.0)).height(px(150.0))))
}

/// The rectangles and borders with gradients that every renderer draws alike.
fn gradients_in_boxes() -> Element<Panel> {
    panel().child(at(0.0, 0.0, 200.0, 150.0).child(Element::new(GradientBoxes)))
}

struct GradientBoxes;

impl smudge_core::widget::Widget for GradientBoxes {
    fn paint(
        &self,
        _: &smudge_core::widget::PaintCx<'_>,
        out: &mut Vec<smudge_core::paint::PaintOp>,
    ) {
        out.extend(smudge_test::gradients::boxes());
    }
}

/// Text with gradients, of which one comes from a color font and one is bold.
fn gradients_in_text() -> Element<Panel> {
    use smudge_core::brush::BoxGradient;

    let two = |gradient: BoxGradient| {
        let gradient = gradient.with_color(Color::rgb(220, 30, 40));
        gradient.with_color(Color::rgb(30, 70, 220))
    };
    text_lines()
        .child(label("Gradient text").text_gradient(two(BoxGradient::linear(90.0))))
        .child(
            label("Bold and faint")
                .font_weight(700)
                .text_gradient(two(BoxGradient::linear(180.0)).with_color(Color::TRANSPARENT)),
        )
}

/// A small deterministic generator for the grid scene's box colors.
struct Rng(u64);

impl Rng {
    /// Creates a generator from a seed, which may be zero.
    fn new(seed: u64) -> Rng {
        Rng(seed | 1)
    }

    /// Returns the next value.
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Returns the next value as an opaque sRGB color.
    fn color(&mut self) -> Color {
        let value = self.next();
        Color::rgb(value as u8, (value >> 8) as u8, (value >> 16) as u8)
    }
}

#[test]
fn a_sample_that_stands_alone_in_a_live_chart_is_a_dot_on_both_renderers() {
    use smudge_widgets::chart::{LiveLineExt, LiveSeries, live_line};

    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    let mut app = App::new(
        AppConfig {
            viewport: Size::new(60.0, 40.0),
            scale: 1.0,
            clear_color: Color::WHITE.into(),
            repaint: RepaintMode::Full,
        },
        || {
            let series = LiveSeries::new(3);
            series.extend(&[f32::NAN, 7.0, f32::NAN]);
            live_line(&series)
                .line_width(12.0)
                .text_color(Color::BLACK)
                .width(px(60.0))
                .height(px(40.0))
        },
    );
    let frame = app.frame();
    let mut cpu = CpuRenderer::new(60, 40);
    cpu.render(&frame);
    let mut gpu = GpuRenderer::new(device, queue, 60, 40).expect("the test extent is valid");
    gpu.render(&frame);
    let drawn = gpu.read_pixels().expect("GPU readback succeeded");
    for pixels in [cpu.pixels(), &drawn] {
        let red = |x: usize, y: usize| pixels[(y * 60 + x) * 4];
        assert_eq!((red(30, 20), red(27, 17), red(32, 22)), (0, 0, 0));
        assert_eq!((red(20, 20), red(40, 20), red(30, 30)), (255, 255, 255));
    }
}

/// Draws a single glyph on both renderers without shaping or loading system fonts.
fn single_color_glyph(
    gpu: &mut GpuRenderer,
    font: &[u8],
    id: u32,
    identity: u64,
    scale: f32,
) -> (Vec<u8>, Vec<u8>) {
    use smudge_core::app::FrameOutput;
    use smudge_core::geometry::{PixelRect, Rect};
    use smudge_core::paint::{
        DisplayList, ExternalTable, FontBlob, GlyphRun, PaintOp, PositionedGlyph,
    };

    let mut list = DisplayList::new();
    list.push_op(PaintOp::Glyphs {
        origin: Point::default(),
        brush: Color::BLACK.into(),
        run: Arc::new(GlyphRun {
            font: FontBlob {
                id: identity,
                data: Arc::new(font.to_vec()),
                index: 0,
            },
            size: 20.0,
            glyphs: vec![PositionedGlyph {
                id,
                x: 8.0,
                y: 48.0,
            }],
            embolden: 0.0,
            skew: 0.0,
            coords: Vec::new(),
            ink_bounds: Rect::new(0.0, 0.0, 96.0, 96.0),
        }),
    });
    list.finish();
    let mut cpu = CpuRenderer::new(192, 192);
    let frame = FrameOutput {
        list: &list,
        externals: &ExternalTable::default(),
        damage: &[PixelRect {
            x: 0,
            y: 0,
            width: 192,
            height: 192,
        }],
        full: true,
        clear_color: Color::WHITE,
        scale,
    };
    cpu.render(&frame);
    gpu.render(&frame);
    (
        cpu.pixels().to_vec(),
        gpu.read_pixels().expect("GPU readback succeeds"),
    )
}

/// Checks the selected strike's color on both renderers at the given scale.
fn check_color_strike(id: u32, dominant: usize, scale: f32) {
    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    let mut gpu = GpuRenderer::new(device, queue, 192, 192).expect("the test extent is valid");
    let (cpu, actual) =
        single_color_glyph(&mut gpu, smudge_test::COLOR_STRIKES_FONT, id, 9_310, scale);
    let other = 2 - dominant;
    let count = |pixels: &[u8]| {
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[dominant].saturating_sub(p[other]) >= 100)
            .count()
    };
    assert!(
        count(&cpu) > 100,
        "CPU glyph {id} uses channel {dominant} as the strike's color"
    );
    assert!(
        count(&actual) > 100,
        "GPU glyph {id} uses channel {dominant} as the strike's color"
    );
}

#[test]
fn color_bitmaps_choose_physical_strikes() {
    check_color_strike(2, 0, 2.0);
}

#[test]
fn color_bitmaps_retry_the_next_strike_after_a_decode_failure() {
    check_color_strike(1, 2, 2.0);
}

#[test]
fn both_renderers_choose_the_same_strike_near_its_native_size() {
    check_color_strike(2, 2, 1.0002);
}

#[test]
fn premultiplied_bitmap_edges_are_not_multiplied_twice() {
    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    let mut gpu = GpuRenderer::new(device, queue, 192, 192).expect("the test extent is valid");
    let (cpu, actual) = single_color_glyph(&mut gpu, smudge_test::BGRA_FONT, 2, 9_311, 2.0);
    let average = |pixels: &[u8]| {
        let ink: Vec<_> = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[2] < 220)
            .map(|pixel| f64::from(pixel[1] - pixel[2]))
            .collect();
        assert!(ink.len() > 100, "the soft glyph has ink");
        ink.iter().sum::<f64>() / ink.len() as f64
    };
    let expected = average(&cpu);
    let actual = average(&actual);
    assert!(
        (expected - actual).abs() < 9.0,
        "soft edges: CPU {expected}, GPU {actual}"
    );
}

#[test]
fn the_gpu_tries_colrv0_when_colrv1_paint_fails() {
    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    let mut gpu = GpuRenderer::new(device, queue, 192, 192).expect("the test extent is valid");
    let colr = smudge_test::table(smudge_test::COLR_FONT, b"COLR").expect("the font has COLR");
    let layers = u32::from_be_bytes(colr[18..22].try_into().expect("four bytes")) as usize;
    let broken = smudge_test::flip_table_bytes(smudge_test::COLR_FONT, b"COLR", layers + 4, 1)
        .expect("the font has COLR");
    let (cpu, actual) = single_color_glyph(&mut gpu, &broken, 2, 9_312, 2.0);
    assert!(
        colored_and_inked(&cpu).1 > 50,
        "CPU draws the fallback layers"
    );
    assert!(
        colored_and_inked(&actual).1 > 50,
        "GPU draws the fallback layers"
    );
}

#[test]
fn a_color_palette_that_starts_after_record_zero_keeps_the_same_colors() {
    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    let mut gpu = GpuRenderer::new(device, queue, 192, 192).expect("the test extent is valid");
    let (cpu_plain, gpu_plain) =
        single_color_glyph(&mut gpu, smudge_test::COLR_FONT, 1, 9_313, 2.0);
    let (cpu_shifted, gpu_shifted) =
        single_color_glyph(&mut gpu, smudge_test::OFFSET_PALETTE_FONT, 1, 9_314, 2.0);
    assert!(
        colored_and_inked(&cpu_plain).0 > 100,
        "the fixture has visible palette colors"
    );
    assert!(
        cpu_plain == cpu_shifted,
        "CPU ignores the unused color record"
    );
    assert!(
        gpu_plain == gpu_shifted,
        "GPU ignores the unused color record"
    );
}

#[test]
fn the_fixed_sbix_baseline_offset_matches_on_both_renderers() {
    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    let mut gpu = GpuRenderer::new(device, queue, 192, 192).expect("the test extent is valid");
    let (cpu, gpu) = single_color_glyph(&mut gpu, smudge_test::SBIX_BASELINE_FONT, 2, 9_315, 2.0);
    for pixels in [&cpu, &gpu] {
        let row = pixels
            .as_chunks::<{ 192 * 4 }>()
            .0
            .iter()
            .position(|line| line.as_chunks::<4>().0.iter().any(|pixel| pixel[1] < 80));
        assert!(
            matches!(row, Some(80..=82)),
            "the image sits 5 physical pixels below the unadjusted position: {row:?}"
        );
    }
}

#[test]
fn valid_empty_colr_paint_does_not_draw_a_visible_fallback() {
    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    let mut gpu = GpuRenderer::new(device, queue, 192, 192).expect("the test extent is valid");
    let (cpu, gpu) = single_color_glyph(&mut gpu, smudge_test::EMPTY_PAINT_FONT, 2, 9_316, 2.0);
    assert_eq!(
        colored_and_inked(&cpu).1,
        0,
        "the CPU accepts the empty paint"
    );
    assert_eq!(
        colored_and_inked(&gpu).1,
        0,
        "the GPU accepts the empty paint"
    );
}

#[test]
fn an_incomplete_palette_is_rejected_on_both_renderers() {
    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    let mut gpu = GpuRenderer::new(device, queue, 192, 192).expect("the test extent is valid");
    let (cpu, gpu) = single_color_glyph(&mut gpu, smudge_test::INVALID_PALETTE_FONT, 1, 9_317, 2.0);
    assert_eq!(
        colored_and_inked(&cpu).1,
        0,
        "the CPU rejects the incomplete palette"
    );
    assert_eq!(
        colored_and_inked(&gpu).1,
        0,
        "the GPU rejects the incomplete palette"
    );
}

#[test]
fn an_unreadable_colr_outline_falls_back_on_both_renderers() {
    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    let mut gpu = GpuRenderer::new(device, queue, 192, 192).expect("the test extent is valid");
    let (cpu, gpu) = single_color_glyph(
        &mut gpu,
        smudge_test::MISSING_PAINT_OUTLINE_FONT,
        2,
        9_318,
        2.0,
    );
    assert!(
        colored_and_inked(&gpu).1 > 50,
        "the GPU tries the color fallback"
    );
    assert!(
        colored_and_inked(&cpu).1 > 50,
        "the CPU tries the color fallback"
    );
}

#[test]
fn a_color_glyph_fades_as_one_picture_and_repaints_in_damage() {
    use smudge_core::app::FrameOutput;
    use smudge_core::geometry::{PixelRect, Rect};
    use smudge_core::paint::{
        DisplayList, ExternalTable, FontBlob, GlyphRun, PaintOp, PositionedGlyph,
    };

    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    let mut gpu = GpuRenderer::new(device, queue, 192, 192).expect("test size is valid");
    let mut cpu = CpuRenderer::new(192, 192);
    let font: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(smudge_test::COLR_ALPHA_OVERLAP_FONT);
    let list = |alpha, outer_group| {
        let mut list = DisplayList::new();
        if outer_group {
            list.push_group(f32::from(alpha) / 255.0);
        }
        list.push_op(PaintOp::Glyphs {
            origin: Point::default(),
            brush: Color::rgba(0, 0, 255, if outer_group { 255 } else { alpha }).into(),
            run: Arc::new(GlyphRun {
                font: FontBlob {
                    id: 9_319,
                    index: 0,
                    data: Arc::clone(&font),
                },
                size: 48.0,
                glyphs: vec![PositionedGlyph {
                    id: 2,
                    x: 10.0,
                    y: 75.0,
                }],
                embolden: 0.0,
                skew: 0.0,
                coords: vec![],
                ink_bounds: Rect::new(0.0, 0.0, 96.0, 96.0),
            }),
        });
        if outer_group {
            list.pop_group();
        }
        list.finish();
        list
    };
    let external = ExternalTable::default();
    let damage = [PixelRect {
        x: 0,
        y: 0,
        width: 125,
        height: 125,
    }];
    let whole = [PixelRect {
        x: 0,
        y: 0,
        width: 192,
        height: 192,
    }];
    let mut render = |list: &DisplayList, full| {
        let frame = FrameOutput {
            list,
            externals: &external,
            damage: if full { &whole } else { &damage },
            full,
            clear_color: Color::WHITE,
            scale: 1.0,
        };
        cpu.render(&frame);
        gpu.render(&frame);
        (
            cpu.pixels().to_vec(),
            gpu.read_pixels().expect("GPU pixels are readable"),
        )
    };
    let (expected_cpu, expected_gpu) = render(&list(128, true), true);
    let (opaque_cpu, opaque_gpu) = render(&list(255, false), true);
    let (faded_cpu, faded_gpu) = render(&list(128, false), false);
    assert!(faded_cpu != opaque_cpu && faded_gpu != opaque_gpu);
    assert!(
        faded_gpu
            .iter()
            .zip(&expected_gpu)
            .all(|(a, b)| a.abs_diff(*b) <= 1),
        "the GPU draws group opacity"
    );
    assert!(faded_cpu == expected_cpu, "the CPU draws group opacity");
    for pixels in [&faded_cpu, &faded_gpu] {
        let count = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|&&[r, g, b, a]| {
                r.abs_diff(127) <= 1 && g.abs_diff(127) <= 1 && b == 255 && a == 255
            })
            .count();
        assert!(
            count > 100,
            "the blue top layer fades without red underneath"
        );
    }
    let (full_cpu, full_gpu) = render(&list(128, false), true);
    assert!(
        faded_cpu == full_cpu && faded_gpu == full_gpu,
        "damage matches full repaint"
    );
}

#[test]
fn the_native_ebdt_mask_has_the_same_tint_and_placement_on_both_renderers() {
    use smudge_core::app::FrameOutput;
    use smudge_core::geometry::{PixelRect, Rect};
    use smudge_core::paint::{
        DisplayList, ExternalTable, FontBlob, GlyphRun, PaintOp, PositionedGlyph,
    };

    let Some((device, queue, _)) = headless_device() else {
        return;
    };
    let mut gpu = GpuRenderer::new(device, queue, 64, 64).expect("the test extent is valid");
    let mut cpu = CpuRenderer::new(64, 64);
    let mut list = DisplayList::new();
    list.push_op(PaintOp::Glyphs {
        origin: Point::default(),
        brush: Color::rgba(20, 110, 220, 128).into(),
        run: Arc::new(GlyphRun {
            font: FontBlob {
                id: 9_320,
                index: 0,
                data: Arc::new(smudge_test::MONO_STRIKES_FONT),
            },
            size: 16.0,
            glyphs: vec![PositionedGlyph {
                id: 3,
                x: 6.0,
                y: 40.0,
            }],
            embolden: 0.0,
            skew: 0.0,
            coords: vec![],
            ink_bounds: Rect::new(0.0, 0.0, 64.0, 64.0),
        }),
    });
    list.finish();
    let frame = FrameOutput {
        list: &list,
        externals: &ExternalTable::default(),
        damage: &[PixelRect {
            x: 0,
            y: 0,
            width: 64,
            height: 64,
        }],
        scale: 1.0,
        clear_color: Color::WHITE,
        full: true,
    };
    cpu.render(&frame);
    gpu.render(&frame);
    let gpu = gpu.read_pixels().expect("headless readback succeeds");
    for pixels in [&gpu[..], cpu.pixels()] {
        let pixels = pixels.as_chunks::<4>().0;
        for (x, y) in [(6, 32), (11, 39)] {
            let got = pixels[y * 64 + x];
            assert!(
                got.iter()
                    .zip([137, 182, 237, 255])
                    .all(|(&a, b)| a.abs_diff(b) <= 1),
                "the native mask retains the intended tint and alpha at {x},{y}: {got:?}"
            );
        }
        assert_eq!(
            pixels[32 * 64 + 11],
            [255; 4],
            "the notch of the L is not painted"
        );
    }
}
