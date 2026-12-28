//! Bindings for `pdfminer_rs.pdfplumber` and `pdfminer_rs.markitdown`.
//!
//! A page's native layout lives in an `ObjectSet`. Text functions take `Chars`, which come either
//! from an `ObjectSet` or from char dicts the caller may have changed.
use crate::doc::{NativeDocument, run};
use crate::miner::laparams_from_py;
use crate::objects::{NativeUnsupported, dict_to_py, num_from_py, obj_to_py};
use pdf_core::object::Obj;
use pdf_layout::aggregator::{Options, layout_page};
use pdf_layout::{analysis, convert};
use pdf_plumber::chars::PageGeometry;
use pyo3::IntoPyObjectExt;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList};

#[path = "plumber_build.rs"]
mod build;
#[path = "plumber_chars.rs"]
mod chars;
#[path = "plumber_dicts.rs"]
mod dicts;
#[path = "plumber_edges.rs"]
mod edges;
#[path = "plumber_image.rs"]
mod image;
#[path = "plumber_items.rs"]
mod items;
#[path = "plumber_lists.rs"]
mod lists;
#[path = "plumber_map.rs"]
mod map;
#[path = "plumber_nums.rs"]
mod nums;
#[path = "plumber_opts.rs"]
mod opts;
#[path = "plumber_set.rs"]
mod set;
#[path = "plumber_table.rs"]
mod table;
#[path = "plumber_text.rs"]
mod text;

use items::Root;
use set::ObjectSet;

/// Lay out page `index`. `geometry` is (page height, mediabox x0, mediabox top, initial doctop);
/// `normalize` maps a char's text to its unicode-normalised form.
#[pyfunction]
#[allow(clippy::too_many_arguments)]
fn plumber_layout(
    py: Python<'_>,
    doc: &Bound<'_, NativeDocument>,
    index: usize,
    pageno: i64,
    laparams: Option<Bound<'_, PyAny>>,
    geometry: [Bound<'_, PyAny>; 4],
    normalize: Option<Bound<'_, PyAny>>,
    max_chars: Option<u64>,
) -> PyResult<ObjectSet> {
    let this = doc.get();
    let opts = Options {
        laparams: laparams_from_py(laparams.as_ref())?,
        marks: true,
        text_only: false,
        max_chars,
    };
    let [height, mb_x0, mb_top, initial_doctop] = &geometry;
    let geometry = PageGeometry {
        height: num_from_py(height)?,
        mb_x0: num_from_py(mb_x0)?,
        mb_top: num_from_py(mb_top)?,
        initial_doctop: num_from_py(initial_doctop)?,
    };
    let page = this.page(index)?;
    let mut set = run(py, || {
        let page = layout_page(&this.doc, &mut this.resources(), page, pageno, &opts)?;
        Ok(ObjectSet::new(Root { page, geometry, containers: opts.laparams.is_some() }))
    })?;
    if let Some(normalize) = normalize {
        set.normalize(&normalize)?;
    }
    Ok(set)
}

const PAGE_BOXES: [&str; 6] = ["Rotate", "MediaBox", "CropBox", "TrimBox", "BleedBox", "ArtBox"];

/// The page attributes `Page.__init__` reads, unresolved as in `PDFPage.attrs`.
#[pyfunction]
fn page_boxes<'py>(doc: &Bound<'py, NativeDocument>, index: usize) -> PyResult<Bound<'py, PyDict>> {
    let py = doc.py();
    let page = doc.get().page(index)?;
    let out = PyDict::new(py);
    for key in PAGE_BOXES {
        if let Some(value) = page.attrs.get(key) {
            out.set_item(key, obj_to_py(py, value, doc)?)?;
        }
    }
    Ok(out)
}

