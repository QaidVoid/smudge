use std::borrow::Cow;
use std::rc::Rc;

const MAX_DEPTH: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum CssLength {
    Px(f32),
    Percent(f32),
    Em(f32),
    Auto,
}

#[derive(Clone, Copy)]
pub(super) enum Separator {
    None,
    Raw,
    Space,
    Comma,
}

#[derive(Clone, Copy)]
struct Group {
    end: char,
    variable: Option<usize>,
    start: usize,
}

const EMPTY_GROUP: Group = Group {
    end: '\0',
    variable: None,
    start: 0,
};

fn name_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || !ch.is_ascii()
}

fn shift(input: &mut &str) -> Option<char> {
    let ch = input.chars().next()?;
    *input = &input[ch.len_utf8()..];
    Some(ch)
}

fn escape(input: &mut &str, in_string: bool) -> Result<Option<char>, &'static str> {
    let first = shift(input).ok_or("incomplete CSS escape")?;
    if matches!(first, '\n' | '\r' | '\x0c') {
        if !in_string {
            return Err("a name escape cannot continue on another line");
        }
        if first == '\r' {
            *input = input.strip_prefix('\n').unwrap_or(input);
        }
        return Ok(None);
    }
    if let Some(mut point) = first.to_digit(16) {
        for _ in 1..6 {
            let Some(digit) = input.chars().next().and_then(|ch| ch.to_digit(16)) else {
                break;
            };
            point = point * 16 + digit;
            *input = &input[1..];
        }
        if let Some(ch) = input.chars().next().filter(|&ch| css_space(ch)) {
            shift(input);
            if ch == '\r' {
                *input = input.strip_prefix('\n').unwrap_or(input);
            }
        }
        Ok(Some(
            char::from_u32(point)
                .filter(|&ch| ch != '\0')
                .unwrap_or('\u{fffd}'),
        ))
    } else {
        Ok(Some(if first == '\0' { '\u{fffd}' } else { first }))
    }
}

pub(crate) fn parse_css_string(mut input: &str) -> Result<String, &'static str> {
    let quote = shift(&mut input)
        .filter(|ch| matches!(ch, '\'' | '"'))
        .ok_or("expected a quoted string")?;
    let mut out = String::new();
    while let Some(ch) = shift(&mut input) {
        match ch {
            ch if ch == quote => {
                if skip_trivia(input)?.0.is_empty() {
                    return Ok(out);
                }
                return Err("expected the end of the value after the string");
            }
            '\\' => out.extend(escape(&mut input, true)?),
            '\n' | '\r' | '\x0c' => return Err("unescaped newline in a string"),
            '\0' => out.push('\u{fffd}'),
            ch => out.push(ch),
        }
    }
    Err("unterminated string")
}

pub(super) fn css_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r' | '\x0c')
}

pub(super) fn trim(input: &str) -> &str {
    input.trim_matches(css_space)
}

fn take_comment(input: &mut &str) -> Result<bool, &'static str> {
    let Some(comment) = input.strip_prefix("/*") else {
        return Ok(false);
    };
    let (_, rest) = comment.split_once("*/").ok_or("unterminated comment")?;
    *input = rest;
    Ok(true)
}

pub(super) fn skip_trivia(mut input: &str) -> Result<(&str, bool), &'static str> {
    let mut spaced = false;
    loop {
        let next = input.trim_start_matches(css_space);
        spaced |= next.len() != input.len();
        input = next;
        if !take_comment(&mut input)? {
            return Ok((input, spaced));
        }
    }
}

pub(super) fn trim_trivia(input: &str) -> Result<&str, &'static str> {
    let input = trim(input);
    if !input.contains("/*") {
        return Ok(input);
    }
    let input = skip_trivia(input)?.0;
    let mut rest = input;
    let mut quote = None;
    let mut end = 0;
    while !rest.is_empty() {
        if quote.is_none() && take_comment(&mut rest)? {
            continue;
        }
        let Some(ch) = shift(&mut rest) else { break };
        if ch == '\\' {
            escape(&mut rest, quote.is_some())?;
        } else if quote == Some(ch) {
            quote = None;
        } else if quote.is_none() && matches!(ch, '\'' | '"') {
            quote = Some(ch);
        } else if quote.is_none() && css_space(ch) {
            continue;
        }
        end = input.len() - rest.len();
    }
    Ok(&input[..end])
}

