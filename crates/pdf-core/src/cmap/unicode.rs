//! FileUnicodeMap and IdentityUnicodeMap.
use super::UnicodeMap;
use super::parser::CMapSink;
use crate::error::{PdfError, Result};
use crate::object::{Name, Obj};
use rustc_hash::FxHashMap;
use std::sync::Arc;

pub(super) fn char_text(c: char) -> Arc<str> {
    Arc::from(&*c.encode_utf8(&mut [0; 4]))
}

/// `chr(code)`
fn py_chr(code: i64) -> Result<char> {
    match u32::try_from(code) {
        Ok(0xD800..=0xDFFF) => Err(PdfError::Unsupported("lone surrogate from chr()")),
        Ok(v @ ..=0x7FFF_FFFF) => char::from_u32(v).ok_or(PdfError::Raises("ValueError")),
        Err(_) if i32::try_from(code).is_ok() => Err(PdfError::Raises("ValueError")),
        _ => Err(PdfError::Raises("OverflowError")),
    }
}

const DENSE_LIMIT: usize = 0x1_0000;
/// Slot values: a char, POOLED + index into `pool`, or NONE.
const NONE: u32 = u32::MAX;
const POOLED: u32 = 0x8000_0000;
/// Stand-in for cids beyond i64, which no lookup can reach; never stored.
pub(super) const UNREACHABLE_CID: i64 = i64::MAX;

pub type NameLookup = fn(&str) -> Option<String>;

/// cid -> text. Most values are one char, so they are stored inline.
#[derive(Debug, Clone)]
pub struct FileUnicodeMap {
    dense: Vec<u32>,
    sparse: FxHashMap<i64, u32>,
    pool: Vec<Arc<str>>,
    name2unicode: NameLookup,
}

impl Default for FileUnicodeMap {
    fn default() -> Self {
        Self::with_names(crate::font::data::name2unicode)
    }
}

impl FileUnicodeMap {
    pub fn with_names(name2unicode: NameLookup) -> Self {
        FileUnicodeMap {
            dense: Vec::new(),
            sparse: FxHashMap::default(),
            pool: Vec::new(),
            name2unicode,
        }
    }

    #[inline]
    fn slot(&self, cid: i64) -> u32 {
        if (0..DENSE_LIMIT as i64).contains(&cid) {
            self.dense.get(cid as usize).copied().unwrap_or(NONE)
        } else if self.sparse.is_empty() {
            NONE
        } else {
            self.sparse.get(&cid).copied().unwrap_or(NONE)
        }
    }

    #[inline]
    fn set_slot(&mut self, cid: i64, value: u32) {
        if (0..DENSE_LIMIT as i64).contains(&cid) {
            let i = cid as usize;
            if i >= self.dense.len() {
                self.dense.resize(i + 1, NONE);
            }
            self.dense[i] = value;
        } else if cid != UNREACHABLE_CID {
            self.sparse.insert(cid, value);
        }
    }

    #[inline]
    fn set_char(&mut self, cid: i64, c: char) {
        if c == '\u{a0}' && self.slot(cid) == ' ' as u32 {
            return;
        }
        self.set_slot(cid, c as u32);
    }

    fn set_text(&mut self, cid: i64, text: &str) {
        let mut chars = text.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            return self.set_char(cid, c);
        }
        let value = POOLED + self.pool.len() as u32;
        self.pool.push(Arc::from(text));
        self.set_slot(cid, value);
    }

    /// `add_cid2unichr(cid, code)` for an int `code`.
    pub fn add_char(&mut self, cid: i64, code: i64) -> Result<()> {
        self.set_char(cid, py_chr(code)?);
        Ok(())
    }

    fn text(&self, slot: u32) -> Option<Arc<str>> {
        match slot {
            NONE => None,
            POOLED.. => self.pool.get((slot - POOLED) as usize).cloned(),
            _ => char::from_u32(slot).map(char_text),
        }
    }

    /// Every (cid, text) pair, in no particular order.
    pub fn entries(&self) -> impl Iterator<Item = (i64, Arc<str>)> + '_ {
        let dense = (0i64..).zip(self.dense.iter().copied());
        let sparse = self.sparse.iter().map(|(&cid, &slot)| (cid, slot));
        dense.chain(sparse).filter_map(|(cid, slot)| Some((cid, self.text(slot)?)))
    }
}

impl CMapSink for FileUnicodeMap {
    fn add_bytes(&mut self, cid: i64, code: &[u8]) {
        if let [hi, lo] = *code
            && let Some(c) = char::from_u32(u16::from_be_bytes([hi, lo]) as u32)
        {
            return self.set_char(cid, c);
        }
        let units = code.chunks_exact(2).map(|p| u16::from_be_bytes([p[0], p[1]]));
        let text: String = char::decode_utf16(units).filter_map(|c| c.ok()).collect();
        self.set_text(cid, &text);
    }

    fn add_object(&mut self, cid: i64, code: &Obj) -> Result<()> {
        match code {
            Obj::Str(bytes) => self.add_bytes(cid, bytes),
            Obj::Name(Name::Str(name)) => {
                let text = (self.name2unicode)(name).ok_or(PdfError::Raises("PDFKeyError"))?;
                self.set_text(cid, &text);
            }
            Obj::Name(Name::Bytes(_)) => return Err(PdfError::Raises("AssertionError")),
            Obj::Int(code) => self.add_char(cid, *code)?,
            Obj::Bool(code) => self.add_char(cid, *code as i64)?,
            _ => return Err(PdfError::Raises("PDFTypeError")),
        }
        Ok(())
    }
}

impl UnicodeMap for FileUnicodeMap {
    fn get(&self, cid: i64) -> Option<Arc<str>> {
        self.text(self.slot(cid))
    }
}

#[derive(Debug)]
pub struct IdentityUnicodeMap;

impl UnicodeMap for IdentityUnicodeMap {
    fn get(&self, cid: i64) -> Option<Arc<str>> {
        py_chr(cid).ok().map(char_text)
    }

    fn try_get(&self, cid: i64) -> Result<Option<Arc<str>>> {
        py_chr(cid).map(|c| Some(char_text(c)))
    }
}
