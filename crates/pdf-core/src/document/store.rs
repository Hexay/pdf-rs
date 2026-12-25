//! `PDFDocument.getobj` and its caches.
use super::crypt::Handler;
use super::xref::XRef;
use crate::error::{PdfError, Result};
use crate::object::{Obj, Stream};
use crate::parser::{LengthResolver, ObjectParser, Token};
use rustc_hash::FxHashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

pub(super) const PSEOF: PdfError = PdfError::Raises("PSEOF");
pub(super) const SYNTAX: PdfError = PdfError::Raises("PDFSyntaxError");
pub(super) const NOT_FOUND: PdfError = PdfError::Raises("PDFObjectNotFound");
pub(super) const TYPE_ERROR: PdfError = PdfError::Raises("TypeError");

/// Nested getobj calls allowed. The original needs 7 Python frames per level, so it overflows
/// its own stack near 140.
const MAX_DEPTH: u32 = 100;
/// Recursion bound for nested containers; the original manages nearly 1000.
pub(super) const MAX_NESTING: u32 = 300;

const UNTOUCHED: usize = usize::MAX;

/// `_parsed_objs` entry: the objects of an object stream and its raw /N.
struct ParsedStream {
    objs: Vec<Obj>,
    n: Obj,
}

pub(super) struct Store {
    pub data: Arc<[u8]>,
    pub xrefs: Vec<XRef>,
    pub handler: Option<Arc<Handler>>,
    /// `PDFParser.fallback`
    pub fallback: bool,
    cached: RwLock<FxHashMap<i64, Obj>>,
    parsed: RwLock<FxHashMap<i64, Arc<ParsedStream>>>,
    /// Where the last getobj left the parser the original shares; see `take_parser_pos`.
    parser_pos: AtomicUsize,
}

impl Store {
    pub fn new(data: Arc<[u8]>) -> Store {
        Store {
            data,
            xrefs: Vec::new(),
            handler: None,
            fallback: false,
            cached: RwLock::default(),
            parsed: RwLock::default(),
            parser_pos: AtomicUsize::new(UNTOUCHED),
        }
    }

    /// Parser position left behind by getobj since the last call, if one parsed anything.
    /// The fallback scan continues from there, because the original has a single parser.
    pub fn take_parser_pos(&self) -> Option<usize> {
        match self.parser_pos.swap(UNTOUCHED, Ordering::Relaxed) {
            UNTOUCHED => None,
            pos => Some(pos),
        }
    }

    fn cached(&self, objid: i64) -> Option<Obj> {
        self.cached.read().unwrap_or_else(PoisonError::into_inner).get(&objid).cloned()
    }

    /// Keeps the first object when threads race, so a stream's decoded data stays shared.
    fn register(&self, objid: i64, obj: Obj) -> Obj {
        let mut cached = self.cached.write().unwrap_or_else(PoisonError::into_inner);
        cached.entry(objid).or_insert(obj).clone()
    }
}

/// A chain of getobj calls in progress. A repeated objid is where the original recurses for ever.
pub(super) struct Ctx<'a> {
    pub store: &'a Store,
    parent: Option<&'a Ctx<'a>>,
    objid: i64,
    depth: u32,
}

impl LengthResolver for Ctx<'_> {
    fn resolve_int(&self, obj: &Obj) -> Result<i64> {
        self.int_value(obj)
    }
}

impl<'a> Ctx<'a> {
    pub fn root(store: &'a Store) -> Ctx<'a> {
        Ctx { store, parent: None, objid: 0, depth: 0 }
    }

    /// `PDFParser.seek`: a parser with fresh state at `pos`.
    pub fn seek(&self, pos: i64) -> Result<ObjectParser<'a>> {
        let pos = usize::try_from(pos).map_err(|_| PdfError::Raises("ValueError"))?;
        let data: &'a [u8] = &self.store.data;
        let mut parser = ObjectParser::new(data, pos.min(data.len()), false);
        parser.fallback = self.store.fallback;
        Ok(parser)
    }

    /// Fails with `NOT_FOUND` where the original raises PDFObjectNotFound.
    pub fn getobj(&self, objid: i64) -> Result<Obj> {
        if self.store.xrefs.is_empty() {
            return Err(PdfError::Raises("PDFException"));
        }
        if let Some(obj) = self.store.cached(objid) {
            return Ok(obj);
        }
        if self.in_progress(objid) {
            return Err(PdfError::Raises("RecursionError"));
        }
        if self.depth >= MAX_DEPTH {
            return Err(PdfError::Unsupported("deeply nested object resolution"));
        }
        let ctx = Ctx { store: self.store, parent: Some(self), objid, depth: self.depth + 1 };
        let obj = ctx.load()?;
        Ok(self.store.register(objid, obj))
    }

    fn in_progress(&self, objid: i64) -> bool {
        let mut ctx = self;
        while let Some(parent) = ctx.parent {
            if ctx.objid == objid {
                return true;
            }
            ctx = parent;
        }
        false
    }

    fn load(&self) -> Result<Obj> {
        for xref in &self.store.xrefs {
            let Some(loc) = xref.get_pos(self.objid)? else { continue };
            let loaded = match loc.stream {
                Some(strmid) => self.object_in_stream(strmid, loc.index),
                None => self.parse_deciphered(loc.index, loc.genno),
            };
            match loaded {
                Ok(obj) => return Ok(self.stamp(obj, loc.genno)),
                Err(e) if e == PSEOF || e == SYNTAX => continue,
                Err(e) => return Err(e),
            }
        }
        Err(NOT_FOUND)
    }

