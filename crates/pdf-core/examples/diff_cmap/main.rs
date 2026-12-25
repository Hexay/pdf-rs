//! Driver for tests/diff/cmap.py. One tab-separated request per line, byte arguments in hex:
//!
//! D name code       get_cmap(name).decode(code)
//! U name vertical   all of get_unicode_map(name, vertical)
//! T data            all of the FileUnicodeMap after CMapParser(map, data).run()
//! F data code       FileCMap after the same, then decode(code)
//! A ops code        FileCMap.add_code2cid for each "code=cid," in ops, then decode(code)
//! I cid             IdentityUnicodeMap().get_unichr(cid)
//! E                 empty_cmap()
//!
//! N name text       defines a glyph name for the following requests; not answered
//!
//! With --lexer, `parser::Lexer` replaces the private tokenizer. `--bench N` times T requests.
mod tokenizer;

use pdf_core::cmap::parser::{CMapSink, run};
use pdf_core::cmap::{self, CMap, FileCMap, FileUnicodeMap};
use pdf_core::error::{PdfError, Result};
use pdf_core::parser::Lexer;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{BufRead, Write as _};

thread_local! {
    static GLYPHS: RefCell<HashMap<String, String>> = RefCell::default();
}

fn name2unicode(name: &str) -> Option<String> {
    GLYPHS.with_borrow(|glyphs| glyphs.get(name).cloned())
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

fn unhex_str(text: &str) -> String {
    String::from_utf8(unhex(text)).unwrap()
}

fn decoded(map: &dyn CMap, code: &[u8]) -> Result<String> {
    let mut cids = Vec::new();
    map.decode(code, &mut cids)?;
    let mut out = format!("V{}", map.is_vertical() as u8);
    for cid in cids {
        write!(out, " {cid}").unwrap();
    }
    Ok(out)
}

fn dump(entries: impl Iterator<Item = (i64, std::sync::Arc<str>)>) -> String {
    let mut entries: Vec<_> = entries.collect();
    entries.sort();
    let mut out = String::from("M");
    for (cid, text) in entries {
        write!(out, " {cid}:").unwrap();
        for c in text.chars() {
            write!(out, "{:x},", c as u32).unwrap();
        }
    }
    out
}

fn parse(data: &[u8], sink: &mut impl CMapSink, use_lexer: bool) -> Result<()> {
    if use_lexer {
        run(&mut Lexer::new(data, 0), sink)
    } else {
        run(&mut tokenizer::Tokenizer { data, pos: 0 }, sink)
    }
}

fn answer(line: &str, use_lexer: bool) -> Result<String> {
    let mut args = line.split('\t');
    let command = args.next().unwrap();
    let mut arg = || args.next().unwrap_or("");
    let not_found = || Ok("NF".to_string());
    match command {
        "D" => match cmap::get_cmap(&unhex_str(arg()))? {
            Some(map) => decoded(&*map, &unhex(arg())),
            None => not_found(),
        },
        "U" => match cmap::get_unicode_map(&unhex_str(arg()), arg() == "1")? {
            Some(map) => Ok(dump((-3..70_000).filter_map(|cid| Some((cid, map.get(cid)?))))),
            None => not_found(),
        },
        "T" => {
            let mut map = FileUnicodeMap::with_names(name2unicode);
            parse(&unhex(arg()), &mut map, use_lexer)?;
            for (cid, text) in map.entries() {
                assert_eq!(cmap::UnicodeMap::get(&map, cid), Some(text));
            }
            Ok(dump(map.entries()))
        }
        "F" => {
            let mut map = FileCMap::default();
            parse(&unhex(arg()), &mut map, use_lexer)?;
            decoded(&map, &unhex(arg()))
        }
        "A" => {
            let mut map = FileCMap::default();
            for op in arg().split_terminator(',') {
                let (code, cid) = op.split_once('=').unwrap();
                map.add_code2cid(&unhex_str(code), cid.parse().unwrap())?;
            }
            decoded(&map, &unhex(arg()))
        }
        "I" => {
            let cid = arg().parse().unwrap();
            Ok(dump(cmap::identity_unicode_map().try_get(cid)?.map(|t| (cid, t)).into_iter()))
        }
        "E" => decoded(&*cmap::empty_cmap(), b"\0A\0B"),
        _ => panic!("unknown request"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let use_lexer = args.iter().any(|a| a == "--lexer");
    let bench = args.iter().position(|a| a == "--bench").map(|i| args[i + 1].parse().unwrap());
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        if let Some((name, text)) = line.strip_prefix("N\t").and_then(|l| l.split_once('\t')) {
            GLYPHS.with_borrow_mut(|glyphs| glyphs.insert(unhex_str(name), unhex_str(text)));
            continue;
        }
        if let Some(rounds) = bench {
            let data = unhex(line.split('\t').nth(1).unwrap());
            let start = std::time::Instant::now();
            for _ in 0..rounds {
                let mut map = FileUnicodeMap::with_names(name2unicode);
                let _ = std::hint::black_box(parse(&data, &mut map, use_lexer));
                std::hint::black_box(map);
            }
            let each = start.elapsed().as_secs_f64() / rounds as f64;
            writeln!(out, "{each:.9}").unwrap();
            continue;
        }
        let text = answer(&line, use_lexer).unwrap_or_else(|e| match e {
            PdfError::Unsupported(why) => format!("UNSUPPORTED {why}"),
            PdfError::Raises(name) => format!("RAISES {name}"),
        });
        writeln!(out, "{text}").unwrap();
    }
}
