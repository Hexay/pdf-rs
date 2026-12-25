//! Driver for tests/diff/document.py. One case per stdin line: `<hex password> <hex pdf>`; one line
//! of `;`-separated fields per case on stdout, in the format of `dump_*` in the Python script.
use md5::{Digest, Md5};
use pdf_core::document::{Document, Page, decode_text};
use pdf_core::error::{PdfError, Result};
use pdf_core::object::{Dict, Name, Obj, Stream};
use std::fmt::Write as _;
use std::io::{BufRead, Write as _};

const MAX_OBJECTS: usize = 3000;
const MAX_RESOLVED: usize = 40;

fn main() {
    // Python threads get about this much stack.
    let run = std::thread::Builder::new().stack_size(1 << 20).spawn(run).expect("thread");
    run.join().expect("no panic");
}

fn run() {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("stdin");
        let (password, data) = line.split_once(' ').expect("two fields");
        let result = match password.strip_prefix("text:") {
            Some(_) => hex(decode_text(&unhex(data)).as_bytes()),
            None => {
                let password = String::from_utf8(unhex(password)).expect("utf-8 password");
                dump_document(&unhex(data), &password)
            }
        };
        writeln!(out, "{result}").expect("stdout");
        out.flush().expect("stdout");
    }
}

fn unhex(s: &str) -> Vec<u8> {
    let digit = |c: u8| (c as char).to_digit(16).expect("hex") as u8;
    s.as_bytes().chunks_exact(2).map(|p| digit(p[0]) << 4 | digit(p[1])).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn field<T>(result: Result<T>, show: impl Fn(&T) -> String) -> String {
    match result {
        Ok(v) => show(&v),
        Err(PdfError::Raises(name)) => format!("!{name}"),
        Err(PdfError::Unsupported(why)) => format!("?{why}"),
    }
}

fn dump_document(data: &[u8], password: &str) -> String {
    let doc = match Document::open(data.into(), password) {
        Ok(doc) => doc,
        Err(e) => return field(Err::<(), _>(e), |_| String::new()),
    };
    let mut fields = vec![
        format!("extractable={}", doc.is_extractable as u8),
        format!("catalog={}", dump_dict(&doc.catalog)),
    ];
    fields.extend(doc.info.iter().map(|d| format!("info={}", dump_dict(d))));
    fields.extend(doc.trailers().map(|d| format!("trailer={}", dump_dict(d))));
    fields.push(field(doc.pages(), |pages| {
        pages.iter().map(|p| dump_page(&doc, p)).collect::<Vec<_>>().join("|")
    }));
    let objids = doc.xref_objids();
    fields.push(field(objids.clone(), |lists| dump_objids(lists)));
    let Ok(lists) = objids else { return fields.join(";") };
    let mut ids: Vec<i64> = lists.concat().into_iter().take(MAX_OBJECTS).collect();
    ids.extend([0, -1, 7, 99999]);
    for &id in &ids {
        fields.push(format!("{id}={}", field(doc.get_object(id), dump)));
        let obj = match doc.get_object(id) {
            Ok(obj) => obj,
            Err(PdfError::Raises(_)) => continue,
            // The fields that follow would no longer line up.
            Err(PdfError::Unsupported(_)) => return fields.join(";"),
        };
        fields.push(field(helpers(&doc, &obj), |s| s.clone()));
        if let Obj::Stream(s) = &obj {
            fields.push(field(doc.stream_data(s), |d| digest(d)));
        }
    }
    for &id in ids.iter().take(MAX_RESOLVED) {
        fields.push(field(doc.resolve_all(&Obj::Ref(id)), |o| digest(dump(o).as_bytes())));
    }
    fields.join(";")
}

fn dump_objids(lists: &[Vec<i64>]) -> String {
    let show = |ids: &Vec<i64>| {
        let first = ids.iter().take(MAX_OBJECTS).map(i64::to_string).collect::<Vec<_>>();
        format!("{}:{}", ids.len(), first.join(","))
    };
    format!("[{}]", lists.iter().map(show).collect::<Vec<_>>().join(","))
}

/// The `*_value` helpers on the object and on its direct elements.
fn helpers(doc: &Document, obj: &Obj) -> Result<String> {
    let elements: Vec<Obj> = match obj {
        Obj::Array(a) => a.iter().take(8).cloned().collect(),
        Obj::Dict(d) => d.entries.iter().take(8).map(|e| e.1.clone()).collect(),
        _ => vec![obj.clone()],
    };
    let mut out = String::new();
    for o in &elements {
        let num = doc.num_value(o)?;
        let _ = write!(
            out,
            "{},{},{}{},{},{},{},{}/",
            doc.int_value(o)?,
            real(doc.float_value(o)?),
            num.int as u8,
            real(num.v),
            hex(&doc.str_value(o)?),
            doc.list_value(o)?.len(),
            doc.dict_value(o)?.entries.len(),
            doc.stream_value(o)?.raw.len(),
        );
    }
    Ok(out)
}

fn digest(data: &[u8]) -> String {
    format!("{}:{}", data.len(), hex(&Md5::digest(data)))
}

fn dump_page(doc: &Document, p: &Page) -> String {
    let rect = |r: &[pdf_core::num::Num; 4]| {
        r.iter().map(|n| format!("{}{}", n.int as u8, real(n.v))).collect::<Vec<_>>().join(",")
    };
    let contents: Vec<String> = p.contents.iter().map(|c| field(doc.resolve1(c), dump)).collect();
    format!(
        "page {} {} {:?} {} [{}] [{}] {} {}",
        p.objid,
        dump_dict(&p.attrs),
        p.label.as_ref().map(|l| hex(l.as_bytes())),
        dump(&p.resources),
        rect(&p.mediabox),
        rect(&p.cropbox),
        contents.join(","),
        p.rotate
    )
}

fn real(v: f64) -> String {
    format!("{:016x}", v.to_bits())
}

fn dump_dict(d: &Dict) -> String {
    let entries = d.entries.iter().map(|(k, v)| format!("{}:{}", hex(k.as_bytes()), dump(v)));
    format!("{{{}}}", entries.collect::<Vec<_>>().join(","))
}

fn dump_stream(s: &Stream) -> String {
    let id = s.objid.map_or("None".into(), |i| i.to_string());
    format!("S({id},{},{},{})", s.genno, dump_dict(&s.attrs), digest(&s.raw))
}

fn dump(o: &Obj) -> String {
    match o {
        Obj::Null => "n".into(),
        Obj::Bool(b) => format!("b{}", *b as u8),
        Obj::Int(i) => format!("i{i}"),
        Obj::Real(r) => format!("r{}", real(*r)),
        Obj::Str(s) => format!("s{}", hex(s)),
        Obj::Name(Name::Str(s)) => format!("/{}", hex(s.as_bytes())),
        Obj::Name(Name::Bytes(b)) => format!("/b{}", hex(b)),
        Obj::Keyword(k) => format!("k{}", hex(k)),
        Obj::Array(a) => format!("[{}]", a.iter().map(dump).collect::<Vec<_>>().join(",")),
        Obj::Dict(d) => dump_dict(d),
        Obj::Stream(s) => dump_stream(s),
        Obj::Ref(id) => format!("R{id}"),
    }
}