    /// `PDFStream.set_objid`, plus the decipher the original binds while parsing.
    fn stamp(&self, obj: Obj, genno: i64) -> Obj {
        let Obj::Stream(mut stream) = obj else { return obj };
        if Arc::get_mut(&mut stream).is_none() {
            stream = Arc::new(Stream {
                attrs: stream.attrs.clone(),
                raw: stream.raw.clone(),
                objid: None,
                genno: 0,
                encrypted: false,
                decoded: Default::default(),
            });
        }
        if let Some(s) = Arc::get_mut(&mut stream) {
            s.objid = Some(self.objid);
            s.genno = genno;
            s.encrypted = self.store.handler.is_some();
        }
        Obj::Stream(stream)
    }

    fn parse_deciphered(&self, pos: i64, genno: i64) -> Result<Obj> {
        let mut parser = self.seek(pos)?;
        let parsed = self.parse_indirect(&mut parser);
        self.store.parser_pos.store(parser.lexer.pos, Ordering::Relaxed);
        let mut obj = parsed?;
        if let Some(handler) = &self.store.handler {
            decipher_all(handler, self.objid, genno, &mut obj, 0)?;
        }
        Ok(obj)
    }

    /// `_getobj_parse`
    fn parse_indirect(&self, parser: &mut ObjectParser<'_>) -> Result<Obj> {
        let objid1 = next_token(parser)?;
        next_token(parser)?;
        let mut keyword = next_token(parser)?;
        if !token_is_int(&objid1, self.objid) {
            // The original compares the token before `obj`, usually the generation number.
            let mut before = None;
            let mut last = None;
            while !is_keyword(&keyword, b"obj") {
                keyword = next_token(parser)?;
                before = last.replace(keyword.clone());
            }
            if !before.is_some_and(|t| token_is_int(&t, self.objid)) {
                return Err(SYNTAX);
            }
        }
        if !is_keyword(&keyword, b"obj") {
            return Err(SYNTAX);
        }
        match parser.next_object(Some(self))? {
            Some((_, obj)) => Ok(obj),
            None => Err(PSEOF),
        }
    }

    /// `_getobj_objstm`
    fn object_in_stream(&self, strmid: i64, index: i64) -> Result<Obj> {
        let Obj::Stream(stream) = self.resolve1(&self.getobj(strmid)?)? else {
            // stream_value() substitutes an anonymous PDFStream, which fails an assertion.
            return Err(PdfError::Raises("AssertionError"));
        };
        let key = stream.objid.ok_or(PdfError::Raises("AssertionError"))?;
        let known = {
            let parsed = self.store.parsed.read().unwrap_or_else(PoisonError::into_inner);
            parsed.get(&key).cloned()
        };
        let parsed = match known {
            Some(parsed) => parsed,
            None => {
                let new = Arc::new(self.parse_object_stream(&stream)?);
                let mut parsed = self.store.parsed.write().unwrap_or_else(PoisonError::into_inner);
                parsed.entry(key).or_insert(new).clone()
            }
        };
        let n = match parsed.n {
            Obj::Int(n) => n,
            Obj::Bool(b) => b as i64,
            _ => return Err(TYPE_ERROR),
        };
        let i = n as i128 * 2 + index as i128;
        // Python list indexing: a negative index counts from the end.
        let i = if i < 0 { i + parsed.objs.len() as i128 } else { i };
        let obj = usize::try_from(i).ok().and_then(|i| parsed.objs.get(i));
        obj.cloned().ok_or(SYNTAX)
    }

    /// `_get_objects`
    fn parse_object_stream(&self, stream: &Stream) -> Result<ParsedStream> {
        let n = stream.attrs.get("N").cloned().unwrap_or(Obj::Int(0));
        let data = self.stream_data(stream)?;
        Ok(ParsedStream { objs: parse_all(&data, Some(self))?, n })
    }
}

/// Every object of a PDFStreamParser over `data`.
pub(super) fn parse_all(data: &[u8], doc: Option<&dyn LengthResolver>) -> Result<Vec<Obj>> {
    let mut parser = ObjectParser::new(data, 0, true);
    let mut objs = Vec::new();
    while let Some((_, obj)) = parser.next_object(doc)? {
        objs.push(obj);
    }
    Ok(objs)
}

/// `nexttoken`, with PSEOF as an error.
pub(super) fn next_token(parser: &mut ObjectParser<'_>) -> Result<Token> {
    parser.lexer.next_token()?.map(|(_, token)| token).ok_or(PSEOF)
}

pub(super) fn is_keyword(token: &Token, word: &[u8]) -> bool {
    matches!(token, Token::Keyword(k) if **k == *word)
}

/// Python `token == value`, where 5.0 and True compare equal to ints.
fn token_is_int(token: &Token, value: i64) -> bool {
    match token {
        Token::Obj(Obj::Int(i)) => *i == value,
        Token::Obj(Obj::Bool(b)) => *b as i64 == value,
        Token::Obj(Obj::Real(r)) => r.trunc() == *r && r.abs() < 1e18 && *r as i64 == value,
        _ => false,
    }
}

/// `decipher_all`. Stream dictionaries are skipped, as in the original.
fn decipher_all(handler: &Handler, objid: i64, genno: i64, x: &mut Obj, depth: u32) -> Result<()> {
    if depth > MAX_NESTING {
        return Err(PdfError::Unsupported("deeply nested object"));
    }
    match x {
        Obj::Str(s) if !s.is_empty() => {
            *s = handler.decrypt(objid, genno, s, None)?.into_owned().into();
        }
        Obj::Array(items) => {
            for v in Arc::make_mut(items) {
                decipher_all(handler, objid, genno, v, depth + 1)?;
            }
        }
        Obj::Dict(dict) => {
            for (_, v) in &mut Arc::make_mut(dict).entries {
                decipher_all(handler, objid, genno, v, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}
