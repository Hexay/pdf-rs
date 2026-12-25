//! HTMLConverter with its default colours, `debug=0` and no image writer.
use super::fmt::{push_escaped, push_int, push_num};
use super::{HtmlOptions, MAX_DEPTH, Markup, char_at, size_of};
use crate::items::{Container, LineItem, LtChar, LtItem, LtPage, LtTextLine};
use pdf_core::error::{PdfError, Result};
use pdf_core::font::PyText;
use pdf_core::num::{Num, Rect};
use std::sync::Arc;

#[derive(PartialEq, Clone, Copy)]
enum Mode {
    Normal,
    Exact,
    Loose,
}

/// (fontname, fontsize) of the open `<span>`.
type SpanFont = Option<(Arc<str>, Num)>;

pub struct Writer {
    out: String,
    mode: Mode,
    scale: Num,
    fontscale: Num,
    yoffset: Num,
    font: SpanFont,
    fontstack: Vec<SpanFont>,
    pagemargin: Num,
    showpageno: bool,
    last_page: i64,
}

impl Markup for Writer {
    fn finish(mut self: Box<Self>) -> String {
        self.footer();
        self.out
    }

    fn page(&mut self, page: &LtPage) -> Result<()> {
        let y1 = page.bbox[3];
        self.yoffset = (self.yoffset + y1).check()?;
        self.place_border("gray", &page.bbox)?;
        if self.showpageno {
            // The original forgets to apply its `%d`.
            self.out.push_str("<div style=\"position:absolute; top:%dpx;\">");
            let top = self.top(y1)?;
            push_num(&mut self.out, top);
            self.out.push_str("<a name=\"");
            push_int(&mut self.out, page.pageid);
            self.out.push_str("\">Page ");
            push_int(&mut self.out, page.pageid);
            self.out.push_str("</a></div>\n");
        }
        // Text groups have no default colour, so `groups` never shows.
        self.container(&page.body, 0)?;
        self.yoffset = (self.yoffset + self.pagemargin).check()?;
        self.last_page = page.pageid;
        Ok(())
    }
}

impl Writer {
    pub fn new(opts: &HtmlOptions) -> Result<Self> {
        let pagemargin = Num::from_i64(opts.pagemargin)?;
        let mut w = Self {
            out: String::new(),
            mode: match opts.layoutmode.as_str() {
                "exact" => Mode::Exact,
                "loose" => Mode::Loose,
                _ => Mode::Normal,
            },
            scale: opts.scale,
            fontscale: opts.fontscale,
            yoffset: pagemargin,
            font: None,
            fontstack: Vec::new(),
            pagemargin,
            showpageno: opts.showpageno,
            last_page: 0,
        };
        w.header(opts.codec.as_deref());
        Ok(w)
    }

    fn header(&mut self, codec: Option<&str>) {
        self.out.push_str("<html><head>\n<meta http-equiv=\"Content-Type\" content=\"text/html");
        if let Some(codec) = codec.filter(|c| !c.is_empty()) {
            self.out.push_str("; charset=");
            self.out.push_str(codec);
        }
        self.out.push_str("\">\n</head><body>\n");
    }

    fn footer(&mut self) {
        self.out.push_str("<div style=\"position:absolute; top:0px;\">Page: ");
        for i in 1..=self.last_page {
            if i > 1 {
                self.out.push_str(", ");
            }
            self.out.push_str("<a href=\"#");
            push_int(&mut self.out, i);
            self.out.push_str("\">");
            push_int(&mut self.out, i);
            self.out.push_str("</a>");
        }
        self.out.push_str("</div>\n</body></html>\n");
    }

