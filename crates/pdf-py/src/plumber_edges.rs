//! `utils.line_to_edge`, `rect_to_edges` and `curve_to_edges` on lists of object dicts.
use super::dicts::{exact_dict, num, value};
use super::nums::Numbers;
use crate::objects::{native_err, num_from_py, num_to_py};
use pdf_core::num::Num;
use pdf_plumber::chars::check_ints;
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyString, PyTuple};

type Any<'py> = Bound<'py, PyAny>;

fn coord(d: &Bound<'_, PyDict>, key: &Bound<'_, PyString>) -> PyResult<Num> {
    let n = num(d, key)?;
    check_ints(&[n]).map_err(native_err)?;
    Ok(n)
}

#[pyfunction]
fn line_edges<'py>(lines: &Bound<'py, PyList>) -> PyResult<Bound<'py, PyList>> {
    let py = lines.py();
    let out = PyList::empty(py);
    for line in lines.iter() {
        let line = exact_dict(&line)?;
        let horizontal = num(line, intern!(py, "top"))? == num(line, intern!(py, "bottom"))?;
        let edge = line.copy()?;
        edge.set_item(intern!(py, "orientation"), if horizontal { "h" } else { "v" })?;
        out.append(edge)?;
    }
    Ok(out)
}

#[pyfunction]
fn rect_edges<'py>(rects: &Bound<'py, PyList>) -> PyResult<Bound<'py, PyList>> {
    let py = rects.py();
    let out = PyList::empty(py);
    let (object_type, rect_edge) = (intern!(py, "object_type"), intern!(py, "rect_edge"));
    let (width, height) = (intern!(py, "width"), intern!(py, "height"));
    let (x0, x1) = (intern!(py, "x0"), intern!(py, "x1"));
    let (y0, y1) = (intern!(py, "y0"), intern!(py, "y1"));
    let (top, bottom) = (intern!(py, "top"), intern!(py, "bottom"));
    let doctop = intern!(py, "doctop");
    for rect in rects.iter() {
        let rect = exact_dict(&rect)?;
        let tall = coord(rect, height)?;
        let bottom_top = num_to_py(py, coord(rect, top)? + tall);
        let bottom_doctop = num_to_py(py, coord(rect, doctop)? + tall);
        // The keys in the original's order, which counts for those the caller has deleted.
        let edge = |across, items: &[(&Bound<'py, PyString>, Any<'py>)], orientation: &str| {
            let edge = rect.copy()?;
            edge.set_item(object_type, rect_edge)?;
            edge.set_item(across, 0)?;
            for (key, value) in items {
                edge.set_item(key, value)?;
            }
            edge.set_item(intern!(py, "orientation"), PyString::intern(py, orientation))?;
            out.append(edge)
        };
        edge(height, &[(y0, value(rect, y1)?), (bottom, value(rect, top)?)], "h")?;
        let lower = [(y1, value(rect, y0)?), (top, bottom_top), (doctop, bottom_doctop)];
        edge(height, &lower, "h")?;
        edge(width, &[(x1, value(rect, x0)?)], "v")?;
        edge(width, &[(x0, value(rect, x1)?)], "v")?;
    }
    Ok(out)
}

fn point(value: &Any<'_>) -> PyResult<(Num, Num)> {
    let point = value.cast_exact::<PyTuple>()?;
    let xy = (num_from_py(&point.get_item(0)?)?, num_from_py(&point.get_item(1)?)?);
    check_ints(&[xy.0, xy.1]).map_err(native_err)?;
    Ok(xy)
}

#[pyfunction]
fn curve_edges<'py>(curves: &Bound<'py, PyList>) -> PyResult<Bound<'py, PyList>> {
    let py = curves.py();
    let out = PyList::empty(py);
    let edge = PyDict::new(py);
    let orientation = intern!(py, "orientation");
    let keys = ["x0", "x1", "top", "doctop", "bottom", "width", "height"];
    edge.set_item(intern!(py, "object_type"), intern!(py, "curve_edge"))?;
    for key in keys {
        edge.set_item(PyString::intern(py, key), py.None())?;
    }
    edge.set_item(orientation, py.None())?;
    let mut numbers = Numbers::new(py, keys);
    for curve in curves.iter() {
        let curve = exact_dict(&curve)?;
        let pts = value(curve, intern!(py, "pts"))?;
        let pts: Vec<_> =
            pts.cast_exact::<PyList>()?.iter().map(|p| point(&p)).collect::<PyResult<_>>()?;
        if pts.len() < 2 {
            continue;
        }
        let shift = coord(curve, intern!(py, "doctop"))? - coord(curve, intern!(py, "top"))?;
        for pair in pts.windows(2) {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
            let top = ay.min(by);
            numbers.set(
                &edge,
                [ax.min(bx), ax.max(bx), top, top + shift, ay.max(by), (ax - bx).abs(), (ay - by).abs()],
            )?;
            match (ax == bx, ay == by) {
                (true, _) => edge.set_item(orientation, intern!(py, "v"))?,
                (false, true) => edge.set_item(orientation, intern!(py, "h"))?,
                (false, false) => edge.set_item(orientation, py.None())?,
            }
            out.append(edge.copy()?)?;
        }
    }
    Ok(out)
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(line_edges, m)?)?;
    m.add_function(wrap_pyfunction!(rect_edges, m)?)?;
    m.add_function(wrap_pyfunction!(curve_edges, m)?)
}
