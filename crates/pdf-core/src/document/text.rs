//! `utils.decode_text`, and Python's `int(bytes)`.

/// PDFDocEncoding where it differs from Latin-1: 0x16, 0x18..=0x1F, 0x7F, 0x80..=0xA0, 0xAD.
#[rustfmt::skip]
const LOW: [char; 8] = [
    '\u{2d8}', '\u{2c7}', '\u{2c6}', '\u{2d9}', '\u{2dd}', '\u{2db}', '\u{2da}', '\u{2dc}',
];
#[rustfmt::skip]
const HIGH: [char; 33] = [
    '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{192}', '\u{2044}',
    '\u{2039}', '\u{203a}', '\u{2212}', '\u{2030}', '\u{201e}', '\u{201c}', '\u{201d}', '\u{2018}',
    '\u{2019}', '\u{201a}', '\u{2122}', '\u{fb01}', '\u{fb02}', '\u{141}', '\u{152}', '\u{160}',
    '\u{178}', '\u{17d}', '\u{131}', '\u{142}', '\u{153}', '\u{161}', '\u{17e}', '\0', '\u{20ac}',
];

fn doc_encoding(c: u8) -> char {
    match c {
        0x16 => '\u{17}',
        0x18..=0x1f => LOW[(c - 0x18) as usize],
        0x7f | 0xad => '\0',
        0x80..=0xa0 => HIGH[(c - 0x80) as usize],
        _ => c as char,
    }
}

/// Decodes a PDFDocEncoding or BOM-marked UTF-16BE string.
pub fn decode_text(s: &[u8]) -> String {
    match s.strip_prefix(b"\xfe\xff") {
        // errors="ignore" drops lone surrogates and a trailing odd byte.
        Some(utf16) => {
            let units = utf16.as_chunks().0.iter().map(|b| u16::from_be_bytes(*b));
            char::decode_utf16(units).flatten().collect()
        }
        None => s.iter().map(|&c| doc_encoding(c)).collect(),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum PyInt {
    Value(i64),
    /// Python raises ValueError.
    Invalid,
    /// A valid int that does not fit in i64.
    TooBig,
}

/// CPython's `sys.int_info.default_max_str_digits`
const MAX_DIGITS: usize = 4300;

/// `int(s)` for bytes: surrounding whitespace, a sign and single underscores are allowed.
pub(super) fn py_int(s: &[u8]) -> PyInt {
    let s = strip(s);
    let (negative, digits) = match s {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        _ => (false, s),
    };
    let mut value: Option<i64> = Some(0);
    let mut count = 0usize;
    let mut last_digit = false;
    for &c in digits {
        match c {
            b'0'..=b'9' => {
                let d = (c - b'0') as i64;
                let shifted = value.and_then(|v| v.checked_mul(10));
                value = shifted.and_then(|v| if negative { v.checked_sub(d) } else { v.checked_add(d) });
                count += 1;
                last_digit = true;
            }
            b'_' if last_digit => last_digit = false,
            _ => return PyInt::Invalid,
        }
    }
    if !last_digit || count > MAX_DIGITS {
        return PyInt::Invalid;
    }
    value.map_or(PyInt::TooBig, PyInt::Value)
}

/// `bytes.strip()`; unlike `trim_ascii`, vertical tab counts as whitespace.
pub(super) fn strip(mut s: &[u8]) -> &[u8] {
    let space = |c: &u8| matches!(c, b'\t'..=b'\r' | b' ');
    while let [first, rest @ ..] = s {
        if !space(first) {
            break;
        }
        s = rest;
    }
    while let [rest @ .., last] = s {
        if !space(last) {
            break;
        }
        s = rest;
    }
    s
}
