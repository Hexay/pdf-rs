//! Rebuilds analyzed pages for the text converter.
use crate::{Tokens, unhex};
use pdf_core::font::Font;
use pdf_core::interp::GraphicState;
use pdf_core::num::Num;
use pdf_layout::items::*;
use std::sync::Arc;

/// Rebuild an analyzed container: `Cx..` char, `Ax..` anno, `( )` figure, `L )` line, `B )` box.
pub fn tree(t: &mut Tokens, font: &Arc<Font>, gs: &Arc<GraphicState>) -> Container {
    let zero = [Num::ZERO; 4];
    let (bbox, vertical) = (zero, false);
    let mut body = Container::default();
    let mut boxed: Option<Vec<LtTextLine>> = None;
    let mut line: Option<Vec<LineItem>> = None;
    while let Some(w) = t.0.next() {
        match (w.as_bytes()[0], line.as_mut()) {
            (b'C', into) => {
                let i = body.chars.len() as u32;
                let [width, height, size, adv] = zero;
                body.chars.push(LtChar {
                    text: String::from_utf8(unhex(&w[1..])).unwrap().into(),
                    matrix: [Num::ZERO; 6],
                    upright: true,
                    font: font.clone(),
                    gstate: gs.clone(),
                    mark: None,
                    bbox,
                    width,
                    height,
                    size,
                    adv,
                });
                match into {
                    Some(items) => items.push(LineItem::Char(i)),
                    None => body.items.push(LtItem::Char(i)),
                }
            }
            (b'A', Some(items)) => {
                let s = String::from_utf8(unhex(&w[1..])).unwrap();
                items.push(LineItem::Anno(s.chars().next().unwrap()));
            }
            (b'(', _) => {
                let (name, matrix) = (String::new(), [Num::ZERO; 6]);
                let body_ = tree(t, font, gs);
                let fig = LtFigure {
                    name,
                    bbox,
                    matrix,
                    body: body_,
                    mark: None,
                };
                body.items.push(LtItem::Figure(Box::new(fig)));
            }
            (b'B', _) => boxed = Some(Vec::new()),
            (b'L', _) => line = Some(Vec::new()),
            _ => match (line.take(), boxed.as_mut()) {
                (Some(items), Some(lines)) => lines.push(LtTextLine {
                    vertical,
                    bbox,
                    items,
                }),
                (Some(items), None) => body.items.push(LtItem::TextLine(Box::new(LtTextLine {
                    vertical,
                    bbox,
                    items,
                }))),
                (None, Some(_)) => {
                    let lines = boxed.take().unwrap();
                    let b = LtTextBox {
                        vertical,
                        bbox,
                        index: 0,
                        lines,
                    };
                    body.items.push(LtItem::TextBox(Box::new(b)));
                }
                (None, None) => return body,
            },
        }
    }
    body
}
