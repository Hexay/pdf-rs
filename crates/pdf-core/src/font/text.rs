//! `to_unichr` for simple and CID fonts.
use super::encoding::Encoding;
use super::truetype::GidToChar;
use crate::cmap::UnicodeMap;
use crate::error::{PdfError, Result};
use std::sync::Arc;

#[derive(Debug, Default)]
pub enum UnicodeSource {
    #[default]
    None,
    Map(Arc<dyn UnicodeMap>),
    TrueType(GidToChar),
    /// IdentityUnicodeMap: `chr(cid)`
    Identity,
}

#[derive(Debug, Default)]
pub struct TextSource {
    pub unicode: UnicodeSource,
    /// Simple fonts only: `cid2unicode`, tried after the unicode map.
    pub encoding: Option<Encoding>,
}

/// `chr(code)`; a lone surrogate is a valid Python str that Rust cannot hold.
fn chr(code: u32) -> Result<Arc<str>> {
    let c = char::from_u32(code).ok_or(PdfError::Unsupported("lone surrogate in font text"))?;
    Ok(Arc::from(&*c.encode_utf8(&mut [0; 4])))
}

impl TextSource {
    /// Ok(None) is PDFUnicodeNotDefined.
    pub fn to_unichr(&self, cid: i64) -> Result<Option<Arc<str>>> {
        let mapped = match &self.unicode {
            UnicodeSource::None => None,
            UnicodeSource::Map(map) => map.try_get(cid)?,
            UnicodeSource::TrueType(map) => map.get(cid).map(chr).transpose()?,
            UnicodeSource::Identity => {
                let code = u32::try_from(cid).map_err(|_| PdfError::Raises("ValueError"))?;
                Some(chr(code)?)
            }
        };
        Ok(match (mapped, &self.encoding) {
            (None, Some(encoding)) => encoding.get(cid),
            (mapped, _) => mapped,
        })
    }
}
