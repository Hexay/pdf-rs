//! The device itself: container stack, figures, images and chars.
use super::Options;
use super::geometry::{char_box, figure_box, mult_matrix, page_box, vertical_disp};
use super::marks::Marks;
use super::path::Paint;
use super::run::RunBox;
use crate::analysis::analyze;
use crate::items::{Container, LtChar, LtFigure, LtImage, LtItem, LtPage};
use pdf_core::document::Page;
use pdf_core::error::{PdfError, Result};
use pdf_core::font::Glyph;
use pdf_core::interp::{CharEvent, Device, GraphicState, PathOp};
use pdf_core::num::{MATRIX_IDENTITY, Matrix, Num, Rect};
use pdf_core::object::{Obj, Stream};
use rustc_hash::FxHashMap;
use std::mem;
use std::sync::Arc;

/// Well below the depth where the original hits its recursion limit.
pub const MAX_FIGURE_DEPTH: usize = 200;

struct FigureHead {
    name: String,
    bbox: Rect,
    matrix: Matrix,
}

pub struct Analyzer {
    opts: Options,
    pageno: i64,
    page_box: Rect,
    ctm: Matrix,
    /// Body of `cur_item`; `head` is None while that is the page.
    body: Container,
    head: Option<FigureHead>,
    stack: Vec<(Option<FigureHead>, Container)>,
    marks: Marks,
    chars_left: u64,
    run: RunBox,
    undefined: FxHashMap<i64, Arc<str>>,
}

impl Analyzer {
    pub fn new(pageno: i64, opts: &Options) -> Analyzer {
        Analyzer {
            opts: *opts,
            pageno,
            page_box: [Num::ZERO; 4],
            ctm: MATRIX_IDENTITY,
            body: Container::default(),
            head: None,
            stack: Vec::new(),
            marks: Marks::new(opts.marks),
            chars_left: opts.max_chars.unwrap_or(u64::MAX),
            run: RunBox::default(),
            undefined: FxHashMap::default(),
        }
    }

    /// `begin_page` for a page with this mediabox.
    pub fn open_page(&mut self, mediabox: &Rect, ctm: &Matrix) -> Result<()> {
        self.page_box = page_box(mediabox, ctm)?;
        Ok(())
    }

    /// `end_page` plus `get_result`.
    pub fn finish(self) -> Result<LtPage> {
        if !self.stack.is_empty() {
            return Err(PdfError::Raises("AssertionError"));
        }
        let mut body = self.body;
        if let Some(laparams) = &self.opts.laparams {
            analyze(&mut body, &self.page_box, laparams)?;
        }
        Ok(LtPage {
            pageid: self.pageno,
            bbox: self.page_box,
            rotate: Num::ZERO,
            body,
            marks: self.marks.marks,
        })
    }

    /// `render_char` once the font has resolved the cid.
    #[inline]
    pub fn add_char(&mut self, ev: &CharEvent<'_>, glyph: Glyph) -> Result<Num> {
        self.count_char()?;
        let vertical = ev.font.vertical;
        let disp = if vertical {
            vertical_disp(glyph.disp)?
        } else {
            None
        };
        let shape = char_box(ev, ev.font.descent, glyph.width, disp)?;
        let text = match glyph.text {
            Some(text) => text,
            None => self.undefined_char(ev.cid),
        };
        self.push_char(LtChar {
            bbox: shape.bbox,
            width: shape.width,
            height: shape.height,
            size: if vertical { shape.width } else { shape.height },
            adv: shape.adv,
            matrix: ev.matrix,
            upright: shape.upright,
            text,
            font: ev.font.clone(),
            gstate: ev.gstate.clone(),
            mark: self.marks.current(),
        })?;
        Ok(shape.adv)
    }

    fn count_char(&mut self) -> Result<()> {
        let left = self.chars_left.checked_sub(1);
        self.chars_left = left.ok_or(PdfError::Unsupported("char limit"))?;
        Ok(())
    }

    #[inline(always)]
    fn push_char(&mut self, char: LtChar) -> Result<()> {
        let index = u32::try_from(self.body.chars.len())
            .map_err(|_| PdfError::Unsupported("too many chars"))?;
        self.body.chars.push(char);
        self.body.items.push(LtItem::Char(index));
        Ok(())
    }

    fn undefined_char(&mut self, cid: i64) -> Arc<str> {
        self.undefined
            .entry(cid)
            .or_insert_with(|| format!("(cid:{cid})").into())
            .clone()
    }

