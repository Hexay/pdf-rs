//! PDFTextState and PDFTextDevice.render_string.
use super::env::TextFont;
use super::{CharEvent, Device, GraphicState};
use crate::error::Result;
use crate::num::{MATRIX_IDENTITY, Matrix, Num, Point, mult_matrix, translate_matrix};
use crate::object::Obj;
use crate::parser::{Piece, Pieces};
use std::sync::Arc;

/// `render` is left out: no device reads it.
pub(super) struct TextState<F> {
    pub font: Option<Arc<F>>,
    pub fontsize: Num,
    pub charspace: Num,
    pub wordspace: Num,
    pub scaling: Num,
    pub leading: Num,
    pub rise: Num,
    pub matrix: Matrix,
    pub linematrix: Point,
}

const ORIGIN: Point = (Num::ZERO, Num::ZERO);

// Not derived: that would demand F: Clone.
impl<F> Clone for TextState<F> {
    fn clone(&self) -> Self {
        TextState { font: self.font.clone(), ..*self }
    }
}

impl<F> TextState<F> {
    pub fn new() -> Self {
        TextState {
            font: None,
            fontsize: Num::ZERO,
            charspace: Num::ZERO,
            wordspace: Num::ZERO,
            scaling: Num::int(100),
            leading: Num::ZERO,
            rise: Num::ZERO,
            matrix: MATRIX_IDENTITY,
            linematrix: ORIGIN,
        }
    }

    pub fn set_matrix(&mut self, matrix: Matrix) {
        self.matrix = matrix;
        self.linematrix = ORIGIN;
    }

    pub fn move_by(&mut self, tx: Option<f64>, ty: Option<f64>) {
        if let (Some(tx), Some(ty)) = (tx, ty) {
            let (tx, ty) = (Num::float(tx), Num::float(ty));
            let [a, b, c, d, e, f] = self.matrix;
            self.matrix = [a, b, c, d, tx * a + ty * c + e, tx * b + ty * d + f];
        }
        self.linematrix = ORIGIN;
    }

    pub fn next_line(&mut self) {
        let [a, b, c, d, e, f] = self.matrix;
        self.set_matrix([a, b, c, d, self.leading * c + e, self.leading * d + f]);
    }
}

/// What `for obj in seq` yields for the operand of TJ.
pub(super) enum TextSeq<'a> {
    Objects(&'a [Obj]),
    /// Iterating `bytes` yields ints, so each byte is a displacement.
    Ints(&'a [u8]),
    Pieces(&'a Pieces),
}

impl TextSeq<'_> {
    /// What render_string makes of each element; other objects are ignored.
    #[inline(always)]
    fn try_each(&self, mut f: impl FnMut(Piece<'_>) -> Result<()>) -> Result<()> {
        match self {
            TextSeq::Pieces(pieces) => pieces.iter().try_for_each(f),
            TextSeq::Ints(bytes) => bytes.iter().try_for_each(|b| f(Piece::Num(*b as f64))),
            TextSeq::Objects(objects) => objects.iter().try_for_each(|obj| match obj {
                Obj::Int(i) => f(Piece::Num(*i as f64)),
                Obj::Real(r) => f(Piece::Num(*r)),
                Obj::Bool(b) => f(Piece::Num(*b as u8 as f64)),
                Obj::Str(bytes) => f(Piece::Str(bytes)),
                _ => Ok(()),
            }),
        }
    }
}

pub(super) fn render_string<F: TextFont, D: Device<F>>(
    device: &mut D,
    ctm: &Matrix,
    state: &mut TextState<F>,
    seq: TextSeq<'_>,
    gstate: &Arc<GraphicState>,
    cids: &mut Vec<i64>,
) -> Result<()> {
    let Some(font) = &state.font else { return Ok(()) };
    let scaling = state.scaling * Num::float(0.01);
    let wordspace = state.wordspace * scaling;
    let run = Run {
        event: CharEvent {
            matrix: mult_matrix(&state.matrix, ctm),
            font,
            fontsize: state.fontsize,
            scaling,
            rise: state.rise,
            cid: 0,
            gstate,
        },
        charspace: state.charspace * scaling,
        wordspace: if font.is_multibyte() { Num::ZERO } else { wordspace },
        dxscale: Num::float(0.001) * state.fontsize * scaling,
    };
    let (x, y) = state.linematrix;
    state.linematrix = if font.is_vertical() {
        (x, run.render::<true, D>(device, seq, y, x, cids)?)
    } else if run.is_float() && device.begin_run(&run.event, y) {
        (run.render_float(device, seq, x, cids)?, y)
    } else {
        (run.render::<false, D>(device, seq, x, y, cids)?, y)
    };
    Ok(())
}

struct Run<'a, F> {
    /// The event of each char, before its cid and position are filled in.
    event: CharEvent<'a, F>,
    charspace: Num,
    wordspace: Num,
    dxscale: Num,
}

impl<F: TextFont> Run<'_, F> {
    fn is_float(&self) -> bool {
        !self.event.fontsize.int && self.event.matrix.iter().all(|n| !n.int)
    }

    /// `pos` moves along the writing direction, `cross` stays. Returns the final `pos`.
    fn render<const VERTICAL: bool, D: Device<F>>(
        &self,
        device: &mut D,
        seq: TextSeq<'_>,
        mut pos: Num,
        cross: Num,
        cids: &mut Vec<i64>,
    ) -> Result<Num> {
        let mut needcharspace = false;
        seq.try_each(|piece| {
            match piece {
                // dxscale is a float, so the int flag of the operand does not matter.
                Piece::Num(n) => {
                    pos = pos - Num::float(n) * self.dxscale;
                    needcharspace = true;
                }
                Piece::Str(bytes) => {
                    cids.clear();
                    self.event.font.decode(bytes, cids)?;
                    for &cid in cids.iter() {
                        if needcharspace {
                            pos = pos + self.charspace;
                        }
                        let point = if VERTICAL { (cross, pos) } else { (pos, cross) };
                        let matrix = translate_matrix(&self.event.matrix, point);
                        pos = pos + device.render_char(&CharEvent { matrix, cid, ..self.event })?;
                        if cid == 32 && self.wordspace.v != 0.0 {
                            pos = pos + self.wordspace;
                        }
                        needcharspace = true;
                    }
                }
            }
            Ok(())
        })?;
        Ok(pos)
    }

    /// `render::<false>` where every sum and product has a float operand, so that plain f64
    /// arithmetic gives the same bits. The device is past `begin_run`.
    fn render_float<D: Device<F>>(
        &self,
        device: &mut D,
        seq: TextSeq<'_>,
        start: Num,
        cids: &mut Vec<i64>,
    ) -> Result<Num> {
        let mut pos = start.v;
        let mut needcharspace = false;
        seq.try_each(|piece| {
            match piece {
                Piece::Num(n) => {
                    pos -= n * self.dxscale.v;
                    needcharspace = true;
                }
                Piece::Str(bytes) => {
                    cids.clear();
                    self.event.font.decode(bytes, cids)?;
                    for &cid in cids.iter() {
                        if needcharspace {
                            pos += self.charspace.v;
                        }
                        pos += device.run_char(&self.event, cid, pos)?;
                        if cid == 32 && self.wordspace.v != 0.0 {
                            pos += self.wordspace.v;
                        }
                        needcharspace = true;
                    }
                }
            }
            Ok(())
        })?;
        // Still the caller's number, perhaps an int, if nothing was added to it.
        Ok(if needcharspace { Num::float(pos) } else { start })
    }
}
