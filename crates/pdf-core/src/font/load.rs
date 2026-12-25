//! `PDFResourceManager.get_font`, PDFSimpleFont, PDFType1Font, PDFTrueTypeFont and PDFType3Font.
use super::cache::GlyphCache;
use super::descriptor::Descriptor;
use super::encoding::Encoding;
use super::text::{TextSource, UnicodeSource};
use super::values::{int_value, utf8_name};
use super::widths::{WidthTable, Widths};
use super::{Font, MAX_SIMPLE_CID, cid, data, type1_header};
use crate::cmap;
use crate::document::Document;
use crate::error::{PdfError, Result};
use crate::num::Num;
use crate::object::{Dict, Obj, Stream};
use std::sync::Arc;

/// Type0 fonts that descend into themselves end in RecursionError.
const MAX_TYPE0_DEPTH: usize = 50;
pub const SCALE: Num = Num::float(0.001);
const KEY_ERROR: PdfError = PdfError::Raises("KeyError");

pub fn get_font(doc: &Document, spec: &Dict, depth: usize) -> Result<Font> {
    match spec.get("Subtype").and_then(utf8_name) {
        Some("Type3") => type3_font(doc, spec),
        Some("CIDFontType0" | "CIDFontType2") => cid::cid_font(doc, spec),
        Some("Type0") => type0_font(doc, spec, depth),
        _ => type1_font(doc, spec),
    }
}

fn type0_font(doc: &Document, spec: &Dict, depth: usize) -> Result<Font> {
    if depth >= MAX_TYPE0_DEPTH {
        return Err(PdfError::Raises("RecursionError"));
    }
    let descendants = doc.list_value(spec.get("DescendantFonts").ok_or(KEY_ERROR)?)?;
    let first = descendants.first().ok_or(PdfError::Raises("AssertionError"))?;
    let mut subspec = Dict::clone(&*doc.dict_value(first)?);
    for key in ["Encoding", "ToUnicode"] {
        if let Some(value) = spec.get(key) {
            subspec.insert(key.into(), doc.resolve1(value)?);
        }
    }
    get_font(doc, &subspec, depth + 1)
}

/// `FileUnicodeMap` filled from a /ToUnicode stream.
pub fn to_unicode(doc: &Document, strm: &Stream) -> Result<UnicodeSource> {
    Ok(UnicodeSource::Map(cmap::parse_to_unicode(&doc.stream_data(strm)?)?))
}

/// PDFSimpleFont's half of `to_unichr`; the caller supplies `cid2unicode`.
fn simple_text(doc: &Document, spec: &Dict) -> Result<TextSource> {
    let encoding = Some(Encoding::from_spec(doc, spec)?);
    let unicode = match spec.get("ToUnicode") {
        Some(o) => match doc.resolve1(o)? {
            Obj::Stream(strm) => to_unicode(doc, &strm)?,
            // stream_value gives an empty stream, hence an empty map.
            _ => UnicodeSource::None,
        },
        None => UnicodeSource::None,
    };
    Ok(TextSource { unicode, encoding })
}

fn simple_font(d: Descriptor, text: TextSource, widths: Widths) -> Font {
    Font {
        fontname: d.fontname,
        vertical: false,
        multibyte: false,
        descent: d.descent * SCALE,
        cmap: None,
        text,
        widths,
        default_width: d.default_width,
        hscale: SCALE,
        disps: None,
        glyphs: GlyphCache::new(MAX_SIMPLE_CID),
    }
}

fn simple_widths(doc: &Document, spec: &Dict) -> Result<Widths> {
    let firstchar = int_value(doc, spec.get("FirstChar"))?;
    Ok(Widths::ByCid(match spec.get("Widths") {
        Some(w) => WidthTable::simple(doc, firstchar, &doc.list_value(w)?)?,
        None => WidthTable::zeros(firstchar),
    }))
}

fn type1_font(doc: &Document, spec: &Dict) -> Result<Font> {
    let basefont = spec.get("BaseFont").and_then(utf8_name);
    if let Some(metrics) = basefont.and_then(data::standard_metrics) {
        let text = simple_text(doc, spec)?;
        return Ok(simple_font(Descriptor::standard(metrics), text, Widths::ByText(metrics)));
    }
    let descriptor = descriptor_dict(doc, spec)?;
    let widths = simple_widths(doc, spec)?;
    let mut text = simple_text(doc, spec)?;
    let parsed = Descriptor::parse(doc, &descriptor, None)?;
    if !spec.contains("Encoding") {
        if let Some(fontfile) = descriptor.get("FontFile") {
            text.encoding = Some(font_file_encoding(doc, fontfile)?);
        }
    }
    Ok(simple_font(parsed, text, widths))
}

pub fn descriptor_dict(doc: &Document, spec: &Dict) -> Result<Arc<Dict>> {
    match spec.get("FontDescriptor") {
        Some(d) => doc.dict_value(d),
        None => Ok(Arc::default()),
    }
}

fn font_file_encoding(doc: &Document, fontfile: &Obj) -> Result<Encoding> {
    let fontfile = doc.stream_value(fontfile)?;
    let length1 = fontfile.attrs.get("Length1").ok_or(PdfError::Raises("PDFKeyError"))?;
    let length1 = doc.int_value(length1)?;
    let data = doc.stream_data(&fontfile)?;
    type1_header::parse_encoding(slice_to(&data, length1))
}

/// `data[:end]`
fn slice_to(data: &[u8], end: i64) -> &[u8] {
    let len = data.len();
    let distance = usize::try_from(end.unsigned_abs()).unwrap_or(usize::MAX);
    if end < 0 { &data[..len.saturating_sub(distance)] } else { &data[..len.min(distance)] }
}

fn type3_font(doc: &Document, spec: &Dict) -> Result<Font> {
    let widths = simple_widths(doc, spec)?;
    let descriptor = if spec.contains("FontDescriptor") {
        descriptor_dict(doc, spec)?
    } else {
        let bbox = spec.get("FontBBox").ok_or(KEY_ERROR)?;
        Arc::new(Dict { entries: vec![("FontBBox".into(), bbox.clone())] })
    };
    let text = simple_text(doc, spec)?;
    let parsed = Descriptor::parse(doc, &descriptor, None)?;
    let (hscale, vscale) = match spec.get("FontMatrix") {
        Some(m) => type3_scales(&doc.list_value(m)?)?,
        None => return Err(PdfError::Raises("ValueError")),
    };
    // The bounding box replaces the descriptor's /Descent and may be positive.
    let descent = (parsed.bbox[1] * vscale).check()?;
    Ok(Font { descent, hscale, ..simple_font(parsed, text, widths) })
}

/// `apply_matrix_norm(matrix, (1, 1))`
fn type3_scales(matrix: &[Obj]) -> Result<(Num, Num)> {
    if matrix.len() != 6 {
        return Err(PdfError::Raises("ValueError"));
    }
    let mut m = [Num::ZERO; 4];
    for (slot, o) in m.iter_mut().zip(matrix) {
        *slot = match (o.as_num()?, o) {
            (Some(n), _) => n,
            // b"x" * 1 is valid Python.
            (None, Obj::Str(_) | Obj::Array(_)) => {
                return Err(PdfError::Unsupported("FontMatrix holds strings or arrays"));
            }
            _ => return Err(PdfError::Raises("TypeError")),
        };
    }
    let [a, b, c, d] = m;
    let one = Num::ONE;
    Ok(((a * one + c * one).check()?, (b * one + d * one).check()?))
}
