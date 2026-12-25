//! Shortcut for `(...) Tj` and `[...] TJ`, whose operands would be allocated only to be read once.
use super::chars::{DELIM, HEX, SPACE, STRING_END, find, is, skip, unhex};
use super::scan::{number, string_escape};
use crate::object::Obj;

pub enum Piece<'a> {
    Str(&'a [u8]),
    Num(f64),
}

enum Part {
    /// Ends here in `bytes`, and starts where the previous one ends.
    Str(usize),
    Num(f64),
}

/// The operand of a text-showing operator; reused from one operator to the next.
#[derive(Default)]
pub struct Pieces {
    bytes: Vec<u8>,
    parts: Vec<Part>,
}

impl Pieces {
    pub fn iter(&self) -> impl Iterator<Item = Piece<'_>> {
        let mut start = 0;
        self.parts.iter().map(move |part| match *part {
            Part::Num(n) => Piece::Num(n),
            Part::Str(end) => Piece::Str(&self.bytes[std::mem::replace(&mut start, end)..end]),
        })
    }

    /// Reads one operand and its operator; returns the end of the operator. None leaves anything
    /// but the plain case, errors included, to the tokenizer.
    pub(super) fn read(&mut self, data: &[u8], base: usize, start: usize) -> Option<usize> {
        self.bytes.clear();
        self.parts.clear();
        let (operand_end, operator) = match data.get(start)? {
            b'[' => (self.array(data, base, start + 1)?, b"TJ"),
            _ => (self.string(data, base, start)?, b"Tj"),
        };
        let i = skip(data, operand_end, SPACE);
        let end = i + operator.len();
        (data.get(i..end)? == operator && is(*data.get(end)?, DELIM)).then_some(end)
    }

    fn array(&mut self, data: &[u8], base: usize, mut i: usize) -> Option<usize> {
        loop {
            i = match *data.get(i)? {
                b'0'..=b'9' | b'-' | b'+' | b'.' => {
                    let (end, value) = number(data, i).ok()?;
                    self.parts.push(Part::Num(match value? {
                        Obj::Int(v) => v as f64,
                        Obj::Real(v) => v,
                        _ => return None,
                    }));
                    end
                }
                b'(' | b'<' => self.string(data, base, i)?,
                b']' => return Some(i + 1),
                c if is(c, SPACE) => i + 1,
                _ => return None,
            };
        }
    }

    fn string(&mut self, data: &[u8], base: usize, start: usize) -> Option<usize> {
        let end = match data.get(start)? {
            b'(' => self.literal(data, base, start + 1)?,
            b'<' => {
                let end = skip(data, start + 1, HEX | SPACE);
                // The tokenizer drops a single `>`.
                if *data.get(end)? != b'>' || *data.get(end + 1)? == b'>' {
                    return None;
                }
                unhex(&data[start + 1..end], &mut self.bytes);
                end + 1
            }
            _ => return None,
        };
        self.parts.push(Part::Str(self.bytes.len()));
        Some(end)
    }

    fn literal(&mut self, data: &[u8], base: usize, mut i: usize) -> Option<usize> {
        let mut depth = 1usize;
        loop {
            let end = find(data, i, STRING_END);
            let c = *data.get(end)?;
            let nested = match c {
                b'(' => {
                    depth += 1;
                    true
                }
                b')' => {
                    depth -= 1;
                    depth > 0
                }
                _ => false,
            };
            self.bytes.extend_from_slice(&data[i..end + nested as usize]);
            i = end + 1;
            if c == b'\\' {
                i = string_escape(data, base, i, &mut self.bytes).ok()??;
            } else if !nested {
                return Some(i);
            }
        }
    }
}
