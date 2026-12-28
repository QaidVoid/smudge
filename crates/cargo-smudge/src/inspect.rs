//! Reading an ELF file for any machine, on every host: its segments, and what
//! an executable needs to run.
//!
//! The input is untrusted, so a malformed file gives an error and never a
//! panic.

use std::fmt;

use object::elf::{
    DF_1_PIE, DT_FLAGS_1, DT_NEEDED, DT_STRSZ, DT_STRTAB, ET_DYN, ET_EXEC, FileHeader32,
    FileHeader64, PT_GNU_RELRO, PT_LOAD,
};
use object::read::StringTable;
use object::read::elf::{Dyn, FileHeader, ProgramHeader};
use object::{Endianness, FileKind};

/// The size of the largest memory page of an Android device.
pub(crate) const PAGE: u64 = 0x4000;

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

    /// Where in the file the memory at `address` comes from.
    fn place(&self, address: u64) -> Option<u64> {
        self.loads.iter().find_map(|load| {
            let inside = address.checked_sub(load.address)?;
            (inside < load.file_size).then(|| load.offset + inside)
        })
    }

    /// Checks that a loader can map the library with pages of [`PAGE`] bytes.
    ///
    /// Each load segment needs that alignment or a larger one, and has to lie
    /// at the same place in a page of the file and of memory. The loader
    /// makes whole pages read-only for the RELRO segment, so that one ends at
    /// the end of a page, or with its load segment, where no data follows
    /// that the library writes to.
    ///
    /// # Errors
    ///
    /// Returns the segment that breaks a rule, with its numbers.
    pub(crate) fn check_pages(&self) -> Result<(), String> {
        if self.loads.is_empty() {
            return Err(String::from("the library has no load segment"));
        }
        for (index, load) in self.loads.iter().enumerate() {
            let Segment {
                offset,
                address,
                alignment,
                ..
            } = *load;
            let numbers =
                format!("(p_align {alignment:#x}, p_offset {offset:#x}, p_vaddr {address:#x})");
            if alignment < PAGE || !alignment.is_power_of_two() {
                return Err(format!(
                    "load segment {index} is not aligned to {PAGE:#x} bytes {numbers}"
                ));
            }
            if offset % alignment != address % alignment {
                return Err(format!(
                    "load segment {index} lies at different places in a page of the file and of \
                     memory {numbers}"
                ));
            }
        }
        let Some(relro) = self.relro else {
            return Ok(());
        };
        let end = |segment: &Segment| segment.address.checked_add(segment.memory_size);
        let fits = end(&relro).is_some_and(|last| {
            last % PAGE == 0
                || self
                    .loads
                    .iter()
                    .any(|load| load.address <= relro.address && end(load) == Some(last))
        });
        if fits {
            return Ok(());
        }
        Err(format!(
            "the RELRO segment ends at {:#x}, inside a page that the library writes to",
            relro.address.saturating_add(relro.memory_size)
        ))
    }
}

/// How the system starts an ELF file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// An executable that runs at any address and that no loader has to
    /// prepare.
    StaticPie,
    /// An executable that runs at any address, through the loader it names.
    Pie,
    /// An executable for one fixed address.
    Exec,
    /// A library, which does not run on its own.
    SharedObject,
    /// Anything else, such as an object file.
    Unknown,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Kind::StaticPie => "static-pie",
            Kind::Pie => "pie",
            Kind::Exec => "exec",
            Kind::SharedObject => "shared-object",
            Kind::Unknown => "unknown",
        })
    }
}

/// What an ELF file is and which libraries it can reach. Shown, it is the
/// report of `cargo smudge inspect`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Binary<'data> {
    /// How the system starts it.
    pub kind: Kind,
    /// The loader the file names.
    pub interpreter: Option<&'data [u8]>,
    /// The libraries that the loader maps before the program starts, in the
    /// order of the file.
    pub needed: Vec<&'data [u8]>,
    /// The library names in the memory of the program that are not needed,
    /// sorted. It may open these while it runs.
    pub embedded: Vec<&'data [u8]>,
    /// The alignment of each load segment.
    pub alignments: Vec<u64>,
}

impl<'data> Binary<'data> {
    /// Reads the ELF file in `bytes`.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with the file: everything that
    /// [`Library::read`] refuses, and an interpreter, a dynamic section or its
    /// names that lie outside the file or do not end.
    pub(crate) fn read(bytes: &'data [u8]) -> Result<Binary<'data>, String> {
        match FileKind::parse(bytes) {
            Ok(FileKind::Elf32) => read_binary::<FileHeader32<Endianness>>(bytes),
            Ok(FileKind::Elf64) => read_binary::<FileHeader64<Endianness>>(bytes),
            _ => Err(String::from("this is no ELF file")),
        }
    }
}

impl fmt::Display for Binary<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = |names: &[&[u8]]| {
            if names.is_empty() {
                return String::from("none");
            }
            let names: Vec<_> = names
                .iter()
                .map(|name| String::from_utf8_lossy(name))
                .collect();
            names.join(", ")
        };
        let mut alignments = self.alignments.clone();
        alignments.sort_unstable();
        alignments.dedup();
        let alignment = match &*alignments {
            [] => String::from("none"),
            [every] => format!("{every:#x} (every PT_LOAD)"),
            _ => {
                let each: Vec<_> = self.alignments.iter().map(|a| format!("{a:#x}")).collect();
                each.join(", ")
            }
        };
        let interpreter: Vec<_> = self.interpreter.into_iter().collect();
        writeln!(f, "ELF type:       {}", self.kind)?;
        writeln!(f, "interpreter:    {}", names(&interpreter))?;
        writeln!(f, "needed:         {}", names(&self.needed))?;
        writeln!(f, "embedded names: {}", names(&self.embedded))?;
        write!(f, "load alignment: {alignment}")
    }
}

