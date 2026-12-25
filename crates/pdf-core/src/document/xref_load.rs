//! `find_xref`, `read_xref_from` and the `load` methods of the xref classes.
use super::store::{Ctx, PSEOF, Store, SYNTAX, TYPE_ERROR, is_keyword, next_token, parse_all};
use super::text::{PyInt, py_int, strip};
use super::xref::{Location, StreamXRef, TableXRef, XRef};
use crate::error::{PdfError, Result};
use crate::object::{Dict, Obj, Stream};
use crate::parser::{ObjectParser, Token};
use std::sync::Arc;

pub(super) const NO_VALID_XREF: PdfError = PdfError::Raises("PDFNoValidXRef");
const VALUE_ERROR: PdfError = PdfError::Raises("ValueError");
const BIG_INT: PdfError = PdfError::Unsupported("int beyond i64");
/// The original overflows its stack a little below 1000 linked sections.
const MAX_SECTIONS: usize = 400;
const MAX_JUMPS: u32 = 1000;

/// Position after the last `startxref`.
pub(super) fn find_xref(data: &[u8]) -> Result<i64> {
    let mut prev: &[u8] = b"";
    let mut end = data.len();
    // The text before the first line break is never looked at.
    while let Some(start) = memchr::memrchr2(b'\r', b'\n', &data[..end]) {
        let line = strip(&data[start..end]);
        end = start;
        if line == b"startxref" {
            if prev.is_empty() || !prev.iter().all(u8::is_ascii_digit) {
                return Err(NO_VALID_XREF);
            }
            return match py_int(prev) {
                PyInt::Value(pos) if pos < 1 << 31 => Ok(pos),
                PyInt::Invalid => Err(VALUE_ERROR),
                _ => Err(NO_VALID_XREF),
            };
        }
        if !line.is_empty() {
            prev = line;
        }
    }
    Err(NO_VALID_XREF)
}

/// `read_xref_from`. `active` holds the positions being read; sections loaded before a failure
/// stay in `store.xrefs`.
pub(super) fn read_xref_from(store: &mut Store, start: i64, active: &mut Vec<i64>) -> Result<()> {
    if active.contains(&start) {
        return Err(PdfError::Raises("RecursionError"));
    }
    if active.len() >= MAX_SECTIONS {
        return Err(PdfError::Unsupported("long chain of xref sections"));
    }
    active.push(start);
    let xref = load_section(&Ctx::root(store), start)?;
    let trailer = xref.trailer();
    let next = [trailer.get("XRefStm").cloned(), trailer.get("Prev").cloned()];
    store.xrefs.push(xref);
    for pos in next.into_iter().flatten() {
        let pos = Ctx::root(store).int_value(&pos)?;
        read_xref_from(store, pos, active)?;
    }
    active.pop();
    Ok(())
}

fn load_section(ctx: &Ctx<'_>, start: i64) -> Result<XRef> {
    let mut parser = ctx.seek(start)?;
    match parser.lexer.next_token()? {
        None => Err(NO_VALID_XREF),
        Some((pos, Token::Obj(Obj::Int(_) | Obj::Bool(_)))) => {
            Ok(XRef::Stream(load_stream(ctx, pos)?))
        }
        Some((_, token)) => {
            if is_keyword(&token, b"xref") {
                parser.lexer.next_line()?.ok_or(PSEOF)?;
            }
            Ok(XRef::Table(load_table(ctx, parser)?))
        }
    }
}

/// `PDFXRef.load`
fn load_table(ctx: &Ctx<'_>, mut parser: ObjectParser<'_>) -> Result<TableXRef> {
    let mut table = TableXRef::default();
    loop {
        let (pos, line) = parser.lexer.next_line()?.ok_or(NO_VALID_XREF)?;
        let line = strip(line);
        if line.is_empty() {
            continue;
        }
        if line.starts_with(b"trailer") {
            load_trailer(ctx, pos, &mut table.trailer)?;
            return Ok(table);
        }
        let [start, nobjs] = split_spaces(line).ok_or(NO_VALID_XREF)?;
        let (start, nobjs) = match (py_int(start), py_int(nobjs)) {
            (PyInt::Invalid, _) | (_, PyInt::Invalid) => return Err(NO_VALID_XREF),
            (PyInt::Value(start), PyInt::Value(nobjs)) => (start, nobjs),
            _ => return Err(BIG_INT),
        };
        for objid in start..start.checked_add(nobjs).ok_or(BIG_INT)? {
            let (_, line) = parser.lexer.next_line()?.ok_or(NO_VALID_XREF)?;
            let [pos, genno, kind] = split_spaces(strip(line)).ok_or(NO_VALID_XREF)?;
            if kind != b"n" {
                continue;
            }
            match (py_int(pos), py_int(genno)) {
                (PyInt::Invalid, _) | (_, PyInt::Invalid) => {}
                (PyInt::Value(index), PyInt::Value(genno)) => {
                    table.set(objid, Location { stream: None, index, genno });
                }
                _ => return Err(BIG_INT),
            }
        }
    }
}

