//! Small fonts that a test makes.

/// A font that a test makes, with one square glyph for all of its characters.
///
/// ```
/// use smudge_test::MadeFont;
///
/// let font = MadeFont::new("Made JP", &['\u{4e00}']).file();
/// assert_eq!(font[..4], [0, 1, 0, 0]);
/// ```
#[derive(Clone, Debug)]
pub struct MadeFont {
    family: String,
    chars: Vec<char>,
    names: Vec<(u16, String)>,
    code_pages: u32,
    weight: u16,
    advance: u16,
}

impl MadeFont {
    /// Makes a regular font of `family` that maps `chars`.
    pub fn new(family: &str, chars: &[char]) -> MadeFont {
        let mut chars = chars.to_vec();
        chars.sort_unstable();
        chars.dedup();
        MadeFont {
            family: family.to_owned(),
            chars,
            names: Vec::new(),
            code_pages: 0,
            weight: 400,
            advance: 1000,
        }
    }

    /// Adds the name of the family in the Windows language `language`, such as
    /// `0x0411` for Japanese.
    pub fn named(mut self, language: u16, name: &str) -> MadeFont {
        self.names.push((language, name.to_owned()));
        self
    }

    /// Sets the character sets that the font says it covers, as the first
    /// range of code pages in its `OS/2` table.
    pub fn code_pages(mut self, code_pages: u32) -> MadeFont {
        self.code_pages = code_pages;
        self
    }

    /// Sets the weight of the font.
    pub fn weight(mut self, weight: u16) -> MadeFont {
        self.weight = weight;
        self
    }

    /// Sets the advance of every character in thousandths of the font size.
    pub fn advance(mut self, advance: u16) -> MadeFont {
        self.advance = advance;
        self
    }

    /// Returns the font as a TrueType file.
    pub fn file(&self) -> Vec<u8> {
        let mut tables = [
            (*b"OS/2", self.os2()),
            (*b"cmap", self.cmap()),
            (*b"glyf", square()),
            (*b"head", head()),
            (*b"hhea", self.hhea()),
            (*b"hmtx", self.hmtx()),
            (*b"loca", words(&[0, 0, square().len() as u16 / 2])),
            (
                *b"maxp",
                [&[0, 1, 0, 0][..], &words(&[2]), &[0; 26]].concat(),
            ),
            (*b"name", self.name()),
        ];
        let mut file = [&[0, 1, 0, 0][..], &words(&[tables.len() as u16, 0, 0, 0])].concat();
        let mut offset = file.len() + 16 * tables.len();
        for (tag, table) in &mut tables {
            file.extend(*tag);
            file.extend([0; 4]);
            file.extend((offset as u32).to_be_bytes());
            file.extend((table.len() as u32).to_be_bytes());
            table.resize(table.len().next_multiple_of(4), 0);
            offset += table.len();
        }
        for (_, table) in tables {
            file.extend(table);
        }
        file
    }

    fn os2(&self) -> Vec<u8> {
        let mut table = vec![0; 96];
        table[1] = 4;
        table[4..6].copy_from_slice(&self.weight.to_be_bytes());
        table[7] = 5;
        table[63] = if self.weight >= 700 { 0x20 } else { 0x40 };
        table[78..82].copy_from_slice(&self.code_pages.to_be_bytes());
        table
    }

    /// One group for each character, which all have the glyph 1.
    fn cmap(&self) -> Vec<u8> {
        let mut table = words(&[0, 1, 3, 10, 0, 12, 12, 0]);
        let length = 16 + 12 * self.chars.len() as u32;
        for number in [length, 0, self.chars.len() as u32] {
            table.extend(number.to_be_bytes());
        }
        for c in &self.chars {
            for number in [*c as u32, *c as u32, 1] {
                table.extend(number.to_be_bytes());
            }
        }
        table
    }

    fn hhea(&self) -> Vec<u8> {
        let mut table = words(&[1, 0, 800, (-200i16) as u16, 0, self.advance]);
        table.resize(34, 0);
        table.extend(words(&[2]));
        table
    }

    fn hmtx(&self) -> Vec<u8> {
        words(&[self.advance, 0, self.advance, 0])
    }

    fn name(&self) -> Vec<u8> {
        let mut names = vec![(0x0409, self.family.clone())];
        names.extend(self.names.iter().cloned());
        names.sort_unstable();
        let mut table = words(&[0, names.len() as u16, 6 + 12 * names.len() as u16]);
        let mut texts = Vec::new();
        for (language, name) in names {
            let text: Vec<u8> = name.encode_utf16().flat_map(u16::to_be_bytes).collect();
            table.extend(words(&[
                3,
                1,
                language,
                1,
                text.len() as u16,
                texts.len() as u16,
            ]));
            texts.extend(text);
        }
        table.extend(texts);
        table
    }
}

fn head() -> Vec<u8> {
    let mut table = words(&[1, 0, 1, 0, 0, 0, 0x5f0f, 0x3cf5, 0, 1000]);
    table.resize(54, 0);
    table
}

/// A square of 500 units on the baseline.
fn square() -> Vec<u8> {
    let mut glyph = words(&[1, 0, 0, 500, 500, 3, 0]);
    glyph.extend([1; 4]);
    glyph.extend(words(&[0, 500, 0, (-500i16) as u16, 0, 0, 500, 0]));
    glyph
}

fn words(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_be_bytes()).collect()
}

/// Puts fonts into one collection file.
///
/// # Panics
///
/// Panics when one of `fonts` is no font file.
pub fn font_collection(fonts: &[&[u8]]) -> Vec<u8> {
    let mut file = b"ttcf\0\x01\0\0".to_vec();
    file.extend((fonts.len() as u32).to_be_bytes());
    file.resize(12 + 4 * fonts.len(), 0);
    for (face, font) in fonts.iter().enumerate() {
        file.resize(file.len().next_multiple_of(4), 0);
        let start = file.len();
        file[12 + 4 * face..][..4].copy_from_slice(&(start as u32).to_be_bytes());
        file.extend(*font);
        for table in 0..usize::from(u16::from_be_bytes([font[4], font[5]])) {
            let place = start + 12 + 16 * table + 8;
            let offset = u32::from_be_bytes(file[place..][..4].try_into().expect("four bytes"));
            file[place..][..4].copy_from_slice(&(offset + start as u32).to_be_bytes());
        }
    }
    file
}
