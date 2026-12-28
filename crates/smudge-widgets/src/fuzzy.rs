//! Fuzzy matching: whether the letters of a query occur in a text in their
//! order, how well, and which letters of the text they are.
//!
//! [`score`] ranks what a person can mean, as a list that filters while they
//! type does, and [`matches()`] finds the letters to set off in a row that
//! shows. The [`combobox`](crate::combobox) and the
//! [`command_palette`](crate::command_palette) use both.
//!
//! The case of a letter does not count. A query of several words needs each
//! of them, in any order, so `set dark` finds `Dark mode settings`. Letters at
//! the start of a word and letters next to each other score higher than ones
//! spread over the text. Only the first 256 characters of a text and the first
//! 64 of a word count, which bounds the time for one pair.
//!
//! ```
//! use smudge_widgets::fuzzy;
//!
//! let mut files = ["paint_pass.rs", "app.rs", "path.rs"];
//! files.sort_by_key(|file| std::cmp::Reverse(fuzzy::score("pa", file)));
//! assert_eq!(files, ["paint_pass.rs", "path.rs", "app.rs"]);
//! assert_eq!(fuzzy::score("pa", "lib.rs"), None);
//! ```

use std::ops::Range;

/// The characters of a text that count.
const TEXT_CAP: usize = 256;

/// The characters of one word of a query that count.
const WORD_CAP: usize = 64;

/// What each matched letter scores.
const LETTER: i32 = 16;

/// What a letter scores on top right after the letter matched before it.
const NEXT: i32 = 6;

/// What a letter scores on top at the start of the text.
const FIRST: i32 = 10;

/// What a letter scores on top at the start of a word.
const WORD: i32 = 8;

/// What a letter scores on top at a capital or a digit inside a word.
const HUMP: i32 = 7;

/// What the first letter left out between two matched ones costs.
const GAP: i32 = 3;

/// What each further letter left out costs.
const GAP_MORE: i32 = 1;

/// The score of a place that no match ends at.
const NONE: i32 = i32::MIN / 2;

/// Returns how well `query` matches `text`, or `None` when it does not.
///
/// A higher score is a better match. Scores compare only between texts for the
/// same query. An empty query matches every text with the score zero. Among
/// texts with the same score, the shorter one is most often what was meant.
///
/// ```
/// use smudge_widgets::fuzzy;
///
/// let file = fuzzy::score("of", "Open File");
/// assert!(file > fuzzy::score("of", "Move to front"));
/// assert_eq!(fuzzy::score("open!", "Open File"), None);
/// ```
pub fn score(query: &str, text: &str) -> Option<u32> {
    Matcher::new(query).score(text)
}

/// Returns the parts of `text` that the letters of `query` match, as byte
/// ranges in order and apart from one another, or `None` when it does not
/// match.
///
/// They are the letters that [`score`] counted. An empty query matches every
/// text and none of its letters.
///
/// ```
/// use smudge_widgets::fuzzy;
///
/// assert_eq!(fuzzy::matches("opfi", "Open File"), Some(vec![0..2, 5..7]));
/// assert_eq!(fuzzy::matches("x", "Open File"), None);
/// ```
pub fn matches(query: &str, text: &str) -> Option<Vec<Range<usize>>> {
    Matcher::new(query).matches(text)
}

/// A query to match many texts with, which keeps its buffers between them.
pub(crate) struct Matcher {
    /// The words of the query in lower case.
    words: Vec<Vec<char>>,
    /// The characters of the text in lower case.
    text: Vec<char>,
    /// What each character of the text scores on top for its place.
    bonus: Vec<i32>,
    /// For each character of the text, the best score of the word up to the
    /// letter before, when that one is matched there.
    before: Vec<i32>,
    /// The same up to the current letter.
    best: Vec<i32>,
    /// For each letter of the word and each character of the text, where the
    /// letter before is matched in the best match that ends there.
    from: Vec<u16>,
}

impl Matcher {
    /// Prepares `query`.
    pub(crate) fn new(query: &str) -> Matcher {
        let word = |word: &str| word.chars().take(WORD_CAP).map(lower).collect();
        Matcher {
            words: query.split_whitespace().map(word).collect(),
            text: Vec::new(),
            bonus: Vec::new(),
            before: Vec::new(),
            best: Vec::new(),
            from: Vec::new(),
        }
    }

