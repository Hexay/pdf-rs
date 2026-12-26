//! Conversions from native values to the objects pdfminer itself would have produced.
use crate::doc::NativeDocument;
use pdf_core::error::PdfError;
use pdf_core::font::PyText;
use pdf_core::interp::{Color, ColorSpace, GraphicState};
use pdf_core::num::{MAX_EXACT_INT, Num};
use pdf_core::object::{Dict, Name, Obj, Stream};
use pyo3::exceptions::PyException;
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBool, PyBytes, PyDict, PyFloat, PyInt, PyList, PyString, PyTuple};
use std::sync::Arc;

pyo3::create_exception!(
    pdfminer_rs._native,
    NativeUnsupported,
    PyException,
    "The native engine cannot answer exactly; use the original library."
);

pub fn native_err(e: PdfError) -> PyErr {
    match e {
        PdfError::Unsupported(what) => NativeUnsupported::new_err(what),
        PdfError::Raises(class) => NativeUnsupported::new_err(format!("raises {class}")),
    }
}

/// pdfminer classes and tables used by the conversions.
pub struct Pdfminer {
    object_new: Py<PyAny>,
    lit: Py<PyAny>,
    kwd: Py<PyAny>,
    pub obj_ref: Py<PyAny>,
    pub stream: Py<PyAny>,
    color_space: Py<PyAny>,
    predefined: Py<PyAny>,
    graphic_state: Py<PyAny>,
}

pub fn pdfminer(py: Python<'_>) -> PyResult<&'static Pdfminer> {
    static CELL: PyOnceLock<Pdfminer> = PyOnceLock::new();
    CELL.get_or_try_init(py, || {
        let get = |module: &str, name: &str| -> PyResult<Py<PyAny>> {
            Ok(py.import(module)?.getattr(name)?.unbind())
        };
        Ok(Pdfminer {
            object_new: py.import("builtins")?.getattr("object")?.getattr("__new__")?.unbind(),
            lit: get("pdfminer.psparser", "LIT")?,
            kwd: get("pdfminer.psparser", "KWD")?,
            obj_ref: get("pdfminer.pdftypes", "PDFObjRef")?,
            stream: get("pdfminer.pdftypes", "PDFStream")?,
            color_space: get("pdfminer.pdfcolor", "PDFColorSpace")?,
            predefined: get("pdfminer.pdfcolor", "PREDEFINED_COLORSPACE")?,
            graphic_state: get("pdfminer.pdfinterp", "PDFGraphicState")?,
        })
    })
}

/// `cls.__new__` without `__init__`, then the attributes in the given (`__dict__`) order.
pub fn instance<'py, const N: usize>(
    cls: &Bound<'py, PyAny>,
    attrs: [(&Bound<'py, PyString>, Bound<'py, PyAny>); N],
) -> PyResult<Bound<'py, PyAny>> {
    let py = cls.py();
    let obj = pdfminer(py)?.object_new.bind(py).call1((cls,))?;
    for (name, value) in attrs {
        obj.setattr(name, value)?;
    }
    Ok(obj)
}

pub fn num_to_py(py: Python<'_>, n: Num) -> Bound<'_, PyAny> {
    if n.int {
        PyInt::new(py, n.v as i64).into_any()
    } else {
        PyFloat::new(py, n.v).into_any()
    }
}

/// Exactly `int` or `float`; anything else could compute differently in Python.
pub fn num_from_py(value: &Bound<'_, PyAny>) -> PyResult<Num> {
    if value.is_exact_instance_of::<PyFloat>() {
        return Ok(Num::float(value.extract()?));
    }
    if value.is_exact_instance_of::<PyInt>()
        && let Ok(i) = value.extract::<i64>()
        && (i as f64).abs() < MAX_EXACT_INT
    {
        return Num::from_i64(i).map_err(native_err);
    }
    Err(NativeUnsupported::new_err("number argument"))
}

pub fn nums_to_tuple<'py>(py: Python<'py>, nums: &[Num]) -> PyResult<Bound<'py, PyAny>> {
    Ok(PyTuple::new(py, nums.iter().map(|n| num_to_py(py, *n)))?.into_any())
}

pub fn text_to_py<'py>(py: Python<'py>, text: &PyText) -> Bound<'py, PyAny> {
    match text {
        PyText::Str(s) => PyString::new(py, s).into_any(),
        PyText::Bytes(b) => PyBytes::new(py, b).into_any(),
    }
}

pub fn color_to_py<'py>(py: Python<'py>, color: &Color) -> PyResult<Bound<'py, PyAny>> {
    Ok(match color {
        Color::Gray(n) => num_to_py(py, *n),
        Color::Rgb(c) => nums_to_tuple(py, c)?,
        Color::Cmyk(c) => nums_to_tuple(py, c)?,
        Color::Pattern(name) => PyString::new(py, name).into_any(),
        Color::Uncolored(base, name) => {
            (color_to_py(py, base)?, PyString::new(py, name)).into_pyobject(py)?.into_any()
        }
    })
}

/// The shared `PREDEFINED_COLORSPACE` entry when there is one, as `init_resources` uses.
pub fn color_space_to_py<'py>(py: Python<'py>, cs: &ColorSpace) -> PyResult<Bound<'py, PyAny>> {
    let types = pdfminer(py)?;
    let ncomponents = intern!(py, "ncomponents");
    if let Ok(known) = types.predefined.bind(py).get_item(&*cs.name)
        && known.getattr(ncomponents)?.extract::<i64>()? == cs.ncomponents
    {
        return Ok(known);
    }
    instance(
        types.color_space.bind(py),
        [
            (intern!(py, "name"), PyString::new(py, &cs.name).into_any()),
            (ncomponents, PyInt::new(py, cs.ncomponents).into_any()),
        ],
    )
}