/// A number or a list of numbers, without the import of pdfminer that `obj_to_py` needs.
fn numbers_to_py<'py>(py: Python<'py>, value: &Obj) -> PyResult<Bound<'py, PyAny>> {
    match value {
        Obj::Int(n) => n.into_bound_py_any(py),
        Obj::Real(n) => n.into_bound_py_any(py),
        Obj::Array(items) => {
            let items: PyResult<Vec<_>> = items.iter().map(|v| numbers_to_py(py, v)).collect();
            items?.into_bound_py_any(py)
        }
        _ => Err(NativeUnsupported::new_err("page attribute")),
    }
}

/// `page_boxes` with every reference resolved, if all of it is numbers.
#[pyfunction]
fn resolved_boxes<'py>(
    doc: &Bound<'py, NativeDocument>,
    index: usize,
) -> PyResult<Bound<'py, PyDict>> {
    let py = doc.py();
    let this = doc.get();
    let page = this.page(index)?;
    let out = PyDict::new(py);
    for key in PAGE_BOXES {
        if let Some(value) = page.attrs.get(key) {
            let value = run(py, || this.doc.resolve_all(value))?;
            out.set_item(key, numbers_to_py(py, &value)?)?;
        }
    }
    Ok(out)
}

/// Whether the metadata holds nothing but scalars, which pdfplumber decodes without fail.
#[pyfunction]
fn plain_info(doc: &Bound<'_, NativeDocument>) -> PyResult<bool> {
    let document = &doc.get().doc;
    run(doc.py(), || {
        for (_, value) in document.info.iter().flat_map(|info| &info.entries) {
            match document.resolve1(value)? {
                Obj::Array(_) | Obj::Dict(_) | Obj::Stream(_) | Obj::Ref(_) => return Ok(false),
                _ => {}
            }
        }
        Ok(true)
    })
}

/// `PDFPage.annots`
#[pyfunction]
fn page_annots<'py>(doc: &Bound<'py, NativeDocument>, index: usize) -> PyResult<Bound<'py, PyAny>> {
    match doc.get().page(index)?.attrs.get("Annots") {
        Some(annots) => obj_to_py(doc.py(), annots, doc),
        None => Ok(doc.py().None().into_bound(doc.py())),
    }
}

/// `PDFDocument.info`
#[pyfunction]
fn document_info<'py>(doc: &Bound<'py, NativeDocument>) -> PyResult<Bound<'py, PyList>> {
    let py = doc.py();
    let out = PyList::empty(py);
    for info in &doc.get().doc.info {
        out.append(dict_to_py(py, info, doc)?)?;
    }
    Ok(out)
}

#[pyfunction]
fn document_bytes<'py>(doc: &Bound<'py, NativeDocument>) -> Bound<'py, PyBytes> {
    PyBytes::new(doc.py(), &doc.get().doc.data)
}

/// pdfminer's TextConverter output for a page laid out by `plumber_layout` without LAParams.
#[pyfunction]
fn converter_text(py: Python<'_>, set: &ObjectSet, laparams: Bound<'_, PyAny>) -> PyResult<String> {
    let laparams = laparams_from_py(Some(&laparams))?.unwrap_or_default();
    run(py, || {
        let mut page = set.root.page.clone();
        analysis::analyze(&mut page.body, &page.bbox, &laparams)?;
        let mut out = String::new();
        convert::text(&page, false, &mut out)?;
        Ok(out)
    })
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<ObjectSet>()?;
    m.add_function(wrap_pyfunction!(plumber_layout, m)?)?;
    m.add_function(wrap_pyfunction!(page_boxes, m)?)?;
    m.add_function(wrap_pyfunction!(resolved_boxes, m)?)?;
    m.add_function(wrap_pyfunction!(plain_info, m)?)?;
    m.add_function(wrap_pyfunction!(page_annots, m)?)?;
    m.add_function(wrap_pyfunction!(document_info, m)?)?;
    m.add_function(wrap_pyfunction!(document_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(converter_text, m)?)?;
    dicts::register(m)?;
    edges::register(m)?;
    text::register(m)?;
    map::register(m)?;
    table::register(m)
}
