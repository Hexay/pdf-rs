//! Python bindings: `pdfminer_rs._native`. See docs/CONTRACT.md.
use pyo3::prelude::*;

mod doc;
mod miner;
mod objects;
mod plumber;

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let unicode = m.py().import("unicodedata")?.getattr("unidata_version")?;
    pdf_core::pycompat::set_unicode_version(&unicode.extract::<String>()?);
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add("NativeUnsupported", m.py().get_type::<objects::NativeUnsupported>())?;
    m.add_class::<doc::NativeDocument>()?;
    miner::register(m)?;
    plumber::register(m)
}
