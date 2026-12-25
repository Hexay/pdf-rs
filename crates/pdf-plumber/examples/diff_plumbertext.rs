//! Driven by tests/diff/plumbertext.py. Reads one operation per line and prints one line each.
//! Numbers are `i<decimal>` or `f<bits as hex>`; strings are `x<utf-8 as hex>`; None is `-`.
use pdf_core::error::{PdfError, Result};
use pdf_core::num::Num;
use pdf_plumber::chars::{PChar, PageGeometry, place_bbox};
use pdf_plumber::text::*;
use std::fmt::Write as _;
use std::io::{Read, Write as _};
use std::str::SplitAsciiWhitespace;

struct Tokens<'a>(SplitAsciiWhitespace<'a>);

impl<'a> Tokens<'a> {
    fn word(&mut self) -> &'a str {
        self.0.next().expect("missing token")
    }
    fn opt_num(&mut self) -> Option<Num> {
        let t = self.word();
        match t.as_bytes()[0] {
            b'-' => None,
            b'i' => Some(Num { v: t[1..].parse::<i64>().unwrap() as f64, int: true }),
            _ => Some(Num::float(f64::from_bits(u64::from_str_radix(&t[1..], 16).unwrap()))),
        }
    }
    fn num(&mut self) -> Num {
        self.opt_num().expect("number")
    }
    fn int(&mut self) -> i64 {
        self.word().parse().unwrap()
    }
    fn flag(&mut self) -> bool {
        self.word() == "1"
    }
    fn text(&mut self) -> String {
        let hex = &self.word()[1..];
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap();
        String::from_utf8((0..hex.len()).step_by(2).map(byte).collect()).unwrap()
    }
    fn dir(&mut self) -> Dir {
        match self.word() {
            "ttb" => Dir::Ttb,
            "btt" => Dir::Btt,
            "ltr" => Dir::Ltr,
            _ => Dir::Rtl,
        }
    }
    fn char(&mut self) -> PChar {
        PChar {
            x0: self.num(),
            x1: self.num(),
            top: self.num(),
            bottom: self.num(),
            doctop: self.num(),
            width: self.num(),
            height: self.num(),
            size: self.num(),
            upright: self.flag(),
            text: self.text().into(),
            extra: self.int() as u32,
        }
    }
    fn word_options(&mut self) -> WordOptions {
        WordOptions {
            x_tolerance: self.num(),
            y_tolerance: self.num(),
            x_tolerance_ratio: self.opt_num(),
            y_tolerance_ratio: self.opt_num(),
            keep_blank_chars: self.flag(),
            use_text_flow: self.flag(),
            vertical_ttb: self.flag(),
            horizontal_ltr: self.flag(),
            line_dir: self.dir(),
            char_dir: self.dir(),
            line_dir_rotated: self.dir(),
            char_dir_rotated: self.dir(),
            split_at_punctuation: self.text(),
            expand_ligatures: self.flag(),
        }
    }
    fn map_options(&mut self) -> TextMapOptions {
        TextMapOptions {
            layout: self.flag(),
            layout_width: self.num(),
            layout_height: self.num(),
            layout_width_chars: self.int(),
            layout_height_chars: self.int(),
            layout_bbox: [self.num(), self.num(), self.num(), self.num()],
            x_density: self.num(),
            y_density: self.num(),
            x_shift: self.num(),
            y_shift: self.num(),
            y_tolerance: self.num(),
            line_dir: self.dir(),
            char_dir: self.dir(),
            line_dir_render: self.dir(),
            char_dir_render: self.dir(),
            use_text_flow: self.flag(),
            presorted: self.flag(),
            expand_ligatures: self.flag(),
        }
    }
}

fn put_num(out: &mut String, n: Num) {
    match n.int {
        true => write!(out, "i{} ", n.v as i64).unwrap(),
        false => write!(out, "f{:016x} ", n.v.to_bits()).unwrap(),
    }
}

fn put_text(out: &mut String, s: &str) {
    out.push('x');
    s.bytes().for_each(|b| write!(out, "{b:02x}").unwrap());
    out.push(' ');
}

