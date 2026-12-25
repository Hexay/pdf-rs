//! Peer of tests/diff/convert.py: reads length-prefixed LTPage trees and jobs, writes documents.
use pdf_core::error::{PdfError, Result};
use pdf_core::font::{Font, PyText};
use pdf_core::interp::{Color, ColorSpace, GraphicState};
use pdf_core::num::{MATRIX_IDENTITY, Num, Rect};
use pdf_core::object::{Dict, Stream};
use pdf_layout::convert::{self, HtmlOptions};
use pdf_layout::items::*;
use std::io::{Read, Write};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

struct Input<'a> {
    data: &'a [u8],
    fonts: Vec<Arc<Font>>,
    gstates: Vec<Arc<GraphicState>>,
    stream: Arc<Stream>,
}

impl<'a> Input<'a> {
    fn new(data: &'a [u8]) -> Self {
        let stream = Stream {
            attrs: Dict::default(),
            raw: Arc::from(&[][..]),
            objid: None,
            genno: 0,
            encrypted: false,
            decoded: OnceLock::new(),
        };
        Input { data, fonts: vec![], gstates: vec![], stream: Arc::new(stream) }
    }
    fn bytes(&mut self, n: usize) -> &'a [u8] {
        let (head, tail) = self.data.split_at(n);
        self.data = tail;
        head
    }
    fn u8(&mut self) -> u8 {
        self.bytes(1)[0]
    }
    fn u32(&mut self) -> usize {
        u32::from_le_bytes(self.bytes(4).try_into().unwrap()) as usize
    }
    fn i64(&mut self) -> i64 {
        i64::from_le_bytes(self.bytes(8).try_into().unwrap())
    }
    fn num(&mut self) -> Num {
        let int = self.u8() == 1;
        Num { v: f64::from_le_bytes(self.bytes(8).try_into().unwrap()), int }
    }
    fn nums<const N: usize>(&mut self) -> [Num; N] {
        std::array::from_fn(|_| self.num())
    }
    fn str(&mut self) -> &'a str {
        let n = self.u32();
        std::str::from_utf8(self.bytes(n)).unwrap()
    }
    fn list<T>(&mut self, mut f: impl FnMut(&mut Self) -> T) -> Vec<T> {
        let n = self.u32();
        (0..n).map(|_| f(self)).collect()
    }

    fn color(&mut self) -> Color {
        match self.u8() {
            0 => Color::Gray(self.num()),
            1 => Color::Rgb(self.nums()),
            2 => Color::Cmyk(self.nums()),
            3 => Color::Pattern(self.str().into()),
            _ => {
                let base = Box::new(self.color());
                Color::Uncolored(base, self.str().into())
            }
        }
    }
    fn font(&mut self) -> Arc<Font> {
        let is_bytes = self.u8() == 1;
        let n = self.u32();
        let raw = self.bytes(n);
        let fontname = if is_bytes {
            PyText::Bytes(raw.into())
        } else {
            PyText::Str(std::str::from_utf8(raw).unwrap().into())
        };
        Arc::new(Font::from_glyphs(fontname, false, false, Num::ZERO, []))
    }
    fn gstate(&mut self) -> Arc<GraphicState> {
        let ncs = Arc::new(ColorSpace { name: self.str().into(), ncomponents: 1 });
        Arc::new(GraphicState {
            linewidth: Num::ZERO,
            linecap: None,
            linejoin: None,
            miterlimit: None,
            dash: None,
            intent: None,
            flatness: None,
            scolor: Color::Gray(Num::ZERO),
            scs: ncs.clone(),
            ncolor: self.color(),
            ncs,
        })
    }
    fn char(&mut self) -> LtChar {
        let bbox: Rect = self.nums();
        LtChar {
            bbox,
            width: bbox[2] - bbox[0],
            height: bbox[3] - bbox[1],
            size: self.num(),
            adv: Num::ZERO,
            matrix: MATRIX_IDENTITY,
            upright: true,
            text: self.str().into(),
            font: { let i = self.u32(); self.fonts[i].clone() },
            gstate: { let i = self.u32(); self.gstates[i].clone() },
            mark: None,
        }
    }
    fn line(&mut self) -> LtTextLine {
        LtTextLine {
            vertical: self.u8() == 1,
            bbox: self.nums(),
            items: self.list(|r| match r.u32() {
                0xffff_ffff => LineItem::Anno(' '),
                0xffff_fffe => LineItem::Anno('\n'),
                i => LineItem::Char(i as u32),
            }),
        }
    }
    fn curve(&mut self, kind: CurveKind) -> LtItem {
        LtItem::Curve(Box::new(LtCurve {
            kind,
            bbox: self.nums(),
            linewidth: self.num(),
            pts: self.list(|r| (r.num(), r.num())),
            stroke: false,
            fill: false,
            evenodd: false,
            stroking_color: Color::Gray(Num::ZERO),
            non_stroking_color: Color::Gray(Num::ZERO),
            original_path: vec![],
            dashing_style: None,
            mark: None,
        }))
    }
    fn item(&mut self) -> LtItem {
        match self.u8() {
            0 => LtItem::Char(self.u32() as u32),
            1 => self.curve(CurveKind::Line),
            2 => self.curve(CurveKind::Rect),
            3 => self.curve(CurveKind::Curve),
            4 => LtItem::Image(Box::new(LtImage {
                name: String::new(),
                bbox: self.nums(),
                stream: self.stream.clone(),
                mark: None,
            })),
            5 => LtItem::Figure(Box::new(LtFigure {
                name: self.str().into(),
                bbox: self.nums(),
                matrix: MATRIX_IDENTITY,
                body: self.container(),
                mark: None,
            })),
            6 => LtItem::TextBox(Box::new(LtTextBox {
                vertical: self.u8() == 1,
                bbox: self.nums(),
                index: self.i64(),
                lines: self.list(Self::line),
            })),
            _ => LtItem::TextLine(Box::new(self.line())),
        }
    }
    fn group(&mut self) -> GroupNode {
        match self.u8() {
            0 => GroupNode::Box(self.i64()),
            _ => GroupNode::Group {
                vertical: false,
                bbox: self.nums(),
                children: self.list(Self::group),
            },
        }
    }
    fn container(&mut self) -> Container {
        Container {
            chars: self.list(Self::char),
            items: self.list(Self::item),
            groups: (self.u8() == 1).then(|| self.list(Self::group)),
        }
    }
    fn page(&mut self) -> LtPage {
        LtPage {
            pageid: self.i64(),
            bbox: self.nums(),
            rotate: self.num(),
            body: self.container(),
            marks: vec![],
        }
    }
    fn job(&mut self, pages: &[LtPage]) -> Result<String> {
        let kind = self.u8();
        let codec = (self.u8() == 1).then(|| self.str());
        let flag = self.u8() == 1;
        let mut markup = match kind {
            0 => {
                let opts = HtmlOptions {
                    codec: codec.map(Into::into),
                    showpageno: flag,
                    scale: self.num(),
                    fontscale: self.num(),
                    layoutmode: self.str().into(),
                    pagemargin: self.i64(),
                };
                convert::html(&opts)?
            }
            1 => convert::xml(codec, flag),
            _ => convert::hocr(codec),
        };
        for page in pages {
            markup.page(page)?;
        }
        Ok(markup.finish())
    }
}

