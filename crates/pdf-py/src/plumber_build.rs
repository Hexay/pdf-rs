//! `Page.process_object`: the dicts of `page.objects`, with the original's key order.
use super::items::{Item, Kind};
use super::nums::{NumCache, atomic_tuple};
use super::set::{Geo, ObjectSet};
use crate::doc::NativeDocument;
use crate::objects::{
    NativeUnsupported, color_to_py, dash_to_py, num_to_py, obj_to_py, text_to_py,
};
use pdf_core::font::PyText;
use pdf_core::num::Rect;
use pdf_core::object::Obj;
use pdf_layout::items::{Container, LineItem, LtCurve, LtTextLine, Mark};
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyInt, PyList, PyString};
use std::cell::RefCell;

type Any<'py> = Bound<'py, PyAny>;

pub struct Builder<'a, 'py> {
    pub py: Python<'py>,
    set: &'a ObjectSet,
    pub doc: &'a Bound<'py, NativeDocument>,
    page_number: &'a Any<'py>,
    normalize: Option<&'a Any<'py>>,
    resolve_all: Any<'py>,
    numbers: RefCell<NumCache<'py>>,
}

macro_rules! set {
    ($py:expr, $dict:expr, $($key:literal = $value:expr),* $(,)?) => {{
        $($dict.set_item(intern!($py, $key), $value)?;)*
    }};
}

pub(super) use set;

impl<'a, 'py> Builder<'a, 'py> {
    pub fn new(
        set: &'a ObjectSet,
        doc: &'a Bound<'py, NativeDocument>,
        page_number: &'a Any<'py>,
        normalize: Option<&'a Any<'py>>,
    ) -> PyResult<Self> {
        let py = doc.py();
        Ok(Builder {
            py,
            set,
            doc,
            page_number,
            normalize,
            resolve_all: py.import("pdfplumber.utils")?.getattr("resolve_all")?,
            numbers: RefCell::new(NumCache::new()),
        })
    }

