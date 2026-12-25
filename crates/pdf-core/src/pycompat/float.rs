//! `float(bytes)` and `round(x)`.
use std::borrow::Cow;

/// `round(x)`: half to even. A zero result is +0.0, as Python returns the int 0. The caller rules
/// out NaN (ValueError) and infinities (OverflowError).
#[inline]
pub fn round_half_even(x: f64) -> f64 {
    x.round_ties_even() + 0.0
}

/// `float(bytes)`: None where Python raises ValueError.
pub fn parse_float(b: &[u8]) -> Option<f64> {
    let b = strip_c_space(b);
    let b = if b.contains(&b'_') { Cow::Owned(drop_underscores(b)?) } else { Cow::Borrowed(b) };
    let s = std::str::from_utf8(&b).ok()?;
    let value = s.parse().ok()?;
    // Rust misreads exponents from 655360 up, which matters only next to that many digits.
    if s.len() > 600_000 { parse_huge(s) } else { Some(value) }
}

/// C `isspace` in the "C" locale: neither `str.isspace` nor `is_ascii_whitespace` (no \x0b).
fn strip_c_space(mut b: &[u8]) -> &[u8] {
    let space = |c: &u8| matches!(c, b'\t'..=b'\r' | b' ');
    while let [first, rest @ ..] = b
        && space(first)
    {
        b = rest;
    }
    while let [rest @ .., last] = b
        && space(last)
    {
        b = rest;
    }
    b
}

/// Underscores are legal only between two digits.
fn drop_underscores(b: &[u8]) -> Option<Vec<u8>> {
    let digit = |i: Option<usize>| i.and_then(|i| b.get(i)).is_some_and(u8::is_ascii_digit);
    let mut out = Vec::with_capacity(b.len());
    for (i, &c) in b.iter().enumerate() {
        if c != b'_' {
            out.push(c);
        } else if !(digit(i.checked_sub(1)) && digit(Some(i + 1))) {
            return None;
        }
    }
    Some(out)
}

/// Rewrites a syntactically valid literal as `0.<digits>e<exp>` with few digits, then parses it.
fn parse_huge(s: &str) -> Option<f64> {
    // More digits than any halfway point between two doubles has.
    const KEEP: usize = 800;
    let (sign, s) = match s.as_bytes()[0] {
        b'-' => ("-", &s[1..]),
        b'+' => ("", &s[1..]),
        _ => ("", s),
    };
    let (mantissa, exp) = s.split_once(['e', 'E']).unwrap_or((s, "0"));
    let exp = exp.bytes().filter(u8::is_ascii_digit).fold(0i64, |acc, c| {
        acc.saturating_mul(10).saturating_add(i64::from(c - b'0')).min(1 << 40)
    }) * if exp.starts_with('-') { -1 } else { 1 };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));

    let mut point = whole.len() as i64;
    let mut digits = String::with_capacity(KEEP + 1);
    let mut sticky = false;
    for c in whole.chars().chain(fraction.chars()) {
        if digits.is_empty() && c == '0' {
            point -= 1;
        } else if digits.len() < KEEP {
            digits.push(c);
        } else {
            sticky |= c != '0';
        }
    }
    if sticky {
        digits.push('1');
    }
    if digits.is_empty() {
        digits.push('0');
    }
    let exp = (exp + point).clamp(-10_000, 10_000);
    format!("{sign}0.{digits}e{exp}").parse().ok()
}
