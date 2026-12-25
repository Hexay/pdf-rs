//! PDFXRef / PDFXRefFallback (`TableXRef`) and PDFXRefStream (`StreamXRef`) lookups.
use crate::error::{PdfError, Result};
use crate::object::{Dict, Stream};
use rustc_hash::FxHashMap;
use std::sync::Arc;

/// `get_pos` result. Without `stream`, `index` is a file offset.
#[derive(Debug, Clone, Copy)]
pub(super) struct Location {
    pub stream: Option<i64>,
    pub index: i64,
    pub genno: i64,
}

pub(super) enum XRef {
    Table(TableXRef),
    Stream(StreamXRef),
}

impl XRef {
    pub fn trailer(&self) -> &Dict {
        match self {
            XRef::Table(t) => &t.trailer,
            XRef::Stream(s) => &s.stream.attrs,
        }
    }

    /// None where the original raises KeyError.
    pub fn get_pos(&self, objid: i64) -> Result<Option<Location>> {
        match self {
            XRef::Table(t) => Ok(t.get(objid)),
            XRef::Stream(s) => s.get_pos(objid),
        }
    }

    pub fn objids(&self) -> Result<Vec<i64>> {
        match self {
            XRef::Table(t) if t.odd_keys => {
                Err(PdfError::Unsupported("non-integer object id in object stream"))
            }
            XRef::Table(t) => Ok(t.entries.iter().map(|(id, _)| *id).collect()),
            XRef::Stream(s) => s.objids(),
        }
    }
}

/// The `offsets` dict, in insertion order.
#[derive(Default)]
pub(super) struct TableXRef {
    entries: Vec<(i64, Location)>,
    /// Built once the ids stop ascending; until then lookups are binary searches.
    index: Option<FxHashMap<i64, usize>>,
    pub trailer: Dict,
    /// Some keys were not ints. No lookup finds them, but `get_objids` would yield them.
    pub odd_keys: bool,
}

impl TableXRef {
    pub fn set(&mut self, objid: i64, loc: Location) {
        if self.index.is_none() && self.entries.last().is_some_and(|(last, _)| *last >= objid) {
            self.index = Some(self.entries.iter().enumerate().map(|(i, e)| (e.0, i)).collect());
        }
        if let Some(index) = &mut self.index {
            if let Some(&i) = index.get(&objid) {
                self.entries[i].1 = loc;
                return;
            }
            index.insert(objid, self.entries.len());
        }
        self.entries.push((objid, loc));
    }

    fn get(&self, objid: i64) -> Option<Location> {
        let i = match &self.index {
            Some(index) => *index.get(&objid)?,
            // The usual table is dense, so try the direct slot first.
            None => {
                let slot = objid.checked_sub(self.entries.first()?.0)?;
                match self.entries.get(usize::try_from(slot).ok()?) {
                    Some((id, loc)) if *id == objid => return Some(*loc),
                    _ => self.entries.binary_search_by_key(&objid, |e| e.0).ok()?,
                }
            }
        };
        Some(self.entries[i].1)
    }
}

pub(super) struct StreamXRef {
    pub stream: Arc<Stream>,
    pub data: Arc<[u8]>,
    pub ranges: Vec<(i64, i64)>,
    /// `fl1`, `fl2`, `fl3`
    pub widths: [i64; 3],
}

const OVERFLOW: PdfError = PdfError::Unsupported("xref stream value beyond i64");
const MAX_OBJIDS: i64 = 10_000_000;

impl StreamXRef {
    fn entry(&self, index: i64) -> Result<&[u8]> {
        let [w1, w2, w3] = self.widths;
        let len = w1.checked_add(w2).and_then(|w| w.checked_add(w3)).ok_or(OVERFLOW)?;
        let start = len.checked_mul(index).ok_or(OVERFLOW)?;
        Ok(py_slice(&self.data, start, start.checked_add(len).ok_or(OVERFLOW)?))
    }

    /// Entry type; None is a type too big to be 1 or 2.
    fn kind(&self, entry: &[u8]) -> Option<i64> {
        nunpack(py_slice(entry, 0, self.widths[0]), 1)
    }

    fn get_pos(&self, objid: i64) -> Result<Option<Location>> {
        let mut index = 0i64;
        let mut found = false;
        for &(start, nobjs) in &self.ranges {
            if start <= objid && objid < start.checked_add(nobjs).ok_or(OVERFLOW)? {
                index = index.checked_add(objid - start).ok_or(OVERFLOW)?;
                found = true;
                break;
            }
            index = index.checked_add(nobjs).ok_or(OVERFLOW)?;
        }
        if !found {
            return Ok(None);
        }
        let entry = self.entry(index)?;
        let kind = self.kind(entry);
        if !matches!(kind, Some(1 | 2)) {
            return Ok(None);
        }
        let [w1, w2, _] = self.widths;
        let f2 = nunpack(py_slice(entry, w1, w1 + w2), 0).ok_or(OVERFLOW)?;
        let f3 = nunpack(py_slice(entry, w1 + w2, i64::MAX), 0).ok_or(OVERFLOW)?;
        Ok(Some(match kind {
            Some(1) => Location { stream: None, index: f2, genno: f3 },
            _ => Location { stream: Some(f2), index: f3, genno: 0 },
        }))
    }

    fn objids(&self) -> Result<Vec<i64>> {
        let mut out = Vec::new();
        for &(start, nobjs) in &self.ranges {
            if nobjs > MAX_OBJIDS {
                return Err(PdfError::Unsupported("oversized xref stream range"));
            }
            for i in 0..nobjs {
                // Every range starts again at entry 0, as in the original.
                if matches!(self.kind(self.entry(i)?), Some(1 | 2)) {
                    out.push(start.checked_add(i).ok_or(OVERFLOW)?);
                }
            }
        }
        Ok(out)
    }
}

/// `utils.nunpack`; None beyond i64.
fn nunpack(s: &[u8], default: i64) -> Option<i64> {
    if s.is_empty() {
        return Some(default);
    }
    s.iter().try_fold(0i64, |n, &b| n.checked_mul(256)?.checked_add(b as i64))
}

/// Python `s[start:stop]`
pub(super) fn py_slice(s: &[u8], start: i64, stop: i64) -> &[u8] {
    let len = s.len() as i64;
    let clamp = |i: i64| if i < 0 { i.saturating_add(len).max(0) } else { i.min(len) } as usize;
    s.get(clamp(start)..clamp(stop)).unwrap_or(&[])
}
