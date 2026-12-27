//! Native entry points behind `pdfminer_rs.pdfminer`.
use crate::doc::{NativeDocument, release_document, run};
use crate::objects::{NativeUnsupported, num_from_py};
use pdf_core::document::Page;
use pdf_core::error::{PdfError, Result};
use pdf_core::num::Num;
use pdf_layout::aggregator::{Options, layout_page, page_text};
use pdf_layout::convert::{self, HtmlOptions};
use pdf_layout::items::{Container, LineItem, LtItem, LtPage};
use pdf_layout::params::LaParams;
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBool, PyBytes, PyString};
use std::borrow::Cow;

mod build;
pub use build::Builder;

/// Stands for `LAParams()` where importing pdfminer for it would dominate the call.
#[pyclass(frozen)]
struct DefaultLaparams;

#[pymethods]
impl DefaultLaparams {
    #[new]
    fn new() -> Self {
        Self
    }
}

/// Exactly an `LAParams` with plain numbers and bools; None stays None.
pub fn laparams_from_py(value: Option<&Bound<'_, PyAny>>) -> PyResult<Option<LaParams>> {
    static CLASS: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
    let Some(value) = value else { return Ok(None) };
    if value.is_exact_instance_of::<DefaultLaparams>() {
        return Ok(Some(LaParams::default()));
    }
    let py = value.py();
    let class = CLASS.get_or_try_init(py, || -> PyResult<_> {
        Ok(py.import("pdfminer.layout")?.getattr("LAParams")?.unbind())
    })?;
    if !value.get_type().is(class) {
        return Err(NativeUnsupported::new_err("LAParams subclass"));
    }
    let number = |name: &Bound<'_, _>| -> PyResult<Num> {
        let n = num_from_py(&value.getattr(name)?)?;
        if n.v.is_finite() { Ok(n) } else { Err(NativeUnsupported::new_err("non-finite LAParams")) }
    };
    let flag = |name: &Bound<'_, _>| -> PyResult<bool> {
        let flag = value.getattr(name)?;
        if !flag.is_exact_instance_of::<PyBool>() {
            return Err(NativeUnsupported::new_err("LAParams flag"));
        }
        flag.extract()
    };
    let boxes_flow = intern!(py, "boxes_flow");
    Ok(Some(LaParams {
        line_overlap: number(intern!(py, "line_overlap"))?,
        char_margin: number(intern!(py, "char_margin"))?,
        line_margin: number(intern!(py, "line_margin"))?,
        word_margin: number(intern!(py, "word_margin"))?,
        boxes_flow: match value.getattr(boxes_flow)?.is_none() {
            true => None,
            false => Some(number(boxes_flow)?),
        },
        detect_vertical: flag(intern!(py, "detect_vertical"))?,
        all_texts: flag(intern!(py, "all_texts"))?,
    }))
}

/// Raises NativeUnsupported before any file is read for parameters `laparams_from_py` declines.
#[pyfunction]
fn check_laparams(laparams: Option<Bound<'_, PyAny>>) -> PyResult<()> {
    laparams_from_py(laparams.as_ref()).map(drop)
}

/// `page.rotate = (page.rotate + rotation) % 360`
fn rotated(page: &Page, rotation: i64) -> Cow<'_, Page> {
    if rotation == 0 {
        return Cow::Borrowed(page);
    }
    let mut page = page.clone();
    page.rotate = (page.rotate + rotation).rem_euclid(360);
    Cow::Owned(page)
}

fn layout(
    py: Python<'_>,
    doc: &NativeDocument,
    pageno: usize,
    rotation: i64,
    pageid: i64,
    opts: &Options,
) -> PyResult<LtPage> {
    let page = rotated(doc.page(pageno)?, rotation);
    run(py, || layout_page(&doc.doc, &mut doc.resources(), &page, pageid, opts))
}

/// (position in `pages`, reason)
type Failure = Option<(usize, String)>;

