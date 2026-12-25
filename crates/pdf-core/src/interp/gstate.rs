//! Operators that change the graphics state.
use super::convert::{name_text, safe_floats, same_color, same_num};
use super::env::Env;
use super::exec::Interp;
use super::{Color, ColorSpace, Device, GraphicState};
use crate::error::{PdfError, Result};
use crate::num::Num;
use crate::object::Obj;
use std::hint::black_box;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) enum Paint {
    Stroke,
    Fill,
}

impl<E: Env, D: Device<E::Font>> Interp<'_, '_, E, D> {
    pub fn set_linewidth(&mut self) -> Result<()> {
        let Some([width]) = self.pop_nums() else { return Ok(()) };
        let scale = py_pow(py_pow(self.ctm[0].v, 2.0)? + py_pow(self.ctm[1].v, 2.0)?, 0.5)?;
        let width = width * Num::float(scale);
        if !same_num(self.gs.linewidth, width) {
            Arc::make_mut(&mut self.gs).linewidth = width;
        }
        Ok(())
    }

    pub fn set_param(&mut self, field: impl Fn(&mut GraphicState) -> &mut Option<Obj>) {
        if let Some([value]) = self.pop() {
            *field(Arc::make_mut(&mut self.gs)) = Some(value);
        }
    }

    pub fn set_space(&mut self, paint: Paint) -> Result<()> {
        if let Some([name]) = self.pop() {
            let res = self.res.clone();
            if let Some(space) = res.space(&name)? {
                self.update_color(paint, None, Some(space));
            }
        }
        Ok(())
    }

    pub fn set_device_color<const N: usize>(
        &mut self,
        paint: Paint,
        space: usize,
        make: impl Fn([Num; N]) -> Color,
    ) -> Result<()> {
        if let Some(values) = self.pop_nums() {
            let space = self.res.device_space(space)?.clone();
            self.update_color(paint, Some(make(values)), Some(&space));
        }
        Ok(())
    }

    /// Leaves the shared state alone when nothing changes, which saves a copy per text run.
    fn update_color(&mut self, paint: Paint, color: Option<Color>, space: Option<&Arc<ColorSpace>>) {
        let (old_color, old_space) = match paint {
            Paint::Stroke => (&self.gs.scolor, &self.gs.scs),
            Paint::Fill => (&self.gs.ncolor, &self.gs.ncs),
        };
        let color = color.filter(|c| !same_color(c, old_color));
        let space = space.filter(|s| !Arc::ptr_eq(s, old_space) && *s != old_space);
        if color.is_none() && space.is_none() {
            return;
        }
        let gs = Arc::make_mut(&mut self.gs);
        let (color_slot, space_slot) = match paint {
            Paint::Stroke => (&mut gs.scolor, &mut gs.scs),
            Paint::Fill => (&mut gs.ncolor, &mut gs.ncs),
        };
        if let Some(color) = color {
            *color_slot = color;
        }
        if let Some(space) = space {
            *space_slot = space.clone();
        }
    }

    /// `do_SCN` and `do_scn`
    pub fn set_components(&mut self, paint: Paint) {
        let space = match paint {
            Paint::Stroke => &self.gs.scs,
            Paint::Fill => &self.gs.ncs,
        };
        let n = space.ncomponents;
        let count = usize::try_from(n.unsigned_abs()).unwrap_or(usize::MAX);
        if n <= 0 {
            // `argstack[:-n]` keeps the first |n| operands; pop(0) takes none.
            if n < 0 {
                self.args.truncate(count);
            }
            return;
        }
        let base = self.args.len().saturating_sub(count);
        let components = &self.args[base..];
        let color = if components.len() != count {
            None
        } else if &*space.name != "Pattern" {
            parse_components(components)
        } else {
            parse_pattern(components)
        };
        self.args.truncate(base);
        self.update_color(paint, color, None);
    }
}

/// `_parse_color_components`
fn parse_components(components: &[Obj]) -> Option<Color> {
    match components.len() {
        1 => safe_floats(components).map(|[v]| Color::Gray(v)),
        3 => safe_floats(components).map(Color::Rgb),
        4 => safe_floats(components).map(Color::Cmyk),
        _ => None,
    }
}

fn parse_pattern(components: &[Obj]) -> Option<Color> {
    let (Obj::Name(name), base) = components.split_last()? else { return None };
    if base.is_empty() {
        return Some(Color::Pattern(name_text(name)));
    }
    Some(Color::Uncolored(Box::new(parse_components(base)?), name_text(name)))
}

/// `x ** y` for floats, which raises when a finite base overflows. The exponent is hidden from the
/// optimizer: it would turn `pow(x, 0.5)` into `sqrt`, which can differ in the last bit.
fn py_pow(x: f64, y: f64) -> Result<f64> {
    let r = x.powf(black_box(y));
    if r.is_infinite() && x.is_finite() {
        return Err(PdfError::Raises("OverflowError"));
    }
    Ok(r)
}
