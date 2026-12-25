//! `char_box` for horizontal runs in which every number is a float (see `Device::begin_run`):
//! plain f64 arithmetic in the original's order, with the terms shared by a run computed once.
use crate::analysis::{pick_max as max, pick_min as min};
use pdf_core::interp::CharEvent;
use pdf_core::num::Num;

#[derive(Default)]
pub struct RunBox {
    /// Linear part of the run's matrix.
    linear: [f64; 4],
    offset: [f64; 2],
    /// `cross` times the matrix.
    cross: [f64; 2],
    /// Bottom and top edge of the local box times the matrix.
    bottom: [f64; 2],
    top: [f64; 2],
    size: f64,
    scaling: f64,
    pub upright: bool,
}

pub struct RunChar {
    pub bbox: [f64; 4],
    pub width: f64,
    pub height: f64,
    pub adv: f64,
    /// Last two elements of the char's matrix.
    pub offset: [f64; 2],
}

impl RunBox {
    pub fn new(run: &CharEvent<'_>, cross: Num) -> RunBox {
        let [a, b, c, d, e, f] = run.matrix.map(|n| n.v);
        let (size, scaling, y) = (run.fontsize.v, run.scaling.v, cross.v);
        let bottom = run.font.descent.v * size + run.rise.v;
        let top = bottom + size;
        RunBox {
            linear: [a, b, c, d],
            offset: [e, f],
            cross: [y * c, y * d],
            bottom: [c * bottom, d * bottom],
            top: [c * top, d * top],
            size,
            scaling,
            upright: a * d * scaling > 0.0 && b * c <= 0.0,
        }
    }

    #[inline(always)]
    pub fn char(&self, textwidth: f64, pos: f64) -> RunChar {
        let [a, b, ..] = self.linear;
        let adv = textwidth * self.size * self.scaling;
        let e = pos * a + self.cross[0] + self.offset[0];
        let f = pos * b + self.cross[1] + self.offset[1];
        let left = [a * 0.0 + self.bottom[0] + e, a * 0.0 + self.top[0] + e];
        let right = [a * adv + self.bottom[0] + e, a * adv + self.top[0] + e];
        let low = [b * 0.0 + self.bottom[1] + f, b * adv + self.bottom[1] + f];
        let high = [b * adv + self.top[1] + f, b * 0.0 + self.top[1] + f];
        let x0 = min(min(min(left[0], left[1]), right[0]), right[1]);
        let y0 = min(min(min(low[0], low[1]), high[0]), high[1]);
        let x1 = max(max(max(left[0], left[1]), right[0]), right[1]);
        let y1 = max(max(max(low[0], low[1]), high[0]), high[1]);
        RunChar { bbox: [x0, y0, x1, y1], width: x1 - x0, height: y1 - y0, adv, offset: [e, f] }
    }

    pub fn matrix(&self, char: &RunChar) -> [Num; 6] {
        let ([a, b, c, d], [e, f]) = (self.linear, char.offset);
        [a, b, c, d, e, f].map(Num::float)
    }
}
