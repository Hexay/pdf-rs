//! A page's objects before they become dicts, and the crop family on them.
use super::items::{Item, Kind, Root};
use super::text::Chars;
use crate::doc::{NativeDocument, run};
use crate::objects::{NativeUnsupported, num_from_py};
use pdf_core::num::{Num, Rect};
use pdf_plumber::chars::{PChar, place_bbox, process_char};
use pdf_plumber::text::dedupe_chars;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use rustc_hash::FxHashMap;
use std::sync::Arc;

/// The dict values a crop changes. `bbox` is (x0, top, x1, bottom).
#[derive(Debug, Clone, Copy)]
pub struct Geo {
    pub bbox: Rect,
    pub doctop: Num,
    pub width: Num,
    pub height: Num,
}

#[derive(Debug, Clone, Copy)]
pub struct ObjRef {
    /// Index into `Root::items`.
    pub item: u32,
    /// Index into the list of this kind on the page that owns the dicts.
    pub id: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Shape {
    pub kind: Kind,
    pub at: ObjRef,
    pub geo: Geo,
}

#[pyclass(frozen, module = "pdfminer_rs._native")]
pub struct ObjectSet {
    pub root: Arc<Root>,
    /// The keys of `page.objects`, kept by crops even when nothing is left.
    pub kinds: Vec<Kind>,
    pub chars: Arc<Vec<PChar>>,
    pub char_refs: Vec<ObjRef>,
    /// Everything but chars.
    pub shapes: Vec<Shape>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Crop {
    Clip,
    Within,
    Outside,
}

impl Crop {
    pub fn parse(name: &str) -> PyResult<Crop> {
        match name {
            "crop" => Ok(Crop::Clip),
            "within" => Ok(Crop::Within),
            "outside" => Ok(Crop::Outside),
            _ => Err(NativeUnsupported::new_err("crop mode")),
        }
    }

