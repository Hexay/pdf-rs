//! Reading char, edge and object dicts the caller may have changed. Anything that is not exactly
//! what pdfplumber itself builds is declined.
use super::set::{Crop, rect_from_py};
use super::text::Chars;
use crate::objects::{NativeUnsupported, num_from_py, num_to_py};
use pdf_core::num::{Num, Rect};
use pdf_plumber::chars::PChar;
use pdf_plumber::table::{Edge, EdgeKind};
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyFloat, PyInt, PyList, PyString, PyTuple};
use std::sync::Arc;

type Any<'py> = Bound<'py, PyAny>;

pub fn exact_dict<'a, 'py>(obj: &'a Any<'py>) -> PyResult<&'a Bound<'py, PyDict>> {
    if obj.is_exact_instance_of::<PyDict>() {
        Ok(obj.cast::<PyDict>()?)
    } else {
        Err(NativeUnsupported::new_err("object is not a dict"))
    }
}

pub fn value<'py>(d: &Bound<'py, PyDict>, key: &Bound<'py, PyString>) -> PyResult<Any<'py>> {
    d.get_item(key)?.ok_or_else(|| NativeUnsupported::new_err("missing key"))
}

pub fn num(d: &Bound<'_, PyDict>, key: &Bound<'_, PyString>) -> PyResult<Num> {
    let n = num_from_py(&value(d, key)?)?;
    if n.v.is_finite() { Ok(n) } else { Err(NativeUnsupported::new_err("non-finite coordinate")) }
}

/// Values as (x0, top, x1, bottom), with the Python objects they came from.
pub fn bbox_objects<'py>(obj: &Any<'py>) -> PyResult<(Rect, [Any<'py>; 4])> {
    let (py, d) = (obj.py(), exact_dict(obj)?);
    let objects = [
        value(d, intern!(py, "x0"))?,
        value(d, intern!(py, "top"))?,
        value(d, intern!(py, "x1"))?,
        value(d, intern!(py, "bottom"))?,
    ];
    let mut rect = [Num::ZERO; 4];
    for (n, o) in rect.iter_mut().zip(&objects) {
        *n = num_from_py(o)?;
        if n.v.is_nan() {
            return Err(NativeUnsupported::new_err("non-finite coordinate"));
        }
    }
    Ok((rect, objects))
}

/// Single ASCII letters are shared instead of allocated per char.
struct Texts([Option<Arc<str>>; 128]);

impl Texts {
    fn get(&mut self, text: &Any<'_>) -> PyResult<Arc<str>> {
        if !text.is_exact_instance_of::<PyString>() {
            return Err(NativeUnsupported::new_err("text is not a str"));
        }
        let text = text.cast::<PyString>()?.to_cow();
        let text = text.map_err(|_| NativeUnsupported::new_err("text is not valid UTF-8"))?;
        match text.as_bytes() {
            &[b] if b < 128 => {
                Ok(self.0[b as usize].get_or_insert_with(|| Arc::from(&*text)).clone())
            }
            _ => Ok(Arc::from(&*text)),
        }
    }
}

/// Equal `extra_attrs` values get equal ids.
struct Groups<'py> {
    attrs: Vec<Bound<'py, PyString>>,
    ids: Bound<'py, PyDict>,
    /// `dedupe_chars` also sorts by the values, so they must be comparable.
    sorted: bool,
    kinds: Vec<Option<bool>>,
}

impl<'py> Groups<'py> {
    fn id(&mut self, d: &Bound<'py, PyDict>) -> PyResult<u32> {
        if self.attrs.is_empty() {
            return Ok(0);
        }
        let mut key = Vec::with_capacity(self.attrs.len());
        for (attr, kind) in self.attrs.iter().zip(&mut self.kinds) {
            let v = value(d, attr)?;
            if v.is_instance_of::<PyFloat>() && v.extract::<f64>()?.is_nan() {
                return Err(NativeUnsupported::new_err("NaN in extra_attrs"));
            }
            if self.sorted {
                let is_str = v.is_exact_instance_of::<PyString>();
                let is_num =
                    v.is_exact_instance_of::<PyFloat>() || v.is_exact_instance_of::<PyInt>();
                if !(is_str || is_num) || *kind.get_or_insert(is_str) != is_str {
                    return Err(NativeUnsupported::new_err("extra_attrs order"));
                }
            }
            key.push(v);
        }
        let key = PyTuple::new(d.py(), key)?;
        if let Some(id) = self.ids.get_item(&key)? {
            return id.extract();
        }
        let id = self.ids.len() as u32;
        self.ids.set_item(key, id)?;
        Ok(id)
    }
}