/// `line.split(b" ")`, if it gives exactly N fields.
fn split_spaces<const N: usize>(line: &[u8]) -> Option<[&[u8]; N]> {
    let mut fields = line.split(|&c| c == b' ');
    let mut out: [&[u8]; N] = [&[]; N];
    for slot in &mut out {
        *slot = fields.next()?;
    }
    fields.next().is_none().then_some(out)
}

/// `load_trailer`, with the parser at the start of the `trailer` line.
fn load_trailer(ctx: &Ctx<'_>, pos: usize, trailer: &mut Dict) -> Result<()> {
    let mut parser = ctx.seek(pos as i64)?;
    let token = parser.lexer.next_token()?.ok_or(NO_VALID_XREF)?.1;
    if !is_keyword(&token, b"trailer") {
        return Err(PdfError::Raises("AssertionError"));
    }
    let obj = match parser.next_object(Some(ctx))? {
        Some((_, obj)) => obj,
        // At end of file the dictionary is still on the parser's stack.
        None => parser.stack.pop(1).next().ok_or(NO_VALID_XREF)?.1,
    };
    for (key, value) in &ctx.dict_value(&obj)?.entries {
        trailer.insert(key.clone(), value.clone());
    }
    Ok(())
}

/// `PDFXRefStream.load`
fn load_stream(ctx: &Ctx<'_>, pos: usize) -> Result<StreamXRef> {
    const KEY_ERROR: PdfError = PdfError::Raises("PDFKeyError");
    let mut parser = ctx.seek(pos as i64)?;
    for _ in 0..3 {
        next_token(&mut parser)?;
    }
    let (_, obj) = parser.next_object(Some(ctx))?.ok_or(PSEOF)?;
    let stream = match obj {
        Obj::Stream(s) if s.attrs.get("Type").is_some_and(|t| t.is_name("XRef")) => s,
        _ => return Err(NO_VALID_XREF),
    };
    let size = stream.attrs.get("Size").ok_or(KEY_ERROR)?;
    let ranges = match stream.attrs.get("Index") {
        None => vec![(0, plain_int(size)?)],
        Some(Obj::Array(a)) if a.len() % 2 != 0 => return Err(SYNTAX),
        Some(Obj::Array(a)) => a
            .as_chunks()
            .0
            .iter()
            .map(|[start, nobjs]| Ok((plain_int(start)?, plain_int(nobjs)?)))
            .collect::<Result<_>>()?,
        Some(_) => return Err(PdfError::Unsupported("xref stream /Index is not a list")),
    };
    let widths = match stream.attrs.get("W").ok_or(KEY_ERROR)? {
        Obj::Array(a) => match &a[..] {
            [a, b, c] => [plain_int(a)?, plain_int(b)?, plain_int(c)?],
            _ => return Err(VALUE_ERROR),
        },
        _ => return Err(PdfError::Unsupported("xref stream /W is not a list")),
    };
    let data = ctx.stream_data(&stream)?;
    Ok(StreamXRef { stream, data, ranges, widths })
}

/// Numbers in xref streams are used unresolved; anything but an int fails later in odd ways.
fn plain_int(o: &Obj) -> Result<i64> {
    match o {
        Obj::Int(i) => Ok(*i),
        Obj::Bool(b) => Ok(*b as i64),
        _ => Err(PdfError::Unsupported("non-integer in xref stream dictionary")),
    }
}

