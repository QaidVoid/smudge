use object::elf::{
    EM_386, EM_AARCH64, EM_PPC64, EM_X86_64, ET_REL, PF_R, PF_W, PF_X, PT_DYNAMIC, PT_INTERP,
};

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

/// An executable or a library to write, for a 64-bit machine.
struct Program {
    machine: u16,
    alignment: u64,
    kind: u16,
    interpreter: &'static str,
    needed: &'static [&'static str],
    pie: bool,
    text: &'static [u8],
}

impl Program {
    /// A dynamic executable, as a compiler links it by default.
    fn dynamic(machine: u16, alignment: u64) -> Program {
        Program {
            machine,
            alignment,
            kind: ET_DYN,
            interpreter: "/lib/ld.so.1",
            needed: &["libc.so.6", "libm.so.6"],
            pie: true,
            text: b"",
        }
    }

    /// An executable that no loader prepares.
    fn fixed(machine: u16, alignment: u64, kind: u16, pie: bool) -> Program {
        Program {
            kind,
            interpreter: "",
            needed: &[],
            pie,
            ..Program::dynamic(machine, alignment)
        }
    }

    /// Writes the file. The names lie at 0x200, the dynamic section at 0x300
    /// and the text at 0x400, and the second load segment is one page further
    /// in memory than in the file.
    fn write(&self) -> Vec<u8> {
        let shift = self.alignment;
        let mut names = vec![0];
        let mut dynamic = Vec::new();
        for name in self.needed {
            dynamic.push((u64::from(DT_NEEDED), names.len() as u64));
            names.extend(name.as_bytes());
            names.push(0);
        }
        dynamic.push((u64::from(DT_STRTAB), shift + 0x200));
        dynamic.push((u64::from(DT_STRSZ), names.len() as u64));
        if self.pie {
            dynamic.push((u64::from(DT_FLAGS_1), u64::from(DF_1_PIE)));
        }
        dynamic.push((0, 0));
        let mut loads = Fixture::new(self.machine, self.alignment, false);
        loads.library.loads = vec![
            segment([0, 0, 0x200, 0x200], PF_R | PF_X, self.alignment),
            segment([0x200, shift + 0x200, 0x300, 0x300], PF_R, self.alignment),
        ];
        let mut bytes = loads.write();
        bytes[16..18].copy_from_slice(&self.kind.to_le_bytes());
        let mut entries = vec![(PT_DYNAMIC, 0x300, dynamic.len() as u64 * 16)];
        if !self.interpreter.is_empty() {
            entries.push((PT_INTERP, 0x480, self.interpreter.len() as u64 + 1));
        }
        let count = 3 + entries.len() as u16;
        bytes[56..58].copy_from_slice(&count.to_le_bytes());
        for (index, (kind, offset, size)) in entries.into_iter().enumerate() {
            let place = 64 + (3 + index) * 56;
            bytes[place..place + 4].copy_from_slice(&kind.to_le_bytes());
            bytes[place + 8..place + 16].copy_from_slice(&u64::to_le_bytes(offset));
            bytes[place + 32..place + 40].copy_from_slice(&size.to_le_bytes());
        }
        bytes.resize(0x500, 0);
        bytes[0x200..0x200 + names.len()].copy_from_slice(&names);
        for (index, (tag, value)) in dynamic.into_iter().enumerate() {
            let place = 0x300 + index * 16;
            bytes[place..place + 8].copy_from_slice(&tag.to_le_bytes());
            bytes[place + 8..place + 16].copy_from_slice(&value.to_le_bytes());
        }
        bytes[0x400..0x400 + self.text.len()].copy_from_slice(self.text);
        bytes[0x480..0x480 + self.interpreter.len()].copy_from_slice(self.interpreter.as_bytes());
        bytes
    }
}

#[test]
fn a_report_says_how_a_program_starts_and_what_it_needs() {
    for machine in [EM_X86_64, EM_AARCH64] {
        for alignment in [0x1000, 0x4000] {
            let program = Program {
                text:
                    b"see libc.so.6 and libX11.so.6lib64libXi.so.6lib.so/libfoo.sock libz.so.1.2.",
                ..Program::dynamic(machine, alignment)
            };
            let bytes = program.write();
            let report = Binary::read(&bytes).expect("a program").to_string();
            assert_eq!(
                report,
                format!(
                    "ELF type:       pie\n\
                     interpreter:    /lib/ld.so.1\n\
                     needed:         libc.so.6, libm.so.6\n\
                     embedded names: libX11.so.6, libXi.so.6, libfoo.so, libz.so.1.2\n\
                     load alignment: {alignment:#x} (every PT_LOAD)"
                )
            );
            for (kind, pie, name) in [
                (ET_DYN, true, "static-pie"),
                (ET_DYN, false, "shared-object"),
                (ET_EXEC, false, "exec"),
                (ET_REL, false, "unknown"),
            ] {
                let bytes = Program::fixed(machine, alignment, kind, pie).write();
                let binary = Binary::read(&bytes).expect("a program");
                assert_eq!(binary.kind.to_string(), name);
                let report = binary.to_string();
                for line in [
                    "interpreter:    none",
                    "needed:         none",
                    "names: none",
                ] {
                    assert!(report.contains(line), "{line} is not in:\n{report}");
                }
            }
        }
    }
}

#[test]
fn load_segments_with_different_alignments_are_listed() {
    let mut fixture = Fixture::new(EM_AARCH64, 0x4000, false);
    fixture.library.loads[1].alignment = 0x1000;
    let bytes = fixture.write();
    let report = Binary::read(&bytes).expect("a library").to_string();
    assert!(
        report.ends_with("load alignment: 0x4000, 0x1000"),
        "{report}"
    );
}

#[test]
fn a_dynamic_section_or_a_name_outside_the_file_is_an_error() {
    let bytes = Program::dynamic(EM_X86_64, 0x1000).write();
    let dynamic = 64 + 3 * 56;
    let interpreter = 64 + 4 * 56;
    for (place, value, part) in [
        (dynamic + 32, 0x1000, "the dynamic section"),
        (interpreter + 8, 0x1000, "the interpreter"),
        (interpreter + 32, 4, "the interpreter"),
        (0x308, 0x100, "the name of a needed library"),
        (0x308, u64::MAX, "the name of a needed library"),
        (0x328, 0x10000, "the names of the needed libraries"),
        (0x338, 0x1000, "the names of the needed libraries"),
        (0x338, u64::MAX, "the names of the needed libraries"),
        (0x338, 4, "the name of a needed library"),
    ] {
        let mut bytes = bytes.clone();
        bytes[place..place + 8].copy_from_slice(&u64::to_le_bytes(value));
        let error = Binary::read(&bytes).expect_err("a broken program");
        assert!(error.contains(part), "{place:#x} {value:#x}: {error}");
    }
}
