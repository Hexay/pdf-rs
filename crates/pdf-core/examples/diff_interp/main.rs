//! Rust side of tests/diff/interp.py: replays recorded or scripted cases (one per stdin line) and
//! prints the device events of each.
mod codec;

use codec::{count, read, read_num, unhex, write_nums, write_obj};
use pdf_core::document::Page;
use pdf_core::error::{PdfError, Result};
use pdf_core::interp::env::{Content, Env, TextFont};
use pdf_core::interp::{CharEvent, Color, Device, GraphicState, PathOp, page_ctm, run_contents};
use pdf_core::num::{Matrix, Num, Rect};
use pdf_core::object::{Dict, Obj, Stream};
use rustc_hash::FxHashMap;
use std::fmt::Write as _;
use std::io::{BufRead, Write as _};
use std::sync::Arc;

struct FakeFont {
    index: usize,
    multibyte: bool,
    vertical: bool,
    int_advance: bool,
    decode: FxHashMap<Vec<u8>, Vec<i64>>,
}

struct Script(std::vec::IntoIter<Obj>);

impl Content for Script {
    fn next_object(&mut self) -> Result<Option<Obj>> {
        match self.0.next() {
            // The recorder marks a parser exception this way.
            Some(Obj::Ref(-1)) => Err(PdfError::Raises("Parser")),
            other => Ok(other),
        }
    }
}

struct FontRef(Arc<FakeFont>);

impl TextFont for FontRef {
    fn is_vertical(&self) -> bool {
        self.0.vertical
    }
    fn is_multibyte(&self) -> bool {
        self.0.multibyte
    }
    fn decode(&self, bytes: &[u8], out: &mut Vec<i64>) -> Result<()> {
        out.extend(self.0.decode.get(bytes).ok_or(PdfError::Raises("Undecoded"))?);
        Ok(())
    }
}

struct ScriptEnv {
    objects: FxHashMap<i64, Obj>,
    scripts: FxHashMap<String, Vec<Obj>>,
    fonts: Vec<Arc<FakeFont>>,
    cache: FxHashMap<i64, Arc<FontRef>>,
    caching: bool,
}

impl Env for ScriptEnv {
    type Font = FontRef;
    type Content = Script;
    fn resolve1(&mut self, o: &Obj) -> Result<Obj> {
        let mut o = o.clone();
        while let Obj::Ref(id) = o {
            o = self.objects.get(&id).cloned().ok_or(PdfError::Raises("Unrecorded object"))?;
        }
        Ok(o)
    }
    fn load_font(&mut self, spec: &Dict) -> Result<FontRef> {
        let index = match spec.get("__font") {
            Some(Obj::Int(i)) => *i,
            _ => 0,
        };
        let font = usize::try_from(index).ok().and_then(|i| self.fonts.get(i));
        font.cloned().map(FontRef).ok_or(PdfError::Raises("Font"))
    }
    fn font_cache(&mut self) -> (&mut FxHashMap<i64, Arc<FontRef>>, bool) {
        (&mut self.cache, self.caching)
    }
    fn content(&mut self, streams: &[Arc<Stream>]) -> Result<Script> {
        let ids: Vec<_> = streams.iter().map(|s| s.objid.unwrap().to_string()).collect();
        let script = self.scripts.get(&ids.join(",")).ok_or(PdfError::Raises("Unrecorded script"))?;
        Ok(Script(script.clone().into_iter()))
    }
}

#[derive(Default)]
struct Recorder {
    out: String,
    gstate: String,
}

impl Recorder {
    fn event(&mut self, name: &str, nums: &[Num]) {
        self.out.push('|');
        self.out.push_str(name);
        write_nums(&mut self.out, nums);
    }

    fn gstate(&mut self, g: &GraphicState) {
        let mut s = String::from("|G");
        write_nums(&mut s, &[g.linewidth]);
        for o in [&g.linecap, &g.linejoin, &g.miterlimit, &g.intent, &g.flatness] {
            s.push(' ');
            write_obj(&mut s, o.as_ref().unwrap_or(&Obj::Null));
        }
        if let Some((dash, phase)) = &g.dash {
            s.push_str(" dash ");
            write_obj(&mut s, dash);
            s.push(' ');
            write_obj(&mut s, phase);
        }
        for (color, space) in [(&g.scolor, &g.scs), (&g.ncolor, &g.ncs)] {
            write_color(&mut s, color);
            write!(s, " {}:{}", space.name, space.ncomponents).unwrap();
        }
        if s != self.gstate {
            self.out.push_str(&s);
            self.gstate = s;
        }
    }
}

fn write_color(s: &mut String, c: &Color) {
    match c {
        Color::Gray(v) => write_nums(s, &[*v]),
        Color::Rgb(v) => (s.push_str(" ("), write_nums(s, v)).1,
        Color::Cmyk(v) => (s.push_str(" ("), write_nums(s, v)).1,
        Color::Pattern(p) => write!(s, " '{p}'").unwrap(),
        Color::Uncolored(base, p) => (write_color(s, base), write!(s, "+'{p}'").unwrap()).1,
    }
}