/// `PDFXRefFallback.load`: scan the whole file for `N G obj` lines.
pub(super) fn load_fallback(ctx: &Ctx<'_>) -> Result<TableXRef> {
    let mut table = TableXRef::default();
    let mut parser = ctx.seek(0)?;
    let mut jumps = 0;
    while let Some((pos, line)) = parser.lexer.next_line()? {
        if line.starts_with(b"trailer") {
            load_trailer(ctx, pos, &mut table.trailer)?;
            break;
        }
        let Some((objid, genno)) = match_obj_cue(line) else { continue };
        let int = |s| match py_int(s) {
            PyInt::Value(v) => Ok(v),
            PyInt::Invalid => Err(VALUE_ERROR),
            PyInt::TooBig => Err(BIG_INT),
        };
        let (objid, genno) = (int(objid)?, int(genno)?);
        table.set(objid, Location { stream: None, index: pos as i64, genno });
        parser = ctx.seek(pos as i64)?;
        match parser.next_object(Some(ctx))?.ok_or(PSEOF)?.1 {
            Obj::Stream(s) if s.attrs.get("Type").is_some_and(|t| t.is_name("ObjStm")) => {
                ctx.store.take_parser_pos();
                expand_object_stream(ctx, &s, objid, &mut table)?;
                if let Some(pos) = ctx.store.take_parser_pos() {
                    // The original scans the same object for ever if this always leads back.
                    jumps += (pos <= parser.lexer.pos) as u32;
                    if jumps > MAX_JUMPS {
                        return Err(PdfError::Unsupported("fallback scan does not advance"));
                    }
                    parser = ctx.seek(pos as i64)?;
                }
            }
            _ => {}
        }
    }
    Ok(table)
}

fn expand_object_stream(
    ctx: &Ctx<'_>,
    stream: &Arc<Stream>,
    objid: i64,
    table: &mut TableXRef,
) -> Result<()> {
    let data = ctx.stream_data(stream)?;
    let objs = parse_all(&data, None)?;
    let pairs = (objs.len() / 2) as i64;
    // min(n, pairs) keeps n on a tie, and range() rejects a float.
    let n = match stream.attrs.get("N") {
        None => 0,
        Some(Obj::Int(n)) => pairs.min(*n),
        Some(Obj::Bool(b)) => pairs.min(*b as i64),
        Some(Obj::Real(n)) if (pairs as f64) < *n => pairs,
        Some(_) => return Err(TYPE_ERROR),
    };
    for index in 0..n {
        let inner = match objs[index as usize * 2] {
            Obj::Int(i) => i,
            Obj::Bool(b) => {
                table.odd_keys = true;
                b as i64
            }
            // A dict key 5.0 is the same as 5.
            Obj::Real(r) if r.trunc() == r && r.abs() < 1e18 => {
                table.odd_keys = true;
                r as i64
            }
            Obj::Array(_) | Obj::Dict(_) => return Err(TYPE_ERROR),
            _ => {
                table.odd_keys = true;
                continue;
            }
        };
        table.set(inner, Location { stream: Some(objid), index, genno: 0 });
    }
    Ok(())
}

/// `^(\d+)\s+(\d+)\s+obj\b` on the line decoded as Latin-1.
fn match_obj_cue(line: &[u8]) -> Option<(&[u8], &[u8])> {
    fn split(s: &[u8], pred: impl Fn(u8) -> bool) -> Option<(&[u8], &[u8])> {
        let n = s.iter().position(|&c| !pred(c)).unwrap_or(s.len());
        (n > 0).then(|| s.split_at(n))
    }
    let digit = |c: u8| c.is_ascii_digit();
    let space = |c: u8| matches!(c, 0x09..=0x0d | 0x1c..=0x20 | 0x85 | 0xa0);
    let (objid, rest) = split(line, digit)?;
    let (_, rest) = split(rest, space)?;
    let (genno, rest) = split(rest, digit)?;
    let (_, rest) = split(rest, space)?;
    let rest = rest.strip_prefix(b"obj")?;
    (!rest.first().is_some_and(|&c| is_word(c))).then_some((objid, genno))
}

/// Python `\w` for a Latin-1 character.
fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(c, b'_' | 0xaa | 0xb2 | 0xb3 | 0xb5 | 0xb9 | 0xba | 0xbc..=0xbe)
        || (c >= 0xc0 && c != 0xd7 && c != 0xf7)
}
