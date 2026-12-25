//! `literal_name` and the `repr` it falls back to when a dict key is not a name.
use crate::error::{PdfError, Result};
use crate::num::Num;
use crate::object::{Name, Obj};
use crate::pycompat::{repr_bytes, repr_num, try_repr_str};
use std::sync::Arc;

/// Each nesting level can double the backslashes of a dict used as a key.
const MAX_REPR: usize = 1 << 20;

/// `psparser.literal_name`: the dict key made from `obj`.
#[inline]
pub fn literal_name(obj: &Obj) -> Result<Arc<str>> {
    match obj {
        Obj::Name(Name::Str(s)) => Ok(s.clone()),
        Obj::Name(Name::Bytes(b)) => Ok(repr_bytes(b).into()),
        _ => py_repr(obj).map(Into::into),
    }
}

/// `repr(obj)`, which equals `str(obj)` for everything a parser stack can hold.
pub fn py_repr(obj: &Obj) -> Result<String> {
    let mut out = String::new();
    write(obj, &mut out)?;
    Ok(out)
}

fn write(obj: &Obj, out: &mut String) -> Result<()> {
    match obj {
        Obj::Null => out.push_str("None"),
        Obj::Bool(true) => out.push_str("True"),
        Obj::Bool(false) => out.push_str("False"),
        Obj::Int(i) => out.push_str(&i.to_string()),
        Obj::Real(r) => out.push_str(&repr_num(Num::float(*r))),
        Obj::Str(s) => out.push_str(&repr_bytes(s)),
        Obj::Name(Name::Str(s)) => {
            out.push('/');
            out.push_str(&try_repr_str(s)?);
        }
        Obj::Name(Name::Bytes(b)) | Obj::Keyword(b) => {
            out.push('/');
            out.push_str(&repr_bytes(b));
        }
        Obj::Ref(id) => {
            out.push_str("<PDFObjRef:");
            out.push_str(&id.to_string());
            out.push('>');
        }
        Obj::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write(item, out)?;
            }
            out.push(']');
        }
        Obj::Dict(dict) => {
            out.push('{');
            for (i, (key, value)) in dict.entries.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&try_repr_str(key)?);
                out.push_str(": ");
                write(value, out)?;
            }
            out.push('}');
        }
        // Its repr changes once the stream has been decoded.
        Obj::Stream(_) => return Err(PdfError::Unsupported("repr of a stream")),
    }
    if out.len() > MAX_REPR {
        return Err(PdfError::Unsupported("huge non-name dict key"));
    }
    Ok(())
}
