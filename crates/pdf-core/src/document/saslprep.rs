//! _saslprep.py for Latin-1 passwords. The original uses the Unicode 3.2 tables for the rest.
use crate::error::{PdfError, Result};

pub(super) fn saslprep(password: &str) -> Result<String> {
    let mut out = String::with_capacity(password.len());
    let mut prohibited = false;
    for c in password.chars() {
        match c {
            '\0'..='\x1f' | '\x7f'..='\u{9f}' => prohibited = true,
            '\u{a0}' => out.push(' '),
            '\u{ad}' => {}
            '\u{a8}' => out.push_str(" \u{308}"),
            '\u{af}' => out.push_str(" \u{304}"),
            '\u{b4}' => out.push_str(" \u{301}"),
            '\u{b8}' => out.push_str(" \u{327}"),
            '\u{aa}' => out.push('a'),
            '\u{b2}' => out.push('2'),
            '\u{b3}' => out.push('3'),
            '\u{b5}' => out.push('\u{3bc}'),
            '\u{b9}' => out.push('1'),
            '\u{ba}' => out.push('o'),
            '\u{bc}' => out.push_str("1\u{2044}4"),
            '\u{bd}' => out.push_str("1\u{2044}2"),
            '\u{be}' => out.push_str("3\u{2044}4"),
            ' '..='\u{ff}' => out.push(c),
            _ => return Err(PdfError::Unsupported("password outside Latin-1")),
        }
    }
    if prohibited {
        return Err(PdfError::Raises("PDFValueError"));
    }
    if out.is_empty() {
        return Err(PdfError::Raises("IndexError"));
    }
    Ok(out)
}
