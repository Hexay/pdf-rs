//! CMapParser on top of PSStackParser's array/dict/proc handling.
use super::range::{Counter, cid_key, code_range, reachable};
use super::section::HexStrings;
use super::{Found, find_cmap};
use crate::error::{PdfError, Result};
use crate::object::{Dict, Name, Obj};
use crate::parser::{Lexer, Token};
use std::sync::Arc;

/// What CMapParser does to its `cmap` argument. The defaults are CMapBase's no-ops.
pub trait CMapSink {
    /// `set_attr("WMode", value)`; other attributes are never read.
    fn set_wmode(&mut self, _value: &Obj) {}
    fn use_cmap(&mut self, _found: Found) -> Result<()> {
        Ok(())
    }
    /// `add_cid2unichr` with a bytes code.
    fn add_bytes(&mut self, _cid: i64, _code: &[u8]) {}
    fn add_object(&mut self, _cid: i64, _code: &Obj) -> Result<()> {
        Ok(())
    }
}

/// PSBaseParser as this parser needs it. After a keyword, `position` must be right behind it.
pub trait TokenSource {
    fn data(&self) -> &[u8];
    fn position(&self) -> usize;
    fn set_position(&mut self, pos: usize);
    fn next_token(&mut self) -> Result<Option<Token>>;
}

impl TokenSource for Lexer<'_> {
    fn data(&self) -> &[u8] {
        self.data
    }
    fn position(&self) -> usize {
        self.pos
    }
    fn set_position(&mut self, pos: usize) {
        self.pos = pos;
    }
    fn next_token(&mut self) -> Result<Option<Token>> {
        Ok(Lexer::next_token(self)?.map(|(_, token)| token))
    }
}

/// Mappings one parse may add before we give up; the original would need seconds or run out of
/// memory.
const MAX_MAPPINGS: u64 = 1 << 22;
/// Deeper nesting risks Python's recursion limit in `str()` and our stack on drop.
const MAX_DEPTH: usize = 200;

const VALUE_ERROR: PdfError = PdfError::Raises("ValueError");

#[derive(Clone, Copy, PartialEq)]
enum Type {
    Array,
    Dict,
    Proc,
}

struct Parser<'s, S> {
    sink: &'s mut S,
    in_cmap: bool,
    curtype: Option<Type>,
    stack: Vec<Obj>,
    context: Vec<(Option<Type>, Vec<Obj>)>,
    budget: u64,
    hex: HexStrings,
}

/// `CMapParser(sink, data).run()`
pub fn run(source: &mut impl TokenSource, sink: &mut impl CMapSink) -> Result<()> {
    let mut parser = Parser {
        sink,
        in_cmap: true,
        curtype: None,
        stack: Vec::new(),
        context: Vec::new(),
        budget: MAX_MAPPINGS,
        hex: HexStrings::default(),
    };
    while let Some(token) = source.next_token()? {
        let keyword = match token {
            Token::Obj(obj) => {
                parser.stack.push(obj);
                continue;
            }
            Token::Keyword(keyword) => keyword,
        };
        match &*keyword {
            b"[" => parser.start_type(Type::Array)?,
            b"<<" => parser.start_type(Type::Dict)?,
            b"{" => parser.start_type(Type::Proc)?,
            b"]" => parser.end_type(Type::Array)?,
            b">>" => parser.end_type(Type::Dict)?,
            b"}" => parser.end_type(Type::Proc)?,
            _ => parser.do_keyword(keyword, source)?,
        }
    }
    Ok(())
}

