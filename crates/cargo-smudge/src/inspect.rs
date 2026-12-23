//! Reading the segments of an ELF file for any machine, on every host.
//!
//! The input is untrusted, so a malformed file gives an error and never a
//! panic.

use object::elf::{FileHeader32, FileHeader64, PT_GNU_RELRO, PT_LOAD};
use object::read::elf::{FileHeader, ProgramHeader};
use object::{Endianness, FileKind};

/// What the header and the program headers of an ELF file say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Library {
    /// Whether the file is of the 64-bit class.
    pub is_64: bool,
    /// The byte order.
    pub order: Endianness,
    /// The machine, as one of the `EM_` constants of [`object::elf`].
    pub machine: u16,
    /// Every `PT_LOAD` segment in the order of the file. An object file that
    /// was never linked has none.
    pub loads: Vec<Segment>,
    /// The `PT_GNU_RELRO` segment, which the loader makes read-only once it
    /// has relocated it.
    pub relro: Option<Segment>,
}

/// One segment as its program header describes it. Nothing here is checked
/// against the other numbers, so sums can overflow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Segment {
    /// Where the segment starts in the file.
    pub offset: u64,
    /// Where it starts in memory.
    pub address: u64,
    /// How many bytes it has in the file.
    pub file_size: u64,
    /// How many bytes it has in memory.
    pub memory_size: u64,
    /// The `PF_` flags of [`object::elf`].
    pub flags: u32,
    /// The alignment in memory and in the file.
    pub alignment: u64,
}

impl Library {
    /// Reads the segments of the ELF file in `bytes`.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with the file when it is no ELF file, when its
    /// header is cut off or invalid, and when its program headers or the
    /// contents of a load segment lie outside the file.
    pub(crate) fn read(bytes: &[u8]) -> Result<Library, String> {
        match FileKind::parse(bytes) {
            Ok(FileKind::Elf32) => read::<FileHeader32<Endianness>>(bytes),
            Ok(FileKind::Elf64) => read::<FileHeader64<Endianness>>(bytes),
            _ => Err(String::from("this is no ELF file")),
        }
    }
}

fn read<Header: FileHeader<Endian = Endianness>>(bytes: &[u8]) -> Result<Library, String> {
    let header = Header::parse(bytes)
        .map_err(|error| format!("the ELF header is cut off or invalid: {error}"))?;
    let order = header
        .endian()
        .map_err(|error| format!("the ELF header has no known byte order: {error}"))?;
    let segments = header
        .program_headers(order, bytes)
        .map_err(|error| format!("the program headers are invalid or outside the file: {error}"))?;
    let mut library = Library {
        is_64: header.is_class_64(),
        order,
        machine: header.e_machine(order),
        loads: Vec::new(),
        relro: None,
    };
    for (index, segment) in segments.iter().enumerate() {
        let read = Segment {
            offset: segment.p_offset(order).into(),
            address: segment.p_vaddr(order).into(),
            file_size: segment.p_filesz(order).into(),
            memory_size: segment.p_memsz(order).into(),
            flags: segment.p_flags(order),
            alignment: segment.p_align(order).into(),
        };
        match segment.p_type(order) {
            PT_LOAD => {
                let end = read.offset.checked_add(read.file_size);
                if end.is_none_or(|end| end > bytes.len() as u64) {
                    return Err(format!(
                        "the load segment of program header {index} ends outside the file"
                    ));
                }
                library.loads.push(read);
            }
            PT_GNU_RELRO => library.relro = Some(read),
            _ => {}
        }
    }
    Ok(library)
}

#[cfg(test)]
#[path = "inspect_tests.rs"]
mod tests;
