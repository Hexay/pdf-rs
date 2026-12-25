//! PDFLayoutAnalyzer / PDFPageAggregator: turns device events into an LtPage.
mod device;
mod geometry;
mod marks;
mod path;
mod run;
mod text;

pub use device::Analyzer;

use crate::items::LtPage;
use crate::params::LaParams;
use pdf_core::document::{Document, Page};
use pdf_core::error::Result;
use pdf_core::interp::{ResourceManager, process_page};

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// None skips layout analysis, as `laparams=None` does.
    pub laparams: Option<LaParams>,
    /// Track MCIDs and tags like pdfplumber's PDFPageAggregatorWithMarkedContent.
    pub marks: bool,
    /// TextConverter: ignore paths and images.
    pub text_only: bool,
    /// Fail with Unsupported("char limit") once a page renders more chars than this.
    pub max_chars: Option<u64>,
}

/// What TextConverter writes for one page: `convert::text(&layout_page(..)?, false, out)` without
/// the page in between. `out` is left alone on errors.
pub fn page_text(
    doc: &Document,
    rsrc: &mut ResourceManager,
    page: &Page,
    opts: &Options,
    out: &mut String,
) -> Result<()> {
    let mut device = text::TextAnalyzer::new(opts);
    process_page(doc, rsrc, page, &mut device)?;
    device.finish(out)?;
    out.push('\u{c}');
    Ok(())
}

/// Interpret and (optionally) analyze one page. `pageno` becomes `LtPage::pageid`.
pub fn layout_page(
    doc: &Document,
    rsrc: &mut ResourceManager,
    page: &Page,
    pageno: i64,
    opts: &Options,
) -> Result<LtPage> {
    let mut device = Analyzer::new(pageno, opts);
    process_page(doc, rsrc, page, &mut device)?;
    device.finish()
}
