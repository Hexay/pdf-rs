//! PDFContentParser read one operator at a time, which spares plain operands the parser stack.
use super::chars::{ALPHA, DELIM, SPACE, find, is, skip};
use super::content::ContentParser;
use super::scan::{Word, number};
use super::show::Pieces;
use crate::error::Result;
use crate::object::Obj;
use std::sync::Arc;

/// What `ContentParser::next_operator` stopped at.
pub enum Operator<'a> {
    Word(&'a [u8]),
    Owned(Arc<[u8]>),
    /// Tj or TJ together with its operand.
    Show(&'a Pieces),
}

enum Found {
    Word(Word),
    Show,
}

impl ContentParser {
    /// Appends objects to `args` up to the next keyword; Ok(None) is PSEOF.
    pub fn next_operator(&mut self, args: &mut Vec<Obj>) -> Result<Option<Operator<'_>>> {
        let found = loop {
            if let Some((_, obj)) = self.stack.next_result() {
                match obj {
                    Obj::Keyword(word) => break Found::Word(Word::Own(word)),
                    obj => args.push(obj),
                }
                continue;
            }
            if self.stack.is_idle()
                && !self.eof
                && let Some(found) = self.read_ahead(args)
            {
                break found;
            }
            let Some((pos, raw)) = self.next_raw()? else { return Ok(None) };
            self.accept(pos, raw)?;
        };
        Ok(Some(match found {
            Found::Show => Operator::Show(&self.pieces),
            Found::Word(Word::Own(word)) => Operator::Owned(word),
            Found::Word(Word::At(start, end)) => Operator::Word(&self.data[start..end]),
        }))
    }

    /// Takes numbers, plain names and the operator after them straight from the data. None leaves
    /// the next token, which is anything else, to `scan`.
    fn read_ahead(&mut self, args: &mut Vec<Obj>) -> Option<Found> {
        let data = &*self.data;
        loop {
            let start = skip(data, self.pos, SPACE);
            self.pos = start;
            let c = *data.get(start)?;
            let end = match c {
                b'0'..=b'9' | b'-' | b'+' | b'.' => match number(data, start) {
                    Ok((end, Some(value))) if end < data.len() => {
                        args.push(value);
                        end
                    }
                    _ => return None,
                },
                b'/' => {
                    let end = find(data, start + 1, DELIM);
                    if *data.get(end)? == b'#' {
                        return None;
                    }
                    args.push(Obj::Name(self.ctx.interner.name(&data[start + 1..end])));
                    end
                }
                b'(' | b'[' | b'<' => {
                    self.pos = self.pieces.read(data, self.base, start)?;
                    return Some(Found::Show);
                }
                _ if is(c, ALPHA) => {
                    let end = find(data, start, DELIM);
                    let special = matches!(&data[start..end], b"BI" | b"ID" | b"true" | b"false");
                    if special || end >= data.len() {
                        return None;
                    }
                    self.pos = end;
                    return Some(Found::Word(Word::At(start, end)));
                }
                b']' | b'{' | b'}' | b'>' | b'%' | 0 => return None,
                _ => {
                    self.pos = start + 1;
                    return Some(Found::Word(Word::At(start, start + 1)));
                }
            };
            self.pos = end;
        }
    }
}
