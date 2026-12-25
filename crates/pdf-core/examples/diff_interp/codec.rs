//! The token format of tests/diff/interp_record.py.
use pdf_core::num::Num;
use pdf_core::object::{Dict, Name, Obj, Stream};
use std::fmt::Write as _;
use std::sync::{Arc, OnceLock};

pub type Tokens<'a> = std::str::SplitAsciiWhitespace<'a>;

pub fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn text(s: &str) -> Arc<str> {
    String::from_utf8(unhex(s)).unwrap().into()
}

pub fn count(t: &mut Tokens) -> usize {
    t.next().unwrap().parse().unwrap()
}

fn read_dict(t: &mut Tokens, n: usize) -> Dict {
    Dict { entries: (0..n).map(|_| (text(&t.next().unwrap()[1..]), read(t))).collect() }
}

pub fn read(t: &mut Tokens) -> Obj {
    let token = t.next().unwrap();
    let rest = &token[1..];
    match token.as_bytes()[0] {
        b'N' => Obj::Null,
        b'T' => Obj::Bool(true),
        b'F' => Obj::Bool(false),
        b'I' => Obj::Int(rest.parse().unwrap()),
        b'R' => Obj::Real(f64::from_bits(u64::from_str_radix(rest, 16).unwrap())),
        b'S' => Obj::Str(unhex(rest).into()),
        b'n' => Obj::Name(Name::Str(text(rest))),
        b'b' => Obj::Name(Name::Bytes(unhex(rest).into())),
        b'K' => Obj::Keyword(unhex(rest).into()),
        b'P' => Obj::Ref(rest.parse().unwrap()),
        b'A' => Obj::Array(Arc::new((0..rest.parse().unwrap()).map(|_| read(t)).collect())),
        b'D' => Obj::Dict(Arc::new(read_dict(t, rest.parse().unwrap()))),
        b'O' => {
            let n = count(t);
            Obj::Stream(Arc::new(Stream {
                attrs: read_dict(t, n),
                raw: Vec::new().into(),
                objid: rest.parse().ok(),
                genno: 0,
                encrypted: false,
                decoded: OnceLock::new(),
            }))
        }
        c => panic!("bad token {}", c as char),
    }
}

pub fn read_num(t: &mut Tokens) -> Num {
    read(t).as_num().unwrap().unwrap()
}

pub fn write_obj(out: &mut String, o: &Obj) {
    let hex = |out: &mut String, b: &[u8]| b.iter().for_each(|b| write!(out, "{b:02x}").unwrap());
    match o {
        Obj::Null => out.push('N'),
        Obj::Bool(b) => out.push(if *b { 'T' } else { 'F' }),
        Obj::Int(i) => write!(out, "I{i}").unwrap(),
        Obj::Real(r) => write_num(out, Num::float(*r)),
        Obj::Str(s) => (out.push('S'), hex(out, s)).1,
        Obj::Name(Name::Str(s)) => (out.push('n'), hex(out, s.as_bytes())).1,
        Obj::Name(Name::Bytes(s)) => (out.push('b'), hex(out, s)).1,
        Obj::Keyword(s) => (out.push('K'), hex(out, s)).1,
        Obj::Ref(i) => write!(out, "P{i}").unwrap(),
        Obj::Array(a) => {
            write!(out, "A{}", a.len()).unwrap();
            a.iter().for_each(|o| (out.push(' '), write_obj(out, o)).1);
        }
        Obj::Dict(d) => (write!(out, "D{}", d.entries.len()).unwrap(), write_entries(out, d)).1,
        Obj::Stream(s) => {
            match s.objid {
                Some(id) => write!(out, "O{id} {}", s.attrs.entries.len()).unwrap(),
                None => write!(out, "O- {}", s.attrs.entries.len()).unwrap(),
            }
            write_entries(out, &s.attrs);
        }
    }
    fn write_entries(out: &mut String, d: &Dict) {
        for (k, v) in &d.entries {
            out.push_str(" k");
            k.bytes().for_each(|b| write!(out, "{b:02x}").unwrap());
            out.push(' ');
            write_obj(out, v);
        }
    }
}

pub fn write_num(out: &mut String, n: Num) {
    if n.int {
        assert!(n.v.fract() == 0.0 && !(n.v == 0.0 && n.v.is_sign_negative()));
        write!(out, "I{}", n.v as i64).unwrap()
    } else if n.v.is_nan() {
        out.push_str("Rnan")
    } else {
        write!(out, "R{:016x}", n.v.to_bits()).unwrap()
    }
}

pub fn write_nums(out: &mut String, nums: &[Num]) {
    nums.iter().for_each(|n| (out.push(' '), write_num(out, *n)).1);
}
