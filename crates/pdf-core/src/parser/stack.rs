//! PSStackParser.
use super::lexer::Lexer;
use super::repr::literal_name;
use super::scan::{Raw, Word};
use crate::error::{PdfError, Result};
use crate::object::{Dict, Obj};
use rustc_hash::FxHashMap;
use std::collections::VecDeque;
use std::sync::Arc;

pub type Entry = (usize, Obj);

/// Objects are dropped, resolved and printed recursively, so their depth must be bounded.
const MAX_DEPTH: u32 = 256;
/// Below this many entries `Dict::insert`'s linear search is cheaper than an index.
const LINEAR_DICT: usize = 32;

/// `curtype`
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Array,
    Dict,
    Proc,
    Inline,
}

struct Frame {
    pos: usize,
    kind: Kind,
    /// Where this frame's `curstack` starts in `Stack::items`.
    start: usize,
    /// Depth of the deepest object inside.
    depth: u32,
}

/// The parser stack: `context`, `curstack` and `results` of PSStackParser.
#[derive(Default)]
pub struct Stack {
    frames: Vec<Frame>,
    items: Vec<Entry>,
    results: VecDeque<Entry>,
}

pub(super) const TYPE_MISMATCH: PdfError = PdfError::Raises("PSTypeError");

impl Stack {
    pub fn reset(&mut self) {
        self.frames.clear();
        self.items.clear();
        self.results.clear();
    }

    fn start(&self) -> usize {
        self.frames.last().map_or(0, |f| f.start)
    }

    /// `len(self.curstack)`
    pub fn len(&self) -> usize {
        self.items.len() - self.start()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `not self.context`
    #[inline(always)]
    pub fn at_top(&self) -> bool {
        self.frames.is_empty()
    }

    /// Nothing is pending, so a plain token would be pushed and flushed straight away.
    #[inline(always)]
    pub(super) fn is_idle(&self) -> bool {
        self.frames.is_empty() && self.items.is_empty()
    }

    #[inline]
    pub fn push(&mut self, pos: usize, obj: Obj) {
        self.items.push((pos, obj));
    }

    /// `self.pop(n)` for n >= 1: the last n entries, or all of them if there are fewer.
    pub fn pop(&mut self, n: usize) -> std::vec::Drain<'_, Entry> {
        let from = self.items.len() - n.min(self.len());
        self.items.drain(from..)
    }

    pub fn popall(&mut self) -> std::vec::Drain<'_, Entry> {
        let from = self.start();
        self.items.drain(from..)
    }

    /// `self.add_results(*self.pop(n))`
    pub(super) fn pop_to_results(&mut self, n: usize) {
        let from = self.items.len() - n.min(self.len());
        self.results.extend(self.items.drain(from..));
    }

    pub fn has_results(&self) -> bool {
        !self.results.is_empty()
    }

    #[inline]
    pub fn next_result(&mut self) -> Option<Entry> {
        self.results.pop_front()
    }

    pub(super) fn start_type(&mut self, pos: usize, kind: Kind) {
        self.frames.push(Frame { pos, kind, start: self.items.len(), depth: 0 });
    }

    /// None is the PSTypeError of a mismatched closer, which leaves the stack as it was.
    pub(super) fn end_type(&mut self, kind: Kind) -> Result<Option<(usize, Vec<Obj>)>> {
        let Some(frame) = self.frames.pop_if(|f| f.kind == kind) else { return Ok(None) };
        let depth = frame.depth + 1;
        if depth > MAX_DEPTH {
            return Err(PdfError::Unsupported("deeply nested object"));
        }
        if let Some(parent) = self.frames.last_mut() {
            parent.depth = parent.depth.max(depth);
        }
        let objs = self.items.drain(frame.start..).map(|(_, obj)| obj).collect();
        Ok(Some((frame.pos, objs)))
    }

    fn end_array(&mut self, kind: Kind) -> Result<()> {
        if let Some((pos, objs)) = self.end_type(kind)? {
            self.push(pos, Obj::Array(Arc::new(objs)));
        }
        Ok(())
    }

    fn end_dict(&mut self) -> Result<()> {
        if let Some((pos, objs)) = self.end_type(Kind::Dict)? {
            if objs.len() % 2 != 0 {
                return Err(PdfError::Raises("PSSyntaxError"));
            }
            let dict = build_dict(objs, false)?;
            self.push(pos, Obj::Dict(Arc::new(dict)));
        }
        Ok(())
    }

    /// The generic part of `nextobject`; returns a keyword that is left for `do_keyword`.
    #[inline(always)]
    pub(super) fn accept(&mut self, pos: usize, raw: Raw) -> Result<Option<Word>> {
        match raw {
            Raw::Obj(obj) => self.push(pos, obj),
            Raw::Keyword(word) => return Ok(Some(word)),
            Raw::Punct(b'[') => self.start_type(pos, Kind::Array),
            Raw::Punct(b']') => self.end_array(Kind::Array)?,
            Raw::Punct(b'<') => self.start_type(pos, Kind::Dict),
            Raw::Punct(b'>') => self.end_dict()?,
            Raw::Punct(b'{') => self.start_type(pos, Kind::Proc),
            Raw::Punct(_) => self.end_array(Kind::Proc)?,
        }
        Ok(None)
    }
}

/// `{literal_name(k): v for k, v in choplist(2, objs)}`; ordinary dicts drop null values.
pub(super) fn build_dict(objs: Vec<Obj>, keep_null: bool) -> Result<Dict> {
    let pairs = objs.len() / 2;
    let mut dict = Dict { entries: Vec::with_capacity(pairs) };
    let mut index: FxHashMap<Arc<str>, usize> = FxHashMap::default();
    let mut objs = objs.into_iter();
    while let (Some(key), Some(value)) = (objs.next(), objs.next()) {
        if !keep_null && matches!(value, Obj::Null) {
            continue;
        }
        let key = literal_name(&key)?;
        if pairs <= LINEAR_DICT {
            dict.insert(key, value);
            continue;
        }
        let next = dict.entries.len();
        match *index.entry(key.clone()).or_insert(next) {
            i if i < next => dict.entries[i].1 = value,
            _ => dict.entries.push((key, value)),
        }
    }
    Ok(dict)
}

/// PSStackParser for subclasses that live in other modules (CMapParser, Type1FontHeaderParser):
/// the caller's loop over `next_keyword` takes the place of `do_keyword`.
pub struct StackParser<'a> {
    pub lexer: Lexer<'a>,
    pub stack: Stack,
}

impl<'a> StackParser<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        StackParser { lexer: Lexer::new(data, 0), stack: Stack::default() }
    }

    /// Stacks tokens up to the next `do_keyword` call; Ok(None) is PSEOF.
    pub fn next_keyword(&mut self) -> Result<Option<(usize, Arc<[u8]>)>> {
        while let Some((pos, raw)) = self.lexer.next_raw()? {
            if let Some(word) = self.stack.accept(pos, raw)? {
                return Ok(Some((pos, self.lexer.intern(word))));
            }
        }
        Ok(None)
    }
}
