//! PSBaseParser over one contiguous buffer.
use super::machine::Machine;
use super::scan::{Ctx, Raw, Scan, Word, scan};
use crate::error::Result;
use crate::object::Obj;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum Token {
    Obj(Obj),
    Keyword(Arc<[u8]>),
}

/// PSBaseParser over one contiguous buffer. Reported positions match the original.
///
/// Move with `seek`, not by writing `pos`: the original's buffer edges count from the last seek.
pub struct Lexer<'a> {
    pub data: &'a [u8],
    pub pos: usize,
    base: usize,
    eof: bool,
    ctx: Ctx,
}

impl<'a> Lexer<'a> {
    pub fn new(data: &'a [u8], pos: usize) -> Self {
        Lexer { data, pos, base: pos, eof: false, ctx: Ctx::default() }
    }

    /// PSBaseParser.seek; positions past the end are allowed and read as EOF.
    pub fn seek(&mut self, pos: usize) {
        self.pos = pos;
        self.base = pos;
        self.eof = false;
    }

    #[inline]
    pub(super) fn next_raw(&mut self) -> Result<Option<(usize, Raw)>> {
        if self.eof {
            return Ok(None);
        }
        match scan(self.data, self.base, &mut self.pos, &mut self.ctx)? {
            Scan::Token(pos, raw) => Ok(Some((pos, raw))),
            Scan::End(start) => self.last_token(start),
        }
    }

    /// The original finishes a token cut by EOF by feeding it one newline.
    #[cold]
    fn last_token(&mut self, start: usize) -> Result<Option<(usize, Raw)>> {
        self.eof = true;
        let interner = &mut self.ctx.interner;
        let mut machine = Machine::new();
        machine.run(self.data, self.base, start, interner)?;
        machine.newline(interner)?;
        Ok(machine.out.map(|raw| (machine.token_pos, raw)))
    }

    /// `word` must be the token read last.
    pub(super) fn intern(&mut self, word: Word) -> Arc<[u8]> {
        word.intern(self.data, &mut self.ctx.interner)
    }

    /// Ok(None) is PSEOF.
    pub fn next_token(&mut self) -> Result<Option<(usize, Token)>> {
        let Some((pos, raw)) = self.next_raw()? else { return Ok(None) };
        let token = match raw {
            Raw::Obj(obj) => Token::Obj(obj),
            Raw::Keyword(word) => Token::Keyword(self.intern(word)),
            Raw::Punct(c) => {
                let word: &[u8] = match c {
                    b'<' => b"<<",
                    b'>' => b">>",
                    _ => &[c],
                };
                Token::Keyword(self.ctx.interner.keyword(word))
            }
        };
        Ok(Some((pos, token)))
    }

    /// Ok(None) is PSEOF, which also swallows a last line that has no line end. A CR as the very
    /// last byte does not count as one: the original looks for its LF and hits EOF.
    pub fn next_line(&mut self) -> Result<Option<(usize, &'a [u8])>> {
        let start = self.pos;
        let end = self.data.get(start..).and_then(|rest| {
            let i = start + memchr::memchr2(b'\r', b'\n', rest)?;
            if self.data[i] == b'\n' {
                return Some(i + 1);
            }
            self.data.get(i + 1).map(|&c| i + 1 + (c == b'\n') as usize)
        });
        self.pos = end.unwrap_or(self.data.len().max(start));
        Ok(end.map(|end| (start, &self.data[start..end])))
    }
}

/// PSBaseParser.revreadlines: lines from the end of the data, each *starting* with its CR or LF.
/// The first line of the data is never yielded.
pub fn rev_lines(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut end = data.len();
    memchr::memrchr2_iter(b'\r', b'\n', data).map(move |i| {
        let line = &data[i..end];
        end = i;
        line
    })
}