    /// Returns whether the query has no letters, so that it matches anything.
    pub(crate) fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Returns what [`score`] does for `text`.
    pub(crate) fn score(&mut self, text: &str) -> Option<u32> {
        if !self.take(text) {
            return None;
        }
        let words = (0..self.words.len()).map(|word| self.place::<false>(word).1);
        u32::try_from(words.sum::<i32>().max(0)).ok()
    }

    /// Returns what [`matches`] does for `text`.
    pub(crate) fn matches(&mut self, text: &str) -> Option<Vec<Range<usize>>> {
        if !self.take(text) {
            return None;
        }
        let mut hit = vec![false; self.text.len()];
        for word in 0..self.words.len() {
            let mut at = self.place::<true>(word).0;
            for letter in (0..self.words[word].len()).rev() {
                hit[at] = true;
                at = usize::from(self.from[letter * self.text.len() + at]);
            }
        }
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for ((start, char), _) in text.char_indices().zip(hit).filter(|(_, hit)| *hit) {
            let end = start + char.len_utf8();
            match ranges.last_mut() {
                Some(last) if last.end == start => last.end = end,
                _ => ranges.push(start..end),
            }
        }
        Some(ranges)
    }

    /// Reads `text` and returns whether every word has its letters in it, in
    /// their order.
    fn take(&mut self, text: &str) -> bool {
        self.text.clear();
        self.text.extend(text.chars().take(TEXT_CAP).map(lower));
        let found = self.words.iter().all(|word| {
            let mut rest = self.text.iter();
            word.iter().all(|letter| rest.any(|char| char == letter))
        });
        if !found {
            return false;
        }
        self.bonus.clear();
        let mut last = None;
        self.bonus.extend(
            text.chars()
                .take(TEXT_CAP)
                .map(|char| match last.replace(char) {
                    None => FIRST,
                    Some(_) if !char.is_alphanumeric() => 0,
                    Some(last) if !last.is_alphanumeric() => WORD,
                    Some(last) if last.is_lowercase() && char.is_uppercase() => HUMP,
                    Some(last) if !last.is_numeric() && char.is_numeric() => HUMP,
                    Some(_) => 0,
                }),
        );
        true
    }

    /// Finds the best place for the word at `word`, which has its letters in
    /// the text, and returns where its last letter is and the score. With
    /// `TRACE`, it notes the way there in [`Matcher::from`].
    fn place<const TRACE: bool>(&mut self, word: usize) -> (usize, i32) {
        let width = self.text.len();
        let letters = &self.words[word];
        if TRACE {
            self.from.clear();
            self.from.resize(letters.len() * width, 0);
        }
        self.before.clear();
        self.before.resize(width, NONE);
        self.best.clear();
        self.best.resize(width, NONE);
        for (row, letter) in letters.iter().enumerate() {
            std::mem::swap(&mut self.before, &mut self.best);
            let (mut gap, mut gap_from) = (NONE, 0);
            for at in 0..width {
                if at >= 2 {
                    gap -= GAP_MORE;
                    let opened = self.before[at - 2] - GAP;
                    if opened > gap {
                        (gap, gap_from) = (opened, at - 2);
                    }
                }
                self.best[at] = NONE;
                if self.text[at] != *letter {
                    continue;
                }
                let bonus = self.bonus[at];
                if row == 0 {
                    self.best[at] = LETTER + 2 * bonus;
                    continue;
                }
                let next = match at.checked_sub(1) {
                    Some(last) => self.before[last] + bonus.max(NEXT),
                    None => NONE,
                };
                let apart = gap + bonus;
                let reached = next.max(apart);
                if reached <= NONE / 2 {
                    continue;
                }
                self.best[at] = reached + LETTER;
                if TRACE {
                    let last = if next >= apart { at - 1 } else { gap_from };
                    self.from[row * width + at] = last as u16;
                }
            }
        }
        let ends = self.best.iter().copied().enumerate();
        ends.fold(
            (0, NONE),
            |best, end| if end.1 > best.1 { end } else { best },
        )
    }
}

/// Returns `char` in lower case, or itself when that is several characters.
fn lower(char: char) -> char {
    if char.is_ascii() {
        return char.to_ascii_lowercase();
    }
    let mut lower = char.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(one), None) => one,
        _ => char,
    }
}

#[cfg(test)]
#[path = "fuzzy_tests.rs"]
mod tests;
