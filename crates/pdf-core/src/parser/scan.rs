//! Fast tokenizer for tokens that end inside the data.
use super::chars::{ALPHA, DELIM, HEX, SPACE, STRING_END};
use super::chars::{at_buffer_end, escape, find, hex_value, is, skip, unhex};
use super::intern::Interner;
use super::number::{MAX_EXACT_MANTISSA, MAX_FAST_FLOAT, MAX_FAST_INT, POW10};
use super::number::{float_token, int_token};
use crate::error::{PdfError, Result};
use crate::object::Obj;
use std::sync::Arc;

/// A token before the stack parser has looked at it.
pub(super) enum Raw {
    Obj(Obj),
    /// `[ ] { }`, with `<` for `<<` and `>` for `>>`.
    Punct(u8),
    Keyword(Word),
}

pub(super) enum Word {
    /// Start and end in the data just scanned.
    At(usize, usize),
    Own(Arc<[u8]>),
}

impl Word {
    #[inline]
    pub fn bytes<'a>(&'a self, data: &'a [u8]) -> &'a [u8] {
        match self {
            Word::At(start, end) => &data[*start..*end],
            Word::Own(word) => word,
        }
    }

    pub fn intern(self, data: &[u8], interner: &mut Interner) -> Arc<[u8]> {
        match self {
            Word::At(start, end) => interner.keyword(&data[start..end]),
            Word::Own(word) => word,
        }
    }
}

pub(super) enum Scan {
    Token(usize, Raw),
    /// The data ends inside (or right after) the token starting here.
    End(usize),
}

#[derive(Default)]
pub(super) struct Ctx {
    pub interner: Interner,
    buf: Vec<u8>,
}

pub(super) const BAD_OCTAL: PdfError = PdfError::Raises("AssertionError");

#[inline]
pub(super) fn keyword(bytes: &[u8], word: impl FnOnce() -> Word) -> Raw {
    match bytes {
        b"true" => Raw::Obj(Obj::Bool(true)),
        b"false" => Raw::Obj(Obj::Bool(false)),
        _ => Raw::Keyword(word()),
    }
}

/// `base` is the last seek position. `pos` moves past the token, or to the end of the data.
#[inline(always)]
pub(super) fn scan(data: &[u8], base: usize, pos: &mut usize, ctx: &mut Ctx) -> Result<Scan> {
    let len = data.len();
    let mut i = *pos;
    macro_rules! token {
        ($start:expr, $end:expr, $raw:expr) => {{
            let raw = $raw;
            *pos = $end;
            return Ok(Scan::Token($start, raw));
        }};
    }
    macro_rules! end {
        ($start:expr) => {{
            *pos = len.max(*pos);
            return Ok(Scan::End($start));
        }};
    }
    loop {
        while i < len && is(data[i], SPACE) {
            i += 1;
        }
        if i >= len {
            end!(i);
        }
        let start = i;
        let c = data[i];
        i += 1;
        match c {
            b'0'..=b'9' | b'-' | b'+' | b'.' => {
                let (end, value) = number(data, start)?;
                i = end;
                if i >= len {
                    end!(start);
                }
                if let Some(obj) = value {
                    token!(start, i, Raw::Obj(obj));
                }
            }
            b'/' => {
                i = find(data, i, DELIM);
                if i >= len {
                    end!(start);
                }
                if data[i] != b'#' {
                    let name = ctx.interner.name(&data[start + 1..i]);
                    token!(start, i, Raw::Obj(Obj::Name(name)));
                }
                ctx.buf.clear();
                ctx.buf.extend_from_slice(&data[start + 1..i]);
                match escaped_name(data, i, &mut ctx.buf) {
                    Some(end) => {
                        let name = ctx.interner.name(&ctx.buf);
                        token!(start, end, Raw::Obj(Obj::Name(name)));
                    }
                    None => end!(start),
                }
            }
            b'(' => match string(data, base, i, &mut ctx.buf)? {
                Some((s, end)) => token!(start, end, Raw::Obj(Obj::Str(s))),
                None => end!(start),
            },
            b'[' | b']' | b'{' | b'}' => token!(start, i, Raw::Punct(c)),
            b'<' => {
                if i >= len {
                    end!(start);
                }
                if data[i] == b'<' {
                    token!(start, i + 1, Raw::Punct(b'<'));
                }
                let first = i;
                i = skip(data, i, HEX | SPACE);
                if i >= len {
                    end!(start);
                }
                ctx.buf.clear();
                unhex(&data[first..i], &mut ctx.buf);
                token!(start, i, Raw::Obj(Obj::Str(ctx.buf.as_slice().into())));
            }
            b'>' => {
                if i >= len {
                    end!(start);
                }
                if data[i] == b'>' {
                    token!(start, i + 1, Raw::Punct(b'>'));
                }
            }
            b'%' => match memchr::memchr2(b'\r', b'\n', &data[i..]) {
                Some(n) => i += n,
                None => end!(start),
            },
            0 => {}
            _ if is(c, ALPHA) => {
                i = find(data, i, DELIM);
                if i >= len {
                    end!(start);
                }
                token!(start, i, keyword(&data[start..i], || Word::At(start, i)));
            }
            _ => token!(start, i, Raw::Keyword(Word::At(start, i))),
        }
    }
}

