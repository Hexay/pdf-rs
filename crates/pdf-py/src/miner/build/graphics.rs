//! LTImage and LTCurve objects.
use super::{Any, Builder, new_instance, set, untracked};
use crate::objects::{color_to_py, stream_to_py};
use pdf_core::num::Point;
use pdf_layout::items::{CurveKind, LtCurve, LtImage};
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyInt, PyList, PyString, PyTuple};

impl<'py> Builder<'_, 'py> {
    pub(super) fn image(&mut self, i: &LtImage) -> PyResult<Any<'py>> {
        let py = self.py;
        let stream = self.pause.outside(|| stream_to_py(py, &i.stream, self.doc))?;
        let name = match i.stream.objid {
            Some(_) => PyString::new(py, &i.name).into_any(),
            None => PyString::new(py, &(stream.as_ptr() as usize).to_string()).into_any(),
        };
        let attrs = stream.getattr(intern!(py, "attrs"))?;
        let attrs = attrs.cast::<PyDict>()?;
        let get_any = |keys: [&str; 2]| -> PyResult<Option<Any<'py>>> {
            match attrs.get_item(keys[0])? {
                Some(v) => Ok(Some(v)),
                None => attrs.get_item(keys[1]),
            }
        };
        let or_none = |v: Option<Any<'py>>| v.unwrap_or_else(|| py.None().into_bound(py));
        let srcsize =
            (or_none(get_any(["W", "Width"])?), or_none(get_any(["H", "Height"])?)).into_pyobject(py)?;
        let bits =
            get_any(["BPC", "BitsPerComponent"])?.unwrap_or_else(|| PyInt::new(py, 1).into_any());
        let colorspace = or_none(get_any(["CS", "ColorSpace"])?);
        let colorspace = if colorspace.is_instance_of::<PyList>() {
            colorspace
        } else {
            PyList::new(py, [colorspace])?.into_any()
        };
        let obj = component!(self, self.classes.image, &i.bbox, [], [
            "name" = &name,
            "stream" = &stream,
            "srcsize" = &srcsize.into_any(),
            "imagemask" = &or_none(get_any(["IM", "ImageMask"])?),
            "bits" = &bits,
            "colorspace" = &colorspace
        ])?;
        self.mark(&obj, i.mark)?;
        Ok(obj)
    }

    fn points(&mut self, pts: &[Point]) -> PyResult<Vec<Any<'py>>> {
        pts.iter().map(|&(x, y)| self.numbers.tuple(&[x, y])).collect()
    }

    pub(super) fn curve(&mut self, c: &LtCurve) -> PyResult<Any<'py>> {
        let py = self.py;
        let cls = match c.kind {
            CurveKind::Line => &self.classes.line,
            CurveKind::Rect => &self.classes.rect,
            CurveKind::Curve => &self.classes.curve,
        };
        let path = PyList::empty(py);
        for seg in &c.original_path {
            let mut parts = vec![PyString::new(py, (seg.op as char).encode_utf8(&mut [0; 4])).into_any()];
            parts.extend(self.points(&seg.pts)?);
            path.append(PyTuple::new(py, parts)?)?;
        }
        let obj = component!(self, cls, &c.bbox, [], [
            "pts" = &PyList::new(py, self.points(&c.pts)?)?.into_any(),
            "linewidth" = self.numbers.get(c.linewidth),
            "stroke" = &PyBool::new(py, c.stroke),
            "fill" = &PyBool::new(py, c.fill),
            "evenodd" = &PyBool::new(py, c.evenodd),
            "stroking_color" = &color_to_py(py, &c.stroking_color)?,
            "non_stroking_color" = &color_to_py(py, &c.non_stroking_color)?,
            "original_path" = &path.into_any(),
            "dashing_style" = &match &c.dashing_style {
                Some((array, phase)) => {
                    (self.object(array)?, self.object(phase)?).into_pyobject(py)?.into_any()
                }
                None => self.none(),
            }
        ])?;
        self.mark(&obj, c.mark)?;
        Ok(obj)
    }
}
