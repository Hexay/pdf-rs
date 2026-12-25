//! What the interpreter needs from the rest of the crate. A trait, so that the differential test
//! can drive it with scripted objects; it is monomorphised away for real documents.
use super::ResourceManager;
use crate::document::Document;
use crate::error::Result;
use crate::font::Font;
use crate::object::{Dict, Obj, Stream};
use crate::parser::{ContentParser, Operator};
use rustc_hash::FxHashMap;
use std::sync::Arc;

pub trait TextFont {
    fn is_vertical(&self) -> bool;
    fn is_multibyte(&self) -> bool;
    /// Appends the cids of `bytes` to `out`.
    fn decode(&self, bytes: &[u8], out: &mut Vec<i64>) -> Result<()>;
}

pub trait Content {
    /// Ok(None) is PSEOF.
    fn next_object(&mut self) -> Result<Option<Obj>>;
    /// Appends objects to `args` up to the next keyword; Ok(None) is PSEOF.
    fn next_operator(&mut self, args: &mut Vec<Obj>) -> Result<Option<Operator<'_>>> {
        while let Some(obj) = self.next_object()? {
            match obj {
                Obj::Keyword(word) => return Ok(Some(Operator::Owned(word))),
                obj => args.push(obj),
            }
        }
        Ok(None)
    }
}

pub trait Env {
    type Font: TextFont;
    type Content: Content;
    fn resolve1(&mut self, o: &Obj) -> Result<Obj>;
    fn load_font(&mut self, spec: &Dict) -> Result<Self::Font>;
    /// The font cache and whether new fonts are added to it.
    fn font_cache(&mut self) -> (&mut FxHashMap<i64, Arc<Self::Font>>, bool);
    fn content(&mut self, streams: &[Arc<Stream>]) -> Result<Self::Content>;
}

pub struct DocEnv<'a> {
    pub doc: &'a Document,
    pub rsrc: &'a mut ResourceManager,
}

impl Env for DocEnv<'_> {
    type Font = Font;
    type Content = ContentParser;

    fn resolve1(&mut self, o: &Obj) -> Result<Obj> {
        self.doc.resolve1(o)
    }
    fn load_font(&mut self, spec: &Dict) -> Result<Font> {
        Font::load(self.doc, spec)
    }
    fn font_cache(&mut self) -> (&mut FxHashMap<i64, Arc<Font>>, bool) {
        (&mut self.rsrc.fonts, self.rsrc.caching)
    }
    fn content(&mut self, streams: &[Arc<Stream>]) -> Result<ContentParser> {
        let data = streams.iter().map(|s| self.doc.stream_data(s)).collect::<Result<_>>()?;
        Ok(ContentParser::new(data))
    }
}

impl TextFont for Font {
    #[inline]
    fn is_vertical(&self) -> bool {
        self.vertical
    }
    #[inline]
    fn is_multibyte(&self) -> bool {
        self.multibyte
    }
    #[inline]
    fn decode(&self, bytes: &[u8], out: &mut Vec<i64>) -> Result<()> {
        Font::decode(self, bytes, out)
    }
}

impl Content for ContentParser {
    #[inline]
    fn next_object(&mut self) -> Result<Option<Obj>> {
        ContentParser::next_object(self)
    }
    #[inline]
    fn next_operator(&mut self, args: &mut Vec<Obj>) -> Result<Option<Operator<'_>>> {
        ContentParser::next_operator(self, args)
    }
}

pub(super) fn resolve<E: Env>(env: &mut E, o: &Obj) -> Result<Obj> {
    match o {
        Obj::Ref(_) => env.resolve1(o),
        _ => Ok(o.clone()),
    }
}

pub(super) fn dict_value<E: Env>(env: &mut E, o: &Obj) -> Result<Arc<Dict>> {
    Ok(match resolve(env, o)? {
        Obj::Dict(d) => d,
        _ => Arc::default(),
    })
}

pub(super) fn list_value<E: Env>(env: &mut E, o: &Obj) -> Result<Arc<Vec<Obj>>> {
    Ok(match resolve(env, o)? {
        Obj::Array(a) => a,
        _ => Arc::default(),
    })
}

/// None stands for the empty `PDFStream({}, b"")` that replaces any other type.
pub(super) fn stream_value<E: Env>(env: &mut E, o: &Obj) -> Result<Option<Arc<Stream>>> {
    Ok(match resolve(env, o)? {
        Obj::Stream(s) => Some(s),
        _ => None,
    })
}
