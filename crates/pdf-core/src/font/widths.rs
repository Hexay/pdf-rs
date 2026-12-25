//! `get_widths`, `get_widths2` and the lookups behind `char_width` and `char_disp`.
//!
//! Tables only hold cids a font can decode to. Python keeps the unreachable keys as well, but
//! nothing ever looks them up.
use super::data::FontMetrics;
use super::values::{as_int, resolved, resolved_float};
use super::{MAX_CID, MAX_SIMPLE_CID};
use crate::document::Document;
use crate::error::{PdfError, Result};
use crate::num::Num;
use crate::object::Obj;
use rustc_hash::FxHashMap;
use smallvec::SmallVec;

/// Cids in one range after which the original runs out of memory rather than finishing.
const MAX_RANGE: i64 = 1 << 24;

pub enum Widths {
    ByCid(WidthTable),
    /// The standard 14 fonts are keyed by unicode text instead of cid.
    ByText(&'static FontMetrics),
}

impl std::fmt::Debug for Widths {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Widths::ByCid(table) => write!(f, "ByCid({} cids)", table.0.len()),
            Widths::ByText(metrics) => write!(f, "ByText({})", metrics.font_name),
        }
    }
}

impl Default for Widths {
    fn default() -> Self {
        Widths::ByCid(WidthTable::default())
    }
}

impl Widths {
    /// None falls back to the default width: absent, or rejected by `safe_float`.
    pub fn get(&self, cid: i64, text: Option<&str>) -> Option<f64> {
        match self {
            Widths::ByCid(table) => table.get(cid),
            Widths::ByText(metrics) => {
                let mut chars = text?.chars();
                let (c, None) = (chars.next()?, chars.next()) else { return None };
                metrics.widths.iter().find(|(k, _)| *k == c).map(|(_, w)| w.v)
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct WidthTable(Vec<Option<f64>>);

impl WidthTable {
    fn get(&self, cid: i64) -> Option<f64> {
        *self.0.get(usize::try_from(cid).ok()?)?
    }

    fn set(&mut self, cid: i64, width: Option<f64>) {
        self.fill(cid, cid, width);
    }

    fn fill(&mut self, first: i64, last: i64, width: Option<f64>) {
        let Some((first, last)) = clamp_range(first, last) else { return };
        if self.0.len() <= last {
            self.0.resize(last + 1, None);
        }
        self.0[first..=last].fill(width);
    }

    /// `{i + firstchar: w for (i, w) in enumerate(width_list)}`
    pub fn simple(doc: &Document, firstchar: i64, list: &[Obj]) -> Result<WidthTable> {
        let mut table = WidthTable::default();
        for (i, w) in list.iter().enumerate() {
            let w = resolved_float(doc, w)?;
            let cid = firstchar.saturating_add(i as i64);
            if cid <= MAX_SIMPLE_CID {
                table.set(cid, w);
            }
        }
        Ok(table)
    }

    /// The `[0] * 256` default of /Widths.
    pub fn zeros(firstchar: i64) -> WidthTable {
        let mut table = WidthTable::default();
        table.fill(firstchar, firstchar.saturating_add(255).min(MAX_SIMPLE_CID), Some(0.0));
        table
    }
}

fn clamp_range(first: i64, last: i64) -> Option<(usize, usize)> {
    let (first, last) = (first.max(0), last.min(MAX_CID));
    (first <= last).then_some((first as usize, last as usize))
}

fn check_range(first: i64, last: i64) -> Result<()> {
    if last.saturating_sub(first) > MAX_RANGE {
        return Err(PdfError::Unsupported("oversized width range"));
    }
    Ok(())
}

/// The dict key a number is equal to when looked up by an int; floats such as 3.0 match 3.
fn key(o: &Obj) -> Option<i64> {
    match o {
        Obj::Real(r) if r.fract() == 0.0 && r.abs() <= MAX_CID as f64 => Some(*r as i64),
        other => as_int(other),
    }
}

fn is_number(o: &Obj) -> bool {
    matches!(o, Obj::Bool(_) | Obj::Int(_) | Obj::Real(_))
}

pub fn get_widths(doc: &Document, seq: &[Obj]) -> Result<WidthTable> {
    let mut widths = WidthTable::default();
    let mut r: SmallVec<[Obj; 3]> = SmallVec::new();
    for v in seq {
        let Some(v) = resolved(doc, Some(v))? else { continue };
        if let Obj::Array(list) = &v {
            let Some(char1) = r.last() else { continue };
            let char1 = key(char1);
            for (i, w) in list.iter().enumerate() {
                let w = resolved_float(doc, w)?;
                if let Some(char1) = char1 {
                    widths.set(char1.saturating_add(i as i64), w);
                }
            }
            r.clear();
        } else if is_number(&v) {
            r.push(v);
            if r.len() == 3 {
                if let (Some(char1), Some(char2)) = (as_int(&r[0]), as_int(&r[1])) {
                    check_range(char1, char2)?;
                    widths.fill(char1, char2, resolved_float(doc, &r[2])?);
                }
                r.clear();
            }
        }
    }
    Ok(widths)
}

/// (vx or None, vy); None raises TypeError when LTChar computes with it.
type Disp = Option<(Option<Num>, Num)>;

#[derive(Debug)]
pub struct Disps {
    by_cid: FxHashMap<i64, Disp>,
    default: Disp,
}

impl Disps {
    pub fn get(&self, cid: i64) -> Result<(Option<Num>, Num)> {
        self.by_cid.get(&cid).unwrap_or(&self.default).ok_or(PdfError::Raises("TypeError"))
    }

    /// `default_disp = (None, vy)`
    pub fn set_default(&mut self, vy: &Obj) -> Result<()> {
        self.default = disp(&Obj::Null, vy)?;
        Ok(())
    }
}

fn disp(vx: &Obj, vy: &Obj) -> Result<Disp> {
    let vx = match vx {
        Obj::Null => None,
        other => match other.as_num()? {
            Some(n) => Some(n),
            None => return Ok(None),
        },
    };
    Ok(vy.as_num()?.map(|vy| (vx, vy)))
}

/// `get_widths2` split into its widths and displacements. References are not resolved here, as in
/// the original.
pub fn get_widths2(doc: &Document, seq: &[Obj]) -> Result<(WidthTable, Disps)> {
    let mut widths = WidthTable::default();
    let mut by_cid = FxHashMap::default();
    let mut r: SmallVec<[&Obj; 5]> = SmallVec::new();
    for v in seq {
        if let Obj::Array(list) = v {
            let Some(char1) = r.last() else { continue };
            let char1 = key(char1);
            for (i, entry) in list.chunks_exact(3).enumerate() {
                let w = resolved_float(doc, &entry[0])?;
                if let Some(char1) = char1 {
                    let cid = char1.saturating_add(i as i64);
                    widths.set(cid, w);
                    by_cid.insert(cid, disp(&entry[1], &entry[2])?);
                }
            }
            r.clear();
        } else if is_number(v) {
            r.push(v);
            if r.len() == 5 {
                let (Some(char1), Some(char2)) = (as_int(r[0]), as_int(r[1])) else {
                    return Err(PdfError::Raises("TypeError"));
                };
                check_range(char1, char2)?;
                if let Some((first, last)) = clamp_range(char1, char2) {
                    widths.fill(char1, char2, resolved_float(doc, r[2])?);
                    let d = disp(r[3], r[4])?;
                    by_cid.extend((first..=last).map(|cid| (cid as i64, d)));
                }
                r.clear();
            }
        }
    }
    Ok((widths, Disps { by_cid, default: None }))
}