fn layout_each(
    py: Python<'_>,
    doc: &NativeDocument,
    pages: &[usize],
    rotation: i64,
    laparams: Option<LaParams>,
    work: &mut (dyn FnMut(&Page, i64, &Options) -> Result<()> + Send),
) -> PyResult<Failure> {
    let opts = Options { laparams, text_only: true, ..Options::default() };
    for (i, &pageno) in pages.iter().enumerate() {
        py.check_signals()?;
        let page = rotated(doc.page(pageno)?, rotation);
        let result = run(py, || work(&page, i as i64 + 1, &opts));
        match result {
            Ok(()) => {}
            Err(e) if e.is_instance_of::<NativeUnsupported>(py) => {
                return Ok(Some((i, e.value(py).to_string())));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

/// TextConverter output of `pages` up to the first page the engine cannot do.
#[pyfunction]
fn extract_text(
    py: Python<'_>,
    doc: &Bound<'_, NativeDocument>,
    pages: Vec<usize>,
    laparams: Option<Bound<'_, PyAny>>,
    rotation: i64,
) -> PyResult<(String, Failure)> {
    let laparams = laparams_from_py(laparams.as_ref())?;
    let doc = doc.get();
    let mut out = String::new();
    let failure = layout_each(py, doc, &pages, rotation, laparams, &mut |page, _, opts| {
        page_text(&doc.doc, &mut doc.resources(), page, opts, &mut out)
    })?;
    Ok((out, failure))
}

/// Like `extract_text`, but one string per `write` call the original makes.
#[pyfunction]
fn extract_text_pieces(
    py: Python<'_>,
    doc: &Bound<'_, NativeDocument>,
    pages: Vec<usize>,
    laparams: Option<Bound<'_, PyAny>>,
    rotation: i64,
) -> PyResult<(Vec<String>, Failure)> {
    let laparams = laparams_from_py(laparams.as_ref())?;
    let doc = doc.get();
    let mut out = Vec::new();
    let failure = layout_each(py, doc, &pages, rotation, laparams, &mut |page, pageid, opts| {
        let page = layout_page(&doc.doc, &mut doc.resources(), page, pageid, opts)?;
        let start = out.len();
        let result = text_pieces(&page.body, &mut out);
        if result.is_err() {
            out.truncate(start);
        } else {
            out.push("\x0c".to_owned());
        }
        result
    })?;
    Ok((out, failure))
}

fn text_pieces(body: &Container, out: &mut Vec<String>) -> Result<()> {
    let char = |i: u32| match body.chars.get(i as usize) {
        Some(c) => Ok(c.text.to_string()),
        None => Err(PdfError::Unsupported("char index")),
    };
    let line = |items: &[LineItem], out: &mut Vec<String>| -> Result<()> {
        for item in items {
            out.push(match item {
                LineItem::Char(i) => char(*i)?,
                LineItem::Anno(c) => c.to_string(),
            });
        }
        Ok(())
    };
    for item in &body.items {
        match item {
            LtItem::Char(i) => out.push(char(*i)?),
            LtItem::TextLine(l) => line(&l.items, out)?,
            LtItem::TextBox(b) => {
                for l in &b.lines {
                    line(&l.items, out)?;
                }
                out.push("\n".to_owned());
            }
            LtItem::Figure(f) => text_pieces(&f.body, out)?,
            LtItem::Curve(_) | LtItem::Image(_) => {}
        }
    }
    Ok(())
}

/// The whole html, xml or hocr document: UTF-8 bytes if `encoded`, else str.
#[pyfunction]
#[allow(clippy::too_many_arguments)]
fn extract_markup<'py>(
    py: Python<'py>,
    doc: &Bound<'py, NativeDocument>,
    kind: &str,
    pages: Vec<usize>,
    laparams: Option<Bound<'_, PyAny>>,
    rotation: i64,
    codec: Option<String>,
    scale: Bound<'_, PyAny>,
    layoutmode: String,
    strip_control: bool,
    encoded: bool,
) -> PyResult<Bound<'py, PyAny>> {
    let opts = Options { laparams: laparams_from_py(laparams.as_ref())?, ..Options::default() };
    let mut markup = match kind {
        "html" => {
            let opts = HtmlOptions {
                codec,
                scale: num_from_py(&scale)?,
                fontscale: Num::float(1.0),
                layoutmode,
                showpageno: true,
                pagemargin: 50,
            };
            run(py, || convert::html(&opts))?
        }
        "xml" => convert::xml(codec.as_deref(), strip_control),
        "hocr" => convert::hocr(codec.as_deref()),
        _ => return Err(NativeUnsupported::new_err("output type")),
    };
    let doc = doc.get();
    for (i, &pageno) in pages.iter().enumerate() {
        py.check_signals()?;
        let page = rotated(doc.page(pageno)?, rotation);
        run(py, || {
            let layout = layout_page(&doc.doc, &mut doc.resources(), &page, i as i64 + 1, &opts)?;
            markup.page(&layout)
        })?;
    }
    let text = markup.finish();
    Ok(match encoded {
        true => PyBytes::new(py, text.as_bytes()).into_any(),
        false => PyString::new(py, &text).into_any(),
    })
}

/// One analyzed page as `pdfminer.layout` objects.
#[pyfunction]
fn extract_page<'py>(
    py: Python<'py>,
    doc: &Bound<'py, NativeDocument>,
    pageno: usize,
    pageid: i64,
    laparams: Option<Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let opts = Options { laparams: laparams_from_py(laparams.as_ref())?, ..Options::default() };
    let page = layout(py, doc.get(), pageno, 0, pageid, &opts)?;
    let word_margin = match &laparams {
        Some(l) => l.getattr(intern!(py, "word_margin"))?,
        None => py.None().into_bound(py),
    };
    Builder::page(doc, &page, word_margin)
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<DefaultLaparams>()?;
    m.add_function(wrap_pyfunction!(check_laparams, m)?)?;
    m.add_function(wrap_pyfunction!(extract_text, m)?)?;
    m.add_function(wrap_pyfunction!(extract_text_pieces, m)?)?;
    m.add_function(wrap_pyfunction!(extract_markup, m)?)?;
    m.add_function(wrap_pyfunction!(extract_page, m)?)?;
    m.add_function(wrap_pyfunction!(release_document, m)?)
}
