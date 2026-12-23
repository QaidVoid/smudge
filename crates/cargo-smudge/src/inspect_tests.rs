use object::elf::{EM_386, EM_AARCH64, EM_PPC64, EM_X86_64, PF_R, PF_W, PF_X};

use super::*;

/// A file to write, whose segments come after `gap` bytes.
struct Fixture {
    library: Library,
    gap: usize,
}

fn segment(place: [u64; 4], flags: u32, alignment: u64) -> Segment {
    let [offset, address, file_size, memory_size] = place;
    Segment {
        offset,
        address,
        file_size,
        memory_size,
        flags,
        alignment,
    }
}

impl Fixture {
    /// A library with code and data, as a linker lays them out.
    fn new(machine: u16, alignment: u64, relro: bool) -> Fixture {
        let library = Library {
            is_64: true,
            order: Endianness::Little,
            machine,
            loads: vec![
                segment([0, 0, 0x300, 0x300], PF_R | PF_X, alignment),
                segment(
                    [0x300, alignment + 0x300, 0x80, 0x200],
                    PF_R | PF_W,
                    alignment,
                ),
            ],
            relro: relro.then(|| segment([0x300, alignment + 0x300, 0x40, 0x100], PF_R, 1)),
        };
        Fixture { library, gap: 0 }
    }

    fn put(&self, bytes: &mut Vec<u8>, value: u64, size: usize) {
        match self.library.order {
            Endianness::Little => bytes.extend(&value.to_le_bytes()[..size]),
            Endianness::Big => bytes.extend(&value.to_be_bytes()[8 - size..]),
        }
    }

    /// Writes the file, with a segment of another type before the others.
    fn write(&self) -> Vec<u8> {
        let library = &self.library;
        let word = if library.is_64 { 8 } else { 4 };
        let (header, entry) = if library.is_64 { (64, 56) } else { (52, 32) };
        let note = segment([0, 0, 0, 0], PF_R, 4);
        let mut segments = vec![(4, note)];
        segments.extend(library.loads.iter().map(|load| (PT_LOAD, *load)));
        segments.extend(library.relro.map(|relro| (PT_GNU_RELRO, relro)));

        let mut bytes = b"\x7fELF".to_vec();
        let order = 1 + u8::from(library.order == Endianness::Big);
        bytes.extend([1 + u8::from(library.is_64), order, 1]);
        bytes.resize(16, 0);
        self.put(&mut bytes, 3, 2);
        self.put(&mut bytes, library.machine.into(), 2);
        self.put(&mut bytes, 1, 4);
        for place in [0, header + self.gap, 0] {
            self.put(&mut bytes, place as u64, word);
        }
        self.put(&mut bytes, 0, 4);
        for size in [header, entry, segments.len(), 0, 0, 0] {
            self.put(&mut bytes, size as u64, 2);
        }
        assert_eq!(bytes.len(), header);
        bytes.resize(header + self.gap, 0);
        for (kind, segment) in segments {
            self.put(&mut bytes, kind.into(), 4);
            if library.is_64 {
                self.put(&mut bytes, segment.flags.into(), 4);
            }
            for value in [
                segment.offset,
                segment.address,
                segment.address,
                segment.file_size,
                segment.memory_size,
            ] {
                self.put(&mut bytes, value, word);
            }
            if !library.is_64 {
                self.put(&mut bytes, segment.flags.into(), 4);
            }
            self.put(&mut bytes, segment.alignment, word);
        }
        bytes.resize(0x380, 0);
        bytes
    }
}

#[test]
fn the_segments_of_a_library_are_read_as_they_were_written() {
    for machine in [EM_X86_64, EM_AARCH64] {
        for alignment in [0x1000, 0x4000] {
            for relro in [false, true] {
                let fixture = Fixture::new(machine, alignment, relro);
                let library = Library::read(&fixture.write()).expect("a library");
                assert_eq!(library, fixture.library);
                assert_eq!(library.loads[1].address, alignment + 0x300);
                assert_eq!(library.relro.is_some(), relro);
            }
        }
    }
}

