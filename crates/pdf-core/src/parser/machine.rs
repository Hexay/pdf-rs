//! State-by-state port of PSBaseParser's `_parse_*` methods, for tokens cut by the end of the
//! data. One `Machine` lives from the cut token's first byte until it is back in `State::Main`.
use super::chars::{ALPHA, DELIM, DIGIT, HEX, SPACE, STRING_END};
use super::chars::{at_buffer_end, escape, find, hex_value, is, skip, unhex};
use super::intern::Interner;
use super::number::{float_token, int_token};
use super::scan::{BAD_OCTAL, Raw, Word, keyword};
use crate::error::Result;
use crate::object::Obj;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Main,
    Comment,
    Literal,
    LiteralHex,
    Number,
    Float,
    Keyword,
    Str,
    StrEscape,
    WOpen,
    WClose,
    HexString,
}

pub(super) struct Machine {
    state: State,
    /// `_curtoken`
    pub cur: Vec<u8>,
    /// `_curtokenpos`
    pub token_pos: usize,
    /// `hex` or `oct`
    digits: Vec<u8>,
    paren: usize,
    pub out: Option<Raw>,
}

impl Machine {
    pub fn new() -> Self {
        Machine {
            state: State::Main,
            cur: Vec::new(),
            token_pos: 0,
            digits: Vec::new(),
            paren: 0,
            out: None,
        }
    }

    pub fn is_main(&self) -> bool {
        self.state == State::Main
    }

    fn emit(&mut self, raw: Raw) {
        self.out = Some(raw);
        self.state = State::Main;
    }

    /// Runs over `data` from `i` until a token comes out or the data ends.
    pub fn run(
        &mut self,
        data: &[u8],
        base: usize,
        mut i: usize,
        interner: &mut Interner,
    ) -> Result<usize> {
        while i < data.len() && self.out.is_none() {
            i = self.step(data, base, i, interner)?;
        }
        Ok(i)
    }

    /// `self._parse1(b"\n", 0)`: what the original does at EOF and when a stream ends.
    pub fn newline(&mut self, interner: &mut Interner) -> Result<()> {
        self.step(b"\n", 0, 0, interner).map(|_| ())
    }

    /// One `_parse1` call; `i` must be in bounds.
    fn step(&mut self, s: &[u8], base: usize, i: usize, interner: &mut Interner) -> Result<usize> {
        match self.state {
            State::Main => return Ok(self.main(s, i, interner)),
            State::Comment => match memchr::memchr2(b'\r', b'\n', &s[i..]) {
                Some(n) => {
                    self.cur.extend_from_slice(&s[i..i + n]);
                    self.state = State::Main;
                    return Ok(i + n);
                }
                None => return Ok(self.take_all(s, i)),
            },
            State::Literal => {
                let j = self.take(s, i, find(s, i, DELIM));
                if j == s.len() {
                    return Ok(j);
                }
                if s[j] == b'#' {
                    self.digits.clear();
                    self.state = State::LiteralHex;
                    return Ok(j + 1);
                }
                let name = interner.name(&self.cur);
                self.emit(Raw::Obj(Obj::Name(name)));
                return Ok(j);
            }
            State::LiteralHex => {
                if is(s[i], HEX) && self.digits.len() < 2 {
                    self.digits.push(s[i]);
                    return Ok(i + 1);
                }
                if !self.digits.is_empty() {
                    let v = self.digits.iter().fold(0, |v, &c| v << 4 | hex_value(c));
                    self.cur.push(v);
                }
                self.state = State::Literal;
            }
            State::Number => {
                let j = self.take(s, i, skip(s, i, DIGIT));
                if j == s.len() {
                    return Ok(j);
                }
                if s[j] == b'.' {
                    self.cur.push(b'.');
                    self.state = State::Float;
                    return Ok(j + 1);
                }
                self.state = State::Main;
                self.out = int_token(&self.cur)?.map(|v| Raw::Obj(Obj::Int(v)));
                return Ok(j);
            }
            State::Float => {
                let j = self.take(s, i, skip(s, i, DIGIT));
                if j < s.len() {
                    self.state = State::Main;
                    self.out = float_token(&self.cur).map(|v| Raw::Obj(Obj::Real(v)));
                }
                return Ok(j);
            }
            State::Keyword => {
                let j = self.take(s, i, find(s, i, DELIM));
                if j < s.len() {
                    let raw = keyword(&self.cur, || Word::Own(interner.keyword(&self.cur)));
                    self.emit(raw);
                }
                return Ok(j);
            }
            State::Str => return Ok(self.string(s, i)),
            State::StrEscape => return self.string_escape(s, base, i),
            State::WOpen => {
                if s[i] == b'<' {
                    self.emit(Raw::Punct(b'<'));
                    return Ok(i + 1);
                }
                self.state = State::HexString;
            }
            State::WClose => {
                self.state = State::Main;
                if s[i] == b'>' {
                    self.emit(Raw::Punct(b'>'));
                    return Ok(i + 1);
                }
            }
            State::HexString => {
                let j = self.take(s, i, skip(s, i, HEX | SPACE));
                if j < s.len() {
                    let mut out = Vec::with_capacity(self.cur.len() / 2 + 1);
                    unhex(&self.cur, &mut out);
                    self.emit(Raw::Obj(Obj::Str(out.into())));
                }
                return Ok(j);
            }
        }
        Ok(i)
    }

