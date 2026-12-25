//! Table finding and `Table.extract`.
use super::dicts::edges_from_dicts;
use super::opts::{ExtractOpts, WordOpts, table_settings};
use super::items::{Item, Kind};
use super::set::{ObjectSet, rect_from_py};
use super::text::Chars;
use crate::doc::run;
use crate::objects::nums_to_tuple;
use pdf_core::num::{Point, Rect};
use pdf_core::pycompat::{SumMode, py_sum_as};
use pdf_plumber::table::{self, Edge, Shape, SumFn};
use pdf_plumber::text;
use pyo3::prelude::*;
use pyo3::types::PyList;

type Any<'py> = Bound<'py, PyAny>;

/// `page.edges`, from the untouched layout or from the caller's edge dicts.
#[derive(FromPyObject)]
enum PageEdges<'py> {
    Native(PyRef<'py, ObjectSet>),
    Dicts(Bound<'py, PyList>),
}

fn native_edges(set: &ObjectSet) -> Vec<Edge> {
    let shapes = |kind: Kind| -> Vec<Shape> {
        let of_kind = set.shapes.iter().filter(|s| s.kind == kind);
        of_kind
            .map(|s| {
                let [x0, top, x1, bottom] = s.geo.bbox;
                Shape { x0, x1, top, bottom, width: s.geo.width, height: s.geo.height }
            })
            .collect()
    };
    let items = set.root.items();
    let mut curves: Vec<Vec<Point>> = Vec::new();
    for s in set.shapes.iter().filter(|s| s.kind == Kind::Curve) {
        if let Some(Item::Curve(c)) = items.get(s.at.item as usize) {
            curves.push(c.pts.iter().map(|p| set.root.point(*p)).collect());
        }
    }
    table::page_edges(&shapes(Kind::Line), &shapes(Kind::Rect), &curves)
}

/// `[t.cells for t in TableFinder(page, settings).tables]`
#[pyfunction]
fn find_tables<'py>(
    py: Python<'py>,
    page_edges: Option<PageEdges<'py>>,
    words: Option<(PyRef<'py, Chars>, PyRef<'py, WordOpts>)>,
    explicit_v: Bound<'py, PyList>,
    explicit_h: Bound<'py, PyList>,
    settings: &Any<'py>,
) -> PyResult<Bound<'py, PyList>> {
    let sum: SumFn = match SumMode::for_minor(py.version_info().minor) {
        SumMode::Plain => |xs, _| py_sum_as(xs.iter().copied(), SumMode::Plain),
        SumMode::CompensateFloats => |xs, _| py_sum_as(xs.iter().copied(), SumMode::CompensateFloats),
        SumMode::CompensateAll => |xs, _| py_sum_as(xs.iter().copied(), SumMode::CompensateAll),
    };
    let settings = table_settings(settings)?;
    let explicit_v = edges_from_dicts(&explicit_v, true)?;
    let explicit_h = edges_from_dicts(&explicit_h, true)?;
    let dict_edges = match &page_edges {
        Some(PageEdges::Dicts(d)) => Some(edges_from_dicts(d, false)?),
        _ => None,
    };
    let set = match &page_edges {
        Some(PageEdges::Native(set)) => Some(&**set),
        _ => None,
    };
    let words = words.as_ref().map(|(chars, opts)| (&chars.chars, &opts.0));
    let tables = run(py, || {
        let edges = dict_edges.or_else(|| set.map(native_edges)).unwrap_or_default();
        let words = match words {
            Some((chars, opts)) => text::extract_words(chars, opts)?,
            None => Vec::new(),
        };
        let found = table::find_tables_with(
            &edges,
            &words,
            &explicit_v,
            &explicit_h,
            &settings,
            true,
            sum,
        )?;
        Ok(found.tables)
    })?;
    let out = PyList::empty(py);
    for cells in &tables {
        let cells = cells.iter().map(|c| nums_to_tuple(py, c)).collect::<PyResult<Vec<_>>>()?;
        out.append(PyList::new(py, cells)?)?;
    }
    Ok(out)
}

/// `Table.extract`
#[pyfunction]
fn extract_table(
    py: Python<'_>,
    cells: Vec<Any<'_>>,
    chars: &Chars,
    opts: &ExtractOpts,
) -> PyResult<Vec<Vec<Option<String>>>> {
    let cells: Vec<Rect> = cells.iter().map(rect_from_py).collect::<PyResult<_>>()?;
    run(py, || table::extract_table(&cells, &chars.chars, &opts.0))
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(find_tables, m)?)?;
    m.add_function(wrap_pyfunction!(extract_table, m)?)
}
