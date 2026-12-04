use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DiffKind {
    File,
    Hunk,
    Context,
    Added,
    Removed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DiffLine<'a> {
    pub(crate) kind: DiffKind,
    pub(crate) text: &'a str,
    pub(crate) old: Option<u64>,
    pub(crate) new: Option<u64>,
    pub(crate) no_newline: bool,
}

/// A malformed unified diff. Its display message names the problem and gives
/// the one-based line in the patch where it was detected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffParseError {
    line: usize,
    reason: &'static str,
}

impl fmt::Display for DiffParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unified diff line {}: {}", self.line, self.reason)
    }
}

impl std::error::Error for DiffParseError {}

struct Range {
    next: u64,
    remaining: u64,
}

impl Range {
    fn parse(text: &str) -> Option<Self> {
        let (start, count) = text.split_once(',').unwrap_or((text, "1"));
        let next = decimal(start)?;
        let remaining = decimal(count)?;
        if remaining != 0 {
            if next == 0 {
                return None;
            }
            next.checked_add(remaining - 1)?;
        }
        Some(Self { next, remaining })
    }

    fn take(&mut self) -> Option<u64> {
        if self.remaining == 0 {
            return None;
        }
        let number = self.next;
        self.remaining -= 1;
        if self.remaining != 0 {
            self.next += 1;
        }
        Some(number)
    }
}

fn decimal(text: &str) -> Option<u64> {
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        text.parse().ok()
    } else {
        None
    }
}

struct Hunk {
    old: Range,
    new: Range,
    crlf: bool,
}

impl Hunk {
    fn parse(line: &str, crlf: bool) -> Option<Self> {
        let (old, rest) = line.strip_prefix("@@ -")?.split_once(" +")?;
        let (new, heading) = rest.split_once(" @@")?;
        if !heading.is_empty() && !heading.starts_with([' ', '\t']) {
            return None;
        }
        Some(Self {
            old: Range::parse(old)?,
            new: Range::parse(new)?,
            crlf,
        })
    }

    fn complete(&self) -> bool {
        self.old.remaining == 0 && self.new.remaining == 0
    }

    fn body<'a>(&mut self, kind: DiffKind, text: &'a str) -> Option<DiffLine<'a>> {
        let old = if kind == DiffKind::Added {
            None
        } else {
            Some(self.old.take()?)
        };
        let new = if kind == DiffKind::Removed {
            None
        } else {
            Some(self.new.take()?)
        };
        Some(DiffLine {
            kind,
            text,
            old,
            new,
            no_newline: false,
        })
    }
}

fn header(kind: DiffKind, text: &str) -> DiffLine<'_> {
    DiffLine {
        kind,
        text,
        old: None,
        new: None,
        no_newline: false,
    }
}

fn line_text(raw: &str) -> &str {
    raw.strip_suffix("\r\n")
        .or_else(|| raw.strip_suffix('\n'))
        .unwrap_or(raw)
}

const NO_NEWLINE: &str = "\\ No newline at end of file";

/// Borrow rows from a unified patch, omitting preamble metadata. File and
/// hunk headers retain their prefixes; body rows contain only their text.
/// The hunk header's line ending determines whether a carriage return at
/// the end of a body row belongs to its text or to its line ending.
///
/// # Errors
/// Returns an error for malformed hunk headers, mismatched hunk counts,
/// invalid body prefixes or misplaced no-newline markers.
pub(crate) fn parse(patch: &str) -> Result<Vec<DiffLine<'_>>, DiffParseError> {
    let mut rows: Vec<DiffLine<'_>> = Vec::new();
    let mut hunk: Option<Hunk> = None;
    let mut lines = patch.split_inclusive('\n').enumerate().peekable();
    let mut eof_line = 1;

    while let Some((index, raw)) = lines.next() {
        let lf_text = raw.strip_suffix('\n').unwrap_or(raw);
        let crlf = raw.ends_with("\r\n");
        let line = line_text(raw);
        let body = if hunk.as_ref().is_some_and(|hunk| !hunk.crlf) {
            lf_text
        } else {
            line
        };
        eof_line = index + 2;
        let error = |reason| DiffParseError {
            line: index + 1,
            reason,
        };

        if body == NO_NEWLINE {
            let previous = rows.last_mut().filter(|row| {
                hunk.is_some() && (row.old.is_some() || row.new.is_some()) && !row.no_newline
            });
            let Some(previous) = previous else {
                return Err(error("misplaced no-newline marker"));
            };
            previous.no_newline = true;
            continue;
        }

        if hunk.as_ref().is_none_or(Hunk::complete) {
            if line.starts_with("@@") {
                hunk = Some(Hunk::parse(line, crlf).ok_or_else(|| error("invalid hunk header"))?);
                rows.push(header(DiffKind::Hunk, line));
                continue;
            }
            if line.starts_with("--- ")
                && let Some((_, new)) = lines.next_if(|(_, l)| l.starts_with("+++ "))
            {
                if hunk.is_some() && !lines.peek().is_some_and(|(_, l)| l.starts_with("@@")) {
                    return Err(error("expected hunk after file header"));
                }
                rows.push(header(DiffKind::File, line));
                rows.push(header(DiffKind::File, line_text(new)));
                hunk = None;
                continue;
            }
            if line.starts_with("diff ") || line.starts_with("Index: ") {
                hunk = None;
                continue;
            }
            if hunk.is_none() {
                continue;
            }
        }

        if let Some(hunk) = hunk.as_mut() {
            let mut chars = body.chars();
            let kind = match chars.next() {
                Some(' ') => DiffKind::Context,
                Some('+') => DiffKind::Added,
                Some('-') => DiffKind::Removed,
                _ => return Err(error("invalid hunk line prefix")),
            };
            rows.push(
                hunk.body(kind, chars.as_str())
                    .ok_or_else(|| error("hunk line exceeds declared count"))?,
            );
        }
    }
    if hunk.as_ref().is_some_and(|hunk| !hunk.complete()) {
        return Err(DiffParseError {
            line: eof_line,
            reason: "unexpected end of patch in hunk",
        });
    }
    Ok(rows)
}

#[cfg(test)]
#[path = "unified_diff_tests.rs"]
mod tests;
