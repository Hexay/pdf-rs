//! PDFParser and PDFStreamParser.
use super::lexer::Lexer;
use super::number::py_int_bytes;
use super::scan::Word;
use super::stack::Stack;
use crate::error::{PdfError, Result};
use crate::object::{Dict, Obj, Stream};
use memchr::{memchr2, memmem, memrchr2};
use std::sync::{Arc, OnceLock};

/// How PDFParser resolves a stream's /Length while parsing.
pub trait LengthResolver {
    /// `int_value(obj)`; only called for `Obj::Ref`.
    fn resolve_int(&self, obj: &Obj) -> Result<i64>;
}

/// PDFParser (file level) or PDFStreamParser (`object_stream`).
pub struct ObjectParser<'a> {
    pub lexer: Lexer<'a>,
    pub fallback: bool,
    pub object_stream: bool,
    /// Copied to every parsed stream: the document has a security handler by now.
    pub encrypted: bool,
    /// Survives PSEOF, so the caller can `pop` what is left as `load_trailer` does.
    pub stack: Stack,
}

const NO_DOCUMENT: PdfError = PdfError::Raises("AssertionError");
/// Reading more than the file holds works or raises MemoryError depending on the file object.
const MAX_OVERLONG_READ: i64 = 1 << 31;

impl<'a> ObjectParser<'a> {
    pub fn new(data: &'a [u8], pos: usize, object_stream: bool) -> Self {
        ObjectParser {
            lexer: Lexer::new(data, pos),
            fallback: false,
            object_stream,
            encrypted: false,
            stack: Stack::default(),
        }
    }

    /// PSStackParser.seek: also drops everything on the stack.
    pub fn seek(&mut self, pos: usize) {
        self.lexer.seek(pos);
        self.stack.reset();
    }

    /// PSStackParser.nextobject; Ok(None) is PSEOF. Keywords come back as `Obj::Keyword`.
    /// Parsing a stream needs `doc`; without one the original's assertion fails.
    pub fn next_object(&mut self, doc: Option<&dyn LengthResolver>) -> Result<Option<(usize, Obj)>> {
        loop {
            if let Some(entry) = self.stack.next_result() {
                return Ok(Some(entry));
            }
            let Some((pos, raw)) = self.lexer.next_raw()? else { return Ok(None) };
            if let Some(word) = self.stack.accept(pos, raw)? {
                if self.object_stream {
                    self.do_stream_keyword(pos, word)?;
                } else {
                    self.do_keyword(pos, word, doc)?;
                }
            }
            if self.object_stream && self.stack.at_top() {
                self.stack.pop_to_results(usize::MAX);
            }
        }
    }

    fn do_keyword(
        &mut self,
        pos: usize,
        word: Word,
        doc: Option<&dyn LengthResolver>,
    ) -> Result<()> {
        match word.bytes(self.lexer.data) {
            b"xref" | b"startxref" => self.stack.pop_to_results(1),
            b"endobj" => self.stack.pop_to_results(4),
            b"null" => self.stack.push(pos, Obj::Null),
            b"R" => {
                if self.stack.len() >= 2 {
                    self.reference(pos)?;
                }
            }
            b"stream" => self.stream(pos, doc)?,
            _ => self.stack.push(pos, Obj::Keyword(self.lexer.intern(word))),
        }
        Ok(())
    }

    fn do_stream_keyword(&mut self, pos: usize, word: Word) -> Result<()> {
        match word.bytes(self.lexer.data) {
            b"R" => {
                if self.stack.len() < 2 {
                    return Err(PdfError::Raises("ValueError"));
                }
                self.reference(pos)?;
            }
            b"obj" | b"endobj" => {}
            _ => self.stack.push(pos, Obj::Keyword(self.lexer.intern(word))),
        }
        Ok(())
    }

    /// `objid genno R` with both numbers on the stack.
    fn reference(&mut self, pos: usize) -> Result<()> {
        let id = self.stack.pop(2).next().map(|(_, id)| id);
        if let Some(id) = id
            && let Some(id) = safe_int(&id)?
        {
            self.stack.push(pos, Obj::Ref(id));
        }
        Ok(())
    }

