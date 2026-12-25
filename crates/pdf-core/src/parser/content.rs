//! PDFContentParser.
use super::chars::{SPACE, is};
use super::machine::Machine;
use super::scan::{Ctx, Raw, Scan, Word, scan};
use super::show::Pieces;
use super::stack::{Kind, Stack, TYPE_MISMATCH, build_dict};
use crate::error::{PdfError, Result};
use crate::object::{Dict, Obj, Stream};
use std::sync::{Arc, OnceLock};

/// PDFContentParser over decoded content streams. Operators come back as `Obj::Keyword`; an
/// inline image is an `Obj::Stream` followed by the EI keyword (ASCII85 images: by the stream's
/// own next token).
pub struct ContentParser {
    pub streams: Vec<Arc<[u8]>>,
    /// Index of the next stream to open.
    next: usize,
    /// The open stream, `fp` in the original.
    pub(super) data: Arc<[u8]>,
    pub(super) pos: usize,
    pub(super) base: usize,
    pub(super) eof: bool,
    pub(super) ctx: Ctx,
    pub(super) stack: Stack,
    pub(super) pieces: Pieces,
}

impl ContentParser {
    pub fn new(streams: Vec<Arc<[u8]>>) -> Self {
        let first = streams.first().cloned();
        ContentParser {
            next: 1,
            eof: first.is_none(),
            data: first.unwrap_or_default(),
            streams,
            pos: 0,
            base: 0,
            ctx: Ctx::default(),
            stack: Stack::default(),
            pieces: Pieces::default(),
        }
    }

    /// Ok(None) is PSEOF.
    #[inline]
    pub fn next_object(&mut self) -> Result<Option<Obj>> {
        loop {
            if let Some((_, obj)) = self.stack.next_result() {
                return Ok(Some(obj));
            }
            let Some((pos, raw)) = self.next_raw()? else { return Ok(None) };
            if self.stack.is_idle() {
                match raw {
                    Raw::Obj(obj) => return Ok(Some(obj)),
                    Raw::Keyword(word) if !matches!(word.bytes(&self.data), b"BI" | b"ID") => {
                        let word = word.intern(&self.data, &mut self.ctx.interner);
                        return Ok(Some(Obj::Keyword(word)));
                    }
                    raw => self.accept(pos, raw)?,
                }
            } else {
                self.accept(pos, raw)?;
            }
        }
    }

    /// The part of `nextobject` after `nexttoken`.
    pub(super) fn accept(&mut self, pos: usize, raw: Raw) -> Result<()> {
        if let Some(word) = self.stack.accept(pos, raw)? {
            self.do_keyword(pos, word)?;
        }
        if self.stack.at_top() {
            self.stack.pop_to_results(usize::MAX);
        }
        Ok(())
    }

    #[inline]
    pub(super) fn next_raw(&mut self) -> Result<Option<(usize, Raw)>> {
        while !self.eof {
            match scan(&self.data, self.base, &mut self.pos, &mut self.ctx)? {
                Scan::Token(pos, raw) => return Ok(Some((pos, raw))),
                Scan::End(start) => {
                    if let Some(token) = self.cut_token(start)? {
                        return Ok(Some(token));
                    }
                }
            }
        }
        Ok(None)
    }

    /// Opens the next non-empty stream; false is PSEOF.
    fn next_stream(&mut self) -> bool {
        while let Some(stream) = self.streams.get(self.next) {
            self.next += 1;
            if !stream.is_empty() {
                self.data = stream.clone();
                self.pos = 0;
                self.base = 0;
                return true;
            }
        }
        self.eof = true;
        false
    }

    /// Finishes the token that the end of the current stream cuts at `start`. A newline ends it
    /// there (#1157), but only if the original has collected some of it: an empty `_curtoken`,
    /// as after `(`, `/` or `<`, goes on in the next stream, and so do unfinished strings.
    #[cold]
    fn cut_token(&mut self, start: usize) -> Result<Option<(usize, Raw)>> {
        let mut machine = Machine::new();
        self.pos = machine.run(&self.data, self.base, start, &mut self.ctx.interner)?;
        while machine.out.is_none() {
            if !self.next_stream() {
                machine.newline(&mut self.ctx.interner)?;
                break;
            }
            if !machine.cur.is_empty() {
                machine.newline(&mut self.ctx.interner)?;
            }
            if machine.is_main() {
                break;
            }
            self.pos = machine.run(&self.data, self.base, self.pos, &mut self.ctx.interner)?;
        }
        Ok(machine.out.map(|raw| (machine.token_pos, raw)))
    }

