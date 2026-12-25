//! Driver for tests/diff/analysis.py: one case per stdin line, one analysed tree per stdout line.
//!
//! Tokens are space separated; numbers are `i<int>` or `f<hex bits>`.
//! case      = lo cm lm wm (bf | "N") detect_vertical all_texts container
//! container = x0 y0 x1 y1 count item*
//! item      = "C" bbox hextext | "O" | "F" container
//! With the argument `time`, prints microseconds per case instead of the tree.
use pdf_core::error::PdfError;
use pdf_core::font::{Font, PyText};
use pdf_core::interp::{Color, ColorSpace, GraphicState};
use pdf_core::num::{MATRIX_IDENTITY, Num, Rect};
use pdf_layout::analysis::analyze;
use pdf_layout::items::*;
use pdf_layout::params::LaParams;
use std::fmt::Write as _;
use std::io::{BufRead, Write as _};
use std::sync::Arc;

struct Reader<'a> {
    tokens: std::str::SplitAsciiWhitespace<'a>,
    font: Arc<Font>,
    gstate: Arc<GraphicState>,
}

fn num(t: &str) -> Num {
    match t.split_at(1) {
        ("i", v) => Num { v: v.parse::<i64>().unwrap() as f64, int: true },
        (_, v) => Num::float(f64::from_bits(u64::from_str_radix(v, 16).unwrap())),
    }
}

impl Reader<'_> {
    fn next(&mut self) -> &str {
        self.tokens.next().unwrap()
    }
    fn num(&mut self) -> Num {
        num(self.next())
    }
    fn rect(&mut self) -> Rect {
        [self.num(), self.num(), self.num(), self.num()]
    }
    fn params(&mut self) -> LaParams {
        LaParams {
            line_overlap: self.num(),
            char_margin: self.num(),
            line_margin: self.num(),
            word_margin: self.num(),
            boxes_flow: match self.next() {
                "N" => None,
                t => Some(num(t)),
            },
            detect_vertical: self.next() == "1",
            all_texts: self.next() == "1",
        }
    }
    fn char(&mut self) -> LtChar {
        let bbox = self.rect();
        let hex = self.next().trim_start_matches('x');
        let bytes = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
            .collect();
        let height = bbox[3] - bbox[1];
        LtChar {
            bbox,
            width: bbox[2] - bbox[0],
            height,
            size: height,
            adv: Num::ZERO,
            matrix: MATRIX_IDENTITY,
            upright: true,
            text: String::from_utf8(bytes).unwrap().into(),
            font: self.font.clone(),
            gstate: self.gstate.clone(),
            mark: None,
        }
    }
    fn container(&mut self) -> (Rect, Container) {
        let bbox = self.rect();
        let count: usize = self.next().parse().unwrap();
        let mut body = Container::default();
        for n in 0..count {
            let item = match self.next() {
                "C" => {
                    let char = self.char();
                    body.chars.push(char);
                    LtItem::Char(body.chars.len() as u32 - 1)
                }
                "O" => LtItem::Curve(Box::new(LtCurve {
                    kind: CurveKind::Curve,
                    bbox: [Num::ZERO; 4],
                    pts: vec![],
                    linewidth: Num::int(n as i32),
                    stroke: false,
                    fill: false,
                    evenodd: false,
                    stroking_color: Color::Gray(Num::ZERO),
                    non_stroking_color: Color::Gray(Num::ZERO),
                    original_path: vec![],
                    dashing_style: None,
                    mark: None,
                })),
                _ => {
                    let (bbox, body) = self.container();
                    let name = n.to_string();
                    let (matrix, mark) = (MATRIX_IDENTITY, None);
                    LtItem::Figure(Box::new(LtFigure { name, bbox, matrix, body, mark }))
                }
            };
            body.items.push(item);
        }
        (bbox, body)
    }
}

fn put_rect(out: &mut String, r: &Rect) {
    for n in r {
        if n.int {
            write!(out, "i{} ", n.v as i64).unwrap();
        } else {
            write!(out, "f{:x} ", n.v.to_bits()).unwrap();
        }
    }
}

fn put_line(out: &mut String, l: &LtTextLine) {
    out.push_str(if l.vertical { "LV " } else { "LH " });
    put_rect(out, &l.bbox);
    for item in &l.items {
        match item {
            LineItem::Char(i) => write!(out, "{i} ").unwrap(),
            LineItem::Anno(' ') => out.push_str("s "),
            LineItem::Anno('\n') => out.push_str("n "),
            LineItem::Anno(_) => out.push_str("? "),
        }
    }
}

fn put_group(out: &mut String, g: &GroupNode) {
    match g {
        GroupNode::Box(i) => write!(out, "B{i} ").unwrap(),
        GroupNode::Group { vertical, bbox, children } => {
            out.push_str(if *vertical { "( V " } else { "( H " });
            put_rect(out, bbox);
            children.iter().for_each(|c| put_group(out, c));
            out.push_str(") ");
        }
    }
}

fn put_container(out: &mut String, body: &Container) {
    out.push_str("{ ");
    for item in &body.items {
        match item {
            LtItem::Char(i) => write!(out, "C{i} ").unwrap(),
            LtItem::Curve(c) => write!(out, "O{} ", c.linewidth.v).unwrap(),
            LtItem::Image(_) => out.push_str("? "),
            LtItem::Figure(f) => {
                write!(out, "F{} ", f.name).unwrap();
                put_container(out, &f.body);
            }
            LtItem::TextBox(b) => {
                write!(out, "T{}{} ", if b.vertical { 'V' } else { 'H' }, b.index).unwrap();
                put_rect(out, &b.bbox);
                b.lines.iter().for_each(|l| put_line(out, l));
            }
            LtItem::TextLine(l) => {
                out.push_str("E ");
                put_line(out, l);
            }
        }
    }
    match &body.groups {
        None => out.push_str("N "),
        Some(groups) => {
            out.push_str("G ");
            groups.iter().for_each(|g| put_group(out, g));
        }
    }
    out.push_str("} ");
}

fn main() {
    let timing = std::env::args().nth(1).as_deref() == Some("time");
    let name = PyText::Str("F".into());
    let font = Arc::new(Font::from_glyphs(name, false, false, Num::ZERO, []));
    let space = Arc::new(ColorSpace { name: "DeviceGray".into(), ncomponents: 1 });
    let gstate = Arc::new(GraphicState {
        linewidth: Num::ZERO,
        linecap: None,
        linejoin: None,
        miterlimit: None,
        dash: None,
        intent: None,
        flatness: None,
        scolor: Color::Gray(Num::ZERO),
        scs: space.clone(),
        ncolor: Color::Gray(Num::ZERO),
        ncs: space,
    });
    let mut stdout = std::io::BufWriter::new(std::io::stdout().lock());
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let tokens = line.split_ascii_whitespace();
        let mut reader = Reader { tokens, font: font.clone(), gstate: gstate.clone() };
        let la = reader.params();
        let (bbox, mut body) = reader.container();
        let start = std::time::Instant::now();
        let result = analyze(&mut body, &bbox, &la);
        let elapsed = start.elapsed().as_micros();
        let mut out = String::new();
        match result {
            _ if timing => write!(out, "{elapsed}").unwrap(),
            Ok(()) => put_container(&mut out, &body),
            Err(PdfError::Unsupported(why)) => write!(out, "U {why}").unwrap(),
            Err(PdfError::Raises(what)) => write!(out, "R {what}").unwrap(),
        }
        writeln!(stdout, "{}", out.trim_end()).unwrap();
    }
}
