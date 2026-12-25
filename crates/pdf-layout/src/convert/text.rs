//! TextConverter.receive_layout.
use crate::items::{Container, LineItem, LtChar, LtItem, LtPage, LtTextLine};
use pdf_core::error::Result;
use std::fmt::Write;

/// TextConverter.receive_layout without an image writer.
pub fn text(page: &LtPage, showpageno: bool, out: &mut String) -> Result<()> {
    if showpageno {
        let _ = writeln!(out, "Page {}", page.pageid);
    }
    container(&page.body, out);
    out.push('\u{c}');
    Ok(())
}

fn container(body: &Container, out: &mut String) {
    for item in &body.items {
        match item {
            LtItem::Char(i) => char_text(&body.chars, *i, out),
            LtItem::Figure(figure) => container(&figure.body, out),
            LtItem::TextLine(line) => line_text(&body.chars, line, out),
            LtItem::TextBox(textbox) => {
                for line in &textbox.lines {
                    line_text(&body.chars, line, out);
                }
                out.push('\n');
            }
            LtItem::Curve(_) | LtItem::Image(_) => {}
        }
    }
}

fn line_text(chars: &[LtChar], line: &LtTextLine, out: &mut String) {
    for item in &line.items {
        match item {
            LineItem::Char(i) => char_text(chars, *i, out),
            LineItem::Anno(c) => out.push(*c),
        }
    }
}

fn char_text(chars: &[LtChar], index: u32, out: &mut String) {
    if let Some(c) = chars.get(index as usize) {
        out.push_str(&c.text);
    }
}
