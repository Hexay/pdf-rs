//! Matrix arithmetic that rejects ints outgrowing 2^53, and the LTChar box.
use pdf_core::error::{PdfError, Result};
use pdf_core::interp::CharEvent;
use pdf_core::num::{Matrix, Num, Point, Rect, apply_matrix_pt, apply_matrix_rect};

/// utils.INF is an int.
const INF: Num = Num::int(i32::MAX);

#[inline(always)]
fn add(a: Num, b: Num) -> Result<Num> {
    (a + b).check()
}

#[inline(always)]
fn sub(a: Num, b: Num) -> Result<Num> {
    (a - b).check()
}

#[inline(always)]
fn mul(a: Num, b: Num) -> Result<Num> {
    (a * b).check()
}

/// A float or int-zero factor cannot produce an inexact int product.
#[inline(always)]
fn exact_factor(n: Num) -> bool {
    !n.int || n.v == 0.0
}

/// `a * x + c * y + e`
fn affine(a: Num, x: Num, c: Num, y: Num, e: Num) -> Result<Num> {
    add(add(mul(a, x)?, mul(c, y)?)?, e)
}

#[inline]
pub fn matrix_pt(m: &Matrix, p: Point) -> Result<Point> {
    if exact_factor(p.0) && exact_factor(p.1) {
        return Ok(apply_matrix_pt(m, p));
    }
    let [a, b, c, d, e, f] = *m;
    Ok((affine(a, p.0, c, p.1, e)?, affine(b, p.0, d, p.1, f)?))
}

#[inline]
fn matrix_rect(m: &Matrix, r: &Rect) -> Result<Rect> {
    if !r.iter().all(|n| exact_factor(*n)) {
        let [x0, y0, x1, y1] = *r;
        for p in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
            matrix_pt(m, p)?;
        }
    }
    Ok(apply_matrix_rect(m, r))
}

pub fn mult_matrix(m1: &Matrix, m0: &Matrix) -> Result<Matrix> {
    let [a1, b1, c1, d1, e1, f1] = *m1;
    let [a0, b0, c0, d0, e0, f0] = *m0;
    let linear = |p, x, q, y| add(mul(p, x)?, mul(q, y)?);
    Ok([
        linear(a0, a1, c0, b1)?,
        linear(b0, a1, d0, b1)?,
        linear(a0, c1, c0, d1)?,
        linear(b0, c1, d0, d1)?,
        affine(a0, e1, c0, f1, e0)?,
        affine(b0, e1, d0, f1, f0)?,
    ])
}

/// The mediabox of `begin_page`.
pub fn page_box(mediabox: &Rect, ctm: &Matrix) -> Result<Rect> {
    let [x0, y0, x1, y1] = matrix_rect(ctm, mediabox)?;
    Ok([Num::ZERO, Num::ZERO, sub(x0, x1)?.abs(), sub(y0, y1)?.abs()])
}

/// The box of an LTFigure whose /BBox is read as (x, y, w, h).
pub fn figure_box(bbox: &Rect, matrix: &Matrix) -> Result<Rect> {
    let [x, y, w, h] = *bbox;
    matrix_rect(matrix, &[x, y, add(x, w)?, add(y, h)?])
}

/// `utils.get_bound`
pub fn bound(pts: &[Point]) -> Rect {
    let [mut x0, mut y0, mut x1, mut y1] = [INF, INF, -INF, -INF];
    for &(x, y) in pts {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    [x0, y0, x1, y1]
}

pub struct CharBox {
    pub bbox: Rect,
    pub width: Num,
    pub height: Num,
    pub adv: Num,
    pub upright: bool,
}

/// Geometry of `LTChar.__init__`. `disp` is given for vertical fonts only.
#[inline]
pub fn char_box(
    ev: &CharEvent<'_>,
    descent: Num,
    textwidth: Num,
    disp: Option<(Option<Num>, Num)>,
) -> Result<CharBox> {
    const MILLI: Num = Num::float(0.001);
    let (size, rise) = (ev.fontsize, ev.rise);
    let adv = mul(mul(textwidth, size)?, ev.scaling)?;
    let local = if let Some((vx, vy)) = disp {
        let vx = match vx {
            None => size * Num::float(0.5),
            Some(vx) => mul(vx, size)? * MILLI,
        };
        let vy = mul(sub(Num::int(1000), vy)?, size)? * MILLI;
        [-vx, vy + rise + adv, -vx + size, vy + rise]
    } else {
        let base = add(mul(descent, size)?, rise)?;
        [Num::ZERO, base, adv, add(base, size)?]
    };
    let [a, b, c, d, _, _] = ev.matrix;
    let upright = (a * d * ev.scaling).v > 0.0 && (b * c).v <= 0.0;
    // The original's x1 < x0 swap is dead: min and max start from the same corner, NaN included.
    let [x0, y0, x1, y1] = matrix_rect(&ev.matrix, &local)?;
    Ok(CharBox {
        bbox: [x0, y0, x1, y1],
        width: sub(x1, x0)?,
        height: sub(y1, y0)?,
        adv,
        upright,
    })
}

/// `font.char_disp` always returns a tuple for vertical fonts.
pub fn vertical_disp(disp: Option<(Option<Num>, Num)>) -> Result<Option<(Option<Num>, Num)>> {
    disp.map(Some).ok_or(PdfError::Raises("AssertionError"))
}
