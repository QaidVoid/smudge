use super::*;

#[test]
fn only_what_is_solid_of_a_picture_shows_without_a_program_that_mixes_colors() {
    let (solid, faint) = (0xff00_0000, 0x7fff_ffff);
    let runs = solid_runs(&[solid, solid, faint, faint, solid, solid], 3);
    let runs: Vec<_> = runs.iter().map(|run| (run.x, run.y, run.width)).collect();
    assert_eq!(runs, [(0, 0, 2), (1, 1, 2)]);
}
