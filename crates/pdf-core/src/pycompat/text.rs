//! Whitespace and `repr` of str and bytes.
use super::printable::{NOT_PRINTABLE, UNICODE_VERSION};
use crate::error::{PdfError, Result};
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[inline]
pub fn is_py_space(c: char) -> bool {
    matches!(
        c,
        '\t'..='\r'
            | '\u{1c}'..='\u{20}'
            | '\u{85}'
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
    )
}

/// `str.isspace()`: false for "", else every char is Python whitespace (which includes
/// U+001C..U+001F, unlike `char::is_whitespace`).
pub fn isspace(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_py_space)
}

/// `str.strip()` with no arguments.
pub fn strip(s: &str) -> &str {
    s.trim_matches(is_py_space)
}

static OTHER_UNICODE: AtomicBool = AtomicBool::new(false);

/// Tells `try_repr_str` which Unicode version the running interpreter has.
pub fn set_unicode_version(version: &str) {
    OTHER_UNICODE.store(version != UNICODE_VERSION, Relaxed);
}

/// `repr_str`, unless the interpreter's Unicode tables could give another result.
pub fn try_repr_str(s: &str) -> Result<String> {
    if !s.is_ascii() && OTHER_UNICODE.load(Relaxed) {
        return Err(PdfError::Unsupported("repr with other Unicode tables"));
    }
    Ok(repr_str(s))
}

/// `repr(str)`. Which characters count as unassigned follows `UNICODE_VERSION`.
pub fn repr_str(s: &str) -> String {
    let quote = pick_quote(s.as_bytes());
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        if c.is_ascii() {
            push_ascii(&mut out, c as u8, quote);
        } else if is_printable(c) {
            out.push(c);
        } else {
            let code = c as u32;
            let _ = match code {
                ..=0xff => write!(out, "\\x{code:02x}"),
                0x100..=0xffff => write!(out, "\\u{code:04x}"),
                _ => write!(out, "\\U{code:08x}"),
            };
        }
    }
    out.push(quote);
    out
}

/// `repr(bytes)`
pub fn repr_bytes(b: &[u8]) -> String {
    let quote = pick_quote(b);
    let mut out = String::with_capacity(b.len() + 3);
    out.push('b');
    out.push(quote);
    for &c in b {
        push_ascii(&mut out, c, quote);
    }
    out.push(quote);
    out
}

fn pick_quote(b: &[u8]) -> char {
    if b.contains(&b'\'') && !b.contains(&b'"') { '"' } else { '\'' }
}

/// Bytes from 0x80 up are escaped like control characters.
fn push_ascii(out: &mut String, c: u8, quote: char) {
    match c {
        b'\t' => out.push_str("\\t"),
        b'\n' => out.push_str("\\n"),
        b'\r' => out.push_str("\\r"),
        b' '..=b'~' => {
            if c == b'\\' || char::from(c) == quote {
                out.push('\\');
            }
            out.push(char::from(c));
        }
        _ => {
            let _ = write!(out, "\\x{c:02x}");
        }
    }
}

/// `str.isprintable()` of one non-ASCII character.
fn is_printable(c: char) -> bool {
    let c = c as u32;
    let next = NOT_PRINTABLE.partition_point(|&(start, _)| start <= c);
    next == 0 || NOT_PRINTABLE[next - 1].1 < c
}
