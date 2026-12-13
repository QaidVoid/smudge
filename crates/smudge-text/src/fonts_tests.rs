use super::{
    MONO_REGULAR, SANS_BOLD, SANS_BOLD_ITALIC, SANS_ITALIC, SANS_REGULAR, decode_packed_faces,
};

#[test]
fn compact_delivery_preserves_every_byte_of_each_registered_face() {
    let packed = decode_packed_faces();
    assert_eq!(
        packed.faces(),
        [
            SANS_REGULAR,
            MONO_REGULAR,
            SANS_BOLD,
            SANS_ITALIC,
            SANS_BOLD_ITALIC
        ]
    );
}
