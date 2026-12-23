use super::*;

/// Each sampled size on a system that enlarges small text the most.
const CURVE: [f32; TextScale::SAMPLED.len()] = [
    16.0, 20.0, 24.0, 28.0, 30.0, 32.0, 34.0, 36.0, 40.0, 52.0, 66.0, 96.0,
];

fn body(scale: TextScale, size: f32) -> f32 {
    scale.scaled(size, TextRole::Body)
}

#[test]
fn a_size_between_two_samples_lies_between_their_results() {
    let scale = TextScale::sampled(CURVE);
    for (size, scaled) in [(14.0, 28.0), (15.0, 29.0), (22.0, 35.0), (39.0, 46.0)] {
        assert!((body(scale, size) - scaled).abs() < 1e-4, "{size}");
    }
}

#[test]
fn a_size_beyond_the_samples_grows_like_the_nearest_one() {
    let scale = TextScale::sampled(CURVE);
    assert_eq!(body(scale, 4.0), 8.0);
    assert_eq!(body(scale, 0.0), 0.0);
    assert_eq!(body(scale, 192.0), 192.0);
}

#[test]
fn without_a_sound_answer_from_the_system_every_size_stays_exactly_as_it_is() {
    let mut broken = CURVE;
    broken[3] = f32::NAN;
    for scale in [TextScale::default(), TextScale::sampled(broken)] {
        for size in [0.1, 7.3, 13.3, 14.7, 95.9, 1.0e6] {
            assert_eq!(body(scale, size), size);
        }
    }
}
