#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = smudge_image::fuzz_decode(bytes);
    smudge_image::fuzz_display(bytes);
    let raster = [
        b"\x89PNG".as_slice(),
        b"\xff\xd8",
        b"GIF",
        b"RIFF",
        b"\0\0\x01\0",
    ];
    if !raster.iter().any(|signature| bytes.starts_with(signature)) {
        let _ = smudge_image::fuzz_svg(bytes);
    }
});
