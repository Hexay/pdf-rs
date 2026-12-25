//! XMLConverter without an image writer.
use super::fmt::{bbox2str, push_color, push_escaped, push_fixed, push_int, push_num};
use super::{MAX_DEPTH, Markup, char_at, size_of};
use crate::items::{
    Container, CurveKind, GroupNode, LineItem, LtChar, LtCurve, LtItem, LtPage, LtTextBox, LtTextLine,
};
use pdf_core::error::{PdfError, Result};
use pdf_core::font::{Font, PyText};
use pdf_core::interp::GraphicState;
use pdf_core::num::Rect;
use std::sync::Arc;

pub struct Writer {
    out: String,
    stripcontrol: bool,
    // Consecutive chars share font and graphic state, so their attributes are formatted once.
    font: Option<Arc<Font>>,
    font_attr: String,
    gstate: Option<Arc<GraphicState>>,
    gstate_attrs: String,
}

impl Writer {
    pub fn new(codec: Option<&str>, stripcontrol: bool) -> Self {
        let mut out = String::from("<?xml version=\"1.0\"");
        if let Some(codec) = codec.filter(|c| !c.is_empty()) {
            out.push_str(" encoding=\"");
            out.push_str(codec);
            out.push('"');
        }
        out.push_str(" ?>\n<pages>\n");
        Self {
            out,
            stripcontrol,
            font: None,
            font_attr: String::new(),
            gstate: None,
            gstate_attrs: String::new(),
        }
    }
}

impl Markup for Writer {
    fn finish(mut self: Box<Self>) -> String {
        self.out.push_str("</pages>\n");
        self.out
    }

    fn page(&mut self, page: &LtPage) -> Result<()> {
        self.out.push_str("<page id=\"");
        push_int(&mut self.out, page.pageid);
        self.out.push('"');
        self.bbox(&page.bbox);
        self.out.push_str(" rotate=\"");
        push_num(&mut self.out, page.rotate);
        self.out.push_str("\">\n");
        self.container(&page.body, 0)?;
        if let Some(groups) = &page.body.groups {
            self.out.push_str("<layout>\n");
            for group in groups {
                self.group(group, &page.body, 0)?;
            }
            self.out.push_str("</layout>\n");
        }
        self.out.push_str("</page>\n");
        Ok(())
    }
}

impl Writer {
    /// ` bbox="..."`
    fn bbox(&mut self, bbox: &Rect) {
        self.out.push_str(" bbox=\"");
        bbox2str(&mut self.out, bbox);
        self.out.push('"');
    }

