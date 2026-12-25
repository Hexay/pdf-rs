//! PDF objects as pdfminer sees them. Cloning is cheap: containers are reference counted.
use crate::error::Result;
use crate::num::Num;
use std::sync::{Arc, OnceLock};

/// Name of a PSLiteral: `str` when the bytes are valid UTF-8, otherwise raw `bytes`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Name {
    Str(Arc<str>),
    Bytes(Arc<[u8]>),
}

#[derive(Debug, Clone)]
pub enum Obj {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Str(Arc<[u8]>),
    Name(Name),
    /// PSKeyword left on a stack.
    Keyword(Arc<[u8]>),
    Array(Arc<Vec<Obj>>),
    Dict(Arc<Dict>),
    Stream(Arc<Stream>),
    /// PDFObjRef
    Ref(i64),
}

/// Insertion-ordered dict keyed by `literal_name(key)`; a repeated key keeps its first position
/// and takes the last value, like a Python dict.
#[derive(Debug, Clone, Default)]
pub struct Dict {
    pub entries: Vec<(Arc<str>, Obj)>,
}

impl Dict {
    pub fn get(&self, key: &str) -> Option<&Obj> {
        self.entries.iter().find(|(k, _)| &**k == key).map(|(_, v)| v)
    }

    pub fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    pub fn insert(&mut self, key: Arc<str>, value: Obj) {
        match self.entries.iter_mut().find(|(k, _)| *k == key) {
            Some(entry) => entry.1 = value,
            None => self.entries.push((key, value)),
        }
    }

    /// First present key, as in `PDFStream.get_any`.
    pub fn get_any(&self, keys: &[&str]) -> Option<&Obj> {
        keys.iter().find_map(|k| self.get(k))
    }
}

#[derive(Debug)]
pub struct Stream {
    pub attrs: Dict,
    pub raw: Arc<[u8]>,
    pub objid: Option<i64>,
    pub genno: i64,
    /// Raw data must go through the document's security handler first.
    pub encrypted: bool,
    /// Filled by `Document::stream_data`.
    pub decoded: OnceLock<Result<Arc<[u8]>>>,
}

impl Obj {
    pub fn is_name(&self, name: &str) -> bool {
        matches!(self, Obj::Name(Name::Str(s)) if &**s == name)
    }

    pub fn as_dict(&self) -> Option<&Arc<Dict>> {
        match self {
            Obj::Dict(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&Arc<Vec<Obj>>> {
        match self {
            Obj::Array(a) => Some(a),
            _ => None,
        }
    }

    /// Python `isinstance(x, (int, float))`; bool counts as int.
    pub fn as_num(&self) -> Result<Option<Num>> {
        Ok(match self {
            Obj::Bool(b) => Some(Num::int(*b as i32)),
            Obj::Int(i) => Some(Num::from_i64(*i)?),
            Obj::Real(r) => Some(Num::float(*r)),
            _ => None,
        })
    }
}
