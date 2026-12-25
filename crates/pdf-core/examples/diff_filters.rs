//! Driver for tests/diff/filters.py. One request per line, `name int... hex`, one reply per line.
//! `--bench N` decodes every request N times and reports the time per filter on stderr.
use pdf_core::error::{PdfError, Result};
use pdf_core::filters::*;
use std::collections::BTreeMap;
use std::io::{BufRead, BufWriter, Write};
use std::panic::catch_unwind;
use std::time::{Duration, Instant};

struct Request {
    name: String,
    args: Vec<i64>,
    data: Vec<u8>,
}

fn parse(line: &str) -> Request {
    let mut parts: Vec<&str> = line.split(' ').collect();
    let hex = parts.pop().unwrap().as_bytes();
    let digit = |b: u8| (b as char).to_digit(16).unwrap() as u8;
    Request {
        name: parts[0].to_owned(),
        args: parts[1..].iter().map(|a| a.parse().unwrap()).collect(),
        data: hex
            .chunks(2)
            .map(|p| digit(p[0]) << 4 | digit(p[1]))
            .collect(),
    }
}

fn run(r: &Request) -> Result<Vec<u8>> {
    let (d, a) = (&r.data[..], &r.args[..]);
    match r.name.as_str() {
        "flate" => {
            let out = try_flate(d)?;
            assert_eq!(out, flate(d));
            Ok(out)
        }
        "lzw" => lzw(d),
        "ascii85" => ascii85(d),
        "asciihex" => asciihex(d),
        "runlength" => runlength(d),
        "ccitt" => ccitt(
            d,
            CcittParams {
                k: a[0],
                columns: a[1],
                encoded_byte_align: a[2] != 0,
                black_is_1: a[3] != 0,
            },
        ),
        "tiff" => tiff_predictor(a[0], a[1], a[2], d),
        "png" => png_predictor(a[0], a[1], a[2], d),
        other => panic!("unknown filter {other}"),
    }
}

fn reply(r: &Request) -> String {
    match catch_unwind(|| run(r)) {
        Err(_) => "panic".to_owned(),
        Ok(Err(PdfError::Raises(name))) => format!("raises {name}"),
        Ok(Err(PdfError::Unsupported(why))) => format!("unsupported {why}"),
        Ok(Ok(out)) => {
            const HEX: &[u8; 16] = b"0123456789abcdef";
            let mut line = String::with_capacity(3 + out.len() * 2);
            line.push_str("ok ");
            for b in out {
                line.push(HEX[usize::from(b >> 4)] as char);
                line.push(HEX[usize::from(b & 15)] as char);
            }
            line
        }
    }
}

fn bench(requests: &[Request], rounds: u32) {
    let mut totals: BTreeMap<&str, (Duration, usize, usize)> = BTreeMap::new();
    for r in requests {
        let start = Instant::now();
        let mut produced = 0;
        for _ in 0..rounds {
            let out = if r.name == "flate" {
                try_flate(&r.data)
            } else {
                run(r)
            };
            produced = out.map_or(0, |o| o.len());
        }
        let total = totals.entry(&r.name).or_default();
        *total = (
            total.0 + start.elapsed() / rounds,
            total.1 + r.data.len(),
            total.2 + produced,
        );
    }
    for (name, (time, read, written)) in totals {
        eprintln!("{name:10} {time:>12?} in {read} out {written}");
    }
}

fn main() {
    let lines = std::io::stdin().lock().lines();
    let requests = lines.map(|l| parse(&l.unwrap()));
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "--bench") {
        let requests: Vec<Request> = requests.collect();
        return bench(&requests, args[2].parse().unwrap());
    }
    let mut out = BufWriter::new(std::io::stdout().lock());
    for r in requests {
        writeln!(out, "{}", reply(&r)).unwrap();
    }
}