/// `Chars` from a list of char dicts.
#[pyfunction]
fn chars_from_dicts<'py>(
    chars: &Bound<'py, PyList>,
    extra_attrs: Vec<Bound<'py, PyString>>,
    sorted: bool,
) -> PyResult<Chars> {
    let py = chars.py();
    let mut texts = Texts([const { None }; 128]);
    let kinds = vec![None; extra_attrs.len()];
    let mut groups = Groups { attrs: extra_attrs, ids: PyDict::new(py), sorted, kinds };
    let mut out = Vec::with_capacity(chars.len());
    for obj in chars.iter() {
        let d = exact_dict(&obj)?;
        let upright = value(d, intern!(py, "upright"))?;
        if !upright.is_exact_instance_of::<PyBool>() {
            return Err(NativeUnsupported::new_err("upright is not a bool"));
        }
        out.push(PChar {
            x0: num(d, intern!(py, "x0"))?,
            x1: num(d, intern!(py, "x1"))?,
            top: num(d, intern!(py, "top"))?,
            bottom: num(d, intern!(py, "bottom"))?,
            doctop: num(d, intern!(py, "doctop"))?,
            width: Num::ZERO,
            height: num(d, intern!(py, "height"))?,
            size: num(d, intern!(py, "size"))?,
            upright: upright.extract()?,
            text: texts.get(&value(d, intern!(py, "text"))?)?,
            extra: groups.id(d)?,
        });
    }
    Ok(Chars { chars: Arc::new(out), fontnames: Vec::new() })
}

/// `utils.crop_to_bbox`, `within_bbox` and `outside_bbox` on dicts.
#[pyfunction]
fn crop_dicts<'py>(
    objs: &Bound<'py, PyList>,
    bbox: &Any<'py>,
    mode: &str,
) -> PyResult<Bound<'py, PyList>> {
    let py = objs.py();
    let (crop, mode) = (rect_from_py(bbox)?, Crop::parse(mode)?);
    let out = PyList::empty(py);
    for obj in objs.iter() {
        let (old, _) = bbox_objects(&obj)?;
        let Some(new) = mode.apply(&old, &crop) else { continue };
        if mode != Crop::Clip {
            out.append(obj)?;
            continue;
        }
        let d = exact_dict(&obj)?.copy()?;
        let [x0, top, x1, bottom] = new;
        d.set_item(intern!(py, "x0"), num_to_py(py, x0))?;
        d.set_item(intern!(py, "top"), num_to_py(py, top))?;
        d.set_item(intern!(py, "x1"), num_to_py(py, x1))?;
        d.set_item(intern!(py, "bottom"), num_to_py(py, bottom))?;
        let doctop = intern!(py, "doctop");
        if let Some(old_doctop) = d.get_item(doctop)? {
            let doctop_num = num_from_py(&old_doctop)? + (top - old[1]);
            d.set_item(doctop, num_to_py(py, doctop_num))?;
        }
        d.set_item(intern!(py, "width"), num_to_py(py, x1 - x0))?;
        d.set_item(intern!(py, "height"), num_to_py(py, bottom - top))?;
        out.append(d)?;
    }
    Ok(out)
}

/// Edge dicts with an orientation; a dimension the original would fail on is declined.
pub fn edges_from_dicts(edges: &Bound<'_, PyList>, explicit: bool) -> PyResult<Vec<Edge>> {
    let py = edges.py();
    let mut out = Vec::with_capacity(edges.len());
    for (i, obj) in edges.iter().enumerate() {
        let d = exact_dict(&obj)?;
        let orientation = value(d, intern!(py, "orientation"))?;
        if orientation.is_none() {
            continue;
        }
        let vertical = match orientation.extract::<&str>()? {
            "v" => true,
            "h" => false,
            _ => return Err(NativeUnsupported::new_err("orientation")),
        };
        let kind = if explicit {
            EdgeKind::Explicit
        } else {
            match value(d, intern!(py, "object_type"))?.extract::<&str>()? {
                "line" => EdgeKind::Line,
                "rect_edge" => EdgeKind::RectEdge,
                "curve_edge" => EdgeKind::CurveEdge,
                _ => return Err(NativeUnsupported::new_err("edge type")),
            }
        };
        let (width, height) = if vertical {
            (Num::ZERO, num(d, intern!(py, "height"))?)
        } else {
            (num(d, intern!(py, "width"))?, Num::ZERO)
        };
        out.push(Edge {
            vertical,
            kind,
            x0: num(d, intern!(py, "x0"))?,
            x1: num(d, intern!(py, "x1"))?,
            top: num(d, intern!(py, "top"))?,
            bottom: num(d, intern!(py, "bottom"))?,
            width,
            height,
            source: Some(i as u32),
        });
    }
    Ok(out)
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(chars_from_dicts, m)?)?;
    m.add_function(wrap_pyfunction!(crop_dicts, m)?)
}
