//! The descriptor part of `PDFFont.__init__`.
use super::PyText;
use super::data::FontMetrics;
use super::values::{num_value, resolved, safe_float};
use crate::document::Document;
use crate::error::{PdfError, Result};
use crate::num::Num;
use crate::object::{Dict, Name, Obj};
use crate::pycompat;

/// Unscaled descriptor values.
pub struct Descriptor {
    pub fontname: PyText,
    pub descent: Num,
    /// None raises TypeError when a glyph falls back to it.
    pub default_width: Option<Num>,
    pub bbox: [Num; 4],
}

impl Descriptor {
    pub fn standard(metrics: &FontMetrics) -> Descriptor {
        Descriptor {
            fontname: PyText::Str(metrics.font_name.into()),
            descent: force_negative(metrics.descent),
            default_width: Some(Num::ZERO),
            bbox: metrics.bbox.map(|n| Num::float(n.v)),
        }
    }

    /// `default_width` is the constructor argument; None or null means /MissingWidth.
    pub fn parse(doc: &Document, d: &Dict, default_width: Option<&Obj>) -> Result<Descriptor> {
        let fontname = match resolved(doc, d.get("FontName"))? {
            None => PyText::Str("unknown".into()),
            Some(Obj::Name(Name::Str(s))) => PyText::Str(s),
            Some(Obj::Name(Name::Bytes(b))) => PyText::Str(pycompat::repr_bytes(&b).into()),
            Some(Obj::Str(b)) => PyText::Bytes(b),
            Some(_) => return Err(PdfError::Unsupported("FontName is not text")),
        };
        // Nothing reads these, but resolving a reference can raise.
        for key in ["Flags", "Ascent", "ItalicAngle", "Leading"] {
            if let Some(Obj::Ref(_)) = d.get(key) {
                resolved(doc, d.get(key))?;
            }
        }
        let descent = force_negative(num_value(doc, d.get("Descent"))?);
        let default_width = match default_width {
            None | Some(Obj::Null) => Some(num_value(doc, d.get("MissingWidth"))?),
            Some(w) => match resolved(doc, Some(w))? {
                Some(w) => w.as_num()?,
                None => None,
            },
        };
        let bbox = parse_bbox(doc, d.get("FontBBox"))?;
        Ok(Descriptor { fontname, descent, default_width, bbox })
    }
}

fn force_negative(descent: Num) -> Num {
    if descent.v > 0.0 { -descent } else { descent }
}

/// `safe_rect_list(resolve_all(x))`, or four float zeros.
fn parse_bbox(doc: &Document, o: Option<&Obj>) -> Result<[Num; 4]> {
    let mut bbox = [Num::float(0.0); 4];
    let Some(o) = o else { return Ok(bbox) };
    let values: [Option<f64>; 4] = match doc.resolve_all(o)? {
        Obj::Array(a) if a.len() >= 4 => std::array::from_fn(|i| safe_float(&a[i])),
        Obj::Str(s) if s.len() >= 4 => std::array::from_fn(|i| Some(f64::from(s[i]))),
        Obj::Dict(d) if d.entries.len() >= 4 => {
            return Err(PdfError::Unsupported("FontBBox is a dictionary"));
        }
        // PDFStream has __getitem__, so iterating it asks for the missing key 0.
        Obj::Stream(_) => return Err(PdfError::Raises("PDFKeyError")),
        _ => return Ok(bbox),
    };
    if let [Some(x0), Some(y0), Some(x1), Some(y1)] = values {
        bbox = [x0, y0, x1, y1].map(Num::float);
    }
    Ok(bbox)
}
