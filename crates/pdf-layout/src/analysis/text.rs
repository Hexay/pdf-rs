//! Analysis of a container of which only the text is wanted: chars leave nothing but their text,
//! which the lines share in one buffer.
use super::boxes::Line;
use super::lines::{CharBox, Grouper, Sink, is_flat};
use super::{MAX_NESTING, arrange, check_container, check_params};
use crate::params::LaParams;
use pdf_core::error::{PdfError, Result};
use pdf_core::num::{Num, Rect};
use pdf_core::pycompat;
use std::ops::Range;

struct TextLine {
    vertical: bool,
    bbox: Rect,
    text: Range<usize>,
}

impl Line for TextLine {
    fn vertical(&self) -> bool {
        self.vertical
    }
    fn bbox(&self) -> &Rect {
        &self.bbox
    }
}

/// Chars are held and appended in their original order, so each line is one range of `text`.
#[derive(Default)]
struct Lines {
    text: String,
    lines: Vec<TextLine>,
    empties: Vec<Range<usize>>,
    /// Where the open line, or else the held char, starts.
    start: usize,
    /// The open line has a char that is not whitespace.
    solid: bool,
}

/// Most glyphs are one byte long, which `push` handles without a memcpy.
#[inline(always)]
pub(crate) fn push_text(out: &mut String, text: &str) {
    match text.as_bytes() {
        [b] => out.push(char::from(*b)),
        _ => out.push_str(text),
    }
}

impl Sink for Lines {
    type Char<'a> = &'a str;
    type Bounds = [f64; 4];

    fn hold(&mut self, text: &str) {
        self.start = self.text.len();
        push_text(&mut self.text, text);
    }
    fn open(&mut self, gap: bool) {
        self.solid = is_solid(&self.text[self.start..]);
        if gap {
            self.text.insert(self.start, ' ');
        }
    }
    #[inline(always)]
    fn append(&mut self, gap: bool, text: &str) {
        if gap {
            self.text.push(' ');
        }
        push_text(&mut self.text, text);
        self.solid = self.solid || is_solid(text);
    }
    fn close(&mut self, vertical: bool, bbox: [f64; 4]) {
        let bbox = bbox.map(Num::float);
        let text = self.start..self.text.len();
        if is_flat(&bbox) || (!self.solid && !text.is_empty()) {
            self.empties.push(text);
        } else {
            self.lines.push(TextLine { vertical, bbox, text });
        }
    }
}

fn is_solid(text: &str) -> bool {
    !text.is_empty() && !pycompat::isspace(text)
}

pub(crate) struct TextContainer {
    grouper: Grouper<Lines>,
    in_range: bool,
    any_char: bool,
}

impl TextContainer {
    pub fn new(la: &LaParams) -> TextContainer {
        TextContainer {
            grouper: Grouper::new(la, Lines::default()),
            in_range: true,
            any_char: false,
        }
    }

    /// `in_range` is the char's `check_box`.
    #[inline]
    pub fn add(&mut self, bbox: &[f64; 4], width: f64, height: f64, in_range: bool, text: &str) {
        self.any_char = true;
        self.in_range &= in_range;
        self.grouper.feed(CharBox::new(*bbox, width, height), bbox, text);
    }

    /// Appends what TextConverter writes for the analyzed container. `figures` is the output of
    /// its figures, `depth` their nesting around it. `out` is left alone on errors.
    pub fn write(
        self,
        bbox: &Rect,
        la: &LaParams,
        depth: u32,
        figures: &str,
        out: &mut String,
    ) -> Result<()> {
        check_params(la)?;
        if !self.any_char {
            out.push_str(figures);
            return Ok(());
        }
        check_container(bbox)?;
        if !self.in_range {
            return Err(PdfError::Unsupported("char bbox out of range"));
        }
        let Lines { text, lines, empties, .. } = self.grouper.finish();
        let mut layout = arrange(&lines, bbox, la, MAX_NESTING.saturating_sub(depth), false)?;
        out.reserve(text.len() + lines.len() + layout.boxes.len() + empties.len() + figures.len());
        for b in layout.order {
            for line in layout.boxes[b as usize].take_lines(&lines) {
                out.push_str(&text[lines[line as usize].text.clone()]);
                out.push('\n');
            }
            out.push('\n');
        }
        out.push_str(figures);
        for line in empties {
            out.push_str(&text[line]);
            out.push('\n');
        }
        Ok(())
    }
}