/// `_parse_number` and `_parse_float` in one pass over the digits. The value is None where
/// Python's conversion fails, and meaningless if the number runs into the end of the data.
#[inline(always)]
pub(super) fn number(data: &[u8], start: usize) -> Result<(usize, Option<Obj>)> {
    let first = start + matches!(data[start], b'-' | b'+') as usize;
    let negative = data[start] == b'-';
    let mut mantissa = 0u64;
    let mut i = first;
    let mut digits = |mut i: usize| {
        while let Some(&c) = data.get(i) {
            let digit = c.wrapping_sub(b'0');
            if digit > 9 {
                break;
            }
            mantissa = mantissa.wrapping_mul(10).wrapping_add(digit as u64);
            i += 1;
        }
        i
    };
    i = digits(i);
    if data.get(i) != Some(&b'.') {
        let value = match i - first {
            0 => None,
            1..=MAX_FAST_INT => Some(if negative { -(mantissa as i64) } else { mantissa as i64 }),
            _ => int_token(&data[start..i])?,
        };
        return Ok((i, value.map(Obj::Int)));
    }
    let end = digits(i + 1);
    let value = match end - first - 1 {
        0 => None,
        // Both operands are exact, so the one division rounds correctly.
        1..=MAX_FAST_FLOAT if mantissa <= MAX_EXACT_MANTISSA => {
            let v = mantissa as f64 / POW10[end - i - 1];
            Some(if negative { -v } else { v })
        }
        _ => float_token(&data[start..end]),
    };
    Ok((end, value.map(Obj::Real)))
}

/// Continues a name at its first `#`; returns the end of the name.
fn escaped_name(data: &[u8], mut i: usize, out: &mut Vec<u8>) -> Option<usize> {
    while *data.get(i)? == b'#' {
        i += 1;
        let c = *data.get(i)?;
        if is(c, HEX) {
            let mut v = hex_value(c);
            i += 1;
            let c = *data.get(i)?;
            if is(c, HEX) {
                v = v << 4 | hex_value(c);
                i += 1;
            }
            out.push(v);
        }
        let end = find(data, i, DELIM);
        out.extend_from_slice(data.get(i..end)?);
        i = end;
    }
    Some(i)
}

type StringToken = (Arc<[u8]>, usize);

/// A literal string whose contents start at `i`; returns it with the position after its `)`.
fn string(data: &[u8], base: usize, mut i: usize, out: &mut Vec<u8>) -> Result<Option<StringToken>> {
    let mut depth = 1usize;
    let mut run = i;
    let mut escaped = false;
    loop {
        i = find(data, i, STRING_END);
        let Some(&c) = data.get(i) else { return Ok(None) };
        i += 1;
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    let tail = &data[run..i - 1];
                    if !escaped {
                        return Ok(Some((tail.into(), i)));
                    }
                    out.extend_from_slice(tail);
                    return Ok(Some((out.as_slice().into(), i)));
                }
            }
            _ => {
                if !escaped {
                    out.clear();
                    escaped = true;
                }
                out.extend_from_slice(&data[run..i - 1]);
                match string_escape(data, base, i, out)? {
                    Some(end) => i = end,
                    None => return Ok(None),
                }
                run = i;
            }
        }
    }
}

/// `_parse_string_1`: the escape after a backslash; returns where the string continues.
pub(super) fn string_escape(
    data: &[u8],
    base: usize,
    i: usize,
    out: &mut Vec<u8>,
) -> Result<Option<usize>> {
    let Some(&c) = data.get(i) else { return Ok(None) };
    if matches!(c, b'0'..=b'7') {
        let mut code = 0u32;
        let mut end = i;
        while end < i + 3 && matches!(data.get(end), Some(b'0'..=b'7')) {
            code = code * 8 + (data[end] - b'0') as u32;
            end += 1;
        }
        if end >= data.len() {
            return Ok(None);
        }
        out.push(u8::try_from(code).map_err(|_| BAD_OCTAL)?);
        return Ok(Some(end));
    }
    if let Some(v) = escape(c) {
        out.push(v);
    } else if c == b'\r' && data.get(i + 1) == Some(&b'\n') && !at_buffer_end(base, i) {
        return Ok(Some(i + 2));
    }
    Ok(Some(i + 1))
}