impl Device<FontRef> for Recorder {
    fn set_ctm(&mut self, ctm: &Matrix) {
        self.event("ctm", ctm);
    }
    fn begin_page(&mut self, _: &Page, _: &Matrix) -> Result<()> {
        Ok(())
    }
    fn end_page(&mut self, _: &Page) -> Result<()> {
        Ok(())
    }
    fn begin_figure(&mut self, name: &str, bbox: &Rect, matrix: &Matrix) -> Result<()> {
        let nums = [&bbox[..], &matrix[..]].concat();
        // Inline images are named after their address.
        let inline = name.len() > 8 && name.bytes().all(|b| b.is_ascii_digit());
        self.event(&format!("fig {}", if inline { "#" } else { name }), &nums);
        Ok(())
    }
    fn end_figure(&mut self) -> Result<()> {
        self.event("endfig", &[]);
        Ok(())
    }
    fn paint_path(&mut self, g: &Arc<GraphicState>, s: bool, f: bool, e: bool, path: &[PathOp]) -> Result<()> {
        self.gstate(g);
        self.event(&format!("path {}{}{}", s as u8, f as u8, e as u8), &[]);
        for op in path {
            let (name, nums): (&str, &[Num]) = match op {
                PathOp::M(v) => (" m", v),
                PathOp::L(v) => (" l", v),
                PathOp::C(v) => (" c", v),
                PathOp::V(v) => (" v", v),
                PathOp::Y(v) => (" y", v),
                PathOp::H => (" h", &[]),
            };
            self.out.push_str(name);
            write_nums(&mut self.out, nums);
        }
        Ok(())
    }
    fn render_image(&mut self, _: &str, stream: &Arc<Stream>) -> Result<()> {
        self.event("image ", &[]);
        write_obj(&mut self.out, &Obj::Stream(stream.clone()));
        Ok(())
    }
    fn render_char(&mut self, e: &CharEvent<'_, FontRef>) -> Result<Num> {
        self.gstate(e.gstate);
        let nums = [&e.matrix[..], &[e.fontsize, e.scaling, e.rise]].concat();
        self.event(&format!("char {} {}", e.font.0.index, e.cid), &nums);
        if e.font.0.int_advance {
            return Ok(Num::int((e.cid % 7) as i32));
        }
        Ok(Num::int((e.cid * 37 % 1000) as i32) * Num::float(0.001) * e.fontsize * e.scaling)
    }
    fn begin_tag(&mut self, tag: &Obj, props: Option<&Obj>) -> Result<()> {
        self.event("tag ", &[]);
        write_obj(&mut self.out, tag);
        self.out.push(' ');
        match props {
            Some(props) => write_obj(&mut self.out, props),
            None => self.out.push('-'),
        }
        Ok(())
    }
    fn end_tag(&mut self) -> Result<()> {
        self.event("endtag", &[]);
        Ok(())
    }
}

fn run(line: &str) -> String {
    let t = &mut line.split_ascii_whitespace();
    let ctm = match t.next().unwrap() {
        "page" => {
            let rotate = t.next().unwrap().parse().unwrap();
            page_ctm(&std::array::from_fn(|_| read_num(t)), rotate)
        }
        _ => std::array::from_fn(|_| read_num(t)),
    };
    let caching = t.next().unwrap() == "1";
    let (resources, contents) = (read(t), read(t));
    let objects = (0..count(t)).map(|_| (t.next().unwrap().parse().unwrap(), read(t))).collect();
    let scripts = (0..count(t))
        .map(|_| (t.next().unwrap().to_string(), read(t).as_array().unwrap().to_vec()))
        .collect();
    let fonts = (0..count(t))
        .map(|index| {
            let flags = t.next().unwrap().as_bytes();
            let decode = (0..count(t))
                .map(|_| {
                    let bytes = unhex(&t.next().unwrap()[1..]);
                    let n = count(t);
                    (bytes, (0..n).map(|_| t.next().unwrap().parse().unwrap()).collect())
                })
                .collect();
            let [multibyte, vertical, int_advance] = [0, 1, 2].map(|i| flags[i] == b'1');
            Arc::new(FakeFont { index, multibyte, vertical, int_advance, decode })
        })
        .collect();
    let mut env = ScriptEnv { objects, scripts, fonts, cache: FxHashMap::default(), caching };
    let mut device = Recorder::default();
    let streams = contents.as_array().unwrap();
    match run_contents(&mut env, &mut device, &resources, streams, &ctm) {
        Ok(()) => device.out + "|=ok",
        Err(PdfError::Raises(name)) => format!("=raises {name}"),
        Err(PdfError::Unsupported(why)) => format!("=unsupported {why}"),
    }
}

fn main() {
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for line in std::io::stdin().lock().lines() {
        writeln!(out, "{}", run(&line.unwrap())).unwrap();
    }
}
