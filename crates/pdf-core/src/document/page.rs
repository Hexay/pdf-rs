//! `PDFPage.create_pages` and `PDFPage.__init__`.
use super::Page;
use super::labels::Labels;
use super::store::{Ctx, MAX_NESTING, NOT_FOUND, TYPE_ERROR};
use crate::error::{PdfError, Result};
use crate::num::{Num, Rect};
use crate::object::{Dict, Obj};
use crate::pycompat;
use rustc_hash::FxHashSet;
use std::sync::Arc;

const INHERITABLE: [&str; 4] = ["Resources", "MediaBox", "CropBox", "Rotate"];
const US_LETTER: Rect =
    [Num::float(0.0), Num::float(0.0), Num::float(612.0), Num::float(792.0)];

pub(super) fn create_pages(ctx: &Ctx<'_>, catalog: &Arc<Dict>) -> Result<Vec<Page>> {
    let mut builder = Builder {
        ctx,
        labels: Labels::new(ctx, catalog)?,
        visited: FxHashSet::default(),
        pages: Vec::new(),
    };
    if let Some(root) = catalog.get("Pages") {
        builder.visit(root, catalog, 0)?;
    }
    if builder.pages.is_empty() {
        builder.scan_objects()?;
    }
    Ok(builder.pages)
}

struct Builder<'a> {
    ctx: &'a Ctx<'a>,
    labels: Labels,
    visited: FxHashSet<i64>,
    pages: Vec<Page>,
}

impl Builder<'_> {
    /// `depth_first_search`
    fn visit(&mut self, obj: &Obj, parent: &Dict, depth: u32) -> Result<()> {
        if depth > MAX_NESTING {
            return Err(PdfError::Unsupported("deep page tree"));
        }
        let (objid, target) = match obj {
            // An int kid goes through getobj, which raises when the object is missing.
            Obj::Int(id) => (*id, self.ctx.getobj(*id)?),
            Obj::Bool(b) => (*b as i64, self.ctx.getobj(*b as i64)?),
            Obj::Ref(id) => (*id, obj.clone()),
            _ => return Err(PdfError::Raises("AttributeError")),
        };
        let mut props = self.ctx.dict_value(&target)?;
        if !self.visited.insert(objid) {
            return Ok(());
        }
        for (key, value) in &parent.entries {
            if INHERITABLE.contains(&&**key) && !props.contains(key) {
                Arc::make_mut(&mut props).insert(key.clone(), value.clone());
            }
        }
        let kind = present(&props, "Type").or_else(|| present(&props, "type"));
        let is_kind = |name| kind.is_some_and(|k| k.is_name(name));
        if let (true, Some(kids)) = (is_kind("Pages"), props.get("Kids")) {
            for kid in self.ctx.list_value(kids)?.iter() {
                self.visit(kid, &props, depth + 1)?;
            }
        } else if is_kind("Page") {
            self.push(objid, props)?;
        }
        Ok(())
    }

    /// Every page object of every xref section, when the tree gives none.
    fn scan_objects(&mut self) -> Result<()> {
        for xref in &self.ctx.store.xrefs {
            for objid in xref.objids()? {
                match self.ctx.getobj(objid) {
                    Ok(Obj::Dict(d)) if d.get("Type").is_some_and(|t| t.is_name("Page")) => {
                        self.push(objid, d)?;
                    }
                    Err(e) if e != NOT_FOUND => return Err(e),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// `PDFPage.__init__`
    fn push(&mut self, objid: i64, attrs: Arc<Dict>) -> Result<()> {
        let ctx = self.ctx;
        let label = self.labels.next(ctx)?;
        if let Some(last_modified) = attrs.get("LastModified") {
            ctx.resolve1(last_modified)?;
        }
        let resources = match attrs.get("Resources") {
            Some(o) => ctx.resolve1(o)?,
            None => Obj::Dict(Arc::default()),
        };
        let mediabox = parse_box(ctx, present(&attrs, "MediaBox"), US_LETTER)?;
        let cropbox = parse_box(ctx, present(&attrs, "CropBox"), mediabox)?;
        let contents = match present(&attrs, "Contents") {
            None => Vec::new(),
            Some(o) => match ctx.resolve1(o)? {
                Obj::Array(items) => items.to_vec(),
                single => vec![single],
            },
        };
        let rotate = ctx.int_or(&attrs, "Rotate", 0)? as i128 + 360;
        self.pages.push(Page {
            objid,
            label,
            resources,
            mediabox,
            cropbox,
            contents,
            rotate: rotate.rem_euclid(360) as i64,
            attrs,
        });
        Ok(())
    }
}

/// `dict.get(key)` where a null value counts as missing.
fn present<'d>(dict: &'d Dict, key: &str) -> Option<&'d Obj> {
    dict.get(key).filter(|o| !matches!(o, Obj::Null))
}

/// A dict key as the string `float()` would get.
fn key_text(key: &str) -> Result<Obj> {
    if key.bytes().all(|c| matches!(c, b' '..=b'~')) {
        return Ok(Obj::Str(key.as_bytes().into()));
    }
    Err(PdfError::Unsupported("rectangle is a dictionary"))
}

/// `_parse_mediabox` / `_parse_cropbox`: a malformed rectangle gives the default, an element
/// that `float()` rejects by type raises.
fn parse_box(ctx: &Ctx<'_>, value: Option<&Obj>, default: Rect) -> Result<Rect> {
    let Some(value) = value else { return Ok(default) };
    let items = match ctx.resolve1(value)? {
        Obj::Array(items) => items,
        // Iterating bytes gives ints.
        Obj::Str(s) => Arc::new(s.iter().take(5).map(|&b| Obj::Int(b as i64)).collect()),
        Obj::Dict(d) if d.entries.len() != 4 => return Ok(default),
        Obj::Dict(d) => Arc::new(d.entries.iter().map(|(k, _)| key_text(k)).collect::<Result<_>>()?),
        // PDFStream iterates through its __getitem__, which has no key 0.
        Obj::Stream(_) => return Err(PdfError::Raises("PDFKeyError")),
        _ => return Err(TYPE_ERROR),
    };
    // Unpacking into four names stops at the fifth element.
    let resolved: Vec<Obj> = items.iter().take(5).map(|o| ctx.resolve1(o)).collect::<Result<_>>()?;
    if resolved.len() != 4 {
        return Ok(default);
    }
    let mut rect = default;
    for (slot, item) in rect.iter_mut().zip(&resolved) {
        *slot = Num::float(match item {
            Obj::Int(i) => *i as f64,
            Obj::Bool(b) => *b as i64 as f64,
            Obj::Real(r) => *r,
            Obj::Str(s) => match pycompat::parse_float(s) {
                Some(v) => v,
                None => return Ok(default),
            },
            _ => return Err(TYPE_ERROR),
        });
    }
    Ok(rect)
}
