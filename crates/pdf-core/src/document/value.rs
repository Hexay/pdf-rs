//! `resolve1`, `resolve_all` and the `*_value` helpers of pdftypes.py with STRICT == False.
use super::store::{Ctx, MAX_NESTING, NOT_FOUND};
use crate::error::{PdfError, Result};
use crate::num::Num;
use crate::object::{Dict, Obj, Stream};
use std::sync::Arc;

/// References to references followed before assuming the loop the original never leaves.
const MAX_HOPS: u32 = 1000;

impl Ctx<'_> {
    /// `PDFObjRef.resolve`
    pub fn resolve(&self, objid: i64) -> Result<Obj> {
        match self.getobj(objid) {
            Err(e) if e == NOT_FOUND => Ok(Obj::Null),
            other => other,
        }
    }

    pub fn resolve1(&self, o: &Obj) -> Result<Obj> {
        let Obj::Ref(objid) = o else { return Ok(o.clone()) };
        let mut objid = *objid;
        for _ in 0..MAX_HOPS {
            match self.resolve(objid)? {
                Obj::Ref(next) => objid = next,
                obj => return Ok(obj),
            }
        }
        Err(PdfError::Unsupported("reference cycle"))
    }

    pub fn resolve_all(&self, o: &Obj) -> Result<Obj> {
        self.resolve_nested(o, 0)
    }

    fn resolve_nested(&self, o: &Obj, depth: u32) -> Result<Obj> {
        if depth > MAX_NESTING {
            return Err(PdfError::Unsupported("deeply nested or cyclic object"));
        }
        Ok(match self.resolve1(o)? {
            Obj::Array(items) => {
                let items: Result<Vec<Obj>> =
                    items.iter().map(|v| self.resolve_nested(v, depth + 1)).collect();
                Obj::Array(Arc::new(items?))
            }
            Obj::Dict(dict) => {
                let entries: Result<Vec<_>> = dict
                    .entries
                    .iter()
                    .map(|(k, v)| Ok((k.clone(), self.resolve_nested(v, depth + 1)?)))
                    .collect();
                Obj::Dict(Arc::new(Dict { entries: entries? }))
            }
            other => other,
        })
    }

    pub fn int_value(&self, o: &Obj) -> Result<i64> {
        Ok(match self.resolve1(o)? {
            Obj::Int(i) => i,
            Obj::Bool(b) => b as i64,
            _ => 0,
        })
    }

    /// `int_value(dict.get(key, default))`
    pub fn int_or(&self, dict: &Dict, key: &str, default: i64) -> Result<i64> {
        dict.get(key).map_or(Ok(default), |v| self.int_value(v))
    }

    pub fn float_value(&self, o: &Obj) -> Result<f64> {
        Ok(match self.resolve1(o)? {
            Obj::Real(r) => r,
            _ => 0.0,
        })
    }

    pub fn num_value(&self, o: &Obj) -> Result<Num> {
        Ok(self.resolve1(o)?.as_num()?.unwrap_or(Num::ZERO))
    }

    pub fn str_value(&self, o: &Obj) -> Result<Arc<[u8]>> {
        Ok(match self.resolve1(o)? {
            Obj::Str(s) => s,
            _ => Arc::default(),
        })
    }

    pub fn list_value(&self, o: &Obj) -> Result<Arc<Vec<Obj>>> {
        Ok(match self.resolve1(o)? {
            Obj::Array(a) => a,
            _ => Arc::default(),
        })
    }

    pub fn dict_value(&self, o: &Obj) -> Result<Arc<Dict>> {
        Ok(match self.resolve1(o)? {
            Obj::Dict(d) => d,
            _ => Arc::default(),
        })
    }

    pub fn stream_value(&self, o: &Obj) -> Result<Arc<Stream>> {
        Ok(match self.resolve1(o)? {
            Obj::Stream(s) => s,
            _ => Arc::new(Stream {
                attrs: Dict::default(),
                raw: Arc::default(),
                objid: None,
                genno: 0,
                encrypted: false,
                decoded: Default::default(),
            }),
        })
    }
}

/// Python `bool(x)`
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