    fn take(&mut self, s: &[u8], i: usize, j: usize) -> usize {
        self.cur.extend_from_slice(&s[i..j]);
        j
    }

    fn take_all(&mut self, s: &[u8], i: usize) -> usize {
        self.take(s, i, s.len())
    }

    fn main(&mut self, s: &[u8], i: usize, interner: &mut Interner) -> usize {
        let j = skip(s, i, SPACE);
        let Some(&c) = s.get(j) else { return j };
        self.token_pos = j;
        self.cur.clear();
        self.state = match c {
            b'%' => {
                self.cur.push(c);
                State::Comment
            }
            b'/' => State::Literal,
            b'-' | b'+' | b'0'..=b'9' => {
                self.cur.push(c);
                State::Number
            }
            b'.' => {
                self.cur.push(c);
                State::Float
            }
            _ if is(c, ALPHA) => {
                self.cur.push(c);
                State::Keyword
            }
            b'(' => {
                self.paren = 1;
                State::Str
            }
            b'<' => State::WOpen,
            b'>' => State::WClose,
            0 => State::Main,
            b'[' | b']' | b'{' | b'}' => {
                self.out = Some(Raw::Punct(c));
                State::Main
            }
            _ => {
                self.out = Some(Raw::Keyword(Word::Own(interner.keyword(&[c]))));
                State::Main
            }
        };
        j + 1
    }

    fn string(&mut self, s: &[u8], i: usize) -> usize {
        let j = self.take(s, i, find(s, i, STRING_END));
        let Some(&c) = s.get(j) else { return j };
        match c {
            b'\\' => {
                self.digits.clear();
                self.state = State::StrEscape;
            }
            b'(' => {
                self.paren += 1;
                self.cur.push(c);
            }
            _ => {
                self.paren -= 1;
                if self.paren > 0 {
                    self.cur.push(c);
                } else {
                    let token = Raw::Obj(Obj::Str(self.cur.as_slice().into()));
                    self.emit(token);
                }
            }
        }
        j + 1
    }

    fn string_escape(&mut self, s: &[u8], base: usize, i: usize) -> Result<usize> {
        let c = s[i];
        if matches!(c, b'0'..=b'7') && self.digits.len() < 3 {
            self.digits.push(c);
            return Ok(i + 1);
        }
        self.state = State::Str;
        if !self.digits.is_empty() {
            let code = self.digits.iter().fold(0u32, |v, &c| v * 8 + (c - b'0') as u32);
            self.cur.push(u8::try_from(code).map_err(|_| BAD_OCTAL)?);
            return Ok(i);
        }
        if let Some(v) = escape(c) {
            self.cur.push(v);
        } else if c == b'\r' && s.get(i + 1) == Some(&b'\n') && !at_buffer_end(base, i) {
            return Ok(i + 2);
        }
        Ok(i + 1)
    }
}
