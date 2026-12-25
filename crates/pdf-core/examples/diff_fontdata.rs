//! Line server for tests/diff/fontdata.py. Text is hex-encoded UTF-8; see that file for the format.
use pdf_core::error::PdfError;
use pdf_core::font::data::{
    Encoding, base_encoding, name2unicode, standard_metrics, try_name2unicode,
};
use pdf_core::num::Num;
use pdf_core::object::{Name, Obj};
use std::fmt::Write as _;
use std::io::{BufRead, BufWriter, Write, stdin, stdout};

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn text(s: &str) -> String {
    String::from_utf8(unhex(s)).unwrap()
}

fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

fn num(n: Num) -> String {
    format!("{}{:016x}", if n.int { 'i' } else { 'f' }, n.v.to_bits())
}

fn name(arg: &str) -> String {
    let name = text(arg);
    let result = try_name2unicode(&name);
    assert_eq!(result.clone().ok(), name2unicode(&name));
    match result {
        Ok(s) => hex(&s),
        Err(PdfError::Raises(class)) => class.into(),
        Err(e) => format!("{e:?}"),
    }
}

fn diff_item(token: &str) -> Obj {
    let (kind, value) = token.split_at(1);
    match kind {
        "i" => Obj::Int(value.parse().unwrap()),
        "t" => Obj::Bool(true),
        "f" => Obj::Bool(false),
        "n" => Obj::Name(Name::Str(text(value).into())),
        "b" => Obj::Name(Name::Bytes(unhex(value).into())),
        "r" => Obj::Real(value.parse().unwrap()),
        "s" => Obj::Str(unhex(value).into()),
        "0" => Obj::Null,
        _ => panic!("{token}"),
    }
}

fn encoding(arg: &str, items: &str) -> String {
    let base = text(arg);
    let diff: Vec<Obj> = items.split_whitespace().map(diff_item).collect();
    let encoding = Encoding::new(&base, &diff);
    let mut out = String::new();
    for code in 0..=255 {
        let got = encoding.get(code);
        if diff.is_empty() {
            assert_eq!(got, base_encoding(&base, code));
        }
        if let Some(s) = got {
            write!(out, "{code}:{} ", hex(s)).unwrap();
        }
    }
    out
}

fn metrics(arg: &str) -> String {
    let Some(m) = standard_metrics(&text(arg)) else { return "KeyError".into() };
    let mut out = format!("{} {} {}", m.font_name, num(m.ascent), num(m.descent));
    for n in m.bbox {
        write!(out, " {}", num(n)).unwrap();
    }
    for (c, n) in m.widths {
        write!(out, " {:x}={}", *c as u32, num(*n)).unwrap();
    }
    out
}

fn width(font: &str, arg: &str) -> String {
    let m = standard_metrics(&text(font)).unwrap();
    m.width(&text(arg)).map_or("None".into(), num)
}

fn main() {
    let mut out = BufWriter::new(stdout().lock());
    for line in stdin().lock().lines() {
        let line = line.unwrap();
        let mut f = line.split('\t');
        let (op, a, b) = (f.next().unwrap(), f.next().unwrap(), f.next().unwrap_or(""));
        let answer = match op {
            "N" => name(a),
            "E" => encoding(a, b),
            "M" => metrics(a),
            "W" => width(a, b),
            _ => panic!("{op}"),
        };
        writeln!(out, "{answer}").unwrap();
    }
}