/// The header of an ELF file, its byte order and its program headers.
type Headers<'data, Header> = (
    &'data Header,
    Endianness,
    &'data [<Header as FileHeader>::ProgramHeader],
);

fn headers<Header: FileHeader<Endian = Endianness>>(
    bytes: &[u8],
) -> Result<Headers<'_, Header>, String> {
    let header = Header::parse(bytes)
        .map_err(|error| format!("the ELF header is cut off or invalid: {error}"))?;
    let order = header
        .endian()
        .map_err(|error| format!("the ELF header has no known byte order: {error}"))?;
    let segments = header
        .program_headers(order, bytes)
        .map_err(|error| format!("the program headers are invalid or outside the file: {error}"))?;
    Ok((header, order, segments))
}

fn read_binary<Header: FileHeader<Endian = Endianness>>(
    bytes: &[u8],
) -> Result<Binary<'_>, String> {
    let library = read::<Header>(bytes)?;
    let (header, order, segments) = headers::<Header>(bytes)?;
    let mut interpreter = None;
    let mut dynamic: &[Header::Dyn] = &[];
    for segment in segments {
        let named = segment
            .interpreter(order, bytes)
            .map_err(|error| format!("the interpreter cannot be read: {error}"))?;
        interpreter = interpreter.or(named);
        let entries = segment
            .dynamic(order, bytes)
            .map_err(|error| format!("the dynamic section lies outside the file: {error}"))?;
        dynamic = entries.unwrap_or(dynamic);
    }
    let value = |tag| {
        let entry = dynamic
            .iter()
            .find(|entry| entry.tag32(order) == Some(tag))?;
        Some(entry.d_val(order).into())
    };
    let mut needed = Vec::new();
    for entry in dynamic {
        if entry.tag32(order) == Some(DT_NEEDED) {
            let names = value(DT_STRTAB)
                .and_then(|address| library.place(address))
                .zip(value(DT_STRSZ))
                .and_then(|(start, size)| Some((start, start.checked_add(size)?)))
                .filter(|(_, end)| *end <= bytes.len() as u64)
                .ok_or("the names of the needed libraries lie outside the file")?;
            let name = entry
                .string(order, StringTable::new(bytes, names.0, names.1))
                .map_err(|error| format!("the name of a needed library cannot be read: {error}"))?;
            needed.push(name);
        }
    }
    let kind = match header.e_type(order) {
        ET_EXEC => Kind::Exec,
        ET_DYN if interpreter.is_some() => Kind::Pie,
        ET_DYN if value(DT_FLAGS_1).is_some_and(|flags| flags & u64::from(DF_1_PIE) != 0) => {
            Kind::StaticPie
        }
        ET_DYN => Kind::SharedObject,
        _ => Kind::Unknown,
    };
    let mut embedded = Vec::new();
    for load in &library.loads {
        let contents = &bytes[load.offset as usize..][..load.file_size as usize];
        library_names(contents, &mut embedded);
    }
    embedded.sort_unstable();
    embedded.dedup();
    embedded.retain(|name| !needed.contains(name));
    Ok(Binary {
        kind,
        interpreter,
        needed,
        embedded,
        alignments: library.loads.iter().map(|load| load.alignment).collect(),
    })
}

/// Adds every `lib*.so` in `contents` to `names`, with the version behind it.
/// The text of a program has no separators, so a name starts at the last `lib`
/// before its end.
fn library_names<'data>(contents: &'data [u8], names: &mut Vec<&'data [u8]>) {
    let is_name = |byte: &u8| byte.is_ascii_alphanumeric() || b"_+-".contains(byte);
    let mut from = 0;
    while let Some(dot) = contents[from..].windows(3).position(|part| part == b".so") {
        let dot = from + dot;
        let before = &contents[from..dot];
        let run = before.len() - before.iter().rev().take_while(|byte| is_name(byte)).count();
        let start = before[run..].windows(3).rposition(|part| part == b"lib");
        let mut end = dot + 3;
        while let [b'.', rest @ ..] = &contents[end..] {
            let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
            if digits == 0 {
                break;
            }
            end += 1 + digits;
        }
        if let Some(start) = start.filter(|start| run + start + 3 < before.len()) {
            names.push(&contents[from + run + start..end]);
        }
        from = end;
    }
}

fn read<Header: FileHeader<Endian = Endianness>>(bytes: &[u8]) -> Result<Library, String> {
    let (header, order, segments) = headers::<Header>(bytes)?;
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
