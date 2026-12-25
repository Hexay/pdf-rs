//! `repr` and `.Nf` formatting of numbers.
use crate::num::Num;
use std::fmt::Write;

/// `repr(x)` of a Python int or float.
pub fn repr_num(n: Num) -> String {
    let mut out = String::with_capacity(24);
    write_repr(&mut out, n);
    out
}

/// Appends `repr(x)`.
pub fn write_repr(out: &mut String, n: Num) {
    if n.int {
        let _ = write!(out, "{}", n.v as i64);
    } else if !write_non_finite(out, n.v) {
        write_repr_float(out, n.v);
    }
}

/// `f"{x:.{prec}f}"`
pub fn format_fixed(n: Num, prec: usize) -> String {
    let mut out = String::with_capacity(16);
    write_fixed(&mut out, n, prec);
    out
}

/// Appends `f"{x:.{prec}f}"`.
pub fn write_fixed(out: &mut String, n: Num, prec: usize) {
    if write_non_finite(out, n.v) || write_fixed_small(out, n.v, prec) {
        return;
    }
    // Every double ends within 1074 decimals; `write!` panics on precisions above u16::MAX.
    let exact = prec.min(1074);
    let _ = write!(out, "{:.exact$}", n.v);
    out.extend(std::iter::repeat_n('0', prec - exact));
}

fn write_non_finite(out: &mut String, v: f64) -> bool {
    if v.is_finite() {
        return false;
    }
    out.push_str(match v {
        f64::INFINITY => "inf",
        f64::NEG_INFINITY => "-inf",
        _ => "nan",
    });
    true
}

struct Buf {
    bytes: [u8; 32],
    len: usize,
}

impl Buf {
    fn str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl Write for Buf {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let end = self.len + s.len();
        self.bytes.get_mut(self.len..end).ok_or(std::fmt::Error)?.copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// When `v` lies exactly between two shortest candidates, Rust takes the upper one and CPython the
/// one with an even last digit.
fn settle_tie(buf: &mut Buf, v: f64) {
    let Some(end) = buf.bytes[..buf.len].iter().position(|&c| c == b'e') else { return };
    // Ties need 16 or 17 digits plus the point.
    if end < 17 || buf.bytes[end - 1] & 1 == 0 {
        return;
    }
    let mut lower = Buf { bytes: buf.bytes, len: buf.len };
    lower.bytes[end - 1] -= 1;
    let Some(exp) = lower.str().get(end + 1..).and_then(|e| e.parse::<i32>().ok()) else { return };
    let digits = lower.bytes[..end].iter().filter(|c| c.is_ascii_digit());
    let below = digits.fold(0u128, |acc, c| acc * 10 + u128::from(c - b'0'));
    if is_decimal(v, below * 10 + 5, end as i32 - 1 - exp) && lower.str().parse() == Ok(v) {
        *buf = lower;
    }
}

/// Whether a normal `v` equals `digits / 10^decimals` exactly, for odd `digits` below 10^18.
fn is_decimal(v: f64, digits: u128, decimals: i32) -> bool {
    // A tie has a fractional part, and 5^26 exceeds 10^18.
    if !(1..=25).contains(&decimals) {
        return false;
    }
    let bits = v.to_bits();
    let mantissa = (bits & ((1 << 52) - 1)) | 1 << 52;
    let zeros = mantissa.trailing_zeros();
    let shift = 1075 - ((bits >> 52) & 0x7ff) as i32 - zeros as i32;
    shift == decimals && u128::from(mantissa >> zeros) * 5u128.pow(decimals as u32) == digits
}

/// Shortest round-trip digits; exponent form below 1e-4 and from 1e16.
fn write_repr_float(out: &mut String, v: f64) {
    if v.is_sign_negative() {
        out.push('-');
    }
    let mut buf = Buf { bytes: [0; 32], len: 0 };
    let _ = write!(buf, "{:e}", v.abs());
    settle_tie(&mut buf, v.abs());
    let text = buf.str();
    let (mantissa, exp) = text.split_once('e').unwrap_or((text, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if !(-4..16).contains(&exp) {
        let sign = if exp < 0 { '-' } else { '+' };
        let _ = write!(out, "{mantissa}e{sign}{:02}", exp.unsigned_abs());
        return;
    }
    let (first, rest) = mantissa.split_at(1);
    let rest = rest.strip_prefix('.').unwrap_or("");
    if exp < 0 {
        out.push_str("0.");
        out.extend(std::iter::repeat_n('0', exp.unsigned_abs() as usize - 1));
        out.push_str(first);
        out.push_str(rest);
        return;
    }
    let whole = exp as usize;
    out.push_str(first);
    if rest.len() > whole {
        out.push_str(&rest[..whole]);
        out.push('.');
        out.push_str(&rest[whole..]);
    } else {
        out.push_str(rest);
        out.extend(std::iter::repeat_n('0', whole - rest.len()));
        out.push_str(".0");
    }
}

const fn powers_of_ten() -> [u128; 23] {
    let mut table = [1u128; 23];
    let mut i = 1;
    while i < table.len() {
        table[i] = table[i - 1] * 10;
        i += 1;
    }
    table
}
static POW10: [u128; 23] = powers_of_ten();

/// Exact integer path for finite values: `v * 10^prec` rounded half to even. False when out of range.
fn write_fixed_small(out: &mut String, v: f64, prec: usize) -> bool {
    let Some(&scale) = POW10.get(prec) else { return false };
    let bits = v.to_bits();
    let fraction = bits & ((1 << 52) - 1);
    let (mantissa, shift) = match (bits >> 52) & 0x7ff {
        0 => (fraction, 1074),
        exp @ ..=1074 => (fraction | 1 << 52, 1075 - exp),
        _ => return false,
    };
    // Below 2^53 * 10^22 < 2^127, so any shift of 128 or more rounds to zero.
    let scaled = u128::from(mantissa) * scale;
    let quotient = if shift >= 128 {
        0
    } else {
        let quotient = scaled >> shift;
        let rest = scaled & ((1 << shift) - 1);
        let half = 1u128 << (shift - 1);
        quotient + u128::from(rest > half || (rest == half && quotient & 1 == 1))
    };
    let Ok(mut left) = u64::try_from(quotient) else { return false };

    let mut buf = [0u8; 48];
    let mut pos = buf.len();
    let mut written = 0;
    while left > 0 || written <= prec {
        if written == prec && prec > 0 {
            pos -= 1;
            buf[pos] = b'.';
        }
        pos -= 1;
        buf[pos] = b'0' + (left % 10) as u8;
        left /= 10;
        written += 1;
    }
    if v.is_sign_negative() {
        pos -= 1;
        buf[pos] = b'-';
    }
    out.push_str(std::str::from_utf8(&buf[pos..]).unwrap_or(""));
    true
}
