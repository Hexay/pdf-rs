//! The dicts of images and figures.
use super::build::{Builder, set};
use super::items::Kind;
use super::set::Geo;
use crate::objects::{nums_to_tuple, stream_to_py};
use pdf_layout::items::{LtFigure, LtImage, LtItem};
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyInt, PyList, PyString};

type Any<'py> = Bound<'py, PyAny>;

impl<'py> Builder<'_, 'py> {
    pub fn image(&self, i: &LtImage, geo: &Geo) -> PyResult<Bound<'py, PyDict>> {
        let py = self.py;
        let stream = stream_to_py(py, &i.stream, self.doc)?;
        // An inline image is named after the stream's address.
        let name = match i.stream.objid {
            Some(_) => PyString::new(py, &i.name),
            None => PyString::new(py, &(stream.as_ptr() as usize).to_string()),
        };
        let attrs = stream.getattr(intern!(py, "attrs"))?;
        let get_any = |names: [&str; 2]| -> PyResult<Option<Any<'py>>> {
            let attrs = attrs.cast::<PyDict>()?;
            let value = match attrs.get_item(names[0])? {
                Some(v) => Some(v),
                None => attrs.get_item(names[1])?,
            };
            value.map(|v| self.resolve(v)).transpose()
        };
        let colorspace = match attrs.cast::<PyDict>()?.get_item("CS")? {
            Some(v) => Some(v),
            None => attrs.cast::<PyDict>()?.get_item("ColorSpace")?,
        };
        // Wrapped before resolving: a reference to a list ends up nested, as in the original.
        let colorspace = match colorspace {
            Some(v) if v.is_instance_of::<PyList>() => v,
            other => PyList::new(py, [other])?.into_any(),
        };
        let d = PyDict::new(py);
        self.component(&d, &i.bbox, geo)?;
        set!(py, d,
            "name" = name,
            "stream" = stream,
            "srcsize" = (get_any(["W", "Width"])?, get_any(["H", "Height"])?),
            "imagemask" = get_any(["IM", "ImageMask"])?,
            "bits" = get_any(["BPC", "BitsPerComponent"])?
                .unwrap_or_else(|| PyInt::new(py, 1).into_any()),
            "colorspace" = self.resolve(colorspace)?,
        );
        self.set_mark(&d, i.mark)?;
        self.identify(&d, Kind::Image)?;
        Ok(d)
    }

    pub fn figure(&self, f: &LtFigure, geo: &Geo) -> PyResult<Bound<'py, PyDict>> {
        let py = self.py;
        let name = match f.body.items.first() {
            Some(LtItem::Image(i)) if i.stream.objid.is_none() => {
                let stream = stream_to_py(py, &i.stream, self.doc)?;
                PyString::new(py, &(stream.as_ptr() as usize).to_string())
            }
            _ => PyString::new(py, &f.name),
        };
        let d = PyDict::new(py);
        set!(py, d, "name" = name, "matrix" = nums_to_tuple(py, &f.matrix)?);
        self.component(&d, &f.bbox, geo)?;
        self.set_mark(&d, f.mark)?;
        self.identify(&d, Kind::Figure)?;
        Ok(d)
    }
}
