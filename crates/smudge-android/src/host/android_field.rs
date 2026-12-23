//! A text field that follows Android's own rules for the calls of a keyboard.

/// The text as characters, with places that count them.
#[derive(Clone, Debug, Default)]
pub(super) struct Field {
    text: Vec<char>,
    selection: (usize, usize),
    mark: Option<(usize, usize)>,
    /// How many characters edits can make the text long, as Android's own
    /// filter for the length of a text has it.
    pub(super) most: Option<usize>,
}

fn units(text: &[char]) -> usize {
    text.iter().map(|character| character.len_utf16()).sum()
}

impl Field {
    pub(super) fn text(&self) -> String {
        self.text.iter().collect()
    }

    pub(super) fn units(&self) -> i32 {
        units(&self.text) as i32
    }

    /// The selection and the mark in UTF-16 units, or -1 twice without one.
    pub(super) fn state(&self) -> [i32; 4] {
        let unit = |at: usize| units(&self.text[..at]) as i32;
        let (start, end) = self
            .mark
            .map_or((-1, -1), |(start, end)| (unit(start), unit(end)));
        [unit(self.selection.0), unit(self.selection.1), start, end]
    }

    /// Takes what the app wrote, with the caret at the start.
    pub(super) fn write(&mut self, text: &str) {
        *self = Field {
            text: text.chars().collect(),
            most: self.most,
            ..Field::default()
        };
    }

    /// The place of a unit. Inside a character it is before it, or behind it
    /// when `up` is set.
    fn at(&self, unit: i32, up: bool) -> usize {
        let mut seen = 0;
        for (at, character) in self.text.iter().enumerate() {
            if seen >= unit {
                return at;
            }
            seen += character.len_utf16() as i32;
            if seen > unit {
                return at + usize::from(up);
            }
        }
        self.text.len()
    }

    fn low_high(&self) -> (usize, usize) {
        let (anchor, caret) = self.selection;
        (anchor.min(caret), anchor.max(caret))
    }

    /// The text up to `before` units before the selection.
    pub(super) fn before(&self, before: i32) -> String {
        let (start, _) = self.low_high();
        let first = units(&self.text[..start]) as i32 - before;
        self.text[self.at(first, false)..start].iter().collect()
    }

    /// The text up to `after` units behind the selection.
    pub(super) fn after(&self, after: i32) -> String {
        let (_, end) = self.low_high();
        let last = units(&self.text[..end]) as i32 + after;
        self.text[end..self.at(last, true)].iter().collect()
    }

    /// The text from `before` units before the selection to `after` behind it.
    pub(super) fn around(&self, before: i32, after: i32) -> String {
        let (start, end) = self.low_high();
        let first = units(&self.text[..start]) as i32 - before;
        let last = units(&self.text[..end]) as i32 + after;
        self.text[self.at(first, false)..self.at(last, true)]
            .iter()
            .collect()
    }

    fn splice(&mut self, start: usize, end: usize, new: &[char]) {
        if start == end && new.is_empty() {
            return;
        }
        let after = start + new.len();
        let moved = |at: usize| match at {
            at if at < start || (at == start && end > start) => at,
            at if at <= end => after,
            at => at - end + after,
        };
        self.selection = (moved(self.selection.0), moved(self.selection.1));
        self.mark = self.mark.and_then(|(from, to)| {
            let inside = end > start && from >= start && from < end && to <= end;
            if inside && (new.is_empty() || from > start || to < end) {
                return None;
            }
            let tail = match to {
                to if to <= start => to,
                to if to < end => start,
                to => to - end + after,
            };
            Some((moved(from), tail))
        });
        self.text.splice(start..end, new.iter().copied());
    }

    /// Puts in what fits of `text`, and returns how many characters that was.
    fn put(&mut self, (start, end): (usize, usize), text: &str, caret: i32) -> usize {
        let first = units(&self.text[..start]) as i32;
        let last = units(&self.text[..end]) as i32;
        let wanted = if caret > 0 {
            last + caret - 1
        } else {
            first + caret
        };
        let at = self.at(wanted, caret > 0);
        self.selection = (at, at);
        let stays = self.text.len() - (end - start);
        let room = self
            .most
            .map_or(usize::MAX, |most| most.saturating_sub(stays));
        let text: Vec<char> = text.chars().take(room).collect();
        self.splice(start, end, &text);
        if caret == 0 && start == end {
            self.selection = (at, at);
        }
        text.len()
    }

    pub(super) fn commit(&mut self, text: &str, caret: i32) {
        let range = self.mark.take().unwrap_or(self.low_high());
        self.put(range, text, caret);
    }

    /// Composes `text`. A text that was cut is no longer marked, because the
    /// filter gives the field a copy without the mark.
    pub(super) fn compose(&mut self, text: &str, caret: i32) {
        let range = self.mark.take().unwrap_or(self.low_high());
        let kept = self.put(range, text, caret);
        let whole = kept == text.chars().count();
        self.mark = (whole && kept > 0).then_some((range.0, range.0 + kept));
    }

    pub(super) fn replace(&mut self, a: i32, b: i32, text: &str, caret: i32) {
        self.mark = None;
        let start = self.at(a.min(b), false);
        let end = self.at(a.max(b), a != b).max(start);
        self.put((start, end), text, caret);
    }

    pub(super) fn finish(&mut self) {
        self.mark = None;
    }

    pub(super) fn region(&mut self, a: i32, b: i32) {
        let (start, end) = (self.at(a.min(b), false), self.at(a.max(b), a != b));
        self.mark = (start < end).then_some((start, end));
    }

    pub(super) fn select(&mut self, anchor: i32, caret: i32) {
        let inside = 0..=self.units();
        if inside.contains(&anchor) && inside.contains(&caret) {
            self.selection = (self.at(anchor, false), self.at(caret, false));
        }
    }

    fn kept(&self) -> (usize, usize) {
        let (start, end) = self.low_high();
        self.mark
            .map_or((start, end), |mark| (start.min(mark.0), end.max(mark.1)))
    }

    pub(super) fn delete(&mut self, before: i32, after: i32) {
        let (start, end) = self.kept();
        let first = units(&self.text[..start]) as i32 - before;
        let last = units(&self.text[..end]) as i32 + after;
        let (from, to) = (self.at(first, false), self.at(last, true));
        self.splice(end, to, &[]);
        self.splice(from, start, &[]);
    }

    pub(super) fn delete_points(&mut self, before: usize, after: usize) {
        let (start, end) = self.kept();
        self.splice(end, (end + after).min(self.text.len()), &[]);
        self.splice(start.saturating_sub(before), start, &[]);
    }

    /// Types with a key, which replaces the selection. A mark inside it ends.
    pub(super) fn key(&mut self, character: char) {
        let (start, end) = self.low_high();
        self.mark = self
            .mark
            .filter(|mark| start == end || mark.0 < start || mark.1 > end);
        self.put((start, end), &String::from(character), 1);
    }
}