    fn do_keyword(&mut self, pos: usize, word: Word) -> Result<()> {
        match word.bytes(&self.data) {
            b"BI" => self.stack.start_type(pos, Kind::Inline),
            b"ID" => match self.inline_image(pos) {
                Err(e) if e == TYPE_MISMATCH => {}
                other => return other,
            },
            _ => {
                let word = word.intern(&self.data, &mut self.ctx.interner);
                self.stack.push(pos, Obj::Keyword(word));
            }
        }
        Ok(())
    }

    fn inline_image(&mut self, pos: usize) -> Result<()> {
        let (_, objs) = self.stack.end_type(Kind::Inline)?.ok_or(TYPE_MISMATCH)?;
        if objs.len() % 2 != 0 {
            return Err(TYPE_MISMATCH);
        }
        let attrs = build_dict(objs, true)?;
        let ascii85 = is_ascii85(&attrs)?;
        let pos = pos + b"ID ".len();
        let Some(mut data) = self.inline_data(pos, if ascii85 { b"~>" } else { b"EI" }) else {
            return Ok(());
        };
        if ascii85 {
            data.extend_from_slice(b"~>");
        }
        let stream = Stream {
            attrs,
            raw: data.into(),
            objid: None,
            genno: 0,
            encrypted: false,
            decoded: OnceLock::new(),
        };
        self.stack.push(pos, Obj::Stream(Arc::new(stream)));
        if !ascii85 {
            self.stack.push(pos, Obj::Keyword(self.ctx.interner.keyword(b"EI")));
        }
        Ok(())
    }

    /// `get_inline_data`: everything up to `target` plus one whitespace byte. None is PSEOF.
    ///
    /// `pos` counts from the stream that held `ID` but is applied to the open stream, which is
    /// the next one if `ID` was cut by the end of its stream.
    fn inline_data(&mut self, pos: usize, target: &[u8; 2]) -> Option<Vec<u8>> {
        self.stack.reset();
        if self.eof {
            return None;
        }
        self.pos = pos;
        self.base = pos;
        let mut out = Vec::new();
        let mut matched = 0;
        while matched <= target.len() {
            if self.pos >= self.data.len() && !self.next_stream() {
                return None;
            }
            let rest = &self.data[self.pos..];
            let used = if matched == 0 {
                match memchr::memchr(target[0], rest) {
                    Some(i) => {
                        matched = 1;
                        i + 1
                    }
                    None => rest.len(),
                }
            } else {
                let c = rest[0];
                let next = match target.get(matched) {
                    Some(&t) => c == t,
                    None => is(c, SPACE),
                };
                // The byte that breaks a partial match cannot start a new one ("EEI").
                matched = if next { matched + 1 } else { 0 };
                1
            };
            out.extend_from_slice(&rest[..used]);
            self.pos += used;
        }
        out.truncate(out.len() - target.len() - 1);
        out.truncate(out.len() - final_eol_len(&out));
        Some(out)
    }
}

/// How much `re.sub(rb"(\r\n|[\r\n])$", b"", data)` removes. `$` also matches before a final LF,
/// so an LF there takes the line end before it along.
fn final_eol_len(data: &[u8]) -> usize {
    match data {
        [.., b'\r', b'\n', b'\n'] => 3,
        [.., b'\r' | b'\n', b'\n'] => 2,
        [.., b'\r' | b'\n'] => 1,
        _ => 0,
    }
}

/// Whether /F (the full name /Filter is not looked at) starts with ASCII85Decode.
fn is_ascii85(attrs: &Dict) -> Result<bool> {
    let first = match attrs.get("F") {
        None => return Ok(false),
        Some(name @ Obj::Name(_)) => name,
        Some(Obj::Array(filters)) => filters.first().ok_or(PdfError::Raises("IndexError"))?,
        Some(Obj::Str(s)) if s.is_empty() => return Err(PdfError::Raises("IndexError")),
        Some(Obj::Str(_)) => return Ok(false),
        Some(Obj::Dict(_)) => return Err(PdfError::Raises("KeyError")),
        Some(_) => return Err(PdfError::Raises("TypeError")),
    };
    Ok(first.is_name("ASCII85Decode") || first.is_name("A85"))
}
