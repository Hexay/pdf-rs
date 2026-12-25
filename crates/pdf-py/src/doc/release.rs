//! Frees a finished document without waiting for the garbage collector.
//!
//! Cached streams refer back to the document through their `PDFObjRef`s. The collector sees a
//! handful of small objects there, not the megabytes behind them, and may take many documents to
//! run. Breaking the cycle is safe once every reference to the document comes from its own cache.
use super::{NativeDocument, ORIGINAL};
use crate::objects::pdfminer;
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

const MAX_DEPTH: usize = 100;

struct Census<'a, 'py> {
    doc: &'a Bound<'py, NativeDocument>,
    getrefcount: Bound<'py, PyAny>,
    /// What `getrefcount` returns for an object nobody else refers to.
    unowned: isize,
    from_cache: isize,
}

impl<'py> Census<'_, 'py> {
    /// References other than the caller's own.
    fn owners(&self, obj: &Bound<'py, PyAny>) -> PyResult<isize> {
        Ok(self.getrefcount.call1((obj,))?.extract::<isize>()? - self.unowned - 1)
    }

    /// Counts the references to the document below an object with one owner in the cache. False
    /// if something else holds a part of it.
    fn visit(&mut self, obj: &Bound<'py, PyAny>, depth: usize) -> PyResult<bool> {
        let py = obj.py();
        let types = pdfminer(py)?;
        let children: Vec<_> = if let Ok(list) = obj.cast_exact::<PyList>() {
            list.iter().collect()
        } else if let Ok(dict) = obj.cast_exact::<PyDict>() {
            dict.iter().map(|(_, value)| value).collect()
        } else if obj.get_type().is(&types.obj_ref) {
            self.from_cache += obj.getattr(intern!(py, "doc"))?.is(self.doc) as isize;
            vec![]
        } else if obj.get_type().is(&types.stream) {
            // `decipher` of an encrypted stream is bound to the document.
            self.from_cache += !obj.getattr(intern!(py, "decipher"))?.is_none() as isize;
            vec![obj.getattr(intern!(py, "attrs"))?]
        } else {
            return Ok(true);
        };
        if self.owners(obj)? != 1 || depth == MAX_DEPTH {
            return Ok(false);
        }
        for child in &children {
            if !self.visit(child, depth + 1)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// True when the document behind the weak reference is gone or going.
#[pyfunction]
pub fn release_document(reference: &Bound<'_, PyAny>) -> PyResult<bool> {
    let py = reference.py();
    let doc = reference.call0()?;
    if doc.is_none() {
        return Ok(true);
    }
    let doc = doc.cast_into::<NativeDocument>()?;
    let getrefcount = py.import("sys")?.getattr("getrefcount")?;
    let unowned = getrefcount.call1((PyList::empty(py),))?.extract()?;
    let mut census = Census { doc: &doc, getrefcount, unowned, from_cache: 0 };
    let cache = doc.get().cache.bind(py);
    for (key, value) in cache.iter() {
        // An error means that the caller changed the object.
        if !key.eq(ORIGINAL)? && !census.visit(&value, 0).unwrap_or(false) {
            return Ok(false);
        }
    }
    let unused = census.owners(doc.as_any())? == census.from_cache;
    if unused {
        cache.clear();
    }
    Ok(unused)
}
