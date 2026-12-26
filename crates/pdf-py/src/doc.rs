//! `NativeDocument`: a parsed document shared by the pdfminer and pdfplumber bindings.
use crate::objects::{NativeUnsupported, native_err, obj_to_py};
use pdf_core::document::{Document, Page};
use pdf_core::error::Result;
use pdf_core::interp::ResourceManager;
use pdf_core::object::Obj;
use pyo3::exceptions::PyAttributeError;
use pyo3::gc::{PyTraverseError, PyVisit};
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyString};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

mod release;
pub use release::release_document;

/// Also stands in for `PDFDocument` as `PDFObjRef.doc`: attributes it does not have itself come
/// from the original document, which is opened on first need.
#[pyclass(frozen, weakref, module = "pdfminer_rs._native")]
pub struct NativeDocument {
    pub doc: Arc<Document>,
    pub pages: Arc<Vec<Page>>,
    pub rsrc: Mutex<ResourceManager>,
    password: String,
    caching: bool,
    /// Object id -> converted object; ORIGINAL -> the pdfminer PDFDocument.
    pub(crate) cache: Py<PyDict>,
}

const ORIGINAL: &str = "original";

/// Run native work without the GIL. A panic is a bug, but must still end in the fallback.
pub fn run<T: Send>(py: Python<'_>, work: impl FnOnce() -> Result<T> + Send) -> PyResult<T> {
    match py.detach(|| catch_unwind(AssertUnwindSafe(work))) {
        Ok(result) => result.map_err(native_err),
        Err(_) => Err(NativeUnsupported::new_err("panic")),
    }
}

impl NativeDocument {
    pub fn resources(&self) -> MutexGuard<'_, ResourceManager> {
        self.rsrc.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn page(&self, pageno: usize) -> PyResult<&Page> {
        self.pages.get(pageno).ok_or_else(|| NativeUnsupported::new_err("page index"))
    }

    fn original<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let cache = self.cache.bind(py);
        if let Some(doc) = cache.get_item(ORIGINAL)? {
            return Ok(doc);
        }
        let file = py.import("io")?.getattr("BytesIO")?.call1((PyBytes::new(py, &self.doc.data),))?;
        let parser = py.import("pdfminer.pdfparser")?.getattr("PDFParser")?.call1((file,))?;
        let doc = py
            .import("pdfminer.pdfdocument")?
            .getattr("PDFDocument")?
            .call1((parser, &self.password, self.caching))?;
        cache.set_item(ORIGINAL, &doc)?;
        Ok(doc)
    }
}

#[pymethods]
impl NativeDocument {
    #[new]
    #[pyo3(signature = (data, password, caching = true))]
    fn new(data: &Bound<'_, PyBytes>, password: &Bound<'_, PyString>, caching: bool) -> PyResult<Self> {
        let py = data.py();
        let password = password
            .to_str()
            .map_err(|_| NativeUnsupported::new_err("password is not valid UTF-8"))?
            .to_owned();
        let bytes = data.as_bytes();
        let (doc, pages) = run(py, || {
            let doc = Document::open(Arc::from(bytes), &password)?;
            let pages = doc.pages()?;
            Ok((doc, pages))
        })?;
        Ok(NativeDocument {
            doc: Arc::new(doc),
            pages: Arc::new(pages),
            rsrc: Mutex::new(ResourceManager { caching, ..Default::default() }),
            password,
            caching,
            cache: PyDict::new(py).unbind(),
        })
    }

    #[getter]
    fn page_count(&self) -> usize {
        self.pages.len()
    }

    #[getter]
    fn is_extractable(&self) -> bool {
        self.doc.is_extractable
    }

    /// `PDFDocument.getobj`.
    fn getobj<'py>(slf: &Bound<'py, Self>, objid: i64) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let this = slf.get();
        let cache = this.cache.bind(py);
        if let Some(known) = cache.get_item(objid)? {
            return Ok(known);
        }
        let obj = match run(py, || this.doc.get_object(objid)) {
            // Null also stands for a missing object, where the original raises PDFObjectNotFound.
            Ok(Obj::Null) | Err(_) => this.original(py)?.call_method1(intern!(py, "getobj"), (objid,))?,
            Ok(obj) => obj_to_py(py, &obj, slf)?,
        };
        cache.set_item(objid, &obj)?;
        Ok(obj)
    }

    /// `PDFStream.decipher` of encrypted streams.
    #[pyo3(signature = (objid, genno, data, attrs = None))]
    fn _decipher<'py>(
        &self,
        py: Python<'py>,
        objid: Bound<'py, PyAny>,
        genno: Bound<'py, PyAny>,
        data: Bound<'py, PyAny>,
        attrs: Option<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        self.original(py)?.call_method1(intern!(py, "decipher"), (objid, genno, data, attrs))
    }

    fn __getattr__<'py>(&self, name: &Bound<'py, PyString>) -> PyResult<Bound<'py, PyAny>> {
        if name.to_str()?.starts_with("__") {
            return Err(PyAttributeError::new_err(name.clone().unbind()));
        }
        self.original(name.py())?.getattr(name)
    }

    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let this = slf.get();
        let args = (PyBytes::new(py, &this.doc.data), &this.password, this.caching);
        Ok((slf.get_type(), args).into_pyobject(py)?.into_any())
    }

    fn __traverse__(&self, visit: PyVisit<'_>) -> std::result::Result<(), PyTraverseError> {
        visit.call(&self.cache)
    }
}
