//! Formatting helpers from utils.py (`enc`, `bbox2str`, `matrix2str`), appending to a buffer.
use pdf_core::error::{PdfError, Result};
use pdf_core::interp::Color;
use pdf_core::num::{Matrix, Num, Rect};
use pdf_core::pycompat;
use std::fmt::Write;

/// `f"{x:.{P}f}"` for P <= 3, in exact integer arithmetic: |x| = m * 2^-s, and m * 10^P < 2^63.
pub fn push_fixed<const P: usize>(out: &mut String, n: Num) {
    const { assert!(P >= 1 && P <= 3) };
    let bits = n.v.to_bits();
    let biased = (bits >> 52) & 0x7ff;
    let fraction = bits & ((1 << 52) - 1);
    if biased >= 1075 {
        push_fixed_large::<P>(out, n.v);
        return;
    }
    let (m, shift) = if biased == 0 { (fraction, 1074) } else { (fraction | 1 << 52, 1075 - biased) };
    let unit = 10u64.pow(P as u32);
    let scaled = m * unit;
    let mut q = 0;
    if shift < 64 {
        q = scaled >> shift;
        let rest = scaled & ((1 << shift) - 1);
        let half = 1 << (shift - 1);
        if rest > half || (rest == half && q & 1 == 1) {
            q += 1;
        }
    }
    let mut buf = [0u8; 24];
    let mut at = buf.len();
    let mut digits = 0;
    while q > 0 || digits <= P {
        if digits == P {
            at -= 1;
            buf[at] = b'.';
        }
        at -= 1;
        buf[at] = b'0' + (q % 10) as u8;
        q /= 10;
        digits += 1;
    }
    if n.v.is_sign_negative() {
        at -= 1;
        buf[at] = b'-';
    }
    out.push_str(std::str::from_utf8(&buf[at..]).unwrap_or_default());
}

/// Integral values from 2^52 up, infinities and NaN (which Python prints without a sign).
#[cold]
fn push_fixed_large<const P: usize>(out: &mut String, v: f64) {
    if v.is_nan() {
        out.push_str("nan");
    } else {
        let _ = write!(out, "{v:.P$}");
    }
}

pub fn bbox2str(out: &mut String, bbox: &Rect) {
    for (i, n) in bbox.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_fixed::<3>(out, *n);
    }
}

pub fn matrix2str(out: &mut String, m: &Matrix) {
    for (sep, n) in ["[", ",", ",", ",", ", (", ","].into_iter().zip(m) {
        out.push_str(sep);
        push_fixed::<2>(out, *n);
    }
    out.push_str(")]");
}

pub fn push_int(out: &mut String, i: i64) {
    let _ = write!(out, "{i}");
}

/// `str(x)`
pub fn push_num(out: &mut String, n: Num) {
    out.push_str(&pycompat::repr_num(n));
}

/// `str(int(x))`
pub fn push_truncated(out: &mut String, n: Num) -> Result<()> {
    if n.v.is_nan() {
        return Err(PdfError::Raises("ValueError"));
    }
    if n.v.is_infinite() {
        return Err(PdfError::Raises("OverflowError"));
    }
    let t = n.v.trunc();
    if t.abs() < 1e18 {
        push_int(out, t as i64);
    } else {
        let _ = write!(out, "{t:.0}");
    }
    Ok(())
}

/// `str(color)`; pattern names are quoted only inside a tuple.
pub fn push_color(out: &mut String, color: &Color) -> Result<()> {
    match color {
        Color::Pattern(name) => out.push_str(name),
        other => push_color_repr(out, other)?,
    }
    Ok(())
}

fn push_color_repr(out: &mut String, color: &Color) -> Result<()> {
    let mut tuple = |values: &[Num]| {
        for (i, n) in values.iter().enumerate() {
            out.push_str(if i == 0 { "(" } else { ", " });
            push_num(out, *n);
        }
        out.push(')');
    };
    match color {
        Color::Gray(n) => push_num(out, *n),
        Color::Rgb(v) => tuple(v),
        Color::Cmyk(v) => tuple(v),
        Color::Pattern(name) => out.push_str(&pycompat::try_repr_str(name)?),
        Color::Uncolored(base, name) => {
            out.push('(');
            push_color_repr(out, base)?;
            out.push_str(", ");
            out.push_str(&pycompat::try_repr_str(name)?);
            out.push(')');
        }
    }
    Ok(())
}

const CONTROL: u8 = 6;
const ENTITIES: [&str; 6] = ["", "&amp;", "&lt;", "&gt;", "&quot;", "&#x27;"];

/// Index into `ENTITIES`, or CONTROL for the converters' `[\x00-\x08\x0b-\x0c\x0e-\x1f]`.
const CLASS: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 0x20 {
        if i != 0x09 && i != 0x0a && i != 0x0d {
            t[i] = CONTROL;
        }
        i += 1;
    }
    t[b'&' as usize] = 1;
    t[b'<' as usize] = 2;
    t[b'>' as usize] = 3;
    t[b'"' as usize] = 4;
    t[b'\'' as usize] = 5;
    t
};

/// `enc(s)`, after `CONTROL.sub("", s)` when `strip_control` is set.
pub fn push_escaped(out: &mut String, s: &str, strip_control: bool) {
    let mut start = 0;
    for (i, b) in s.bytes().enumerate() {
        let class = CLASS[b as usize];
        if class == 0 || (class == CONTROL && !strip_control) {
            continue;
        }
        out.push_str(&s[start..i]);
        start = i + 1;
        if class != CONTROL {
            out.push_str(ENTITIES[class as usize]);
        }
    }
    out.push_str(&s[start..]);
}