    /// None drops the object, otherwise its new bbox.
    #[inline]
    pub fn apply(self, obj: &Rect, crop: &Rect) -> Option<Rect> {
        let overlap = bbox_overlap(obj, crop);
        match self {
            Crop::Clip => overlap,
            Crop::Within => overlap.filter(|o| o == obj),
            Crop::Outside => overlap.is_none().then_some(*obj),
        }
    }
}

/// `utils.get_bbox_overlap`
#[inline]
fn bbox_overlap(a: &Rect, b: &Rect) -> Option<Rect> {
    let bottom = a[3].min(b[3]);
    let top = a[1].max(b[1]);
    let height = bottom - top;
    if !(height.v >= 0.0) {
        return None;
    }
    let left = a[0].max(b[0]);
    let right = a[2].min(b[2]);
    let width = right - left;
    (width.v >= 0.0 && (height + width).v > 0.0).then_some([left, top, right, bottom])
}

impl Geo {
    fn clip(&self, bbox: Rect) -> Geo {
        Geo {
            bbox,
            doctop: self.doctop + (bbox[1] - self.bbox[1]),
            width: bbox[2] - bbox[0],
            height: bbox[3] - bbox[1],
        }
    }
}

pub fn char_geo(c: &PChar) -> Geo {
    Geo { bbox: [c.x0, c.top, c.x1, c.bottom], doctop: c.doctop, width: c.width, height: c.height }
}

pub fn rect_from_py(value: &Bound<'_, PyAny>) -> PyResult<Rect> {
    let [a, b, c, d]: [Bound<'_, PyAny>; 4] = value.extract()?;
    let rect = [num_from_py(&a)?, num_from_py(&b)?, num_from_py(&c)?, num_from_py(&d)?];
    if rect.iter().all(|n| n.v.is_finite()) {
        Ok(rect)
    } else {
        Err(NativeUnsupported::new_err("non-finite bbox"))
    }
}

impl ObjectSet {
    pub fn new(root: Root) -> ObjectSet {
        let mut chars = Vec::with_capacity(root.page.body.chars.len());
        let mut char_refs = Vec::with_capacity(root.page.body.chars.len());
        let (mut kinds, mut counts, mut shapes) = (Vec::new(), Vec::new(), Vec::new());
        let mut index = 0;
        root.for_each_item(|item| {
            let kind = item.kind();
            let slot = kinds.iter().position(|k| *k == kind).unwrap_or_else(|| {
                kinds.push(kind);
                counts.push(0u32);
                kinds.len() - 1
            });
            let at = ObjRef { item: index, id: counts[slot] };
            index += 1;
            counts[slot] += 1;
            if let Item::Char(c) = item {
                chars.push(process_char(c, &root.geometry));
                char_refs.push(at);
                return;
            }
            let bbox = item.bbox();
            let p = place_bbox(bbox, &root.geometry);
            shapes.push(Shape {
                kind,
                at,
                geo: Geo {
                    bbox: [p.x0, p.top, p.x1, p.bottom],
                    doctop: p.doctop,
                    width: bbox[2] - bbox[0],
                    height: bbox[3] - bbox[1],
                },
            });
        });
        ObjectSet { root: Arc::new(root), kinds, chars: Arc::new(chars), char_refs, shapes }
    }

    pub fn normalize(&mut self, normalize: &Bound<'_, PyAny>) -> PyResult<()> {
        let mut known: FxHashMap<Arc<str>, Arc<str>> = FxHashMap::default();
        let chars = Arc::make_mut(&mut self.chars);
        for c in chars {
            if let Some(text) = known.get(&c.text) {
                c.text = text.clone();
                continue;
            }
            let text: Arc<str> = normalize.call1((&*c.text,))?.extract::<String>()?.into();
            known.insert(std::mem::replace(&mut c.text, text.clone()), text);
        }
        Ok(())
    }

    fn cropped(&self, crop: &Rect, mode: Crop) -> ObjectSet {
        let mut chars = Vec::new();
        let mut char_refs = Vec::new();
        for (c, at) in self.chars.iter().zip(&self.char_refs) {
            let geo = char_geo(c);
            let Some(bbox) = mode.apply(&geo.bbox, crop) else { continue };
            let mut c = c.clone();
            let mut at = *at;
            if mode == Crop::Clip {
                let geo = geo.clip(bbox);
                [c.x0, c.top, c.x1, c.bottom] = geo.bbox;
                (c.doctop, c.width, c.height) = (geo.doctop, geo.width, geo.height);
                at.id = chars.len() as u32;
            }
            chars.push(c);
            char_refs.push(at);
        }
        let mut counts = vec![0u32; self.kinds.len()];
        let mut shapes = Vec::new();
        for shape in &self.shapes {
            let Some(bbox) = mode.apply(&shape.geo.bbox, crop) else { continue };
            let mut shape = *shape;
            if mode == Crop::Clip {
                shape.geo = shape.geo.clip(bbox);
                if let Some(slot) = self.kinds.iter().position(|k| *k == shape.kind) {
                    shape.at.id = counts[slot];
                    counts[slot] += 1;
                }
            }
            shapes.push(shape);
        }
        ObjectSet {
            root: self.root.clone(),
            kinds: self.kinds.clone(),
            chars: Arc::new(chars),
            char_refs,
            shapes,
        }
    }
}

#[pymethods]
impl ObjectSet {
    #[getter]
    fn char_count(&self) -> usize {
        self.chars.len()
    }

    /// mode "crop" makes new dicts, "within" and "outside" keep the parent's.
    fn crop(&self, py: Python<'_>, bbox: &Bound<'_, PyAny>, mode: &str) -> PyResult<ObjectSet> {
        let (bbox, mode) = (rect_from_py(bbox)?, Crop::parse(mode)?);
        run(py, || Ok(self.cropped(&bbox, mode)))
    }

    fn dedupe(
        &self,
        py: Python<'_>,
        tolerance: &Bound<'_, PyAny>,
        extra_attrs: Vec<String>,
    ) -> PyResult<ObjectSet> {
        let tolerance = num_from_py(tolerance)?;
        let chars = self.chars(extra_attrs)?.chars;
        let kept = run(py, || dedupe_chars(&chars, tolerance))?;
        let mut kinds = self.kinds.clone();
        if !kinds.contains(&Kind::Char) {
            kinds.push(Kind::Char);
        }
        Ok(ObjectSet {
            root: self.root.clone(),
            kinds,
            chars: Arc::new(kept.iter().map(|&i| self.chars[i as usize].clone()).collect()),
            char_refs: kept.iter().map(|&i| self.char_refs[i as usize]).collect(),
            shapes: self.shapes.clone(),
        })
    }

    /// New dicts for every object: kind -> list, in `parse_objects` order.
    fn build<'py>(
        &self,
        doc: &Bound<'py, NativeDocument>,
        page_number: Bound<'py, PyAny>,
        normalize: Option<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyDict>> {
        self.build_dicts(doc, &page_number, normalize.as_ref())
    }

    /// The owner's dicts (kind -> tuple) that are left in this set.
    fn select<'py>(&self, owner: &Bound<'py, PyDict>) -> PyResult<Bound<'py, PyDict>> {
        self.select_dicts(owner)
    }

    /// Only "fontname" and "size" are known here; other extra_attrs need the dicts.
    fn chars(&self, extra_attrs: Vec<String>) -> PyResult<Chars> {
        Chars::from_set(self, &extra_attrs)
    }
}
