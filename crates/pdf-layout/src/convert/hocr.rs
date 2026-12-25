//! HOCRConverter. Its `stripcontrol` has no effect: the original never calls `write_text`.
use super::{Markup, char_at};
use super::fmt::{push_int, push_num, push_truncated};
use crate::items::{Container, LineItem, LtChar, LtItem, LtPage, LtTextLine};
use pdf_core::error::{PdfError, Result};
use pdf_core::font::PyText;
use pdf_core::num::{Num, Rect};
use pdf_core::pycompat;

/// The `working_*` attributes.
struct Word {
    text: String,
    bbox: Rect,
    font: PyText,
    size: Num,
}

pub struct Writer {
    out: String,
    page_y1: Num,
    within_chars: bool,
    word: Option<Word>,
}

impl Writer {
    pub fn new(codec: Option<&str>) -> Self {
        let mut w = Writer { out: String::new(), page_y1: Num::ZERO, within_chars: false, word: None };
        w.out.push_str("<html xmlns='http://www.w3.org/1999/xhtml' xml:lang='en' lang='en'");
        if let Some(codec) = codec.filter(|c| !c.is_empty()) {
            w.out.push_str(" charset='");
            w.out.push_str(codec);
            w.out.push('\'');
        }
        w.out.push_str(
            ">\n<head>\n<title></title>\n\
             <meta http-equiv='Content-Type' content='text/html;charset=utf-8' />\n\
             <meta name='ocr-system' content='pdfminer.six HOCR Converter' />\n\
             \x20 <meta name='ocr-capabilities' content='ocr_page ocr_block ocr_line ocrx_word'/>\n\
             </head>\n<body>\n",
        );
        w
    }
}

impl Markup for Writer {
    fn finish(mut self: Box<Self>) -> String {
        self.out.push_str(
            "<!-- comment in the following line to debug -->\n\
             <!--script src='https://unpkg.com/hocrjs'></script--></body></html>\n",
        );
        self.out
    }

    fn page(&mut self, page: &LtPage) -> Result<()> {
        self.page_y1 = page.bbox[3];
        self.out.push_str("<div class='ocr_page' id='");
        push_int(&mut self.out, page.pageid);
        self.out.push_str("' title='");
        self.bbox(&page.bbox)?;
        self.out.push_str("'>\n");
        self.items(&page.body)?;
        self.out.push_str("</div>\n");
        Ok(())
    }
}

impl Writer {
    /// Figures are not entered, so text inside them is lost, as in the original.
    fn items(&mut self, body: &Container) -> Result<()> {
        for item in &body.items {
            match item {
                LtItem::Char(i) => self.char(char_at(body, *i)?)?,
                LtItem::TextLine(line) => self.line(line, body)?,
                LtItem::TextBox(b) => {
                    self.out.push_str("<div class='ocr_block' id='");
                    push_int(&mut self.out, b.index);
                    self.out.push_str("' title='");
                    self.bbox(&b.bbox)?;
                    self.out.push_str("'>\n");
                    for line in &b.lines {
                        self.line(line, body)?;
                    }
                    self.out.push_str("</div>\n");
                }
                LtItem::Curve(_) | LtItem::Image(_) | LtItem::Figure(_) => {}
            }
        }
        Ok(())
    }

    fn line(&mut self, line: &LtTextLine, owner: &Container) -> Result<()> {
        self.out.push_str("<span class='ocr_line' title='");
        self.bbox(&line.bbox)?;
        self.out.push_str("'>");
        for item in &line.items {
            match item {
                LineItem::Char(i) => self.char(char_at(owner, *i)?)?,
                LineItem::Anno(_) if self.within_chars => self.write_word()?,
                LineItem::Anno(_) => {}
            }
        }
        self.out.push_str("</span>\n");
        Ok(())
    }

    fn char(&mut self, ch: &LtChar) -> Result<()> {
        if !self.within_chars {
            self.within_chars = true;
            let mut text = self.word.take().map(|w| w.text).unwrap_or_default();
            text.clear();
            text.push_str(&ch.text);
            self.word = Some(Word { text, bbox: ch.bbox, font: ch.fontname().clone(), size: ch.size });
            return Ok(());
        }
        if pycompat::strip(&ch.text).is_empty() {
            self.write_word()?;
            self.out.push_str(&ch.text);
            return Ok(());
        }
        let changed = self.word.as_ref().is_some_and(|w| {
            w.bbox[1] != ch.bbox[1] || w.font != *ch.fontname() || w.size != ch.size
        });
        if changed {
            self.write_word()?;
        }
        if let Some(word) = &mut self.word {
            if changed {
                word.bbox = ch.bbox;
                word.font = ch.fontname().clone();
                word.size = ch.size;
            }
            // The text is not reset on a change: the next char then starts a new word and drops it.
            word.text.push_str(&ch.text);
            word.bbox[2] = ch.bbox[2];
        }
        Ok(())
    }

    fn write_word(&mut self) -> Result<()> {
        self.within_chars = false;
        let Some(word) = self.word.take_if(|w| !w.text.is_empty()) else {
            return Ok(());
        };
        let PyText::Str(font) = &word.font else {
            // `"Italic" in bytes`
            return Err(PdfError::Raises("TypeError"));
        };
        self.out.push_str("<span style='font:\"");
        self.out.push_str(font);
        self.out.push_str("\"; font-size:");
        push_num(&mut self.out, word.size);
        self.out.push_str("; ");
        if font.contains("Italic") {
            self.out.push_str("font-style: italic; ");
        }
        if font.contains("Bold") {
            self.out.push_str("font-weight: bold; ");
        }
        self.out.push_str("' class='ocrx_word' title='");
        self.bbox(&word.bbox)?;
        self.out.push_str("; x_font ");
        self.out.push_str(font);
        self.out.push_str("; x_fsize ");
        push_num(&mut self.out, word.size);
        self.out.push_str("'>");
        self.out.push_str(pycompat::strip(&word.text));
        self.out.push_str("</span>");
        self.word = Some(word);
        Ok(())
    }

    /// `bbox_repr`: y axis flipped, coordinates truncated.
    fn bbox(&mut self, b: &Rect) -> Result<()> {
        self.out.push_str("bbox ");
        push_truncated(&mut self.out, b[0])?;
        self.out.push(' ');
        push_truncated(&mut self.out, (self.page_y1 - b[3]).check()?)?;
        self.out.push(' ');
        push_truncated(&mut self.out, b[2])?;
        self.out.push(' ');
        push_truncated(&mut self.out, (self.page_y1 - b[1]).check()?)
    }
}
