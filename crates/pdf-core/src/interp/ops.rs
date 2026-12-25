//! Operator dispatch and the `do_*` methods.
//!
//! The original looks up `"do_" + name` after replacing `*`, `"` and `'` by `_a`, `_w` and `_q`, so
//! the mangled spellings (`T_a`, `f_a`, `B_a`, `b_a`, `W_a`, `_q`, `_w`) are operators as well.
//! An operator always removes its operands, but runs only when all of them were there.
use super::convert::{safe_float, same_obj};
use super::env::Env;
use super::exec::Interp;
use super::gstate::Paint;
use super::resources::{CMYK, GRAY, RGB};
use super::text::{TextSeq, TextState, render_string};
use super::{Color, Device, PathOp};
use crate::error::{PdfError, Result};
use crate::num::{MATRIX_IDENTITY, Num, mult_matrix};
use crate::object::{Dict, Obj};
use std::sync::Arc;

impl<E: Env, D: Device<E::Font>> Interp<'_, '_, E, D> {
    pub fn operator(&mut self, name: &[u8]) -> Result<()> {
        match name {
            b"Tj" => self.show_popped()?,
            b"TJ" => {
                if let Some([seq]) = self.pop() {
                    self.show_array(&seq)?;
                }
            }
            b"Td" => {
                if let Some([tx, ty]) = self.pop_floats() {
                    self.text.move_by(tx, ty);
                }
            }
            b"TD" => {
                if let Some([tx, ty]) = self.pop_floats() {
                    self.text.move_by(tx, ty);
                    if let Some(ty) = ty {
                        self.text.leading = Num::float(ty);
                    }
                }
            }
            b"Tm" => {
                if let Some(matrix) = self.pop_nums() {
                    self.text.set_matrix(matrix);
                }
            }
            b"T*" | b"T_a" => self.text.next_line(),
            b"Tf" => self.set_font()?,
            b"Tc" => self.set_text_param(|text| &mut text.charspace),
            b"Tw" => self.set_text_param(|text| &mut text.wordspace),
            b"Tz" => self.set_text_param(|text| &mut text.scaling),
            b"TL" => {
                if let Some([v]) = self.pop_nums() {
                    self.text.leading = -v;
                }
            }
            b"Ts" => self.set_text_param(|text| &mut text.rise),
            b"Tr" => {
                // The mode is unused, but `int(inf)` escapes safe_int.
                if let Some([Obj::Real(r)]) = self.pop()
                    && r.is_infinite()
                {
                    return Err(PdfError::Raises("OverflowError"));
                }
            }
            b"'" | b"_q" => {
                if !self.args.is_empty() {
                    self.text.next_line();
                    self.show_popped()?;
                }
            }
            // Unlike the PDF specification, `"` does not move to the next line.
            b"\"" | b"_w" => {
                if let Some([word, char, string]) = self.pop() {
                    if let Some(v) = safe_float(&word) {
                        self.text.wordspace = Num::float(v);
                    }
                    if let Some(v) = safe_float(&char) {
                        self.text.charspace = Num::float(v);
                    }
                    self.show(TextSeq::Objects(&[string]))?;
                }
            }
            b"BT" => self.text.set_matrix(MATRIX_IDENTITY),

            b"q" => self.gstack.push((self.ctm, self.text.clone(), self.gs.clone())),
            b"Q" => {
                if let Some((ctm, text, gs)) = self.gstack.pop() {
                    self.text = text;
                    self.gs = gs;
                    self.set_ctm(ctm);
                }
            }
            b"cm" => {
                if let Some(matrix) = self.pop_nums() {
                    self.set_ctm(mult_matrix(&matrix, &self.ctm));
                }
            }
            b"w" => self.set_linewidth()?,
            b"J" => self.set_param(|gs| &mut gs.linecap),
            b"j" => self.set_param(|gs| &mut gs.linejoin),
            b"M" => self.set_param(|gs| &mut gs.miterlimit),
            b"ri" => self.set_param(|gs| &mut gs.intent),
            b"i" => self.set_param(|gs| &mut gs.flatness),
            b"d" => {
                if let Some([dash, phase]) = self.pop() {
                    let old = &self.gs.dash;
                    if !old.as_ref().is_some_and(|o| same_obj(&o.0, &dash) && same_obj(&o.1, &phase)) {
                        Arc::make_mut(&mut self.gs).dash = Some((dash, phase));
                    }
                }
            }

            b"m" => self.segment(PathOp::M),
            b"l" => self.segment(PathOp::L),
            b"c" => self.segment(PathOp::C),
            b"v" => self.segment(PathOp::V),
            b"y" => self.segment(PathOp::Y),
            b"h" => self.path.push(PathOp::H),
            b"re" => {
                if let Some([x, y, w, h]) = self.pop_nums() {
                    self.path.extend([
                        PathOp::M([x, y]),
                        PathOp::L([x + w, y]),
                        PathOp::L([x + w, y + h]),
                        PathOp::L([x, y + h]),
                        PathOp::H,
                    ]);
                }
            }
            b"S" => self.paint(true, false, false)?,
            b"s" => self.close_and_paint(true, false, false)?,
            b"f" => self.paint(false, true, false)?,
            b"f*" | b"f_a" => self.paint(false, true, true)?,
            b"B" => self.paint(true, true, false)?,
            b"B*" | b"B_a" => self.paint(true, true, true)?,
            b"b" => self.close_and_paint(true, true, false)?,
            b"b*" | b"b_a" => self.close_and_paint(true, true, true)?,
            b"n" => self.path.clear(),

            b"CS" => self.set_space(Paint::Stroke)?,
            b"cs" => self.set_space(Paint::Fill)?,
            b"G" => self.set_device_color(Paint::Stroke, GRAY, |[v]| Color::Gray(v))?,
            b"g" => self.set_device_color(Paint::Fill, GRAY, |[v]| Color::Gray(v))?,
            b"RG" => self.set_device_color(Paint::Stroke, RGB, Color::Rgb)?,
            b"rg" => self.set_device_color(Paint::Fill, RGB, Color::Rgb)?,
            b"K" => self.set_device_color(Paint::Stroke, CMYK, Color::Cmyk)?,
            b"k" => self.set_device_color(Paint::Fill, CMYK, Color::Cmyk)?,
            b"SCN" | b"SC" => self.set_components(Paint::Stroke),
            b"scn" | b"sc" => self.set_components(Paint::Fill),

            b"Do" => {
                if let Some([name]) = self.pop() {
                    self.do_xobject(&name)?;
                }
            }
            b"EI" => {
                if let Some([Obj::Stream(image)]) = self.pop()
                    && image.attrs.contains("W")
                    && image.attrs.contains("H")
                {
                    // The original names it `str(id(obj))`.
                    let id = (Arc::as_ptr(&image) as usize).to_string();
                    self.do_image(&id, &image)?;
                }
            }
            b"BMC" => {
                if let Some([tag @ Obj::Name(_)]) = self.pop() {
                    self.cx.device.begin_tag(&tag, None)?;
                }
            }
            b"BDC" => {
                if let Some([tag @ Obj::Name(_), props]) = self.pop() {
                    self.cx.device.begin_tag(&tag, Some(&props))?;
                }
            }
            b"EMC" => self.cx.device.end_tag()?,

            // MP and DP only call do_tag, which no ported device implements.
            b"gs" | b"sh" | b"MP" => self.drop_args(1),
            b"DP" => self.drop_args(2),
            b"F" | b"W" | b"W*" | b"W_a" | b"ET" | b"BX" | b"EX" | b"BI" | b"ID" => {}
            _ if !name.is_ascii() => {
                // The keyword is decoded with errors="ignore".
                let text: String = name.utf8_chunks().map(|c| c.valid()).collect();
                if text.is_ascii() {
                    self.operator(text.as_bytes())?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub fn show(&mut self, seq: TextSeq<'_>) -> Result<()> {
        let cx = &mut *self.cx;
        render_string(cx.device, &cx.device_ctm, &mut self.text, seq, &self.gs, &mut cx.cids)
    }

    fn show_popped(&mut self) -> Result<()> {
        match self.args.pop() {
            Some(string) => self.show(TextSeq::Objects(&[string])),
            None => Ok(()),
        }
    }

    fn show_array(&mut self, seq: &Obj) -> Result<()> {
        if self.text.font.is_none() {
            return Ok(());
        }
        match seq {
            Obj::Array(objects) => self.show(TextSeq::Objects(objects)),
            Obj::Str(bytes) => self.show(TextSeq::Ints(bytes)),
            // Iterates over the keys, which are str and ignored.
            Obj::Dict(_) => Ok(()),
            // Old-style iteration through PDFStream.__getitem__(0).
            Obj::Stream(_) => Err(PdfError::Raises("PDFKeyError")),
            _ => Err(PdfError::Raises("TypeError")),
        }
    }

    fn set_font(&mut self) -> Result<()> {
        let Some([name, size]) = self.pop() else { return Ok(()) };
        let font = match self.res.font(&name)? {
            Some(font) => font.clone(),
            None => match &self.cx.default_font {
                Some(font) => font.clone(),
                None => {
                    let font = Arc::new(self.cx.env.load_font(&Dict::default())?);
                    self.cx.default_font.insert(font).clone()
                }
            },
        };
        self.text.font = Some(font);
        if let Some(size) = safe_float(&size) {
            self.text.fontsize = Num::float(size);
        }
        Ok(())
    }

    fn set_text_param(&mut self, field: impl Fn(&mut TextState<E::Font>) -> &mut Num) {
        if let Some([value]) = self.pop_nums() {
            *field(&mut self.text) = value;
        }
    }

    #[inline]
    fn segment<const N: usize>(&mut self, make: impl Fn([Num; N]) -> PathOp) {
        if !self.cx.device.wants_paths() {
            self.drop_args(N);
        } else if let Some(coords) = self.pop_nums() {
            self.path.push(make(coords));
        }
    }

    fn paint(&mut self, stroke: bool, fill: bool, evenodd: bool) -> Result<()> {
        self.cx.device.paint_path(&self.gs, stroke, fill, evenodd, &self.path)?;
        self.path.clear();
        Ok(())
    }

    fn close_and_paint(&mut self, stroke: bool, fill: bool, evenodd: bool) -> Result<()> {
        self.path.push(PathOp::H);
        self.paint(stroke, fill, evenodd)
    }
}
