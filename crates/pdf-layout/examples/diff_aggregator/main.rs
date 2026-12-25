//! Replays device events from stdin and dumps the resulting pages; driven by
//! tests/diff/aggregator.py, which documents the line format.
use pdf_core::error::PdfError;
use pdf_core::font::{Font, Glyph, PyText};
use pdf_core::interp::{CharEvent, Color, ColorSpace, Device, GraphicState, PathOp};
use pdf_core::num::{MATRIX_IDENTITY, Num};
use pdf_core::object::{Dict, Name, Obj, Stream};
use pdf_layout::aggregator::{Analyzer, Options};
use pdf_layout::convert::text;
use pdf_layout::items::LtPage;
use std::io::{BufRead, Write};
use std::sync::{Arc, OnceLock};

mod dump;
mod tree;
use dump::{dump, put, put_text, unhex};
use tree::tree;

type Res<T> = Result<T, PdfError>;

/// Only what the aggregator reads.
fn stub_font(id: usize, vertical: bool, descent: Num) -> Arc<Font> {
    let fontname = PyText::Str(format!("F{id}").into());
    Arc::new(Font::from_glyphs(fontname, vertical, false, descent, []))
}

fn empty_stream() -> Stream {
    let (attrs, raw, decoded) = (Dict::default(), Vec::new().into(), OnceLock::new());
    Stream {
        attrs,
        raw,
        objid: None,
        genno: 0,
        encrypted: false,
        decoded,
    }
}

struct Tokens<'a>(std::str::SplitAsciiWhitespace<'a>);

fn parse_num(t: &str) -> Num {
    match t.split_at(1) {
        ("i", v) => Num::from_i64(v.parse().unwrap()).unwrap(),
        (_, "nan") => Num::float(f64::NAN),
        (_, v) => Num::float(f64::from_bits(u64::from_str_radix(v, 16).unwrap())),
    }
}

impl<'a> Tokens<'a> {
    fn word(&mut self) -> &'a str {
        self.0.next().unwrap()
    }
    fn num(&mut self) -> Num {
        parse_num(self.word())
    }
    fn nums<const N: usize>(&mut self) -> [Num; N] {
        std::array::from_fn(|_| self.num())
    }
    fn index(&mut self) -> usize {
        self.word().parse().unwrap()
    }
    fn flag(&mut self) -> bool {
        self.index() == 1
    }
    fn text(&mut self) -> String {
        String::from_utf8(unhex(self.word())).unwrap()
    }
}

/// `gid` stands in for the colours and the dash so that the dump can check they are passed on.
fn gstate(gid: i32, linewidth: Num) -> Arc<GraphicState> {
    let cs = Arc::new(ColorSpace {
        name: "DeviceGray".into(),
        ncomponents: 1,
    });
    Arc::new(GraphicState {
        linewidth,
        linecap: None,
        linejoin: None,
        miterlimit: None,
        dash: (gid % 2 == 1).then(|| (Obj::Int(gid.into()), Obj::Null)),
        intent: None,
        flatness: None,
        scolor: Color::Gray(Num::int(gid)),
        scs: cs.clone(),
        ncolor: Color::Gray(Num::int(gid + 1)),
        ncs: cs,
    })
}

fn path_ops(t: &mut Tokens) -> Vec<PathOp> {
    let mut ops = Vec::new();
    while let Some(op) = t.0.next() {
        ops.push(match op {
            "m" => PathOp::M(t.nums()),
            "l" => PathOp::L(t.nums()),
            "c" => PathOp::C(t.nums()),
            "v" => PathOp::V(t.nums()),
            "y" => PathOp::Y(t.nums()),
            _ => PathOp::H,
        });
    }
    ops
}

fn begin_tag(a: &mut Analyzer, t: &mut Tokens) -> Res<()> {
    let kind = t.word();
    let raw = unhex(t.word());
    let name = match kind {
        "s" => Name::Str(String::from_utf8(raw).unwrap().into()),
        _ => Name::Bytes(raw.into()),
    };
    let mut dict = Dict::default();
    dict.insert("X".into(), Obj::Int(1));
    let props = match t.word() {
        "-" => None,
        "L" => Some(Obj::Name(Name::Str("MCID".into()))),
        "0" => Some(Obj::Dict(Arc::new(dict))),
        mcid => {
            let v = if mcid == "N" {
                Obj::Null
            } else {
                Obj::Int(mcid.parse().unwrap())
            };
            dict.insert("MCID".into(), v);
            Some(Obj::Dict(Arc::new(dict)))
        }
    };
    a.begin_tag(&Obj::Name(name), props.as_ref())
}

fn render_char(a: &mut Analyzer, t: &mut Tokens, fonts: &[Arc<Font>]) -> Res<()> {
    let font = &fonts[t.index()];
    let gstate = gstate(t.index() as i32, Num::ZERO);
    let ev = CharEvent {
        matrix: t.nums(),
        font,
        fontsize: t.num(),
        scaling: t.num(),
        rise: t.num(),
        cid: t.word().parse().unwrap(),
        gstate: &gstate,
    };
    let width = t.num();
    let disp = match t.word() {
        "N" => Some((None, t.num())),
        "V" => Some((Some(t.num()), t.num())),
        _ => None,
    };
    let text = match t.word() {
        "!" => None,
        w => Some(String::from_utf8(unhex(w)).unwrap().into()),
    };
    a.add_char(&ev, Glyph { text, width, disp }).map(drop)
}

