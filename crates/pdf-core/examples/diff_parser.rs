//! Rust side of tests/diff/parser.py. Usage: diff_parser <case file>; one output line per case.
//!
//! Case lines, tab separated, data in hex (`=` repeats the previous line's data):
//!   content  data,data,...
//!   ops      <fallback><object_stream><encrypted> <start>  op,op,...  data
//!   stack    data
//!   rev      data
//! Ops: t token, l line, o object, O objects to EOF, T tokens to EOF, L lines to EOF, s<pos>, p<n>.
//! `bench <file> <rounds>` times ContentParser on `data,data,...` lines.
use pdf_core::error::{PdfError, Result};
use pdf_core::object::{Name, Obj};
use pdf_core::parser::{
    ContentParser, LengthResolver, ObjectParser, StackParser, Token, py_repr, rev_lines,
};
use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::Arc;

/// Same rules as FakeDoc in parser.py.
struct FakeDoc;

impl LengthResolver for FakeDoc {
    fn resolve_int(&self, obj: &Obj) -> Result<i64> {
        let Obj::Ref(id) = obj else { panic!("resolve_int on {obj:?}") };
        match id.rem_euclid(7) {
            0 | 1 => Ok(0),
            2 => Err(PdfError::Raises("PDFKeyError")),
            3 => Err(PdfError::Raises("PDFTypeError")),
            _ => Ok(*id),
        }
    }
}

fn unhex(s: &str) -> Vec<u8> {
    let nibble = |c: u8| (c as char).to_digit(16).unwrap() as u8;
    s.as_bytes().chunks(2).map(|p| nibble(p[0]) << 4 | nibble(p[1])).collect()
}

fn hex(b: &[u8], out: &mut String) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    for &c in b {
        out.push(DIGITS[(c >> 4) as usize] as char);
        out.push(DIGITS[(c & 15) as usize] as char);
    }
}

fn tagged(tag: char, b: &[u8], out: &mut String) {
    out.push(tag);
    hex(b, out);
}

fn dump_dict(entries: &[(Arc<str>, Obj)], out: &mut String) {
    out.push('{');
    for (key, value) in entries {
        hex(key.as_bytes(), out);
        out.push(':');
        dump(value, out);
        out.push(',');
    }
    out.push('}');
}

fn dump(obj: &Obj, out: &mut String) {
    match obj {
        Obj::Null => out.push('N'),
        Obj::Bool(b) => out.push(if *b { 'T' } else { 'F' }),
        Obj::Int(i) => write!(out, "i{i}").unwrap(),
        Obj::Real(r) => write!(out, "f{:016x}", r.to_bits()).unwrap(),
        Obj::Str(s) => tagged('s', s, out),
        Obj::Name(Name::Str(s)) => tagged('n', s.as_bytes(), out),
        Obj::Name(Name::Bytes(b)) => tagged('b', b, out),
        Obj::Keyword(k) => tagged('k', k, out),
        Obj::Ref(id) => write!(out, "R{id}").unwrap(),
        Obj::Array(items) => {
            out.push('[');
            for item in items.iter() {
                dump(item, out);
                out.push(',');
            }
            out.push(']');
        }
        Obj::Dict(d) => dump_dict(&d.entries, out),
        Obj::Stream(s) => {
            out.push('S');
            if s.encrypted {
                out.push('e');
            }
            dump_dict(&s.attrs.entries, out);
            hex(&s.raw, out);
        }
    }
}

fn entry(pos: usize, obj: &Obj, out: &mut String) {
    write!(out, "@{pos}").unwrap();
    dump(obj, out);
    out.push(' ');
}

fn token(pos: usize, token: &Token, out: &mut String) {
    write!(out, "@{pos}").unwrap();
    match token {
        Token::Obj(obj) => dump(obj, out),
        Token::Keyword(k) => tagged('k', k, out),
    }
    out.push(' ');
}

const EOF: &str = "EOF ";

fn content(streams: &str, out: &mut String) -> Result<()> {
    let streams = match streams {
        "-" => Vec::new(),
        _ => streams.split(',').map(|s| unhex(s).into()).collect(),
    };
    let mut parser = ContentParser::new(streams);
    while let Some(obj) = parser.next_object()? {
        dump(&obj, out);
        out.push(' ');
    }
    out.push_str(EOF);
    Ok(())
}