    fn group(&mut self, node: &GroupNode, body: &Container, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(PdfError::Unsupported("nesting depth"));
        }
        match node {
            GroupNode::Box(index) => {
                let found = box_at(body, *index).ok_or(PdfError::Unsupported("group box index"))?;
                self.open_textbox(found);
                self.out.push_str(" />\n");
            }
            GroupNode::Group { bbox, children, .. } => {
                self.out.push_str("<textgroup");
                self.bbox(bbox);
                self.out.push_str(">\n");
                for child in children {
                    self.group(child, body, depth + 1)?;
                }
                self.out.push_str("</textgroup>\n");
            }
        }
        Ok(())
    }

    fn open_textbox(&mut self, b: &LtTextBox) {
        self.out.push_str("<textbox id=\"");
        push_int(&mut self.out, b.index);
        self.out.push('"');
        self.bbox(&b.bbox);
    }

    fn container(&mut self, body: &Container, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(PdfError::Unsupported("nesting depth"));
        }
        for item in &body.items {
            match item {
                LtItem::Char(i) => self.char(char_at(body, *i)?)?,
                LtItem::Curve(c) => self.curve(c),
                LtItem::Image(image) => {
                    let (w, h) = size_of(&image.bbox)?;
                    self.out.push_str("<image width=\"");
                    push_num(&mut self.out, w);
                    self.out.push_str("\" height=\"");
                    push_num(&mut self.out, h);
                    self.out.push_str("\" />\n");
                }
                LtItem::Figure(f) => {
                    self.out.push_str("<figure name=\"");
                    self.out.push_str(&f.name);
                    self.out.push('"');
                    self.bbox(&f.bbox);
                    self.out.push_str(">\n");
                    self.container(&f.body, depth + 1)?;
                    self.out.push_str("</figure>\n");
                }
                LtItem::TextLine(line) => self.line(line, body)?,
                LtItem::TextBox(b) => {
                    self.open_textbox(b);
                    self.out.push_str(if b.vertical { " wmode=\"vertical\">\n" } else { ">\n" });
                    for line in &b.lines {
                        self.line(line, body)?;
                    }
                    self.out.push_str("</textbox>\n");
                }
            }
        }
        Ok(())
    }

    fn line(&mut self, line: &LtTextLine, owner: &Container) -> Result<()> {
        self.out.push_str("<textline");
        self.bbox(&line.bbox);
        self.out.push_str(">\n");
        for item in &line.items {
            match item {
                LineItem::Char(i) => self.char(char_at(owner, *i)?)?,
                LineItem::Anno(c) => {
                    self.out.push_str("<text>");
                    self.out.push(*c);
                    self.out.push_str("</text>\n");
                }
            }
        }
        self.out.push_str("</textline>\n");
        Ok(())
    }

    fn curve(&mut self, curve: &LtCurve) {
        self.out.push_str(match curve.kind {
            CurveKind::Line => "<line linewidth=\"",
            CurveKind::Rect => "<rect linewidth=\"",
            CurveKind::Curve => "<curve linewidth=\"",
        });
        push_num(&mut self.out, curve.linewidth);
        self.out.push('"');
        self.bbox(&curve.bbox);
        if curve.kind != CurveKind::Curve {
            self.out.push_str(" />\n");
            return;
        }
        self.out.push_str(" pts=\"");
        for (i, (x, y)) in curve.pts.iter().enumerate() {
            if i > 0 {
                self.out.push(',');
            }
            push_fixed::<3>(&mut self.out, *x);
            self.out.push(',');
            push_fixed::<3>(&mut self.out, *y);
        }
        self.out.push_str("\"/>\n");
    }

    fn char(&mut self, ch: &LtChar) -> Result<()> {
        if !self.font.as_ref().is_some_and(|f| Arc::ptr_eq(f, &ch.font)) {
            self.font = Some(ch.font.clone());
            self.font_attr.clear();
            self.font_attr.push_str("<text font=\"");
            // enc(bytes) is ""
            if let PyText::Str(name) = ch.fontname() {
                push_escaped(&mut self.font_attr, name, false);
            }
            self.font_attr.push('"');
        }
        if !self.gstate.as_ref().is_some_and(|g| Arc::ptr_eq(g, &ch.gstate)) {
            self.gstate = Some(ch.gstate.clone());
            self.gstate_attrs.clear();
            self.gstate_attrs.push_str(" colourspace=\"");
            self.gstate_attrs.push_str(&ch.ncs().name);
            self.gstate_attrs.push_str("\" ncolour=\"");
            push_color(&mut self.gstate_attrs, &ch.gstate.ncolor)?;
            self.gstate_attrs.push_str("\" size=\"");
        }
        self.out.push_str(&self.font_attr);
        self.bbox(&ch.bbox);
        self.out.push_str(&self.gstate_attrs);
        push_fixed::<3>(&mut self.out, ch.size);
        self.out.push_str("\">");
        push_escaped(&mut self.out, &ch.text, self.stripcontrol);
        self.out.push_str("</text>\n");
        Ok(())
    }
}

/// After analysis the boxes come first, sorted by index.
fn box_at(body: &Container, index: i64) -> Option<&LtTextBox> {
    let as_box = |item: &'_ LtItem| matches!(item, LtItem::TextBox(b) if b.index == index);
    let direct = usize::try_from(index).ok().and_then(|i| body.items.get(i)).filter(|i| as_box(i));
    match direct.or_else(|| body.items.iter().find(|i| as_box(i))) {
        Some(LtItem::TextBox(b)) => Some(b),
        _ => None,
    }
}
