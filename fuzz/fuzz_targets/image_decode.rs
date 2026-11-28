#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    let _ = smudge_image::fuzz_decode(bytes);
    if !bytes.starts_with(b"\x89PNG") && !bytes.starts_with(b"\xff\xd8") && !bytes.starts_with(b"GIF") {
        let _ = smudge_image::fuzz_svg(bytes);
    }
});
