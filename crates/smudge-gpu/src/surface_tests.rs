//! Tests for the surface presenter's format choice and for what it makes of
//! the surface's answers.

use std::cell::{Cell, RefCell};

use vello::wgpu::{CurrentSurfaceTexture, TextureFormat};

use super::{GpuError, acquire_with, pick_format};

#[test]
fn the_first_supported_format_in_capability_order_wins() {
    let formats = [
        TextureFormat::Bgra8UnormSrgb,
        TextureFormat::Bgra8Unorm,
        TextureFormat::Rgba8Unorm,
    ];
    assert_eq!(pick_format(&formats), Some(TextureFormat::Bgra8Unorm));
}

#[test]
fn a_surface_with_only_unsupported_formats_has_no_pick() {
    let formats = [
        TextureFormat::Rgba16Float,
        TextureFormat::Bgra8UnormSrgb,
        TextureFormat::Rgba8UnormSrgb,
    ];
    assert_eq!(pick_format(&formats), None);
}

/// Acquires once from a surface that gives `answers` in turn, and returns the
/// result with how often the surface was configured.
fn acquire(
    reconfigure: &mut bool,
    covered: &mut bool,
    answers: Vec<Result<(u8, bool), CurrentSurfaceTexture>>,
) -> (Result<Option<u8>, GpuError>, u32) {
    let configured = Cell::new(0);
    let answers = RefCell::new(answers.into_iter());
    let acquired = acquire_with(
        reconfigure,
        covered,
        || configured.set(configured.get() + 1),
        || answers.borrow_mut().next().expect("an answer is left"),
    );
    assert_eq!(answers.borrow().len(), 0, "every answer was asked for");
    (acquired, configured.get())
}

#[test]
fn a_surface_without_a_texture_says_whether_the_window_is_covered() {
    let mut reconfigure = false;
    let mut covered = false;
    for (answers, hidden, configures) in [
        (vec![Err(CurrentSurfaceTexture::Occluded)], true, 0),
        (vec![Err(CurrentSurfaceTexture::Timeout)], false, 0),
        (
            vec![
                Err(CurrentSurfaceTexture::Outdated),
                Err(CurrentSurfaceTexture::Outdated),
            ],
            false,
            1,
        ),
        (
            vec![
                Err(CurrentSurfaceTexture::Outdated),
                Err(CurrentSurfaceTexture::Occluded),
            ],
            true,
            1,
        ),
    ] {
        let (acquired, configured) = acquire(&mut reconfigure, &mut covered, answers);
        assert_eq!(acquired.expect("the surface still works"), None);
        assert_eq!(covered, hidden);
        assert_eq!(configured, configures);
        assert!(!reconfigure);
    }
}

#[test]
fn a_surface_that_cannot_present_anymore_is_an_error() {
    for answer in [
        CurrentSurfaceTexture::Lost,
        CurrentSurfaceTexture::Validation,
    ] {
        let mut covered = true;
        let (acquired, _) = acquire(&mut false, &mut covered, vec![Err(answer)]);
        assert!(matches!(acquired, Err(GpuError::SurfaceLost)));
        assert!(!covered, "an error keeps no older answer");
    }
}

#[test]
fn a_suboptimal_texture_is_drawn_and_reconfigures_the_next_time() {
    let (mut reconfigure, mut covered) = (false, true);
    let (acquired, configured) = acquire(&mut reconfigure, &mut covered, vec![Ok((1, true))]);
    assert_eq!(acquired.expect("the surface works"), Some(1));
    assert!(!covered);
    assert_eq!(configured, 0, "the texture is still out");
    let (acquired, configured) = acquire(&mut reconfigure, &mut covered, vec![Ok((2, false))]);
    assert_eq!(acquired.expect("the surface works"), Some(2));
    assert_eq!(configured, 1);
    let (_, configured) = acquire(&mut reconfigure, &mut covered, vec![Ok((3, false))]);
    assert_eq!(configured, 0, "it is configured once");
}
