//! Python number semantics: an f64 plus an "is a Python int" flag.
//!
//! Ints are exact while |v| <= 2^53: construct with `from_i64` and call `check` on results that
//! could outgrow it. int op int stays int except for true division; an int is never -0.0.
use crate::error::{PdfError, Result};
use std::cmp::Ordering;
use std::ops::{Add, Div, Mul, Neg, Sub};

pub const MAX_EXACT_INT: f64 = 9_007_199_254_740_992.0;

#[derive(Debug, Clone, Copy)]
pub struct Num {
    pub v: f64,
    pub int: bool,
}

impl Num {
    pub const ZERO: Num = Num { v: 0.0, int: true };
    pub const ONE: Num = Num { v: 1.0, int: true };

    #[inline(always)]
    pub const fn float(v: f64) -> Num {
        Num { v, int: false }
    }

    #[inline(always)]
    pub const fn int(v: i32) -> Num {
        Num { v: v as f64, int: true }
    }

    pub fn from_i64(v: i64) -> Result<Num> {
        Num { v: v as f64, int: true }.check()
    }

    pub fn check(self) -> Result<Num> {
        if self.int && self.v.abs() >= MAX_EXACT_INT {
            return Err(PdfError::Unsupported("int beyond 2^53"));
        }
        Ok(self)
    }

    #[inline(always)]
    fn make(v: f64, int: bool) -> Num {
        // Adding 0.0 turns -0.0 into 0.0, which Python ints cannot represent.
        Num { v: if int { v + 0.0 } else { v }, int }
    }

    #[inline(always)]
    pub fn abs(self) -> Num {
        Num { v: self.v.abs(), int: self.int }
    }

    /// Python `min(self, other)`: the first argument wins ties and NaN comparisons.
    #[inline(always)]
    pub fn min(self, other: Num) -> Num {
        if other.v < self.v { other } else { self }
    }

    /// Python `max(self, other)`: the first argument wins ties and NaN comparisons.
    #[inline(always)]
    pub fn max(self, other: Num) -> Num {
        if other.v > self.v { other } else { self }
    }
}

/// Numeric equality as in Python: `1 == 1.0`.
impl PartialEq for Num {
    #[inline(always)]
    fn eq(&self, o: &Num) -> bool {
        self.v == o.v
    }
}

impl PartialOrd for Num {
    #[inline(always)]
    fn partial_cmp(&self, o: &Num) -> Option<Ordering> {
        self.v.partial_cmp(&o.v)
    }
}

macro_rules! arithmetic {
    ($tr:ident, $f:ident, $op:tt) => {
        impl $tr for Num {
            type Output = Num;
            #[inline(always)]
            fn $f(self, o: Num) -> Num {
                Num::make(self.v $op o.v, self.int & o.int)
            }
        }
    };
}
arithmetic!(Add, add, +);
arithmetic!(Sub, sub, -);
arithmetic!(Mul, mul, *);

/// True division. The caller must rule out a zero divisor (ZeroDivisionError in Python).
impl Div for Num {
    type Output = Num;
    #[inline(always)]
    fn div(self, o: Num) -> Num {
        Num::float(self.v / o.v)
    }
}

impl Neg for Num {
    type Output = Num;
    #[inline(always)]
    fn neg(self) -> Num {
        Num::make(-self.v, self.int)
    }
}

pub type Point = (Num, Num);
/// (x0, y0, x1, y1)
pub type Rect = [Num; 4];
pub type Matrix = [Num; 6];

pub const MATRIX_IDENTITY: Matrix =
    [Num::ONE, Num::ZERO, Num::ZERO, Num::ONE, Num::ZERO, Num::ZERO];

#[inline]
pub fn mult_matrix(m1: &Matrix, m0: &Matrix) -> Matrix {
    let [a1, b1, c1, d1, e1, f1] = *m1;
    let [a0, b0, c0, d0, e0, f0] = *m0;
    [
        a0 * a1 + c0 * b1,
        b0 * a1 + d0 * b1,
        a0 * c1 + c0 * d1,
        b0 * c1 + d0 * d1,
        a0 * e1 + c0 * f1 + e0,
        b0 * e1 + d0 * f1 + f0,
    ]
}

#[inline]
pub fn translate_matrix(m: &Matrix, (x, y): Point) -> Matrix {
    let [a, b, c, d, e, f] = *m;
    [a, b, c, d, x * a + y * c + e, x * b + y * d + f]
}

#[inline]
pub fn apply_matrix_pt(m: &Matrix, (x, y): Point) -> Point {
    let [a, b, c, d, e, f] = *m;
    (a * x + c * y + e, b * x + d * y + f)
}

#[inline]
pub fn apply_matrix_rect(m: &Matrix, r: &Rect) -> Rect {
    let [x0, y0, x1, y1] = *r;
    let (left1, bottom1) = apply_matrix_pt(m, (x0, y0));
    let (right1, bottom2) = apply_matrix_pt(m, (x1, y0));
    let (right2, top1) = apply_matrix_pt(m, (x1, y1));
    let (left2, top2) = apply_matrix_pt(m, (x0, y1));
    [
        left1.min(left2).min(right1).min(right2),
        bottom1.min(bottom2).min(top1).min(top2),
        left1.max(left2).max(right1).max(right2),
        bottom1.max(bottom2).max(top1).max(top2),
    ]
}

pub fn apply_matrix_norm(m: &Matrix, (p, q): Point) -> Point {
    let [a, b, c, d, _, _] = *m;
    (a * p + c * q, b * p + d * q)
}