/// A frame without pages: matrices to format with `bbox2str` and `matrix2str`.
fn format_numbers(input: &mut Input) -> String {
    let mut out = String::new();
    for m in input.list(|r| r.nums::<6>()) {
        convert::fmt::bbox2str(&mut out, &[m[0], m[1], m[2], m[3]]);
        convert::fmt::matrix2str(&mut out, &m);
        out.push('\n');
    }
    out
}

fn main() {
    let (mut stdin, mut stdout) = (std::io::stdin().lock(), std::io::stdout().lock());
    let mut len = [0u8; 4];
    while stdin.read_exact(&mut len).is_ok() {
        let mut frame = vec![0; u32::from_le_bytes(len) as usize];
        stdin.read_exact(&mut frame).unwrap();
        let input = &mut Input::new(&frame);
        let mut results = Vec::new();
        if input.u8() == 1 {
            results.push((Ok(format_numbers(input)), 0));
        } else {
            input.fonts = input.list(Input::font);
            input.gstates = input.list(Input::gstate);
            let pages = input.list(Input::page);
            for _ in 0..input.u32() {
                let start = Instant::now();
                let result = input.job(&pages);
                results.push((result, start.elapsed().as_nanos() as u64));
            }
        }
        for (result, nanos) in results {
            let (status, body) = match &result {
                Ok(s) => (0u8, s.as_str()),
                Err(PdfError::Unsupported(s)) => (1, *s),
                Err(PdfError::Raises(s)) => (2, *s),
            };
            stdout.write_all(&[status]).unwrap();
            stdout.write_all(&nanos.to_le_bytes()).unwrap();
            stdout.write_all(&(body.len() as u32).to_le_bytes()).unwrap();
            stdout.write_all(body.as_bytes()).unwrap();
        }
        stdout.flush().unwrap();
    }
}