    fn container(&mut self, body: &Container, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(PdfError::Unsupported("nesting depth"));
        }
        for item in &body.items {
            match item {
                LtItem::Char(i) => self.char(char_at(body, *i)?)?,
                LtItem::Curve(c) => self.place_border("black", &c.bbox)?,
                LtItem::Image(_) => {}
                LtItem::Figure(f) => {
                    self.begin_div("figure", &f.bbox, "False")?;
                    self.container(&f.body, depth + 1)?;
                    self.end_div();
                }
                LtItem::TextLine(line) => self.line(line, body)?,
                LtItem::TextBox(b) => {
                    let mode = if b.vertical { "tb-rl" } else { "lr-tb" };
                    if self.mode != Mode::Exact {
                        self.begin_div("textbox", &b.bbox, mode)?;
                    }
                    for line in &b.lines {
                        self.line(line, body)?;
                    }
                    if self.mode != Mode::Exact {
                        self.end_div();
                    }
                }
            }
        }
        Ok(())
    }

    fn line(&mut self, line: &LtTextLine, owner: &Container) -> Result<()> {
        for item in &line.items {
            match item {
                LineItem::Char(i) => self.char(char_at(owner, *i)?)?,
                LineItem::Anno(c) if self.mode != Mode::Exact => self.out.push(*c),
                LineItem::Anno(_) => {}
            }
        }
        if self.mode == Mode::Normal {
            self.out.push_str("<br>");
        }
        Ok(())
    }

    fn char(&mut self, ch: &LtChar) -> Result<()> {
        if self.mode == Mode::Exact {
            return self.place_char(ch);
        }
        let PyText::Str(fontname) = ch.fontname() else {
            // make_compat_str guesses with charset_normalizer.
            return Err(PdfError::Unsupported("bytes fontname in HTML"));
        };
        if !self.font.as_ref().is_some_and(|(name, size)| name == fontname && *size == ch.size) {
            if self.font.is_some() {
                self.out.push_str("</span>");
            }
            self.out.push_str("<span style=\"font-family: ");
            self.out.push_str(fontname.rsplit('+').next().unwrap_or_default());
            self.out.push_str("; font-size:");
            self.font_size(ch.size)?;
            self.out.push_str("px\">");
            self.font = Some((fontname.clone(), ch.size));
        }
        push_escaped(&mut self.out, &ch.text, false);
        Ok(())
    }

    fn place_char(&mut self, ch: &LtChar) -> Result<()> {
        self.out.push_str("<span style=\"position:absolute; color:black; ");
        self.position(&ch.bbox)?;
        self.out.push_str("font-size:");
        self.font_size(ch.size)?;
        self.out.push_str("px;\">");
        push_escaped(&mut self.out, &ch.text, false);
        self.out.push_str("</span>\n");
        Ok(())
    }

    fn place_border(&mut self, color: &str, bbox: &Rect) -> Result<()> {
        self.out.push_str("<span style=\"position:absolute; border: ");
        self.out.push_str(color);
        self.out.push_str(" 1px solid; ");
        self.position(bbox)?;
        self.extent(bbox)?;
        self.out.push_str("\"></span>\n");
        Ok(())
    }

    fn begin_div(&mut self, color: &str, bbox: &Rect, writing_mode: &str) -> Result<()> {
        self.fontstack.push(self.font.take());
        self.out.push_str("<div style=\"position:absolute; border: ");
        self.out.push_str(color);
        self.out.push_str(" 1px solid; writing-mode:");
        self.out.push_str(writing_mode);
        self.out.push_str("; ");
        self.position(bbox)?;
        self.extent(bbox)?;
        self.out.push_str("\">");
        Ok(())
    }

    fn end_div(&mut self) {
        if self.font.is_some() {
            self.out.push_str("</span>");
        }
        self.font = self.fontstack.pop().flatten();
        self.out.push_str("</div>");
    }

    fn top(&self, y: Num) -> Result<Num> {
        ((self.yoffset - y).check()? * self.scale).check()
    }

    fn position(&mut self, bbox: &Rect) -> Result<()> {
        self.out.push_str("left:");
        push_num(&mut self.out, (bbox[0] * self.scale).check()?);
        self.out.push_str("px; top:");
        let top = self.top(bbox[3])?;
        push_num(&mut self.out, top);
        self.out.push_str("px; ");
        Ok(())
    }

    fn extent(&mut self, bbox: &Rect) -> Result<()> {
        let (w, h) = size_of(bbox)?;
        self.out.push_str("width:");
        push_num(&mut self.out, (w * self.scale).check()?);
        self.out.push_str("px; height:");
        push_num(&mut self.out, (h * self.scale).check()?);
        self.out.push_str("px;");
        Ok(())
    }

    fn font_size(&mut self, size: Num) -> Result<()> {
        push_num(&mut self.out, ((size * self.scale).check()? * self.fontscale).check()?);
        Ok(())
    }
}
