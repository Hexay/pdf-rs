//! PDFCIDFont.
use super::cache::GlyphCache;
use super::descriptor::Descriptor;
use super::load::{SCALE, descriptor_dict, to_unicode};
use super::text::{TextSource, UnicodeSource};
use super::values::{decode_is_infallible, mentions_identity, resolved, utf8_name};
use super::widths::{Disps, WidthTable, Widths, get_widths, get_widths2};
use super::{Font, MAX_CID, truetype};
use crate::cmap::{self, CMap};
use crate::document::Document;
use crate::error::{PdfError, Result};
use crate::object::{Dict, Obj};
use crate::pycompat;
use std::sync::Arc;

const TYPE_ERROR: PdfError = PdfError::Raises("TypeError");

pub fn cid_font(doc: &Document, spec: &Dict) -> Result<Font> {
    let system_info = match spec.get("CIDSystemInfo") {
        Some(o) => doc.dict_value(o)?,
        None => Arc::default(),
    };
    let registry = latin1(doc, &system_info, "Registry")?;
    let ordering = latin1(doc, &system_info, "Ordering")?;
    let cidcoding = format!("{}-{}", pycompat::strip(&registry), pycompat::strip(&ordering));
    let cmap = cmap_from_spec(spec)?;
    let vertical = cmap.is_vertical();
    let descriptor = descriptor_dict(doc, spec)?;
    let unicode = unicode_source(doc, spec, &descriptor, &ordering, &cidcoding, vertical)?;
    let (widths, disps, default_width) = metrics(doc, spec, vertical)?;
    let parsed = Descriptor::parse(doc, &descriptor, Some(&default_width))?;
    Ok(Font {
        fontname: parsed.fontname,
        vertical,
        multibyte: true,
        descent: parsed.descent * SCALE,
        cmap: Some(cmap),
        text: TextSource { unicode, encoding: None },
        widths: Widths::ByCid(widths),
        default_width: parsed.default_width,
        hscale: SCALE,
        disps,
        glyphs: GlyphCache::new(MAX_CID),
    })
}

/// `resolve1(info.get(key, b"unknown")).decode("latin1")`
fn latin1(doc: &Document, info: &Dict, key: &str) -> Result<String> {
    match resolved(doc, info.get(key))? {
        None => Ok("unknown".into()),
        Some(Obj::Str(b)) => Ok(b.iter().map(|&b| char::from(b)).collect()),
        Some(_) => Err(PdfError::Raises("AttributeError")),
    }
}

/// `get_cmap_from_spec`; every unusable name ends in the empty CMap.
fn cmap_from_spec(spec: &Dict) -> Result<Arc<dyn CMap>> {
    let name = match spec.get("Encoding") {
        None | Some(Obj::Keyword(_)) => None,
        Some(name @ Obj::Name(_)) => utf8_name(name),
        Some(Obj::Dict(d)) => d.get("CMapName").and_then(utf8_name),
        Some(Obj::Stream(strm)) => strm.attrs.get("CMapName").and_then(utf8_name),
        Some(_) => return Err(TYPE_ERROR),
    };
    let name = match name {
        Some("DLIdent-H") => "Identity-H",
        Some("DLIdent-V") => "Identity-V",
        Some(name) => name,
        None => return Ok(cmap::empty_cmap()),
    };
    Ok(cmap::get_cmap(name)?.unwrap_or_else(cmap::empty_cmap))
}

fn unicode_source(
    doc: &Document,
    spec: &Dict,
    descriptor: &Dict,
    ordering: &str,
    cidcoding: &str,
    vertical: bool,
) -> Result<UnicodeSource> {
    let wants_font_file =
        !spec.contains("ToUnicode") && matches!(cidcoding, "Adobe-Identity" | "Adobe-UCS");
    let font_file = match descriptor.get("FontFile2") {
        None => None,
        Some(o) => {
            let strm = doc.stream_value(o)?;
            // The original always decodes the font file, so an error must surface either way.
            if wants_font_file || !decode_is_infallible(doc, &strm)? {
                Some(doc.stream_data(&strm)?)
            } else {
                None
            }
        }
    };
    match spec.get("ToUnicode") {
        Some(Obj::Stream(strm)) => to_unicode(doc, strm),
        Some(name) => {
            let encoding = spec.get("Encoding").ok_or(PdfError::Raises("KeyError"))?;
            let identity = ordering.contains("Identity")
                || mentions_identity(name)?
                || mentions_identity(encoding)?;
            Ok(if identity { UnicodeSource::Identity } else { UnicodeSource::None })
        }
        None if wants_font_file => {
            let map = match font_file {
                Some(data) => truetype::create_unicode_map(&data)?,
                None => None,
            };
            Ok(map.map_or(UnicodeSource::None, UnicodeSource::TrueType))
        }
        None => Ok(match cmap::get_unicode_map(cidcoding, vertical)? {
            Some(map) => UnicodeSource::Map(map),
            None => UnicodeSource::None,
        }),
    }
}

/// Widths, displacements and the unresolved default width.
fn metrics(doc: &Document, spec: &Dict, vertical: bool) -> Result<(WidthTable, Option<Disps>, Obj)> {
    let list = |key: &str| match spec.get(key) {
        Some(o) => doc.list_value(o),
        None => Ok(Arc::default()),
    };
    if !vertical {
        let default_width = spec.get("DW").cloned().unwrap_or(Obj::Int(1000));
        return Ok((get_widths(doc, &list("W")?)?, None, default_width));
    }
    let (widths, mut disps) = get_widths2(doc, &list("W2")?)?;
    let (vy, w) = match resolved(doc, spec.get("DW2"))? {
        None => (Obj::Int(880), Obj::Int(-1000)),
        Some(Obj::Array(a)) => match a.as_slice() {
            [vy, w] => (vy.clone(), w.clone()),
            _ => return Err(PdfError::Raises("ValueError")),
        },
        Some(Obj::Str(s)) => match *s {
            [vy, w] => (Obj::Int(vy.into()), Obj::Int(w.into())),
            _ => return Err(PdfError::Raises("ValueError")),
        },
        Some(Obj::Dict(_)) => return Err(PdfError::Unsupported("DW2 is a dictionary")),
        Some(_) => return Err(TYPE_ERROR),
    };
    disps.set_default(&vy)?;
    Ok((widths, Some(disps), w))
}