fn event(a: &mut Analyzer, kind: &str, t: &mut Tokens, fonts: &[Arc<Font>]) -> Res<()> {
    match kind {
        "M" => a.set_ctm(&t.nums()),
        "G" => a.begin_figure(&t.text(), &t.nums(), &t.nums())?,
        "g" => a.end_figure()?,
        "I" => a.render_image(&t.text(), &Arc::new(empty_stream()))?,
        "p" => {
            let gs = gstate(t.index() as i32, t.num());
            let (stroke, fill, evenodd) = (t.flag(), t.flag(), t.flag());
            a.paint_path(&gs, stroke, fill, evenodd, &path_ops(t))?;
        }
        "c" => render_char(a, t, fonts)?,
        "T" => begin_tag(a, t)?,
        _ => a.end_tag()?,
    }
    Ok(())
}

/// Limits and errors that no recorded page of the original can show.
fn check_limits() -> Res<()> {
    let (font, gs) = (stub_font(0, false, Num::ZERO), gstate(0, Num::ONE));
    let unit = [Num::ZERO, Num::ZERO, Num::ONE, Num::ONE];
    let (matrix, one) = (MATRIX_IDENTITY, Num::ONE);
    let ev = CharEvent {
        matrix,
        font: &font,
        fontsize: one,
        scaling: one,
        rise: one,
        cid: 1,
        gstate: &gs,
    };
    let glyph = Glyph {
        text: None,
        width: one,
        disp: None,
    };
    let stream = Arc::new(empty_stream());

    let opts = Options {
        max_chars: Some(2),
        text_only: true,
        ..Options::default()
    };
    let mut a = Analyzer::new(1, &opts);
    a.add_char(&ev, glyph.clone())?;
    a.add_char(&ev, glyph.clone())?;
    let refused = a.add_char(&ev, glyph).unwrap_err();
    assert_eq!(refused, PdfError::Unsupported("char limit"));
    a.paint_path(&gs, true, true, false, &[PathOp::M([one; 2]), PathOp::H])?;
    a.render_image("Im", &stream)?;
    assert_eq!(a.finish()?.body.items.len(), 2);

    let mut a = Analyzer::new(1, &Options::default());
    let raised = Err(PdfError::Raises("AssertionError"));
    assert_eq!(a.render_image("Im", &stream), raised);
    assert_eq!(a.end_figure(), raised);
    let depth = (0..100_000)
        .take_while(|_| a.begin_figure("F", &unit, &matrix).is_ok())
        .count();
    assert_eq!(depth, 200);
    (0..depth).try_for_each(|_| a.end_figure())?;
    let mut s = String::new();
    text(&a.finish()?, false, &mut s)
}

fn main() {
    check_limits().unwrap();
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let mut fonts: Vec<Arc<Font>> = Vec::new();
    let mut state: Res<Analyzer> = Err(PdfError::Unsupported("no page"));
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut t = Tokens(line.split_ascii_whitespace());
        match t.word() {
            "f" => fonts.push(stub_font(fonts.len(), t.flag(), t.num())),
            "P" => {
                let pageno = t.word().parse().unwrap();
                let opts = Options {
                    marks: t.flag(),
                    ..Options::default()
                };
                let mut a = Analyzer::new(pageno, &opts);
                state = a.open_page(&t.nums(), &t.nums()).map(|()| a);
            }
            "X" => {
                let (pageid, show) = (t.word().parse().unwrap(), t.flag());
                let body = tree(
                    &mut t,
                    &stub_font(0, false, Num::ZERO),
                    &gstate(0, Num::ZERO),
                );
                let (bbox, rotate, marks) = ([Num::ZERO; 4], Num::ZERO, Vec::new());
                let mut s = String::new();
                text(
                    &LtPage {
                        pageid,
                        bbox,
                        rotate,
                        body,
                        marks,
                    },
                    show,
                    &mut s,
                )
                .unwrap();
                let mut hex = String::new();
                put_text(&mut hex, s.as_bytes());
                writeln!(out, "{hex}\n=").unwrap();
            }
            "E" => {
                let done = std::mem::replace(&mut state, Err(PdfError::Unsupported("no page")));
                match done.and_then(Analyzer::finish) {
                    Err(e) => writeln!(out, "! {e:?}").unwrap(),
                    Ok(page) => {
                        let mut s = format!("P {}", page.pageid);
                        put(&mut s, &page.bbox);
                        put(&mut s, &[page.rotate]);
                        s.push('\n');
                        dump(&page, &page.body, &mut s);
                        out.write_all(s.as_bytes()).unwrap();
                    }
                }
                writeln!(out, "=").unwrap();
            }
            kind => {
                if let Ok(a) = &mut state
                    && let Err(e) = event(a, kind, &mut t, &fonts)
                {
                    state = Err(e);
                }
            }
        }
    }
}