pub(super) fn comment_boundaries(input: &str) -> Result<Cow<'_, str>, &'static str> {
    if !input.contains("/*") {
        return Ok(Cow::Borrowed(input));
    }
    let mut out = String::new();
    let mut rest = input;
    let mut quote = None;
    let mut copied = 0;
    while !rest.is_empty() {
        let offset = input.len() - rest.len();
        if quote.is_none() && take_comment(&mut rest)? {
            out.push_str(&input[copied..offset]);
            out.push(' ');
            copied = input.len() - rest.len();
            continue;
        }
        let Some(ch) = shift(&mut rest) else { break };
        if ch == '\\' {
            escape(&mut rest, quote.is_some())?;
        } else if quote == Some(ch) {
            quote = None;
        } else if quote.is_none() && matches!(ch, '\'' | '"') {
            quote = Some(ch);
        }
    }
    if copied == 0 {
        return Ok(Cow::Borrowed(input));
    }
    out.push_str(&input[copied..]);
    Ok(Cow::Owned(out))
}

pub(super) fn identifier(input: &str) -> Result<(String, &str), &'static str> {
    let mut rest = input;
    let mut out = String::new();
    let mut first_escaped = false;
    let mut second_escaped = false;
    let mut count = 0;
    while let Some(ch) = rest.chars().next() {
        if !name_char(ch) && ch != '\\' {
            break;
        }
        shift(&mut rest);
        if ch == '\\' {
            match count {
                0 => first_escaped = true,
                1 => second_escaped = true,
                _ => {}
            }
            out.extend(escape(&mut rest, false)?);
        } else {
            out.push(ch);
        }
        count += 1;
    }
    let mut chars = out.chars();
    let first = chars.next().ok_or("expected a CSS identifier")?;
    let second = chars.next();
    if !first_escaped
        && (first.is_ascii_digit()
            || (first == '-'
                && (second.is_none()
                    || (!second_escaped && second.is_some_and(|ch| ch.is_ascii_digit())))))
    {
        return Err("expected a CSS identifier");
    }
    Ok((out, rest))
}

pub(super) fn custom_name(input: &str) -> Result<(Rc<str>, &str), &'static str> {
    let (name, rest) = identifier(input)?;
    if !name.starts_with("--") || name.len() == 2 {
        return Err("a custom property needs a name beginning with '--'");
    }
    Ok((name.into(), rest))
}

fn variable_arguments(input: &str) -> Result<(), &'static str> {
    let (_, remaining) =
        custom_name(skip_trivia(input)?.0).map_err(|_| "var() needs a custom property name")?;
    let remaining = skip_trivia(remaining)?.0;
    if !remaining.is_empty() && !remaining.starts_with(',') {
        return Err("expected a comma before the var() fallback");
    }
    Ok(())
}

fn is_variable(name: &str) -> bool {
    name.eq_ignore_ascii_case("var")
        || (name.contains('\\')
            && identifier(name)
                .is_ok_and(|(name, rest)| rest.is_empty() && name.eq_ignore_ascii_case("var")))
}

pub(super) fn scan(input: &str, separator: Separator) -> Result<(Vec<&str>, bool), &'static str> {
    scan_values(input, separator, |_, _, _| {})
}