    /// `tag_cur_item` when the call added nothing: the previous object is tagged again.
    fn retag_last_item(&mut self) {
        let mark = self.marks.current();
        if mark.is_none() {
            return;
        }
        match self.body.items.last_mut() {
            Some(LtItem::Char(i)) => {
                if let Some(c) = self.body.chars.get_mut(*i as usize) {
                    c.mark = mark;
                }
            }
            Some(LtItem::Curve(c)) => c.mark = mark,
            Some(LtItem::Image(i)) => i.mark = mark,
            Some(LtItem::Figure(f)) => f.mark = mark,
            Some(LtItem::TextBox(_) | LtItem::TextLine(_)) | None => {}
        }
    }
}

impl Device for Analyzer {
    fn set_ctm(&mut self, ctm: &Matrix) {
        self.ctm = *ctm;
    }

    fn begin_page(&mut self, page: &Page, ctm: &Matrix) -> Result<()> {
        self.open_page(&page.mediabox, ctm)
    }

    /// The page is closed by `finish`.
    fn end_page(&mut self, _page: &Page) -> Result<()> {
        Ok(())
    }

    fn begin_figure(&mut self, name: &str, bbox: &Rect, matrix: &Matrix) -> Result<()> {
        if self.stack.len() >= MAX_FIGURE_DEPTH {
            return Err(PdfError::Unsupported("figure nesting"));
        }
        let matrix = mult_matrix(matrix, &self.ctm)?;
        let head = FigureHead {
            name: name.to_owned(),
            bbox: figure_box(bbox, &matrix)?,
            matrix,
        };
        let outer = (self.head.replace(head), mem::take(&mut self.body));
        self.stack.push(outer);
        Ok(())
    }

    fn end_figure(&mut self) -> Result<()> {
        let (Some((outer_head, outer_body)), Some(head)) = (self.stack.pop(), self.head.take())
        else {
            return Err(PdfError::Raises("AssertionError"));
        };
        let body = mem::replace(&mut self.body, outer_body);
        self.head = outer_head;
        self.body.items.push(LtItem::Figure(Box::new(LtFigure {
            name: head.name,
            bbox: head.bbox,
            matrix: head.matrix,
            body,
            mark: None,
        })));
        Ok(())
    }

    fn paint_path(
        &mut self,
        gstate: &Arc<GraphicState>,
        stroke: bool,
        fill: bool,
        evenodd: bool,
        path: &[PathOp],
    ) -> Result<()> {
        if self.opts.text_only {
            return Ok(());
        }
        let mark = self.marks.current();
        let before = self.body.items.len();
        Paint {
            ctm: &self.ctm,
            gstate,
            stroke,
            fill,
            evenodd,
            mark,
        }
        .paint(path, &mut self.body.items)?;
        if self.body.items.len() == before {
            self.retag_last_item();
        }
        Ok(())
    }

    fn render_image(&mut self, name: &str, stream: &Arc<Stream>) -> Result<()> {
        if self.opts.text_only {
            return Ok(());
        }
        let Some(figure) = &self.head else {
            return Err(PdfError::Raises("AssertionError"));
        };
        self.body.items.push(LtItem::Image(Box::new(LtImage {
            name: name.to_owned(),
            bbox: figure.bbox,
            stream: stream.clone(),
            mark: self.marks.current(),
        })));
        Ok(())
    }

    #[inline]
    fn render_char(&mut self, event: &CharEvent<'_>) -> Result<Num> {
        let glyph = event.font.glyph(event.cid)?;
        self.add_char(event, glyph)
    }

    fn wants_paths(&self) -> bool {
        !self.opts.text_only
    }

    fn begin_run(&mut self, run: &CharEvent<'_>, cross: Num) -> bool {
        self.run = RunBox::new(run, cross);
        true
    }

    #[inline]
    fn run_char(&mut self, run: &CharEvent<'_>, cid: i64, pos: f64) -> Result<f64> {
        let glyph = run.font.glyph_ref(cid)?;
        self.count_char()?;
        let shape = self.run.char(glyph.width.v, pos);
        let text = match &glyph.text {
            Some(text) => text.clone(),
            None => self.undefined_char(cid),
        };
        self.push_char(LtChar {
            bbox: shape.bbox.map(Num::float),
            width: Num::float(shape.width),
            height: Num::float(shape.height),
            size: Num::float(shape.height),
            adv: Num::float(shape.adv),
            matrix: self.run.matrix(&shape),
            upright: self.run.upright,
            text,
            font: run.font.clone(),
            gstate: run.gstate.clone(),
            mark: self.marks.current(),
        })?;
        Ok(shape.adv)
    }

    fn begin_tag(&mut self, tag: &Obj, props: Option<&Obj>) -> Result<()> {
        self.marks.begin(tag, props)
    }

    fn end_tag(&mut self) -> Result<()> {
        self.marks.end();
        Ok(())
    }
}
