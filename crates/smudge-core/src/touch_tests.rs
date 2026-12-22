use super::slope;

#[test]
fn the_slope_follows_a_path_that_speeds_up_to_its_end() {
    let path = |t: f64| 3.0 + 500.0 * t + 2000.0 * t * t;
    let samples = [-0.09, -0.06, -0.035, -0.01, 0.0].map(|t| (t, path(t)));
    assert!((slope(samples.into_iter()) - 500.0).abs() < 1e-6);
}

#[test]
fn the_slope_of_too_few_samples_is_a_line_or_nothing() {
    let two = slope([(-0.01, 5.0), (0.0, 10.0)].into_iter());
    assert!((two - 500.0).abs() < 1e-6);
    assert_eq!(slope([(0.0, 10.0)].into_iter()), 0.0);
    assert_eq!(slope([].into_iter()), 0.0);
}