pub(super) fn scan_values(
    input: &str,
    separator: Separator,
    mut visit: impl FnMut(usize, usize, &str),
) -> Result<(Vec<&str>, bool), &'static str> {
    let mut rest = input;
    let mut quote = None;
    let mut groups = [EMPTY_GROUP; MAX_DEPTH];
    let mut depth = 0;
    let mut variable = false;
    let mut start = 0;
    let mut word_start = None;
    let mut segments = Vec::new();
    while !rest.is_empty() {
        let offset = input.len() - rest.len();
        if quote.is_none() && take_comment(&mut rest)? {
            word_start = None;
            if depth == 0 && matches!(separator, Separator::Space) {
                if start < offset {
                    segments.push(&input[start..offset]);
                }
                start = input.len() - rest.len();
            }
            continue;
        }
        let Some(ch) = shift(&mut rest) else { break };
        if ch == '\\' {
            if quote.is_none() {
                word_start.get_or_insert(offset);
            }
            escape(&mut rest, quote.is_some())?;
            continue;
        }
        if let Some(closing) = quote {
            if ch == closing {
                quote = None;
            } else if matches!(ch, '\n' | '\r' | '\x0c') {
                return Err("unescaped newline in a string");
            }
            continue;
        }
        if name_char(ch) {
            word_start.get_or_insert(offset);
            continue;
        }
        let preceding_word = word_start.take();
        match ch {
            '\'' | '"' => quote = Some(ch),
            '(' | '[' | '{' => {
                if depth == MAX_DEPTH {
                    return Err("value nesting exceeds 32 levels");
                }
                let end = match ch {
                    '(' => ')',
                    '[' => ']',
                    _ => '}',
                };
                groups[depth] = Group {
                    end,
                    variable: if ch == '(' && !matches!(separator, Separator::Raw) {
                        preceding_word.filter(|&start| {
                            !input[..start].ends_with(['#', '@'])
                                && is_variable(&input[start..offset])
                        })
                    } else {
                        None
                    },
                    start: offset + 1,
                };
                depth += 1;
            }
            ')' | ']' | '}' => {
                if depth == 0 || groups[depth - 1].end != ch {
                    return Err("unmatched delimiter in the value");
                }
                depth -= 1;
                let group = groups[depth];
                if let Some(start) = group.variable {
                    let arguments = &input[group.start..offset];
                    variable_arguments(arguments)?;
                    visit(start, offset + 1, arguments);
                    variable = true;
                }
            }
            ',' if depth == 0 && matches!(separator, Separator::Comma) => {
                segments.push(trim_trivia(&input[start..offset])?);
                start = offset + 1;
            }
            ch if depth == 0 && matches!(separator, Separator::Space) && css_space(ch) => {
                if start < offset {
                    segments.push(&input[start..offset]);
                }
                start = offset + ch.len_utf8();
            }
            _ => {}
        }
    }
    if quote.is_some() || depth != 0 {
        return Err("unclosed string or group in the value");
    }
    match separator {
        Separator::None | Separator::Raw => {}
        Separator::Space if start < input.len() => segments.push(&input[start..]),
        Separator::Space => {}
        Separator::Comma => segments.push(trim_trivia(&input[start..])?),
    }
    Ok((segments, variable))
}

pub(super) fn space_values(input: &str) -> Result<Vec<&str>, &'static str> {
    scan(trim(input), Separator::Space).map(|(values, _)| values)
}

pub(super) fn comma_values(input: &str) -> Result<Vec<&str>, &'static str> {
    scan(input, Separator::Comma).map(|(values, _)| values)
}

pub(super) fn function(input: &str) -> Option<(&str, &str)> {
    let (name, inner) = input.split_once('(')?;
    if name.is_empty() || !name.chars().all(name_char) {
        return None;
    }
    Some((name, inner.strip_suffix(')')?))
}

pub(super) fn numeric_prefix(input: &str) -> Option<(f64, &str)> {
    let bytes = input.as_bytes();
    let mut at = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let start = at;
    while bytes.get(at).is_some_and(u8::is_ascii_digit) {
        at += 1;
    }
    if bytes.get(at) == Some(&b'.') && bytes.get(at + 1).is_some_and(u8::is_ascii_digit) {
        at += 2;
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
    }
    if at == start {
        return None;
    }
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        let mut exponent = at + 1;
        if matches!(bytes.get(exponent), Some(b'+' | b'-')) {
            exponent += 1;
        }
        let digits = exponent;
        while bytes.get(exponent).is_some_and(u8::is_ascii_digit) {
            exponent += 1;
        }
        if exponent != digits {
            at = exponent;
        }
    }
    let number: f64 = input[..at].parse().ok()?;
    number.is_finite().then_some((number, &input[at..]))
}

fn finite_f32(value: f64) -> Result<f32, &'static str> {
    let value = value as f32;
    if value.is_finite() {
        Ok(value)
    } else {
        Err("number is outside the supported range")
    }
}

#[derive(Clone, Copy)]
struct Calc(f64, bool);

