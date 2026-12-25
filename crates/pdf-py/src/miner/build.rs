//! Builds real `pdfminer.layout` objects, attribute by attribute in the original's `__dict__`
//! order (pdfplumber's output keys follow it).
use crate::doc::NativeDocument;
use crate::objects::{
    color_space_to_py, graphic_state_to_py, obj_to_py, pdfminer, text_to_py,
};
use pdf_core::interp::GraphicState;
use pdf_core::num::{Num, Rect};
use pdf_core::object::Obj;
use pdf_layout::items::{
    Container, GroupNode, LineItem, LtChar, LtFigure, LtItem, LtPage, LtTextBox, LtTextLine, Mark,
};
use pyo3::exceptions::PyIndexError;
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBool, PyDict, PyInt, PyList, PyString, PyTuple, PyType};
use rustc_hash::FxHashMap;
use std::sync::Arc;

type Any<'py> = Bound<'py, PyAny>;

macro_rules! layout_classes {
    ($($field:ident = $name:literal),* $(,)?) => {
        struct Classes { $($field: Py<PyType>),* }

        fn classes(py: Python<'_>) -> PyResult<&'static Classes> {
            static CELL: PyOnceLock<Classes> = PyOnceLock::new();
            CELL.get_or_try_init(py, || {
                let layout = py.import("pdfminer.layout")?;
                Ok(Classes { $($field: layout.getattr($name)?.cast_into::<PyType>()?.unbind()),* })
            })
        }
    };
}

layout_classes! {
    page = "LTPage",
    figure = "LTFigure",
    image = "LTImage",
    curve = "LTCurve",
    line = "LTLine",
    rect = "LTRect",
    char = "LTChar",
    anno = "LTAnno",
    line_h = "LTTextLineHorizontal",
    line_v = "LTTextLineVertical",
    box_h = "LTTextBoxHorizontal",
    box_v = "LTTextBoxVertical",
    group_h = "LTTextGroupLRTB",
    group_v = "LTTextGroupTBRL",
}

pub struct Builder<'a, 'py> {
    py: Python<'py>,
    doc: &'a Bound<'py, NativeDocument>,
    /// `laparams.word_margin`, stored on every text line; None without layout analysis.
    word_margin: Any<'py>,
    marks: &'a [Mark],
    classes: &'static Classes,
    fontnames: FxHashMap<usize, Any<'py>>,
    /// Python graphic state and its `ncs`.
    gstates: FxHashMap<usize, (Any<'py>, Any<'py>)>,
    numbers: Numbers<'py>,
    pause: Pause<'py>,
}

/// `LTComponent.set_bbox` followed by the given attributes.
macro_rules! component {
    ($self:ident, $cls:expr, $bbox:expr, [$($before:literal = $b:expr),*], [$($after:literal = $a:expr),*]) => {{
        let py = $self.py;
        let [x0, y0, x1, y1] = *$bbox;
        let obj = new_instance($cls.bind(py))?;
        $(set(&obj, intern!(py, $before), $b)?;)*
        let edges = [x0, y0, x1, y1].map(|n| $self.numbers.get(n).clone());
        set(&obj, intern!(py, "x0"), &edges[0])?;
        set(&obj, intern!(py, "y0"), &edges[1])?;
        set(&obj, intern!(py, "x1"), &edges[2])?;
        set(&obj, intern!(py, "y1"), &edges[3])?;
        set(&obj, intern!(py, "width"), $self.numbers.get(x1 - x0))?;
        set(&obj, intern!(py, "height"), $self.numbers.get(y1 - y0))?;
        set(&obj, intern!(py, "bbox"), &untracked(PyTuple::new(py, edges)?))?;
        $(set(&obj, intern!(py, $after), $a)?;)*
        PyResult::Ok(obj)
    }};
}

mod collector;
mod graphics;
mod raw;
mod shared;

use collector::{Pause, runs_python};
use raw::{new_instance, set, untracked};
use shared::Numbers;

impl<'a, 'py> Builder<'a, 'py> {
    pub fn page(
        doc: &'a Bound<'py, NativeDocument>,
        page: &'a LtPage,
        word_margin: Any<'py>,
    ) -> PyResult<Any<'py>> {
        let py = doc.py();
        pdfminer(py)?;
        let mut b = Builder {
            py,
            doc,
            word_margin,
            marks: &page.marks,
            classes: classes(py)?,
            fontnames: FxHashMap::default(),
            gstates: FxHashMap::default(),
            numbers: Numbers::new(py),
            pause: Pause::new(py)?,
        };
        let (objs, groups) = b.container(&page.body)?;
        component!(b, b.classes.page, &page.bbox, [], [
            "_objs" = &objs,
            "groups" = &groups,
            "pageid" = &PyInt::new(py, page.pageid).into_any(),
            "rotate" = b.numbers.get(page.rotate)
        ])
    }

    fn none(&self) -> Any<'py> {
        self.py.None().into_bound(self.py)
    }

    fn object(&self, obj: &Obj) -> PyResult<Any<'py>> {
        let convert = || obj_to_py(self.py, obj, self.doc);
        if runs_python(obj) { self.pause.outside(convert) } else { convert() }
    }

    fn container(&mut self, body: &Container) -> PyResult<(Any<'py>, Any<'py>)> {
        let objs = PyList::empty(self.py);
        let boxes = PyDict::new(self.py);
        for item in &body.items {
            let obj = match item {
                LtItem::Char(i) => self.char(body, *i)?,
                LtItem::Curve(c) => self.curve(c)?,
                LtItem::Image(i) => self.image(i)?,
                LtItem::Figure(f) => self.figure(f)?,
                LtItem::TextLine(l) => self.text_line(body, l)?,
                LtItem::TextBox(b) => {
                    let obj = self.text_box(body, b)?;
                    if body.groups.is_some() {
                        boxes.set_item(b.index, &obj)?;
                    }
                    obj
                }
            };
            objs.append(obj)?;
        }
        let groups = match &body.groups {
            Some(nodes) => self.groups(nodes, &boxes)?.into_any(),
            None => self.none(),
        };
        Ok((objs.into_any(), groups))
    }

    fn groups(&mut self, nodes: &[GroupNode], boxes: &Bound<'py, PyDict>) -> PyResult<Bound<'py, PyList>> {
        let out = PyList::empty(self.py);
        for node in nodes {
            out.append(match node {
                GroupNode::Box(index) => boxes.as_any().get_item(index)?,
                GroupNode::Group { vertical, bbox, children } => {
                    let c = self.classes;
                    let cls = if *vertical { &c.group_v } else { &c.group_h };
                    let objs = self.groups(children, boxes)?.into_any();
                    component!(self, cls, bbox, [], ["_objs" = &objs])?
                }
            })?;
        }
        Ok(out)
    }

    fn figure(&mut self, f: &LtFigure) -> PyResult<Any<'py>> {
        let (objs, groups) = self.container(&f.body)?;
        let name = match f.body.items.first() {
            // An inline image and its figure are named after the stream's address.
            Some(LtItem::Image(i)) if i.stream.objid.is_none() => {
                objs.get_item(0)?.getattr(intern!(self.py, "name"))?
            }
            _ => PyString::new(self.py, &f.name).into_any(),
        };
        let obj = component!(self, self.classes.figure, &f.bbox, [
            "name" = &name,
            "matrix" = &self.numbers.tuple(&f.matrix)?
        ], ["_objs" = &objs, "groups" = &groups])?;
        self.mark(&obj, f.mark)?;
        Ok(obj)
    }

    fn char(&mut self, body: &Container, index: u32) -> PyResult<Any<'py>> {
        let py = self.py;
        let c: &LtChar =
            body.chars.get(index as usize).ok_or_else(|| PyIndexError::new_err("char index"))?;
        let key = Arc::as_ptr(&c.gstate) as usize;
        if !self.gstates.contains_key(&key) {
            let new = self.gstate(&c.gstate)?;
            self.gstates.insert(key, new);
        }
        let fontname = self
            .fontnames
            .entry(Arc::as_ptr(&c.font) as usize)
            .or_insert_with(|| text_to_py(py, c.fontname()));
        let (gstate, ncs) = &self.gstates[&key];
        let obj = component!(self, self.classes.char, &c.bbox, [
            "_text" = &PyString::new(py, &c.text).into_any(),
            "matrix" = &self.numbers.tuple(&c.matrix)?,
            "fontname" = fontname,
            "ncs" = ncs,
            "graphicstate" = gstate,
            "adv" = self.numbers.get(c.adv),
            "upright" = &PyBool::new(py, c.upright)
        ], ["size" = self.numbers.get(c.size)])?;
        self.mark(&obj, c.mark)?;
        Ok(obj)
    }

    fn gstate(&self, gs: &GraphicState) -> PyResult<(Any<'py>, Any<'py>)> {
        self.pause.outside(|| {
            let obj = graphic_state_to_py(self.py, gs, self.doc)?;
            let ncs = color_space_to_py(self.py, &gs.ncs)?;
            obj.setattr(intern!(self.py, "ncs"), &ncs)?;
            Ok((obj, ncs))
        })
    }

    fn mark(&self, obj: &Any<'py>, mark: Option<u32>) -> PyResult<()> {
        let Some(mark) = mark.and_then(|m| self.marks.get(m as usize)) else {
            return Ok(());
        };
        let mcid = match &mark.mcid {
            Some(o) => self.object(o)?,
            None => self.none(),
        };
        obj.setattr(intern!(self.py, "mcid"), mcid)?;
        obj.setattr(intern!(self.py, "tag"), mark.tag.as_deref())
    }

    fn text_line(&mut self, body: &Container, line: &LtTextLine) -> PyResult<Any<'py>> {
        let py = self.py;
        let objs = PyList::empty(py);
        let mut last: Option<&Rect> = None;
        for item in &line.items {
            objs.append(match item {
                LineItem::Char(i) => {
                    let obj = self.char(body, *i)?;
                    last = body.chars.get(*i as usize).map(|c| &c.bbox);
                    obj
                }
                LineItem::Anno(c) => {
                    let obj = new_instance(self.classes.anno.bind(py))?;
                    let text = PyString::new(py, c.encode_utf8(&mut [0; 4]));
                    set(&obj, intern!(py, "_text"), &text)?;
                    obj
                }
            })?;
        }
        let edge = |i: usize, empty: i32| last.map_or(Num::int(empty), |b| b[i]);
        let (objs, margin) = (objs.into_any(), self.word_margin.clone());
        if line.vertical {
            component!(self, self.classes.line_v, &line.bbox, [], [
                "_objs" = &objs, "word_margin" = &margin, "_y0" = self.numbers.get(edge(1, -i32::MAX))
            ])
        } else {
            component!(self, self.classes.line_h, &line.bbox, [], [
                "_objs" = &objs, "word_margin" = &margin, "_x1" = self.numbers.get(edge(2, i32::MAX))
            ])
        }
    }

    fn text_box(&mut self, body: &Container, tb: &LtTextBox) -> PyResult<Any<'py>> {
        let objs = PyList::empty(self.py);
        for line in &tb.lines {
            objs.append(self.text_line(body, line)?)?;
        }
        let cls = if tb.vertical { &self.classes.box_v } else { &self.classes.box_h };
        component!(self, cls, &tb.bbox, [], [
            "_objs" = &objs.into_any(),
            "index" = &PyInt::new(self.py, tb.index).into_any()
        ])
    }
}