    pub fn mark(&self, mark: Option<u32>) -> Option<&'a Mark> {
        mark.and_then(|m| self.set.root.page.marks.get(m as usize))
    }

    /// Sets "mcid" and "tag"; true if other dicts with this mark may hold the same objects.
    pub fn set_mark(&self, d: &Bound<'py, PyDict>, mark: Option<u32>) -> PyResult<bool> {
        let Some(mark) = self.mark(mark) else { return Ok(true) };
        let (mcid, atomic) = match &mark.mcid {
            Some(Obj::Int(i)) => (PyInt::new(self.py, *i).into_any(), true),
            Some(o) => (self.resolve(obj_to_py(self.py, o, self.doc)?)?, false),
            None => (self.py.None().into_bound(self.py), true),
        };
        set!(self.py, d, "mcid" = mcid, "tag" = mark.tag.as_deref());
        Ok(atomic)
    }

    pub fn resolve(&self, value: Any<'py>) -> PyResult<Any<'py>> {
        self.resolve_all.call1((value,))
    }

    /// `LTComponent.set_bbox`, with the coordinates already placed.
    pub fn component(&self, d: &Bound<'py, PyDict>, bbox: &Rect, geo: &Geo) -> PyResult<()> {
        let py = self.py;
        set!(py, d,
            "x0" = num_to_py(py, geo.bbox[0]),
            "y0" = num_to_py(py, bbox[1]),
            "x1" = num_to_py(py, geo.bbox[2]),
            "y1" = num_to_py(py, bbox[3]),
            "width" = num_to_py(py, geo.width),
            "height" = num_to_py(py, geo.height),
        );
        Ok(())
    }

    pub fn identify(&self, d: &Bound<'py, PyDict>, kind: Kind) -> PyResult<()> {
        set!(self.py, d,
            "object_type" = PyString::intern(self.py, kind.name()),
            "page_number" = self.page_number,
        );
        Ok(())
    }

    fn curve(&self, c: &LtCurve, kind: Kind, geo: &Geo) -> PyResult<Bound<'py, PyDict>> {
        let py = self.py;
        let numbers = &mut *self.numbers.borrow_mut();
        let mut point = |p: &(_, _)| {
            let (x, y) = self.set.root.point(*p);
            atomic_tuple(py, [numbers.get(py, x), numbers.get(py, y)].into_iter())
        };
        let d = PyDict::new(py);
        self.component(&d, &c.bbox, geo)?;
        let pts: Vec<_> = c.pts.iter().map(&mut point).collect::<PyResult<_>>()?;
        set!(py, d,
            "pts" = PyList::new(py, pts)?,
            "linewidth" = num_to_py(py, c.linewidth),
            "stroke" = PyBool::new(py, c.stroke),
            "fill" = PyBool::new(py, c.fill),
            "evenodd" = PyBool::new(py, c.evenodd),
            "stroking_color" = color_to_py(py, &c.stroking_color)?,
            "non_stroking_color" = color_to_py(py, &c.non_stroking_color)?,
        );
        self.set_mark(&d, c.mark)?;
        self.identify(&d, kind)?;
        let path = PyList::empty(py);
        for seg in &c.original_path {
            let op = PyString::new(py, (seg.op as char).encode_utf8(&mut [0; 4])).into_any();
            let mut parts = vec![op];
            for p in &seg.pts {
                parts.push(point(p)?);
            }
            path.append(atomic_tuple(py, parts.into_iter())?)?;
        }
        set!(py, d, "path" = path, "dash" = dash_to_py(py, &c.dashing_style, self.doc)?);
        Ok(d)
    }

    fn text(
        &self,
        kind: Kind,
        bbox: &Rect,
        geo: &Geo,
        text: String,
    ) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(self.py);
        self.component(&d, bbox, geo)?;
        self.identify(&d, kind)?;
        match self.normalize {
            Some(normalize) => set!(self.py, d, "text" = normalize.call1((text,))?),
            None => set!(self.py, d, "text" = text),
        }
        Ok(d)
    }

    pub fn shape(&self, item: &Item<'_>, geo: &Geo) -> PyResult<Any<'py>> {
        let kind = item.kind();
        let d = match item {
            Item::Char(_) => return Err(NativeUnsupported::new_err("char among shapes")),
            Item::Curve(c) => self.curve(c, kind, geo)?,
            Item::Image(i) => self.image(i, geo)?,
            Item::Figure(f) => self.figure(f, geo)?,
            Item::TextLine(l, body) => {
                let mut text = String::new();
                line_text(l, body, &mut text);
                self.text(kind, &l.bbox, geo, text)?
            }
            Item::Box(b, body) => {
                let mut text = String::new();
                b.lines.iter().for_each(|l| line_text(l, body, &mut text));
                self.text(kind, &b.bbox, geo, text)?
            }
        };
        let [_, top, _, bottom] = geo.bbox.map(|n| num_to_py(self.py, n));
        set!(self.py, d,
            "top" = top,
            "bottom" = bottom,
            "doctop" = num_to_py(self.py, geo.doctop),
        );
        Ok(d.into_any())
    }
}

fn line_text(line: &LtTextLine, body: &Container, out: &mut String) {
    for item in &line.items {
        match item {
            LineItem::Char(i) => out.extend(body.chars.get(*i as usize).map(|c| &*c.text)),
            LineItem::Anno(c) => out.push(*c),
        }
    }
}

pub fn fontname_to_py<'py>(py: Python<'py>, name: &PyText) -> PyResult<Any<'py>> {
    let value = text_to_py(py, name);
    match name {
        PyText::Str(_) => Ok(value),
        PyText::Bytes(_) => {
            py.import("pdfplumber.page")?.getattr("fix_fontname_bytes")?.call1((value,))
        }
    }
}
