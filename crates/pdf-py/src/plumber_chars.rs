//! Char dicts. Neighbouring chars share most values, so each dict is a copy of a template that
//! holds the previous char's values, and only what differs is set.
use super::build::{Builder, fontname_to_py, set};
use super::nums::{Numbers, UNSET, atomic_tuple, same};
use super::set::Geo;
use crate::objects::{color_to_py, num_to_py};
use pdf_core::interp::{Color, GraphicState};
use pdf_core::num::{Matrix, Num};
use pdf_layout::items::LtChar;
use pyo3::prelude::*;
use pyo3::intern;
use pyo3::types::{PyBool, PyDict, PyString};
use rustc_hash::FxHashMap;
use std::sync::Arc;

type Any<'py> = Bound<'py, PyAny>;

const KEYS: [&str; 22] = [
    "matrix", "fontname", "adv", "upright", "x0", "y0", "x1", "y1", "width", "height", "size",
    "mcid", "tag", "object_type", "page_number", "ncs", "text", "stroking_color",
    "non_stroking_color", "top", "bottom", "doctop",
];
const NUMBERS: [&str; 11] =
    ["adv", "x0", "y0", "x1", "y1", "width", "height", "size", "top", "bottom", "doctop"];

/// The dict of the latest char, and where its values came from.
struct Template<'py> {
    dict: Bound<'py, PyDict>,
    numbers: Numbers<'py, 11>,
    matrix: [(Num, Any<'py>); 6],
    upright: Option<bool>,
    font: usize,
    gstate: usize,
    mark: Option<u32>,
}

impl<'py> Template<'py> {
    fn new(page_number: &Any<'py>, marked: bool) -> PyResult<Self> {
        let py = page_number.py();
        let dict = PyDict::new(py);
        for key in KEYS.into_iter().filter(|k| marked || !matches!(*k, "mcid" | "tag")) {
            dict.set_item(PyString::intern(py, key), py.None())?;
        }
        set!(py, dict, "object_type" = intern!(py, "char"), "page_number" = page_number);
        Ok(Template {
            dict,
            numbers: Numbers::new(py, NUMBERS),
            matrix: std::array::from_fn(|_| (UNSET, py.None().into_bound(py))),
            upright: None,
            font: 0,
            gstate: 0,
            mark: None,
        })
    }

    fn matrix(&mut self, new: &Matrix) -> PyResult<Any<'py>> {
        let py = self.dict.py();
        for (old, new) in self.matrix.iter_mut().zip(new) {
            if !same(old.0, *new) {
                *old = (*new, num_to_py(py, *new));
            }
        }
        atomic_tuple(py, self.matrix.iter().map(|(_, value)| value))
    }
}

struct Colors<'py> {
    ncs: Any<'py>,
    stroking: Any<'py>,
    non_stroking: Any<'py>,
}

pub struct CharBuilder<'py> {
    /// For chars without and with marked-content keys.
    templates: [Template<'py>; 2],
    fontnames: FxHashMap<usize, Any<'py>>,
    colors: FxHashMap<usize, Colors<'py>>,
}

impl<'py> CharBuilder<'py> {
    pub fn new(page_number: &Any<'py>) -> PyResult<Self> {
        Ok(CharBuilder {
            templates: [Template::new(page_number, false)?, Template::new(page_number, true)?],
            fontnames: FxHashMap::default(),
            colors: FxHashMap::default(),
        })
    }

    pub fn build(
        &mut self,
        b: &Builder<'_, 'py>,
        c: &LtChar,
        text: &str,
        geo: &Geo,
    ) -> PyResult<Any<'py>> {
        let py = b.py;
        let marked = b.mark(c.mark).is_some();
        let t = &mut self.templates[marked as usize];
        let matrix = t.matrix(&c.matrix)?;
        set!(py, t.dict, "matrix" = matrix, "text" = PyString::new(py, text));
        let [x0, top, x1, bottom] = geo.bbox;
        let [_, y0, _, y1] = c.bbox;
        t.numbers.set(
            &t.dict,
            [c.adv, x0, y0, x1, y1, geo.width, geo.height, c.size, top, bottom, geo.doctop],
        )?;
        if t.upright != Some(c.upright) {
            set!(py, t.dict, "upright" = PyBool::new(py, c.upright));
            t.upright = Some(c.upright);
        }
        let font = Arc::as_ptr(&c.font) as usize;
        if t.font != font {
            let name = match self.fontnames.get(&font) {
                Some(name) => name.clone(),
                None => fontname_to_py(py, c.fontname())?,
            };
            set!(py, t.dict, "fontname" = &name);
            self.fontnames.insert(font, name);
            t.font = font;
        }
        let gstate = Arc::as_ptr(&c.gstate) as usize;
        if t.gstate != gstate {
            let colors = colors(py, &mut self.colors, &c.gstate)?;
            set!(py, t.dict,
                "ncs" = &colors.ncs,
                "stroking_color" = &colors.stroking,
                "non_stroking_color" = &colors.non_stroking,
            );
            t.gstate = gstate;
        }
        if marked && t.mark != c.mark {
            // A list or dict as mcid is a new one for every char.
            let shareable = b.set_mark(&t.dict, c.mark)?;
            t.mark = c.mark.filter(|_| shareable);
        }
        Ok(t.dict.copy()?.into_any())
    }
}

fn colors<'a, 'py>(
    py: Python<'py>,
    known: &'a mut FxHashMap<usize, Colors<'py>>,
    gs: &Arc<GraphicState>,
) -> PyResult<&'a Colors<'py>> {
    let key = Arc::as_ptr(gs) as usize;
    if !known.contains_key(&key) {
        let tuple = |c: &Color| -> PyResult<Any<'py>> {
            match c {
                Color::Rgb(c) => atomic_tuple(py, c.iter().map(|n| num_to_py(py, *n))),
                Color::Cmyk(c) => atomic_tuple(py, c.iter().map(|n| num_to_py(py, *n))),
                Color::Uncolored(..) => color_to_py(py, c),
                Color::Gray(_) | Color::Pattern(_) => {
                    atomic_tuple(py, [color_to_py(py, c)?].into_iter())
                }
            }
        };
        let decode = py.import("pdfplumber.utils")?.getattr("decode_text")?;
        let colors = Colors {
            ncs: decode.call1((&*gs.ncs.name,))?,
            stroking: tuple(&gs.scolor)?,
            non_stroking: tuple(&gs.ncolor)?,
        };
        known.insert(key, colors);
    }
    Ok(&known[&key])
}
