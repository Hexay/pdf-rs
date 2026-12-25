//! `int(bytes)` and `float(bytes)` on number tokens.
use super::chars::{DIGIT, SPACE, is, skip};
use crate::error::{PdfError, Result};

/// CPython's default int-to-str digit limit; whether longer literals parse depends on the
/// interpreter version and its settings.
const MAX_STR_DIGITS: usize = 4300;
/// Digit counts whose value cannot overflow the 64-bit accumulator.
pub(super) const MAX_FAST_INT: usize = 18;
pub(super) const MAX_FAST_FLOAT: usize = 19;
pub(super) const MAX_EXACT_MANTISSA: u64 = 1 << 53;

pub(super) static POW10: [f64; MAX_FAST_FLOAT + 1] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19,
];

fn split_sign(s: &[u8]) -> (bool, &[u8]) {
    match s.first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    }
}

/// `int()` of `[+-]?[0-9]*`; None where Python raises ValueError.
pub(super) fn int_token(s: &[u8]) -> Result<Option<i64>> {
    let (negative, digits) = split_sign(s);
    if digits.is_empty() {
        return Ok(None);
    }
    if digits.len() > MAX_STR_DIGITS {
        return Err(PdfError::Unsupported("int literal over the digit limit"));
    }
    let mut v = 0i64;
    for &c in digits {
        let d = (c - b'0') as i64;
        v = v
            .checked_mul(10)
            .and_then(|v| if negative { v.checked_sub(d) } else { v.checked_add(d) })
            .ok_or(PdfError::Unsupported("int beyond i64"))?;
    }
    Ok(Some(v))
}

/// `float()` of `[+-]?[0-9]*\.[0-9]*`; None where Python raises ValueError.
pub(super) fn float_token(s: &[u8]) -> Option<f64> {
    std::str::from_utf8(s).ok()?.parse().ok()
}

/// Python `int(bytes)`; Ok(None) where it raises ValueError.
pub fn py_int_bytes(s: &[u8]) -> Result<Option<i64>> {
    let start = skip(s, 0, SPACE);
    let mut end = s.len();
    while end > start && is(s[end - 1], SPACE) {
        end -= 1;
    }
    let (negative, body) = split_sign(&s[start..end]);
    let mut digits = Vec::with_capacity(body.len() + 1);
    if negative {
        digits.push(b'-');
    }
    let mut after_digit = false;
    for &c in body {
        if is(c, DIGIT) {
            digits.push(c);
            after_digit = true;
        } else if c == b'_' && after_digit {
            after_digit = false;
        } else {
            return Ok(None);
        }
    }
    if !after_digit {
        return Ok(None);
    }
    int_token(&digits)
}
