//! casting.py, `literal_name` and truthiness for objects on the argument stack.
use super::Color;
use crate::error::{PdfError, Result};
use crate::num::{Matrix, Num};
use crate::object::{Name, Obj};
use crate::pycompat;
use std::borrow::Cow;
use std::sync::Arc;

/// `safe_float`: numeric byte strings count, names do not.
#[inline]
pub(super) fn safe_float(o: &Obj) -> Option<f64> {
    match o {
        Obj::Real(r) => Some(*r),
        Obj::Int(i) => Some(*i as f64),
        Obj::Bool(b) => Some(*b as u8 as f64),
        Obj::Str(s) => pycompat::parse_float(s),
        _ => None,
    }
}

#[inline]
pub(super) fn safe_floats<const N: usize>(objs: &[Obj]) -> Option<[Num; N]> {
    let mut out = [Num::ZERO; N];
    if objs.len() != N {
        return None;
    }
    for (slot, o) in out.iter_mut().zip(objs) {
        *slot = Num::float(safe_float(o)?);
    }
    Some(out)
}

pub(super) fn name_text(name: &Name) -> Arc<str> {
    match name {
        Name::Str(s) => s.clone(),
        Name::Bytes(b) => pycompat::repr_bytes(b).into(),
    }
}

/// `literal_name`; None for containers, whose `str()` is not reproduced.
fn literal_name(o: &Obj) -> Option<Cow<'_, str>> {
    Some(match o {
        Obj::Name(Name::Str(s)) => Cow::Borrowed(&**s),
        Obj::Name(Name::Bytes(b)) | Obj::Str(b) => pycompat::repr_bytes(b).into(),
        Obj::Null => "None".into(),
        Obj::Bool(true) => "True".into(),
        Obj::Bool(false) => "False".into(),
        Obj::Int(i) => i.to_string().into(),
        Obj::Real(r) => pycompat::repr_num(Num::float(*r)).into(),
        _ => return None,
    })
}

/// Index of `literal_name(o)` among the keys of a resource map; None is KeyError.
#[inline]
pub(super) fn find_key<'a>(o: &Obj, mut keys: impl Iterator<Item = &'a str>) -> Result<Option<usize>> {
    match literal_name(o) {
        Some(name) => Ok(keys.position(|k| k == name)),
        // str() of a list, dict, stream or keyword starts with one of these.
        None if keys.any(|k| k.starts_with(['[', '{', '<', '/'])) => {
            Err(PdfError::Unsupported("container used as a resource name"))
        }
        None => Ok(None),
    }
}

/// `bool(x)`
pub(super) fn truthy(o: &Obj) -> bool {
    match o {
        Obj::Null => false,
        Obj::Bool(b) => *b,
        Obj::Int(i) => *i != 0,
        Obj::Real(r) => *r != 0.0,
        Obj::Str(s) => !s.is_empty(),
        Obj::Array(a) => !a.is_empty(),
        Obj::Dict(d) => !d.entries.is_empty(),
        Obj::Name(_) | Obj::Keyword(_) | Obj::Stream(_) | Obj::Ref(_) => true,
    }
}

/// The numbers of a form's BBox or Matrix. The original passes any list on, and unpacking or
/// multiplying it in `begin_figure` raises.
pub(super) fn exact_nums<const N: usize>(objs: &[Obj]) -> Result<[Num; N]> {
    if objs.len() != N {
        return Err(PdfError::Raises("ValueError"));
    }
    let mut out = [Num::ZERO; N];
    for (slot, o) in out.iter_mut().zip(objs) {
        *slot = o.as_num()?.ok_or(PdfError::Raises("TypeError"))?;
    }
    Ok(out)
}

/// Keeps int products and squares of matrix elements far below 2^53.
pub(super) fn check_matrix_ints(m: &Matrix) -> Result<()> {
    if m.iter().any(|n| n.int && n.v.abs() >= (1u32 << 25) as f64) {
        return Err(PdfError::Unsupported("large int in a matrix"));
    }
    Ok(())
}

#[inline]
pub(super) fn same_num(a: Num, b: Num) -> bool {
    a.int == b.int && a.v.to_bits() == b.v.to_bits()
}

pub(super) fn same_color(a: &Color, b: &Color) -> bool {
    let all = |x: &[Num], y: &[Num]| x.iter().zip(y).all(|(p, q)| same_num(*p, *q));
    match (a, b) {
        (Color::Gray(x), Color::Gray(y)) => same_num(*x, *y),
        (Color::Rgb(x), Color::Rgb(y)) => all(x, y),
        (Color::Cmyk(x), Color::Cmyk(y)) => all(x, y),
        (Color::Pattern(x), Color::Pattern(y)) => x == y,
        _ => false,
    }
}

/// Indistinguishable values; may answer false for equal containers.
pub(super) fn same_obj(a: &Obj, b: &Obj) -> bool {
    match (a, b) {
        (Obj::Int(x), Obj::Int(y)) => x == y,
        (Obj::Real(x), Obj::Real(y)) => x.to_bits() == y.to_bits(),
        (Obj::Bool(x), Obj::Bool(y)) => x == y,
        (Obj::Name(x), Obj::Name(y)) => x == y,
        (Obj::Array(x), Obj::Array(y)) => {
            x.len() == y.len()
                && x.iter().zip(y.iter()).all(|(p, q)| !matches!(p, Obj::Array(_)) && same_obj(p, q))
        }
        _ => false,
    }
}
