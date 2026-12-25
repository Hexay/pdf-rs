//! `EncodingDB.get_encoding` and the `cid2unicode` of simple fonts.
use super::data;
use super::values::{as_int, utf8_name};
use crate::document::Document;
use crate::error::Result;
use crate::object::{Dict, Name, Obj};
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct Encoding {
    /// None starts from an empty map (Type 1 font file encodings).
    pub base: Option<Arc<str>>,
    /// Glyph names in file order. A later one wins, unless `name2unicode` rejects it.
    pub names: Vec<(u8, Arc<str>)>,
}

impl Encoding {
    pub fn get(&self, cid: i64) -> Option<Arc<str>> {
        let code = u8::try_from(cid).ok()?;
        let named = self.names.iter().rev().filter(|(c, _)| *c == code);
        for (_, name) in named {
            if let Some(text) = data::name2unicode(name) {
                return Some(text.into());
            }
        }
        data::base_encoding(self.base.as_deref()?, code).map(Arc::from)
    }

    pub fn from_spec(doc: &Document, spec: &Dict) -> Result<Encoding> {
        let default = match spec.get("Subtype").and_then(utf8_name) {
            Some("TrueType") => "WinAnsiEncoding",
            _ => "StandardEncoding",
        };
        let Some(encoding) = spec.get("Encoding") else {
            return Ok(Encoding::named(default));
        };
        match doc.resolve1(encoding)? {
            Obj::Dict(d) => {
                let mut result = Encoding::named(match d.get("BaseEncoding") {
                    Some(base) => utf8_name(base).unwrap_or(""),
                    None => default,
                });
                if let Some(diff) = d.get("Differences") {
                    result.names = differences(&doc.list_value(diff)?);
                }
                Ok(result)
            }
            other => Ok(Encoding::named(utf8_name(&other).unwrap_or(""))),
        }
    }

    /// Unknown names mean StandardEncoding.
    fn named(name: &str) -> Encoding {
        Encoding { base: Some(name.into()), names: Vec::new() }
    }
}

fn differences(diff: &[Obj]) -> Vec<(u8, Arc<str>)> {
    let mut names = Vec::new();
    let mut cid: i64 = 0;
    for x in diff {
        if let Some(i) = as_int(x) {
            cid = i;
        } else if let Obj::Name(name) = x {
            if let (Ok(code), Name::Str(name)) = (u8::try_from(cid), name) {
                names.push((code, name.clone()));
            }
            cid = cid.saturating_add(1);
        }
    }
    names
}