fn run_ops(flags: &str, start: &str, ops: &str, data: &[u8], out: &mut String) -> Result<()> {
    let flags = flags.as_bytes();
    let mut p = ObjectParser::new(data, start.parse().unwrap(), flags[1] == b'1');
    p.fallback = flags[0] == b'1';
    p.encrypted = flags[2] == b'1';
    for op in ops.split(',') {
        let arg = || op[1..].parse::<usize>().unwrap();
        let all = op.as_bytes()[0].is_ascii_uppercase();
        loop {
            let more = match op.as_bytes()[0] {
                b't' | b'T' => {
                    p.lexer.next_token()?.map(|(pos, t)| token(pos, &t, out)).is_some()
                }
                b'l' | b'L' => match p.lexer.next_line()? {
                    Some((pos, line)) => {
                        write!(out, "@{pos}l").unwrap();
                        hex(line, out);
                        out.push(' ');
                        true
                    }
                    None => false,
                },
                b'o' | b'O' => {
                    p.next_object(Some(&FakeDoc))?.map(|(pos, o)| entry(pos, &o, out)).is_some()
                }
                b's' => {
                    p.seek(arg());
                    true
                }
                b'p' => {
                    p.stack.pop(arg()).for_each(|(pos, o)| entry(pos, &o, out));
                    out.push_str("; ");
                    true
                }
                _ => panic!("bad op"),
            };
            if !more {
                out.push_str(EOF);
            }
            if !more || !all {
                break;
            }
        }
    }
    Ok(())
}

/// Mirrors LoggingStack in parser.py.
fn stack(data: &[u8], out: &mut String) -> Result<()> {
    let mut p = StackParser::new(data);
    while let Some((pos, word)) = p.next_keyword()? {
        tagged('k', &word, out);
        out.push(' ');
        match word.len() % 4 {
            0 => p.stack.popall().for_each(|(pos, o)| entry(pos, &o, out)),
            1 => p.stack.pop(2).for_each(|(pos, o)| entry(pos, &o, out)),
            2 => {
                let popped: Vec<_> = p.stack.pop(1).collect();
                for (_, obj) in popped {
                    tagged('r', py_repr(&obj)?.as_bytes(), out);
                    out.push(' ');
                }
            }
            _ => p.stack.push(pos, Obj::Keyword(word)),
        }
    }
    out.push_str(EOF);
    p.stack.popall().for_each(|(pos, o)| entry(pos, &o, out));
    Ok(())
}

fn rev(data: &[u8], out: &mut String) {
    for line in rev_lines(data) {
        tagged('l', line, out);
        out.push(' ');
    }
}

fn bench(path: &str, rounds: usize) {
    let text = std::fs::read_to_string(path).unwrap();
    let pages: Vec<Vec<Arc<[u8]>>> =
        text.lines().map(|l| l.split(',').map(|s| unhex(s).into()).collect()).collect();
    let bytes: usize = pages.iter().flatten().map(|s| s.len()).sum();
    for _ in 0..rounds {
        let start = std::time::Instant::now();
        let mut objects = 0usize;
        for page in &pages {
            let mut parser = ContentParser::new(page.clone());
            while let Ok(Some(obj)) = parser.next_object() {
                std::hint::black_box(&obj);
                objects += 1;
            }
        }
        let t = start.elapsed().as_secs_f64();
        println!(
            "{objects} objects, {bytes} bytes, {:.2} ms, {:.0} MB/s, {:.1} ns/object",
            t * 1e3,
            bytes as f64 / t / 1e6,
            t * 1e9 / objects as f64
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args[1] == "bench" {
        return bench(&args[2], args[3].parse().unwrap());
    }
    let cases = std::fs::read_to_string(&args[1]).unwrap();
    let mut stdout = std::io::BufWriter::new(std::io::stdout().lock());
    let mut out = String::new();
    let mut data = Vec::new();
    for line in cases.lines() {
        out.clear();
        let f: Vec<&str> = line.split('\t').collect();
        if f[0] != "content" && f[f.len() - 1] != "=" {
            data = unhex(f[f.len() - 1]);
        }
        let result = match f[0] {
            "content" => content(f[1], &mut out),
            "ops" => run_ops(f[1], f[2], f[3], &data, &mut out),
            "stack" => stack(&data, &mut out),
            "rev" => {
                rev(&data, &mut out);
                Ok(())
            }
            other => panic!("bad mode {other}"),
        };
        match result {
            Ok(()) => {}
            Err(PdfError::Raises(name)) => write!(out, "!{name}").unwrap(),
            Err(PdfError::Unsupported(why)) => write!(out, "?{why}").unwrap(),
        }
        writeln!(stdout, "{out}").unwrap();
    }
}