impl Calc {
    fn combine(self, op: char, other: Self) -> Result<Self, &'static str> {
        let Calc(x, x_px) = self;
        let Calc(y, y_px) = other;
        let Calc(value, px) = match op {
            '+' if x_px == y_px => Calc(x + y, x_px),
            '-' if x_px == y_px => Calc(x - y, x_px),
            '*' if !x_px || !y_px => Calc(x * y, x_px || y_px),
            '/' if y == 0.0 => return Err("calc() cannot divide by zero"),
            '/' if !y_px || x_px => Calc(x / y, x_px && !y_px),
            _ => return Err("incompatible units in calc()"),
        };
        if !value.is_finite() {
            return Err("calc() result is outside the supported range");
        }
        Ok(Self(value, px))
    }
}

fn calc_primary(input: &mut &str, depth: usize) -> Result<Calc, &'static str> {
    *input = skip_trivia(input)?.0;
    let opening = if input.starts_with('(') {
        1
    } else if input
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("calc("))
    {
        5
    } else {
        0
    };
    if opening != 0 {
        if depth == MAX_DEPTH {
            return Err("value nesting exceeds 32 levels");
        }
        *input = &input[opening..];
        let value = calc_expression(input, depth + 1, false)?;
        *input = skip_trivia(input)?
            .0
            .strip_prefix(')')
            .ok_or("expected ')' in calc()")?;
        return Ok(value);
    }
    let (number, rest) = numeric_prefix(input).ok_or("expected a number or px length in calc()")?;
    if rest.starts_with('%') {
        return Err("percentages are not supported in calc()");
    }
    let px = rest
        .get(..2)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("px"));
    *input = if px { &rest[2..] } else { rest };
    Ok(Calc(number, px))
}

fn calc_expression(input: &mut &str, depth: usize, product: bool) -> Result<Calc, &'static str> {
    let mut left = if product {
        calc_primary(input, depth)?
    } else {
        calc_expression(input, depth, true)?
    };
    loop {
        let (remaining, space_before) = skip_trivia(input)?;
        let Some(op) = remaining.chars().next() else {
            break;
        };
        if product && !matches!(op, '*' | '/') || !product && !matches!(op, '+' | '-') {
            break;
        }
        let right = &remaining[1..];
        if !product && (!space_before || !skip_trivia(right)?.1) {
            return Err("calc() requires spaces around '+' and '-'");
        }
        *input = right;
        let value = if product {
            calc_primary(input, depth)?
        } else {
            calc_expression(input, depth, true)?
        };
        left = left.combine(op, value)?;
    }
    Ok(left)
}

fn calc(input: &str) -> Result<Calc, &'static str> {
    let mut rest = input;
    let value = calc_expression(&mut rest, 1, false)?;
    if !skip_trivia(rest)?.0.is_empty() {
        return Err("unexpected value or unit in calc()");
    }
    Ok(value)
}

pub(super) fn number(input: &str) -> Result<f32, &'static str> {
    if let Some((_, inner)) = function(input).filter(|(name, _)| name.eq_ignore_ascii_case("calc"))
    {
        let Calc(value, px) = calc(inner)?;
        if px {
            return Err("expected a number, not a length");
        }
        return finite_f32(value);
    }
    let (value, rest) = numeric_prefix(input).ok_or("expected a number")?;
    if !rest.is_empty() {
        return Err("expected a number without a unit");
    }
    finite_f32(value)
}

pub(super) fn length(
    input: &str,
    percent: bool,
    auto: bool,
    negative: bool,
) -> Result<CssLength, &'static str> {
    if auto && input.eq_ignore_ascii_case("auto") {
        return Ok(CssLength::Auto);
    }
    let (value, unit) = if let Some((_, inner)) =
        function(input).filter(|(name, _)| name.eq_ignore_ascii_case("calc"))
    {
        let Calc(value, px) = calc(inner)?;
        if !px && value != 0.0 {
            return Err("this calc() needs to produce a length");
        }
        (value, "px")
    } else {
        numeric_prefix(input).ok_or("expected a length in px or em, or zero")?
    };
    if !negative && value < 0.0 {
        return Err("a negative length is not allowed here");
    }
    if (unit.is_empty() && value == 0.0) || unit.eq_ignore_ascii_case("px") {
        Ok(CssLength::Px(finite_f32(value)?))
    } else if unit.eq_ignore_ascii_case("em") {
        Ok(CssLength::Em(finite_f32(value)?))
    } else if unit == "%" && percent {
        Ok(CssLength::Percent(finite_f32(value)?))
    } else if unit == "%" {
        Err("percentages are not supported here")
    } else {
        Err("expected a length in px or em, or zero")
    }
}
