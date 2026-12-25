//! PSBaseParser for the cmap tests, so they do not depend on `parser::Lexer`.
use pdf_core::cmap::parser::TokenSource;
use pdf_core::error::{PdfError, Result};
use pdf_core::object::{Name, Obj};
use pdf_core::parser::Token;
use std::sync::Arc;

const BUFSIZ: usize = 4096;

pub struct Tokenizer<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | 9..=13)
}

fn is_delimiter(b: u8) -> bool {
    is_space(b) || b"#/%[]()<>{}".contains(&b)
}

impl Tokenizer<'_> {
    fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    fn take_while(&mut self, accept: impl Fn(u8) -> bool) -> &[u8] {
        let start = self.pos;
        while self.peek().is_some_and(&accept) {
            self.pos += 1;
        }
        &self.data[start..self.pos]
    }

    /// None: the token is cut off by the end of the data.
    fn literal(&mut self) -> Option<Obj> {
        let mut name = Vec::new();
        loop {
            name.extend_from_slice(self.take_while(|b| !is_delimiter(b)));
            if self.peek() != Some(b'#') {
                break;
            }
            self.pos += 1;
            let mut hex = None;
            for _ in 0..2 {
                let Some(digit) = (self.peek()? as char).to_digit(16) else { break };
                hex = Some(hex.unwrap_or(0) * 16 + digit as u8);
                self.pos += 1;
            }
            name.extend(hex);
            self.peek()?;
        }
        Some(Obj::Name(match String::from_utf8(name) {
            Ok(s) => Name::Str(s.into()),
            Err(e) => Name::Bytes(e.into_bytes().into()),
        }))
    }

    fn string(&mut self) -> Result<Option<Obj>> {
        let mut out = Vec::new();
        let mut depth = 1;
        while let Some(b) = self.peek() {
            self.pos += 1;
            match b {
                b'\\' => {
                    if !self.escape(&mut out)? {
                        return Ok(None);
                    }
                    continue;
                }
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return Ok(Some(Obj::Str(out.into())));
            }
            out.push(b);
        }
        Ok(None)
    }

    fn escape(&mut self, out: &mut Vec<u8>) -> Result<bool> {
        let mut octal = None;
        for _ in 0..3 {
            let Some(b @ b'0'..=b'7') = self.peek() else { break };
            octal = Some(octal.unwrap_or(0) * 8 + (b - b'0') as u32);
            self.pos += 1;
        }
        if let Some(code) = octal {
            out.push(u8::try_from(code).map_err(|_| PdfError::Raises("AssertionError"))?);
            return Ok(true);
        }
        let Some(b) = self.peek() else { return Ok(false) };
        self.pos += 1;
        match b {
            b'b' => out.push(8),
            b't' => out.push(9),
            b'n' => out.push(10),
            b'f' => out.push(12),
            b'r' => out.push(13),
            b'(' | b')' | b'\\' => out.push(b),
            b'\r' if self.peek() == Some(b'\n') && !self.pos.is_multiple_of(BUFSIZ) => {
                self.pos += 1
            }
            _ => {}
        }
        Ok(true)
    }

    fn hex_string(&mut self) -> Option<Obj> {
        let digits: Vec<u8> = self
            .take_while(|b| is_space(b) || b.is_ascii_hexdigit())
            .iter()
            .filter_map(|&b| (b as char).to_digit(16).map(|d| d as u8))
            .collect();
        self.peek()?;
        let bytes: Vec<u8> = digits.chunks(2).map(|p| p.iter().fold(0, |n, d| n << 4 | d)).collect();
        Some(Obj::Str(bytes.into()))
    }

    fn number(&mut self) -> Result<Option<Obj>> {
        let start = self.pos;
        self.pos += 1;
        let mut float = self.data[start] == b'.';
        self.take_while(|b| b.is_ascii_digit());
        if !float && self.peek() == Some(b'.') {
            float = true;
            self.pos += 1;
            self.take_while(|b| b.is_ascii_digit());
        }
        let text = std::str::from_utf8(&self.data[start..self.pos]).unwrap();
        if float {
            return Ok(text.parse().ok().map(Obj::Real));
        }
        if !text.ends_with(|c: char| c.is_ascii_digit()) {
            return Ok(None);
        }
        text.parse().map(|v| Some(Obj::Int(v))).map_err(|_| PdfError::Unsupported("big int"))
    }
}

impl TokenSource for Tokenizer<'_> {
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
        while let Some(b) = self.peek() {
            let start = self.pos;
            if is_space(b) || b == 0 {
                self.pos += 1;
                continue;
            }
            let next = self.data.get(start + 1).copied();
            let obj = match b {
                b'%' => {
                    self.take_while(|b| b != b'\r' && b != b'\n');
                    continue;
                }
                b'/' => {
                    self.pos += 1;
                    self.literal()
                }
                b'(' => {
                    self.pos += 1;
                    self.string()?
                }
                b'<' if next != Some(b'<') => {
                    self.pos += 1;
                    self.hex_string()
                }
                b'>' if next != Some(b'>') => {
                    self.pos += 1;
                    continue;
                }
                b'+' | b'-' | b'.' | b'0'..=b'9' => match self.number()? {
                    Some(obj) => Some(obj),
                    None => continue,
                },
                _ => {
                    self.pos += if matches!(b, b'<' | b'>') { 2 } else { 1 };
                    if b.is_ascii_alphabetic() {
                        self.take_while(|b| !is_delimiter(b));
                    }
                    return Ok(Some(match &self.data[start..self.pos] {
                        b"true" => Token::Obj(Obj::Bool(true)),
                        b"false" => Token::Obj(Obj::Bool(false)),
                        word => Token::Keyword(Arc::from(word)),
                    }));
                }
            };
            return Ok(obj.map(Token::Obj));
        }
        Ok(None)
    }
}
