//! Type1FontHeaderParser: the `<code> /<name> put` pairs of a Type 1 font's clear text.
use super::data;
use super::encoding::Encoding;
use crate::error::{PdfError, Result};
use crate::object::{Name, Obj};
use crate::parser::{Lexer, Token};
use std::sync::Arc;

/// What `put` can tell apart on the PSStackParser stack.
enum Slot {
    Int(i64),
    Name(Arc<str>),
    Other,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Top,
    Array,
    Dict,
    Proc,
}

struct Frame {
    kind: Kind,
    stack: Vec<Slot>,
}

pub fn parse_encoding(data: &[u8]) -> Result<Encoding> {
    let mut lexer = Lexer::new(data, 0);
    let mut names = Vec::new();
    let mut outer: Vec<Frame> = Vec::new();
    let mut frame = Frame { kind: Kind::Top, stack: Vec::new() };
    while let Some((_, token)) = lexer.next_token()? {
        let keyword = match token {
            Token::Obj(obj) => {
                frame.stack.push(match obj {
                    Obj::Int(i) => Slot::Int(i),
                    Obj::Bool(b) => Slot::Int(i64::from(b)),
                    Obj::Name(Name::Str(s)) => Slot::Name(s),
                    _ => Slot::Other,
                });
                continue;
            }
            Token::Keyword(k) => k,
        };
        let opened = match &*keyword {
            b"[" => Some(Kind::Array),
            b"<<" => Some(Kind::Dict),
            b"{" => Some(Kind::Proc),
            _ => None,
        };
        if let Some(kind) = opened {
            outer.push(std::mem::replace(&mut frame, Frame { kind, stack: Vec::new() }));
            continue;
        }
        match &*keyword {
            b"]" => close(&mut frame, &mut outer, Kind::Array)?,
            b">>" => close(&mut frame, &mut outer, Kind::Dict)?,
            b"}" => close(&mut frame, &mut outer, Kind::Proc)?,
            b"put" => put(&mut frame.stack, &mut names)?,
            _ => {}
        }
    }
    Ok(Encoding { base: None, names })
}

/// `end_type`: a mismatched bracket is ignored.
fn close(frame: &mut Frame, outer: &mut Vec<Frame>, kind: Kind) -> Result<()> {
    if frame.kind != kind {
        return Ok(());
    }
    if kind == Kind::Dict && frame.stack.len() % 2 != 0 {
        return Err(PdfError::Raises("PSSyntaxError"));
    }
    if let Some(parent) = outer.pop() {
        *frame = parent;
        frame.stack.push(Slot::Other);
    }
    Ok(())
}

fn put(stack: &mut Vec<Slot>, names: &mut Vec<(u8, Arc<str>)>) -> Result<()> {
    let (Some(value), Some(key)) = (stack.pop(), stack.pop()) else {
        return Err(PdfError::Raises("ValueError"));
    };
    if let (Slot::Int(cid), Slot::Name(name)) = (key, value) {
        reject_value_error(&name)?;
        if let Ok(code) = u8::try_from(cid) {
            names.push((code, name));
        }
    }
    Ok(())
}

/// The original catches only KeyError here, while `name2unicode("u12G4")` raises ValueError.
fn reject_value_error(name: &str) -> Result<()> {
    match data::try_name2unicode(name) {
        Err(PdfError::Raises("KeyError")) | Ok(_) => Ok(()),
        Err(e) => Err(e),
    }
}
