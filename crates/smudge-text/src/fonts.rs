//! The font faces bundled with the library.
//!
//! The files come from the official Noto Sans release and are licensed under
//! the SIL Open Font License 1.1, which `assets/fonts/OFL.txt` carries. They
//! are embedded so that layout produces the same result on every machine and
//! on wasm, which has no fonts of its own.
//!
//! Each file's `post` table is rewritten to version 3, which drops the glyph
//! names and keeps every other table, glyph and metric unchanged. Nothing
//! reads the names when shaping or drawing, and they took about 42 KB per
//! face.

/// The family name of the bundled sans serif faces.
pub(crate) const SANS_FAMILY: &str = "Noto Sans";

#[cfg(all(feature = "bundled-fonts", any(not(target_family = "wasm"), test)))]
pub(crate) static SANS_REGULAR: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");

#[cfg(all(feature = "bundled-fonts", any(not(target_family = "wasm"), test)))]
pub(crate) static SANS_BOLD: &[u8] = include_bytes!("../assets/fonts/NotoSans-Bold.ttf");

#[cfg(all(feature = "bundled-fonts", any(not(target_family = "wasm"), test)))]
pub(crate) static SANS_ITALIC: &[u8] = include_bytes!("../assets/fonts/NotoSans-Italic.ttf");

#[cfg(all(feature = "bundled-fonts", any(not(target_family = "wasm"), test)))]
pub(crate) static SANS_BOLD_ITALIC: &[u8] =
    include_bytes!("../assets/fonts/NotoSans-BoldItalic.ttf");

#[cfg(all(feature = "bundled-fonts", any(not(target_family = "wasm"), test)))]
pub(crate) static MONO_REGULAR: &[u8] = include_bytes!("../assets/fonts/NotoSansMono-Regular.ttf");

/// The bundled faces in their registration order. The Web delivery format
/// expands once per process into the same individual font files.
#[cfg(feature = "bundled-fonts")]
pub(crate) fn bundled_faces() -> [&'static [u8]; 5] {
    #[cfg(target_family = "wasm")]
    {
        use std::sync::OnceLock;
        static DATA: OnceLock<PackedFaces> = OnceLock::new();
        DATA.get_or_init(decode_packed_faces).faces()
    }
    #[cfg(not(target_family = "wasm"))]
    {
        [
            SANS_REGULAR,
            MONO_REGULAR,
            SANS_BOLD,
            SANS_ITALIC,
            SANS_BOLD_ITALIC,
        ]
    }
}

#[cfg(all(feature = "bundled-fonts", any(target_family = "wasm", test)))]
struct PackedFaces {
    data: Box<[u8]>,
    lengths: [usize; 5],
}

#[cfg(all(feature = "bundled-fonts", any(target_family = "wasm", test)))]
impl PackedFaces {
    fn faces(&self) -> [&[u8]; 5] {
        let mut remaining = &*self.data;
        self.lengths.map(|size| {
            let (face, tail) = remaining.split_at(size);
            remaining = tail;
            face
        })
    }
}

#[cfg(all(feature = "bundled-fonts", any(target_family = "wasm", test)))]
fn decode_packed_faces() -> PackedFaces {
    use std::io::Read;

    let packed = include_bytes!("../assets/fonts/bundled.zst");
    let (header, compressed) = packed.split_at(20);
    let lengths: [usize; 5] = std::array::from_fn(|i| {
        let bytes = header[i * 4..][..4]
            .try_into()
            .expect("each embedded face length has four bytes");
        u32::from_le_bytes(bytes) as usize
    });
    let mut data = vec![0; lengths.iter().sum()];
    let mut decoder = ruzstd::decoding::StreamingDecoder::new(compressed)
        .expect("the bundled font archive has a valid frame header");
    decoder
        .read_exact(&mut data)
        .expect("the bundled font archive contains all five complete faces");
    let mut end = [0];
    assert_eq!(
        decoder
            .read(&mut end)
            .expect("the bundled font archive ends cleanly"),
        0
    );
    PackedFaces {
        data: data.into_boxed_slice(),
        lengths,
    }
}

#[cfg(all(test, feature = "bundled-fonts"))]
#[path = "fonts_tests.rs"]
mod tests;