impl<S: CMapSink> Parser<'_, S> {
    fn start_type(&mut self, new: Type) -> Result<()> {
        if self.context.len() >= MAX_DEPTH {
            return Err(PdfError::Unsupported("deeply nested cmap"));
        }
        self.context.push((self.curtype.replace(new), std::mem::take(&mut self.stack)));
        Ok(())
    }

    fn end_type(&mut self, ended: Type) -> Result<()> {
        if self.curtype != Some(ended) {
            return Ok(());
        }
        let Some((outer_type, outer_stack)) = self.context.pop() else { return Ok(()) };
        self.curtype = outer_type;
        let objs = std::mem::replace(&mut self.stack, outer_stack);
        self.stack.push(match ended {
            Type::Dict if objs.len() % 2 != 0 => return Err(PdfError::Raises("PSSyntaxError")),
            // Nothing below looks inside a dict.
            Type::Dict => Obj::Dict(Arc::new(Dict::default())),
            Type::Array | Type::Proc => Obj::Array(Arc::new(objs)),
        });
        Ok(())
    }

    fn do_keyword(&mut self, keyword: Arc<[u8]>, source: &mut impl TokenSource) -> Result<()> {
        match &*keyword {
            b"begincmap" => {
                self.in_cmap = true;
                self.stack.clear();
            }
            b"endcmap" => self.in_cmap = false,
            _ if !self.in_cmap => {}
            b"def" => {
                let value = self.stack.pop().ok_or(VALUE_ERROR)?;
                let key = self.stack.pop().ok_or(VALUE_ERROR)?;
                if key.is_name("WMode") {
                    self.sink.set_wmode(&value);
                }
            }
            b"usecmap" => {
                let name = self.stack.pop().ok_or(VALUE_ERROR)?;
                self.use_cmap(&name)?;
            }
            b"beginbfchar" => {
                self.stack.clear();
                if self.scan_section(source, b"endbfchar") {
                    self.end_bfchar_hex()?;
                }
            }
            b"beginbfrange" => {
                self.stack.clear();
                if self.scan_section(source, b"endbfrange") {
                    self.end_bfrange_hex()?;
                }
            }
            b"begincodespacerange" | b"endcodespacerange" | b"begincidrange" | b"begincidchar"
            | b"beginnotdefrange" | b"endnotdefrange" => self.stack.clear(),
            b"endcidrange" => self.end_cidrange()?,
            b"endcidchar" => self.end_cidchar()?,
            b"endbfrange" => self.end_bfrange()?,
            b"endbfchar" => self.end_bfchar()?,
            _ => self.stack.push(Obj::Keyword(keyword)),
        }
        Ok(())
    }

    fn use_cmap(&mut self, name: &Obj) -> Result<()> {
        // str() of anything but a valid literal never ends in the name of a bundled map.
        let name = match name {
            Obj::Name(Name::Str(name)) => &**name,
            _ => "?",
        };
        match find_cmap(name)? {
            Some(found) => self.sink.use_cmap(found),
            None => Ok(()),
        }
    }

    fn scan_section(&mut self, source: &mut impl TokenSource, end_keyword: &[u8]) -> bool {
        let end = self.hex.scan(source.data(), source.position(), end_keyword);
        if let Some(end) = end {
            source.set_position(end);
        }
        end.is_some()
    }

    fn end_bfchar_hex(&mut self) -> Result<()> {
        for i in 0..self.hex.len() / 2 {
            self.sink.add_bytes(cid_key(self.hex.get(2 * i)), self.hex.get(2 * i + 1));
        }
        Ok(())
    }

    fn end_bfrange_hex(&mut self) -> Result<()> {
        let hex = std::mem::take(&mut self.hex);
        for i in 0..hex.len() / 3 {
            self.bf_range(hex.get(3 * i), hex.get(3 * i + 1), hex.get(3 * i + 2))?;
        }
        self.hex = hex;
        Ok(())
    }

    fn end_bfchar(&mut self) -> Result<()> {
        for pair in std::mem::take(&mut self.stack).chunks_exact(2) {
            if let [Obj::Str(cid), Obj::Str(code)] = pair {
                self.sink.add_bytes(cid_key(cid), code);
            }
        }
        Ok(())
    }

    fn end_bfrange(&mut self) -> Result<()> {
        for triple in std::mem::take(&mut self.stack).chunks_exact(3) {
            match triple {
                [Obj::Str(start), Obj::Str(end), _] if start.len() != end.len() => {}
                [Obj::Str(start), Obj::Str(end), Obj::Array(codes)] => {
                    let Some((first, count)) = code_range(start, end)? else { continue };
                    for (i, code) in (0..count).zip(codes.iter()) {
                        self.sink.add_object(reachable(first + i), code)?;
                    }
                }
                [Obj::Str(start), Obj::Str(end), Obj::Str(code)] => {
                    self.bf_range(start, end, code)?
                }
                [Obj::Str(_), Obj::Str(_), _] => return Err(PdfError::Raises("AssertionError")),
                _ => {}
            }
        }
        Ok(())
    }

    fn end_cidchar(&mut self) -> Result<()> {
        for pair in std::mem::take(&mut self.stack).chunks_exact(2) {
            if let Obj::Str(code) = &pair[1]
                && let Some(cid) = as_int(&pair[0])
            {
                self.sink.add_bytes(cid, code);
            }
        }
        Ok(())
    }

    fn end_cidrange(&mut self) -> Result<()> {
        for triple in std::mem::take(&mut self.stack).chunks_exact(3) {
            let [Obj::Str(start), Obj::Str(end), cid] = triple else { continue };
            let Some(cid) = as_int(cid) else { continue };
            let split = start.len().saturating_sub(4);
            if start.len() != end.len() || start[..split] != end[..split] {
                continue;
            }
            let Some((first, count)) = code_range(&start[split..], &end[split..])? else {
                continue;
            };
            let mut code = Counter::new(start, count)?;
            debug_assert_eq!(first, code.base as u128);
            self.spend(count)?;
            for i in 0..count as i64 {
                let cid = cid.checked_add(i).ok_or(PdfError::Unsupported("cid beyond i64"))?;
                self.sink.add_bytes(cid, code.at(i as u32));
            }
        }
        Ok(())
    }

    fn bf_range(&mut self, start: &[u8], end: &[u8], code: &[u8]) -> Result<()> {
        if start.len() != end.len() {
            return Ok(());
        }
        let Some((first, count)) = code_range(start, end)? else { return Ok(()) };
        let mut code = Counter::new(code, count)?;
        self.spend(count)?;
        for i in 0..count {
            self.sink.add_bytes(reachable(first + i), code.at(i as u32));
        }
        Ok(())
    }

    fn spend(&mut self, count: u128) -> Result<()> {
        self.budget = u64::try_from(count)
            .ok()
            .and_then(|count| self.budget.checked_sub(count))
            .ok_or(PdfError::Unsupported("huge cmap range"))?;
        Ok(())
    }
}

/// Python `isinstance(x, int)`
fn as_int(obj: &Obj) -> Option<i64> {
    match obj {
        Obj::Int(v) => Some(*v),
        Obj::Bool(v) => Some(*v as i64),
        _ => None,
    }
}
