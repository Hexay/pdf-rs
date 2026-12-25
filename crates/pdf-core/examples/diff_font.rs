//! Rust half of tests/diff/font.py. Tab-separated requests on stdin, one answer line each:
//! `T <hex font file>` or `F <pdf path> <objid> <cid,cid,...> <hex string to decode>`.
use pdf_core::document::Document;
use pdf_core::error::PdfError;
use pdf_core::font::{Font, Glyph, PyText, truetype};
use pdf_core::num::Num;
use pdf_core::object::Obj;
use std::fmt::Write as _;
use std::io::{BufRead, Write as _, stdin, stdout};

type Cached = (String, Result<Document, PdfError>);

fn main() {
    let mut out = stdout().lock();
    let mut open: Option<Cached> = None;
    for line in stdin().lock().lines() {
        let line = line.expect("utf-8 request");
        let fields: Vec<&str> = line.split('\t').collect();
        let answer = match fields[..] {
            ["T", data] => truetype_map(&unhex(data)),
            ["F", path, objid, cids, codes] => {
                if open.as_ref().is_none_or(|(p, _)| p != path) {
                    let data = std::fs::read(path).expect("readable pdf");
                    open = Some((path.into(), Document::open(data.into(), "")));
                }
                match &open.as_ref().expect("just opened").1 {
                    Ok(doc) => font(doc, objid.parse().expect("objid"), cids, &unhex(codes)),
                    Err(e) => Err(e.clone()),
                }
            }
            _ => panic!("bad request"),
        };
        writeln!(out, "{}", answer.unwrap_or_else(|e| failure(&e))).expect("stdout");
        out.flush().expect("stdout");
    }
}

fn unhex(s: &str) -> Vec<u8> {
    let digits = |p: &[u8]| std::str::from_utf8(p).ok().and_then(|p| u8::from_str_radix(p, 16).ok());
    s.as_bytes().chunks(2).map(|p| digits(p).expect("hex")).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn failure(e: &PdfError) -> String {
    match e {
        PdfError::Raises(name) => format!("!R {name}"),
        PdfError::Unsupported(why) => format!("!U {why}"),
    }
}

fn num(n: Num) -> String {
    if n.int { format!("i{}", n.v as i64) } else { format!("f{:016x}", n.v.to_bits()) }
}

fn truetype_map(data: &[u8]) -> Result<String, PdfError> {
    let Some(map) = truetype::create_unicode_map(data)? else { return Ok("none".into()) };
    let pairs = (0..=0xFFFF).filter_map(|gid| map.get(gid).map(|c| format!("{gid}:{c}")));
    Ok(format!("map {}", pairs.collect::<Vec<_>>().join(",")))
}

fn font(doc: &Document, objid: i64, cids: &str, codes: &[u8]) -> Result<String, PdfError> {
    let spec = doc.dict_value(&Obj::Ref(objid))?;
    let font = Font::load(doc, &spec)?;
    let name = match &font.fontname {
        PyText::Str(s) => format!("s{}", hex(s.as_bytes())),
        PyText::Bytes(b) => format!("b{}", hex(b)),
    };
    let mut decoded = Vec::new();
    font.decode(codes, &mut decoded)?;
    let (vertical, multibyte) = (u8::from(font.vertical), u8::from(font.multibyte));
    let mut s = format!("{name} {vertical}{multibyte} {} {decoded:?}", num(font.descent));
    for cid in cids.split(',').filter(|c| !c.is_empty()) {
        // Twice: the second answer comes from the cache.
        let cid = cid.parse().expect("cid");
        let answer = glyph(font.glyph(cid));
        assert_eq!(answer, glyph(font.glyph(cid)));
        s.push('|');
        s.push_str(&answer);
    }
    Ok(s)
}

fn glyph(g: Result<Glyph, PdfError>) -> String {
    let g = match g {
        Ok(g) => g,
        Err(e) => return failure(&e),
    };
    let text = g.text.map_or("-".into(), |t| format!("t{}", hex(t.as_bytes())));
    let disp = match g.disp {
        None => "-".into(),
        Some((vx, vy)) => format!("{},{}", vx.map_or("None".into(), num), num(vy)),
    };
    format!("{text} {} {disp}", num(g.width))
}
