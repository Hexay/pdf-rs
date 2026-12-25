//! `sum(xs)` as CPython's `builtin_sum_impl` computes it.
//!
//! Leading ints are added in 64 bits, then floats in a C double. Before 3.14 any int outside C
//! `long` (32 bits on Windows) drops to plain `+` for the rest of the input, uncompensated; in 3.14
//! only a leading one does. Matches the 3.12.5, 3.13.14 and 3.14.6 sources; 3.12.0 on Windows
//! also drops when the leading ints' running total leaves `long`.
use crate::num::Num;
use std::ffi::c_long;

/// How the float phase adds, by CPython version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SumMode {
    /// Up to 3.11: plain additions.
    Plain,
    /// 3.12 and 3.13: Neumaier compensation for floats, plain addition for ints.
    CompensateFloats,
    /// 3.14: compensation for floats and ints.
    CompensateAll,
}

impl SumMode {
    /// The mode of CPython `3.<minor>`.
    pub const fn for_minor(minor: u8) -> SumMode {
        match minor {
            ..=11 => SumMode::Plain,
            12 | 13 => SumMode::CompensateFloats,
            _ => SumMode::CompensateAll,
        }
    }
}

/// `sum(xs)`; CPython 3.12+ uses Neumaier compensation for floats (`compensated`). 3.14 differs
/// once an int follows a float: use `py_sum_as`.
#[inline]
pub fn py_sum(xs: impl Iterator<Item = Num>, compensated: bool) -> Num {
    py_sum_as(xs, if compensated { SumMode::CompensateFloats } else { SumMode::Plain })
}

/// `sum(xs)` under a given CPython version. Call `check` on the result if it can be a large int.
pub fn py_sum_as(mut xs: impl Iterator<Item = Num>, mode: SumMode) -> Num {
    let mut ints = 0i64;
    let mut total = loop {
        let Some(x) = xs.next() else { return int_num(ints.into()) };
        if !x.int {
            break ints as f64 + x.v;
        }
        let value = x.v as i64;
        match ints.checked_add(value) {
            Some(next) if fits_long(value) => ints = next,
            _ => return sum_objects(i128::from(ints) + i128::from(value), xs),
        }
    };
    if mode == SumMode::Plain {
        return Num::float(xs.fold(total, |acc, x| acc + x.v));
    }

    let mut correction = 0.0;
    while let Some(x) = xs.next() {
        if x.int && mode == SumMode::CompensateFloats {
            if !fits_long(x.v as i64) {
                let start = apply_correction(total, correction) + x.v;
                return Num::float(xs.fold(start, |acc, x| acc + x.v));
            }
            total += x.v;
            continue;
        }
        let next = total + x.v;
        correction += if total.abs() >= x.v.abs() {
            (total - next) + x.v
        } else {
            (x.v - next) + total
        };
        total = next;
    }
    Num::float(apply_correction(total, correction))
}

fn fits_long(value: i64) -> bool {
    (c_long::MIN as i64..=c_long::MAX as i64).contains(&value)
}

fn int_num(value: i128) -> Num {
    Num { v: value as f64, int: true }
}

fn apply_correction(total: f64, correction: f64) -> f64 {
    // The zero test keeps a -0.0 total negative.
    if correction != 0.0 && correction.is_finite() { total + correction } else { total }
}

/// Arbitrary-precision ints, then plain float additions from the first float on.
fn sum_objects(mut ints: i128, mut xs: impl Iterator<Item = Num>) -> Num {
    while let Some(x) = xs.next() {
        if !x.int {
            return Num::float(xs.fold(ints as f64 + x.v, |acc, x| acc + x.v));
        }
        ints = ints.saturating_add(x.v as i128);
    }
    int_num(ints)
}