#[test]
fn both_classes_and_byte_orders_are_read() {
    for (machine, is_64, order) in [
        (EM_386, false, Endianness::Little),
        (EM_PPC64, true, Endianness::Big),
        (EM_PPC64, false, Endianness::Big),
    ] {
        let mut fixture = Fixture::new(machine, 0x4000, true);
        fixture.library.is_64 = is_64;
        fixture.library.order = order;
        assert_eq!(Library::read(&fixture.write()), Ok(fixture.library));
    }
}

#[test]
fn a_file_is_read_wherever_it_lies_in_memory() {
    for gap in 0..8 {
        let mut fixture = Fixture::new(EM_AARCH64, 0x4000, true);
        fixture.gap = gap;
        let mut bytes = vec![0];
        bytes.extend(fixture.write());
        assert_eq!(Library::read(&bytes[1..]).as_ref(), Ok(&fixture.library));
    }
}

#[test]
fn a_file_that_is_cut_off_names_what_is_missing() {
    let bytes = Fixture::new(EM_AARCH64, 0x4000, true).write();
    let whole = bytes.len();
    for length in 0..whole {
        let error = Library::read(&bytes[..length]).expect_err("a part of the file");
        let missing = match length {
            0..16 => "no ELF file",
            16..64 => "the ELF header",
            64..288 => "the program headers",
            _ => "ends outside the file",
        };
        assert!(error.contains(missing), "{length}: {error}");
    }
}

#[test]
fn program_headers_outside_the_file_are_an_error() {
    let bytes = Fixture::new(EM_X86_64, 0x4000, false).write();
    for place in [bytes.len() as u64 - 8, bytes.len() as u64, u64::MAX] {
        let mut bytes = bytes.clone();
        bytes[32..40].copy_from_slice(&place.to_le_bytes());
        let error = Library::read(&bytes).expect_err("no program headers");
        assert!(error.contains("the program headers"), "{error}");
    }
}

#[test]
fn a_load_segment_whose_end_overflows_is_an_error() {
    let mut fixture = Fixture::new(EM_X86_64, 0x4000, false);
    fixture.library.loads[1].offset = u64::MAX;
    let error = Library::read(&fixture.write()).expect_err("no such place");
    assert!(error.contains("program header 2"), "{error}");
}

#[test]
fn a_load_segment_needs_pages_of_sixteen_kilobytes() {
    for machine in [EM_AARCH64, EM_X86_64] {
        for (alignment, fits) in [(0x1000, false), (0x4000, true), (0x10000, true), (0, false)] {
            let mut library = Fixture::new(machine, 0x4000, false).library;
            library.loads[1].alignment = alignment;
            library.loads[1].address = 0x10300;
            let checked = library.check_pages();
            assert_eq!(checked.is_ok(), fits, "{alignment:#x}: {checked:?}");
            if let Err(reason) = checked {
                assert!(reason.contains("load segment 1"), "{reason}");
                assert!(
                    reason.contains("p_offset 0x300, p_vaddr 0x10300"),
                    "{reason}"
                );
            }
        }
        let mut library = Fixture::new(machine, 0x4000, false).library;
        library.loads[1].address += 0x1000;
        let reason = library
            .check_pages()
            .expect_err("another place in the page");
        assert!(
            reason.contains("load segment 1 lies at different places"),
            "{reason}"
        );
        library.loads.clear();
        assert!(library.check_pages().is_err(), "nothing was checked");
    }
}

#[test]
fn relro_ends_with_its_page_or_with_its_load_segment() {
    for machine in [EM_AARCH64, EM_X86_64] {
        for (load, relro, fits) in [
            (0x200, None, true),
            (0x4000, Some(0x3d00), true),
            (0x200, Some(0x200), true),
            (0x4000, Some(0xd00), false),
            (0x200, Some(0x100), false),
            (0x200, Some(u64::MAX), false),
        ] {
            let mut library = Fixture::new(machine, 0x4000, true).library;
            library.loads[1].memory_size = load;
            library.relro = relro.map(|size| segment([0x300, 0x4300, 0x40, size], PF_R, 1));
            let checked = library.check_pages();
            assert_eq!(checked.is_ok(), fits, "{relro:x?}: {checked:?}");
            if relro == Some(0xd00) {
                let reason = checked.expect_err("it ends inside a page");
                assert!(reason.contains("ends at 0x5000"), "{reason}");
            }
        }
    }
}
