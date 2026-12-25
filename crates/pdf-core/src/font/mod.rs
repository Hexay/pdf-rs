//! pdffont.py. Encodings, the glyph list and AFM metrics live in `font::data`.
//!
//! Glyphs are computed on first use and cached per font, so an error that the original raises only
//! when a glyph is shown (for example a non-numeric /DW) stays tied to that glyph.
use crate::cmap::CMap;
use crate::document::Document;
use crate::error::{PdfError, Result};
use crate::num::Num;
use crate::object::Dict;
use std::sync::Arc;

mod cache;
mod cid;
pub mod data;
mod descriptor;
mod encoding;
mod load;
mod text;
pub mod truetype;
mod type1_header;
mod values;
mod widths;

use cache::GlyphCache;
use text::TextSource;
use widths::{Disps, Widths};

/// Highest cid any CMap can produce: identity maps read two bytes and the embedded CMaps stay
/// below it.
const MAX_CID: i64 = 0xFFFF;
const MAX_SIMPLE_CID: i64 = 0xFF;

/// `font.fontname`: stays bytes when the PDF used a string instead of a name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PyText {
    Str(Arc<str>),
    Bytes(Arc<[u8]>),
}

/// Everything `render_char` needs for one cid; resolved once per font and cid.
#[derive(Debug, Clone)]
pub struct Glyph {
    /// None is PDFUnicodeNotDefined; the device substitutes "(cid:N)".
    pub text: Option<Arc<str>>,
    /// `font.char_width(cid)`
    pub width: Num,
    /// `font.char_disp(cid)` for vertical fonts: (vx or None, vy).
    pub disp: Option<(Option<Num>, Num)>,
}

#[derive(Debug)]
pub struct Font {
    pub fontname: PyText,
    pub vertical: bool,
    pub multibyte: bool,
    /// `font.get_descent()`
    pub descent: Num,
    /// None maps every byte to itself (simple fonts).
    cmap: Option<Arc<dyn CMap>>,
    text: TextSource,
    widths: Widths,
    /// None raises TypeError when used.
    default_width: Option<Num>,
    hscale: Num,
    disps: Option<Disps>,
    glyphs: GlyphCache,
}

/// Pages may be laid out on several threads with one font cache.
const _: () = {
    const fn shared<T: Send + Sync>() {}
    shared::<Font>()
};

impl Font {
    /// `PDFResourceManager.get_font` without its cache.
    pub fn load(doc: &Document, spec: &Dict) -> Result<Font> {
        load::get_font(doc, spec, 0)
    }

    /// A font with a fixed glyph set and one-byte codes, for testing devices without a document.
    pub fn from_glyphs(
        fontname: PyText,
        vertical: bool,
        multibyte: bool,
        descent: Num,
        glyphs: impl IntoIterator<Item = (u16, Glyph)>,
    ) -> Font {
        let cache = GlyphCache::new(MAX_CID);
        for (cid, glyph) in glyphs {
            cache.insert(cid as usize, glyph);
        }
        Font {
            fontname,
            vertical,
            multibyte,
            descent,
            cmap: None,
            text: TextSource::default(),
            widths: Widths::default(),
            default_width: None,
            hscale: Num::float(0.001),
            disps: None,
            glyphs: cache,
        }
    }

    pub fn decode(&self, bytes: &[u8], out: &mut Vec<i64>) -> Result<()> {
        match &self.cmap {
            Some(cmap) => cmap.decode(bytes, out),
            None => {
                out.extend(bytes.iter().map(|&b| i64::from(b)));
                Ok(())
            }
        }
    }

    pub fn glyph(&self, cid: i64) -> Result<Glyph> {
        self.glyph_ref(cid).cloned()
    }

    /// `glyph` without touching the reference count of its text; use this on hot paths.
    #[inline]
    pub fn glyph_ref(&self, cid: i64) -> Result<&Glyph> {
        let slot = self.glyphs.slot(cid).ok_or(PdfError::Unsupported("cid out of range"))?;
        match slot.get() {
            Some(glyph) => Ok(glyph),
            None => {
                let glyph = self.compute_glyph(cid)?;
                Ok(slot.get_or_init(|| glyph))
            }
        }
    }

    #[cold]
    fn compute_glyph(&self, cid: i64) -> Result<Glyph> {
        let text = self.text.to_unichr(cid)?;
        let width = match self.widths.get(cid, text.as_deref()) {
            Some(w) => Num::float(w) * self.hscale,
            None => self.default_width.ok_or(PdfError::Raises("TypeError"))? * self.hscale,
        };
        let disp = match &self.disps {
            Some(disps) => Some(disps.get(cid)?),
            None => None,
        };
        Ok(Glyph { text, width: width.check()?, disp })
    }
}
