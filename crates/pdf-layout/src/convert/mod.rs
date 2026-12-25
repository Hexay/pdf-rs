//! converter.py output formats.
use crate::items::LtPage;
use pdf_core::error::Result;
use pdf_core::num::Num;

mod text;
pub use text::text;

#[derive(Debug, Clone)]
pub struct HtmlOptions {
    pub codec: Option<String>,
    pub scale: Num,
    pub fontscale: Num,
    pub layoutmode: String,
    pub showpageno: bool,
    pub pagemargin: i64,
}

/// Writes a document page by page, so that no layout has to be kept.
pub trait Markup: Send {
    fn page(&mut self, page: &LtPage) -> Result<()>;
    /// The whole document including header and footer, before encoding to `codec`.
    fn finish(self: Box<Self>) -> String;
}

// The original encodes every `write` separately, so codecs with a BOM or shift state (utf-16,
// utf-8-sig, utf-7, iso-2022-*) cannot be applied to the whole document.
pub fn html(opts: &HtmlOptions) -> Result<Box<dyn Markup>> {
    Ok(Box::new(html::Writer::new(opts)?))
}
pub fn xml(codec: Option<&str>, stripcontrol: bool) -> Box<dyn Markup> {
    Box::new(xml::Writer::new(codec, stripcontrol))
}
pub fn hocr(codec: Option<&str>) -> Box<dyn Markup> {
    Box::new(hocr::Writer::new(codec))
}

pub mod fmt;
mod hocr;
mod html;
mod xml;

use crate::items::{Container, LtChar};
use pdf_core::error::PdfError;
use pdf_core::num::Rect;

/// Deeper trees hit Python's recursion limit while the original builds them.
const MAX_DEPTH: usize = 500;

fn char_at(owner: &Container, index: u32) -> Result<&LtChar> {
    owner.chars.get(index as usize).ok_or(PdfError::Unsupported("char index"))
}

/// `(item.width, item.height)`
fn size_of(b: &Rect) -> Result<(Num, Num)> {
    Ok(((b[2] - b[0]).check()?, (b[3] - b[1]).check()?))
}
