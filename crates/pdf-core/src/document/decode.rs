//! `PDFStream.get_data`, `get_filters` and `decode`.
use super::store::{Ctx, TYPE_ERROR};
use super::value::truthy;
use crate::error::{PdfError, Result};
use crate::filters::{self, CcittParams};
use crate::object::{Dict, Name, Obj, Stream};
use std::borrow::Cow;
use std::sync::Arc;

const NOT_IMPLEMENTED: PdfError = PdfError::Raises("PDFNotImplementedError");

impl Ctx<'_> {
    pub fn stream_data(&self, s: &Stream) -> Result<Arc<[u8]>> {
        if let Some(done) = s.decoded.get() {
            return done.clone();
        }
        // Not get_or_init: decoding can come back to this stream through /Filter references.
        let data = self.decode(s);
        s.decoded.get_or_init(|| data).clone()
    }

    fn decode(&self, s: &Stream) -> Result<Arc<[u8]>> {
        let mut data = Cow::Borrowed(&s.raw[..]);
        if let (true, Some(handler)) = (s.encrypted, &self.store.handler) {
            let objid = s.objid.ok_or(PdfError::Raises("AssertionError"))?;
            data = handler.decrypt(objid, s.genno, &s.raw, Some(&s.attrs))?;
        }
        for (filter, params) in self.filters(&s.attrs)? {
            if let Some(out) = apply_filter(&filter, &params, &data)? {
                data = Cow::Owned(out);
            }
            if let Some(out) = self.apply_predictor(&params, &data)? {
                data = Cow::Owned(out);
            }
        }
        Ok(match data {
            Cow::Borrowed(_) => s.raw.clone(),
            Cow::Owned(out) => out.into(),
        })
    }

    fn filters(&self, attrs: &Dict) -> Result<Vec<(Obj, Obj)>> {
        let resolve = |keys: &[&str]| attrs.get_any(keys).map(|o| self.resolve1(o)).transpose();
        let filters = resolve(&["F", "Filter"])?;
        let params = resolve(&["DP", "DecodeParms", "FDecodeParms"])?;
        let filters = match filters {
            Some(f) if truthy(&f) => f,
            _ => return Ok(Vec::new()),
        };
        let filters = match &filters {
            Obj::Array(a) => &a[..],
            single => std::slice::from_ref(single),
        };
        let default = Obj::Dict(Arc::default());
        let params = params.unwrap_or(default);
        let mut out = Vec::with_capacity(filters.len());
        for (i, filter) in filters.iter().enumerate() {
            let param = match &params {
                // zip() stops at the shorter list, but every filter is still resolved.
                Obj::Array(a) => a.get(i),
                single => Some(single),
            };
            let filter = self.resolve1(filter)?;
            if let Some(param) = param {
                out.push((filter, self.resolve1(param)?));
            }
        }
        if let Obj::Array(a) = &params {
            for extra in a.iter().skip(filters.len()) {
                self.resolve1(extra)?;
            }
        }
        Ok(out)
    }

    fn apply_predictor(&self, params: &Obj, data: &[u8]) -> Result<Option<Vec<u8>>> {
        let params = match params {
            // `"Predictor" in params`: never true for a list, a TypeError for the rest.
            Obj::Array(_) => return Ok(None),
            other if !truthy(other) => return Ok(None),
            other => as_mapping(other).ok_or(TYPE_ERROR)?,
        };
        let Some(predictor) = params.get("Predictor") else { return Ok(None) };
        let apply = match self.int_value(predictor)? {
            1 => return Ok(None),
            2 => filters::tiff_predictor,
            10.. => filters::png_predictor,
            _ => return Err(NOT_IMPLEMENTED),
        };
        let colors = self.int_or(params, "Colors", 1)?;
        let columns = self.int_or(params, "Columns", 1)?;
        let bits = self.int_or(params, "BitsPerComponent", 8)?;
        apply(colors, columns, bits, data).map(Some)
    }
}

/// PDFStream has `get` and `in` too, so a stream works as filter parameters.
fn as_mapping(o: &Obj) -> Option<&Dict> {
    match o {
        Obj::Dict(d) => Some(d),
        Obj::Stream(s) => Some(&s.attrs),
        _ => None,
    }
}

/// None leaves the data as it is.
fn apply_filter(filter: &Obj, params: &Obj, data: &[u8]) -> Result<Option<Vec<u8>>> {
    let Obj::Name(Name::Str(name)) = filter else { return Err(NOT_IMPLEMENTED) };
    Ok(Some(match &**name {
        "FlateDecode" | "Fl" => filters::try_flate(data)?,
        "LZWDecode" | "LZW" => filters::lzw(data)?,
        "ASCII85Decode" | "A85" => filters::ascii85(data)?,
        "ASCIIHexDecode" | "AHx" => filters::asciihex(data)?,
        "RunLengthDecode" | "RL" => filters::runlength(data)?,
        "CCITTFaxDecode" | "CCF" => filters::ccitt(data, ccitt_params(params)?)?,
        "DCTDecode" | "DCT" | "JBIG2Decode" | "JPXDecode" => return Ok(None),
        _ => return Err(NOT_IMPLEMENTED),
    }))
}

/// Parameters are read without resolving references, as `ccittfaxdecode` does.
fn ccitt_params(params: &Obj) -> Result<CcittParams> {
    let params = as_mapping(params).ok_or(PdfError::Raises("AttributeError"))?;
    match params.get("K") {
        Some(Obj::Int(-1)) => {}
        Some(Obj::Real(k)) if *k == -1.0 => {}
        _ => return Err(PdfError::Raises("PDFValueError")),
    }
    let columns = match params.get("Columns") {
        Some(Obj::Int(i)) => *i,
        Some(Obj::Bool(b)) => *b as i64,
        _ => return Err(TYPE_ERROR),
    };
    let flag = |key| params.get(key).is_some_and(truthy);
    Ok(CcittParams {
        k: -1,
        columns,
        encoded_byte_align: flag("EncodedByteAlign"),
        black_is_1: flag("BlackIs1"),
    })
}
