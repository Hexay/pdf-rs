//! TextConverter as a device: groups chars into lines as they come and keeps only their text.
use super::Options;
use super::device::MAX_FIGURE_DEPTH;
use super::geometry::{char_box, figure_box, mult_matrix, page_box, vertical_disp};
use super::run::RunBox;
use crate::analysis::{TextContainer, check_box, check_floats, push_text};
use crate::params::LaParams;
use pdf_core::document::Page;
use pdf_core::error::{PdfError, Result};
use pdf_core::interp::{CharEvent, Device, GraphicState, PathOp};
use pdf_core::num::{MATRIX_IDENTITY, Matrix, Num, Rect};
use pdf_core::object::Stream;
use std::fmt::Write;
use std::mem;
use std::sync::Arc;

struct Char {
    bbox: [f64; 4],
    width: f64,
    height: f64,
    /// Whether the analysis takes a char with this bbox.
    in_range: bool,
}

struct Body {
    bbox: Rect,
    /// None if the container is not analyzed.
    chars: Option<TextContainer>,
    /// Finished output: of the figures, and of the chars that are not analyzed.
    text: String,
}

impl Body {
    fn new(bbox: Rect, laparams: Option<&LaParams>) -> Body {
        Body { bbox, chars: laparams.map(TextContainer::new), text: String::new() }
    }

    #[inline(always)]
    fn add(&mut self, char: &Char, text: &str) {
        match &mut self.chars {
            Some(chars) => chars.add(&char.bbox, char.width, char.height, char.in_range, text),
            None => push_text(&mut self.text, text),
        }
    }
}

pub struct TextAnalyzer {
    laparams: Option<LaParams>,
    ctm: Matrix,
    body: Body,
    stack: Vec<Body>,
    chars_left: u64,
    run: RunBox,
}

impl TextAnalyzer {
    pub fn new(opts: &Options) -> TextAnalyzer {
        TextAnalyzer {
            laparams: opts.laparams,
            ctm: MATRIX_IDENTITY,
            body: Body::new([Num::ZERO; 4], opts.laparams.as_ref()),
            stack: Vec::new(),
            chars_left: opts.max_chars.unwrap_or(u64::MAX),
            run: RunBox::default(),
        }
    }

    /// Appends the page's text, or nothing on errors.
    pub fn finish(mut self, out: &mut String) -> Result<()> {
        if !self.stack.is_empty() {
            return Err(PdfError::Raises("AssertionError"));
        }
        self.close(out)
    }

    /// Appends the output of the current body, which is left empty.
    fn close(&mut self, out: &mut String) -> Result<()> {
        let figures = mem::take(&mut self.body.text);
        match (self.body.chars.take(), &self.laparams) {
            (Some(chars), Some(la)) => {
                chars.write(&self.body.bbox, la, self.stack.len() as u32, &figures, out)
            }
            _ => {
                out.push_str(&figures);
                Ok(())
            }
        }
    }

    #[inline(always)]
    fn add_char(&mut self, char: &Char, text: Option<&str>, cid: i64) -> Result<()> {
        let left = self.chars_left.checked_sub(1);
        self.chars_left = left.ok_or(PdfError::Unsupported("char limit"))?;
        match text {
            Some(text) => self.body.add(char, text),
            None => {
                let mut text = String::new();
                let _ = write!(text, "(cid:{cid})");
                self.body.add(char, &text);
            }
        }
        Ok(())
    }
}

impl Device for TextAnalyzer {
    fn set_ctm(&mut self, ctm: &Matrix) {
        self.ctm = *ctm;
    }

    fn begin_page(&mut self, page: &Page, ctm: &Matrix) -> Result<()> {
        self.body.bbox = page_box(&page.mediabox, ctm)?;
        Ok(())
    }

    fn end_page(&mut self, _page: &Page) -> Result<()> {
        Ok(())
    }

    fn begin_figure(&mut self, _name: &str, bbox: &Rect, matrix: &Matrix) -> Result<()> {
        if self.stack.len() >= MAX_FIGURE_DEPTH {
            return Err(PdfError::Unsupported("figure nesting"));
        }
        let bbox = figure_box(bbox, &mult_matrix(matrix, &self.ctm)?)?;
        let laparams = self.laparams.as_ref().filter(|la| la.all_texts);
        self.stack.push(mem::replace(&mut self.body, Body::new(bbox, laparams)));
        Ok(())
    }

    fn end_figure(&mut self) -> Result<()> {
        if self.stack.is_empty() {
            return Err(PdfError::Raises("AssertionError"));
        }
        let mut text = String::new();
        self.close(&mut text)?;
        if let Some(outer) = self.stack.pop() {
            self.body = outer;
            self.body.text.push_str(&text);
        }
        Ok(())
    }

    fn wants_paths(&self) -> bool {
        false
    }

    fn paint_path(
        &mut self,
        _gstate: &Arc<GraphicState>,
        _stroke: bool,
        _fill: bool,
        _evenodd: bool,
        _path: &[PathOp],
    ) -> Result<()> {
        Ok(())
    }

    fn render_image(&mut self, _name: &str, _stream: &Arc<Stream>) -> Result<()> {
        Ok(())
    }

    /// Vertical runs and those with int coordinates.
    fn render_char(&mut self, event: &CharEvent<'_>) -> Result<Num> {
        let glyph = event.font.glyph_ref(event.cid)?;
        let disp = if event.font.vertical { vertical_disp(glyph.disp)? } else { None };
        let shape = char_box(event, event.font.descent, glyph.width, disp)?;
        let char = Char {
            bbox: shape.bbox.map(|n| n.v),
            width: shape.width.v,
            height: shape.height.v,
            in_range: check_box(&shape.bbox),
        };
        self.add_char(&char, glyph.text.as_deref(), event.cid)?;
        Ok(shape.adv)
    }

    fn begin_run(&mut self, run: &CharEvent<'_>, cross: Num) -> bool {
        self.run = RunBox::new(run, cross);
        true
    }

    #[inline]
    fn run_char(&mut self, run: &CharEvent<'_>, cid: i64, pos: f64) -> Result<f64> {
        let glyph = run.font.glyph_ref(cid)?;
        let shape = self.run.char(glyph.width.v, pos);
        let char = Char {
            bbox: shape.bbox,
            width: shape.width,
            height: shape.height,
            in_range: check_floats(&shape.bbox),
        };
        self.add_char(&char, glyph.text.as_deref(), cid)?;
        Ok(shape.adv)
    }
}