pub fn graphic_state_to_py<'py>(
    py: Python<'py>,
    gs: &GraphicState,
    doc: &Bound<'py, NativeDocument>,
) -> PyResult<Bound<'py, PyAny>> {
    let optional = |o: &Option<Obj>| match o {
        Some(o) => obj_to_py(py, o, doc),
        None => Ok(py.None().into_bound(py)),
    };
    instance(
        pdfminer(py)?.graphic_state.bind(py),
        [
            (intern!(py, "linewidth"), num_to_py(py, gs.linewidth)),
            (intern!(py, "linecap"), optional(&gs.linecap)?),
            (intern!(py, "linejoin"), optional(&gs.linejoin)?),
            (intern!(py, "miterlimit"), optional(&gs.miterlimit)?),
            (intern!(py, "dash"), dash_to_py(py, &gs.dash, doc)?),
            (intern!(py, "intent"), optional(&gs.intent)?),
            (intern!(py, "flatness"), optional(&gs.flatness)?),
            (intern!(py, "scolor"), color_to_py(py, &gs.scolor)?),
            (intern!(py, "scs"), color_space_to_py(py, &gs.scs)?),
            (intern!(py, "ncolor"), color_to_py(py, &gs.ncolor)?),
            (intern!(py, "ncs"), color_space_to_py(py, &gs.ncs)?),
        ],
    )
}

pub fn dash_to_py<'py>(
    py: Python<'py>,
    dash: &Option<(Obj, Obj)>,
    doc: &Bound<'py, NativeDocument>,
) -> PyResult<Bound<'py, PyAny>> {
    Ok(match dash {
        Some((array, phase)) => {
            (obj_to_py(py, array, doc)?, obj_to_py(py, phase, doc)?).into_pyobject(py)?.into_any()
        }
        None => py.None().into_bound(py),
    })
}

/// References become `PDFObjRef`s that resolve through `NativeDocument.getobj`.
pub fn obj_to_py<'py>(
    py: Python<'py>,
    obj: &Obj,
    doc: &Bound<'py, NativeDocument>,
) -> PyResult<Bound<'py, PyAny>> {
    let types = pdfminer(py)?;
    Ok(match obj {
        Obj::Null => py.None().into_bound(py),
        Obj::Bool(b) => PyBool::new(py, *b).to_owned().into_any(),
        Obj::Int(i) => PyInt::new(py, *i).into_any(),
        Obj::Real(r) => PyFloat::new(py, *r).into_any(),
        Obj::Str(s) => PyBytes::new(py, s).into_any(),
        Obj::Name(Name::Str(s)) => types.lit.bind(py).call1((PyString::new(py, s),))?,
        Obj::Name(Name::Bytes(b)) => types.lit.bind(py).call1((PyBytes::new(py, b),))?,
        Obj::Keyword(b) => types.kwd.bind(py).call1((PyBytes::new(py, b),))?,
        Obj::Array(items) => {
            let list = PyList::empty(py);
            for item in items.iter() {
                list.append(obj_to_py(py, item, doc)?)?;
            }
            list.into_any()
        }
        Obj::Dict(d) => dict_to_py(py, d, doc)?.into_any(),
        Obj::Stream(s) => stream_to_py(py, s, doc)?,
        Obj::Ref(id) => instance(
            types.obj_ref.bind(py),
            [
                (intern!(py, "doc"), doc.clone().into_any()),
                (intern!(py, "objid"), PyInt::new(py, *id).into_any()),
            ],
        )?,
    })
}

pub fn dict_to_py<'py>(
    py: Python<'py>,
    dict: &Dict,
    doc: &Bound<'py, NativeDocument>,
) -> PyResult<Bound<'py, PyDict>> {
    let out = PyDict::new(py);
    for (key, value) in &dict.entries {
        out.set_item(PyString::new(py, key), obj_to_py(py, value, doc)?)?;
    }
    Ok(out)
}

/// Indirect streams are cached by object id, so one stream stays one `PDFStream`.
pub fn stream_to_py<'py>(
    py: Python<'py>,
    stream: &Arc<Stream>,
    doc: &Bound<'py, NativeDocument>,
) -> PyResult<Bound<'py, PyAny>> {
    let cache = doc.get().cache.bind(py);
    if let Some(id) = stream.objid
        && let Some(known) = cache.get_item(id)?
    {
        return Ok(known);
    }
    let none = || py.None().into_bound(py);
    let decipher = if stream.encrypted {
        doc.getattr(intern!(py, "_decipher"))?
    } else {
        none()
    };
    let (objid, genno) = match stream.objid {
        Some(id) => (PyInt::new(py, id).into_any(), PyInt::new(py, stream.genno).into_any()),
        None => (none(), none()),
    };
    let out = instance(
        pdfminer(py)?.stream.bind(py),
        [
            (intern!(py, "attrs"), dict_to_py(py, &stream.attrs, doc)?.into_any()),
            (intern!(py, "rawdata"), PyBytes::new(py, &stream.raw).into_any()),
            (intern!(py, "decipher"), decipher),
            (intern!(py, "data"), none()),
            (intern!(py, "objid"), objid),
            (intern!(py, "genno"), genno),
        ],
    )?;
    if let Some(id) = stream.objid {
        cache.set_item(id, &out)?;
    }
    Ok(out)
}
