//! pdftypes/casting/psparser helpers on font dictionaries (settings.STRICT == False).
use crate::document::Document;
use crate::error::{PdfError, Result};
use crate::num::Num;
use crate::object::{Dict, Name, Obj, Stream};
use crate::pycompat;

const MAX_REPR_DEPTH: usize = 200;

/// `resolve1(x)`; an absent key gives None.
pub fn resolved(doc: &Document, o: Option<&Obj>) -> Result<Option<Obj>> {
    match o {
        Some(r @ Obj::Ref(_)) => doc.resolve1(r).map(Some),
        other => Ok(other.cloned()),
    }
}

/// `num_value(x)` with a default of 0 for an absent key.
pub fn num_value(doc: &Document, o: Option<&Obj>) -> Result<Num> {
    let Some(o) = o else { return Ok(Num::ZERO) };
    let n = match o {
        Obj::Ref(_) => doc.resolve1(o)?.as_num()?,
        _ => o.as_num()?,
    };
    Ok(n.unwrap_or(Num::ZERO))
}

/// `int_value(x)` with a default of 0 for an absent key.
pub fn int_value(doc: &Document, o: Option<&Obj>) -> Result<i64> {
    match o {
        Some(o) => doc.int_value(o),
        None => Ok(0),
    }
}

/// `isinstance(x, int)`
pub fn as_int(o: &Obj) -> Option<i64> {
    match o {
        Obj::Int(i) => Some(*i),
        Obj::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

/// `safe_float(x)`: strings go through `float(bytes)`.
pub fn safe_float(o: &Obj) -> Option<f64> {
    match o {
        Obj::Bool(b) => Some(f64::from(u8::from(*b))),
        Obj::Int(i) => Some(*i as f64),
        Obj::Real(r) => Some(*r),
        Obj::Str(s) => pycompat::parse_float(s),
        _ => None,
    }
}

/// `safe_float(resolve_all(x))`; containers are still walked because resolving them can raise.
pub fn resolved_float(doc: &Document, o: &Obj) -> Result<Option<f64>> {
    match o {
        Obj::Ref(_) | Obj::Array(_) | Obj::Dict(_) => Ok(safe_float(&doc.resolve_all(o)?)),
        _ => Ok(safe_float(o)),
    }
}

/// `literal_name(x)` when x is a UTF-8 name. Everything else becomes a `str(...)` that no table
/// or CMap file is named after.
pub fn utf8_name(o: &Obj) -> Option<&str> {
    match o {
        Obj::Name(Name::Str(s)) => Some(s),
        _ => None,
    }
}

/// `"Identity" in literal_name(x)`; for non-names that searches `str(x)`.
pub fn mentions_identity(o: &Obj) -> Result<bool> {
    repr_mentions_identity(o, 0)
}

fn repr_mentions_identity(o: &Obj, depth: usize) -> Result<bool> {
    if depth > MAX_REPR_DEPTH {
        return Err(PdfError::Unsupported("deeply nested font value"));
    }
    let dict = |d: &Dict| -> Result<bool> {
        for (k, v) in &d.entries {
            if k.contains("Identity") || repr_mentions_identity(v, depth + 1)? {
                return Ok(true);
            }
        }
        Ok(false)
    };
    let bytes = |b: &[u8]| memchr::memmem::find(b, b"Identity").is_some();
    Ok(match o {
        Obj::Name(Name::Str(s)) => s.contains("Identity"),
        Obj::Name(Name::Bytes(b)) => bytes(b),
        Obj::Str(b) | Obj::Keyword(b) => bytes(b),
        Obj::Array(items) => {
            for item in items.iter() {
                if repr_mentions_identity(item, depth + 1)? {
                    return Ok(true);
                }
            }
            false
        }
        Obj::Dict(d) => dict(d)?,
        Obj::Stream(s) => dict(&s.attrs)?,
        Obj::Null | Obj::Bool(_) | Obj::Int(_) | Obj::Real(_) | Obj::Ref(_) => false,
    })
}

/// True when `get_data()` cannot raise (plain or flate data without predictors or encryption), so
/// a font file nobody reads need not be decoded.
pub fn decode_is_infallible(doc: &Document, s: &Stream) -> Result<bool> {
    if s.encrypted {
        return Ok(false);
    }
    if s.attrs.get_any(&["DP", "DecodeParms", "FDecodeParms"]).is_some() {
        return Ok(false);
    }
    let Some(filter) = resolved(doc, s.attrs.get_any(&["F", "Filter"]))? else {
        return Ok(true);
    };
    let is_flate = |o: &Obj| o.is_name("FlateDecode") || o.is_name("Fl");
    match &filter {
        Obj::Array(items) => {
            for item in items.iter() {
                if !resolved(doc, Some(item))?.is_some_and(|f| is_flate(&f)) {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        single => Ok(is_flate(single)),
    }
}