fn put_indices(out: &mut String, indices: &[u32]) {
    let joined: Vec<String> = indices.iter().map(u32::to_string).collect();
    write!(out, "[{}] ", joined.join(",")).unwrap();
}

fn put_map(out: &mut String, map: &TextMap) {
    for (letter, source) in &map.tuples {
        write!(out, "{}:{} ", *letter as u32, source.map_or(-1, i64::from)).unwrap();
    }
    put_text(out, &map.as_string);
}

fn put_word(out: &mut String, w: &Word) {
    put_text(out, &w.text);
    [w.x0, w.x1, w.top, w.doctop, w.bottom, w.height, w.width].into_iter().for_each(|n| put_num(out, n));
    write!(out, "{} {} ", w.upright as u8, format!("{:?}", w.direction).to_lowercase()).unwrap();
    put_indices(out, &w.chars);
}

fn run(op: &str, t: &mut Tokens<'_>, chars: &[PChar], out: &mut String) -> Result<()> {
    match op {
        "words" => extract_words(chars, &t.word_options())?.iter().for_each(|w| put_word(out, w)),
        "map" => put_map(out, &chars_to_textmap(chars, &t.word_options(), &t.map_options())?),
        "wordmap" => {
            let words = extract_words(chars, &t.word_options())?;
            put_map(out, &wordmap_to_textmap(chars, &words, &t.map_options())?);
        }
        "text" => {
            let (words, x, y) = (t.word_options(), t.num(), t.num());
            put_text(out, &extract_text(chars, &words, x, y, t.dir(), t.dir())?);
        }
        "simple" => put_text(out, &extract_text_simple(chars, t.num(), t.num())?),
        "dedupe" => put_indices(out, &dedupe_chars(chars, t.num())?),
        "cluster" => {
            let (tolerance, preserve, count) = (t.num(), t.flag(), t.int());
            let keys: Vec<Num> = (0..count).map(|_| t.num()).collect();
            cluster_indices(&keys, tolerance, preserve).iter().for_each(|g| put_indices(out, g));
        }
        "place" => {
            let geometry = PageGeometry {
                height: t.num(),
                mb_x0: t.num(),
                mb_top: t.num(),
                initial_doctop: t.num(),
            };
            let bbox = [t.num(), t.num(), t.num(), t.num()];
            let p = place_bbox(&bbox, &geometry);
            [p.x0, p.x1, p.top, p.bottom, p.doctop].into_iter().for_each(|n| put_num(out, n));
        }
        _ => panic!("unknown operation {op}"),
    }
    Ok(())
}

/// Repeats every operation and reports nanoseconds, for `--bench` runs.
fn bench(op: &str, line: &str, chars: &[PChar]) -> u128 {
    let start = std::time::Instant::now();
    let mut out = String::new();
    let _ = run(op, &mut skip_op(line), chars, &mut out);
    std::hint::black_box(out);
    start.elapsed().as_nanos()
}

fn skip_op(line: &str) -> Tokens<'_> {
    let mut t = Tokens(line.split_ascii_whitespace());
    t.word();
    t
}

fn main() {
    let benching = std::env::args().any(|a| a == "--bench");
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let mut chars: Vec<PChar> = Vec::new();
    let mut out = String::new();
    for line in input.lines() {
        let op = line.split(' ').next().unwrap();
        match op {
            "chars" => chars.clear(),
            "c" => chars.push(skip_op(line).char()),
            _ if benching => {
                let best = (0..20).map(|_| bench(op, line, &chars)).min().unwrap();
                writeln!(out, "{op} {} chars: {best} ns", chars.len()).unwrap();
            }
            _ => {
                let start = out.len();
                match run(op, &mut skip_op(line), &chars, &mut out) {
                    Ok(()) => {}
                    Err(e) => {
                        out.truncate(start);
                        match e {
                            PdfError::Raises(what) => write!(out, "!raises {what}").unwrap(),
                            PdfError::Unsupported(why) => write!(out, "!unsupported {why}").unwrap(),
                        }
                    }
                }
                out.push('\n');
            }
        }
    }
    std::io::stdout().write_all(out.as_bytes()).unwrap();
}