    /// /Length as the original reads it: 0 when it is missing or not an int.
    fn stream_length(&self, dict: &Dict, doc: Option<&dyn LengthResolver>) -> Result<i64> {
        match dict.get("Length") {
            Some(Obj::Int(n)) => Ok(*n),
            Some(Obj::Bool(b)) => Ok(*b as i64),
            Some(length @ Obj::Ref(_)) => match doc.ok_or(NO_DOCUMENT)?.resolve_int(length) {
                // A KeyError from anywhere below counts as a missing /Length.
                Err(PdfError::Raises("KeyError" | "PDFKeyError")) => Ok(0),
                other => other,
            },
            _ => Ok(0),
        }
    }

    fn stream(&mut self, keyword_pos: usize, doc: Option<&dyn LengthResolver>) -> Result<()> {
        let popped = self.stack.pop(1).next();
        let dict = match popped {
            None => return Err(PdfError::Raises("PDFSyntaxError")),
            Some((_, Obj::Dict(dict))) => dict,
            Some((_, Obj::Ref(_))) => {
                return Err(PdfError::Unsupported("indirect stream dictionary"));
            }
            Some(_) => Arc::default(),
        };
        let length = if self.fallback { 0 } else { self.stream_length(&dict, doc)? };

        // This drops any enclosing array or dict: the original seeks here as well.
        self.seek(keyword_pos);
        let Some((_, line)) = self.lexer.next_line()? else { return Ok(()) };
        let start = keyword_pos + line.len();
        let data = self.lexer.data;
        let rest = &data[start..];
        if length > MAX_OVERLONG_READ && length > rest.len() as i64 {
            return Err(PdfError::Unsupported("stream length far beyond the file"));
        }
        let raw = usize::try_from(length).ok().and_then(|n| rest.get(..n)).unwrap_or(rest);
        let after = usize::try_from(start as i64 + length)
            .map_err(|_| PdfError::Raises("ValueError"))?;
        let end = find_endstream(data, after);
        let raw = if self.fallback { &data[start..end] } else { raw };

        self.seek(end);
        if doc.is_none() {
            return Err(NO_DOCUMENT);
        }
        let stream = Stream {
            attrs: Arc::unwrap_or_clone(dict),
            raw: raw.into(),
            objid: None,
            genno: 0,
            encrypted: self.encrypted,
            decoded: OnceLock::new(),
        };
        self.stack.push(start, Obj::Stream(Arc::new(stream)));
        Ok(())
    }
}

/// Where reading lines from `from` stops: at `endstream`, or at the start of the last line if
/// EOF comes first. A line without a complete line end is never seen, see `Lexer::next_line`.
fn find_endstream(data: &[u8], from: usize) -> usize {
    let Some(rest) = data.get(from..) else { return from };
    if let Some(i) = memmem::find(rest, b"endstream")
        && let Some(n) = memchr2(b'\r', b'\n', &rest[i..])
        && (rest[i + n] == b'\n' || i + n + 1 < rest.len())
    {
        return from + i;
    }
    if rest.ends_with(b"\n") {
        return data.len();
    }
    let body = rest.strip_suffix(b"\r").unwrap_or(rest);
    from + memrchr2(b'\r', b'\n', body).map_or(0, |i| i + 1)
}

/// `casting.safe_int`
fn safe_int(obj: &Obj) -> Result<Option<i64>> {
    Ok(match obj {
        Obj::Int(i) => Some(*i),
        Obj::Bool(b) => Some(*b as i64),
        Obj::Real(r) if r.is_infinite() => return Err(PdfError::Raises("OverflowError")),
        Obj::Real(r) if r.abs() < 9.2e18 => Some(*r as i64),
        Obj::Real(_) => return Err(PdfError::Unsupported("int beyond i64")),
        Obj::Str(s) => py_int_bytes(s)?,
        _ => None,
    })
}
