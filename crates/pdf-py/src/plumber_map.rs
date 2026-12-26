//! `TextMap` lookups: spans of text back to chars and their bounding box.
//!
//! `dicts` arguments hold the char dicts, index for index with the chars the map was made from.
//! They are read at call time because the caller may change them; without them no dict exists yet
//! and the native values still hold.
use super::dicts::bbox_objects;
use crate::objects::{NativeUnsupported, num_to_py};
use pdf_core::num::Rect;
use pdf_core::pycompat::isspace;
use pdf_plumber::chars::PChar;
use pdf_plumber::text::TextMap;
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyString};
use std::sync::Arc;

type Any<'py> = Bound<'py, PyAny>;

#[pyclass(frozen, module = "pdfminer_rs._native")]
pub struct NativeTextMap {
    pub map: TextMap,
    pub chars: Arc<Vec<PChar>>,
}

fn pick<T>(cur: &mut (Rect, [T; 4]), new: (Rect, [T; 4])) {
    let (rect, objects) = new;
    for (i, (n, o)) in rect.into_iter().zip(objects).enumerate() {
        // As min() and max(): the first of equal values wins.
        let better = if i < 2 { n.v < cur.0[i].v } else { n.v > cur.0[i].v };
        if better {
            cur.0[i] = n;
            cur.1[i] = o;
        }
    }
}

impl NativeTextMap {
    /// (chars, [x0, top, x1, bottom]) of `tuples[start:end]`.
    fn lookup<'py>(
        &self,
        py: Python<'py>,
        start: usize,
        end: usize,
        dicts: Option<&Bound<'py, PyList>>,
        unchanged: bool,
    ) -> PyResult<(Option<Bound<'py, PyList>>, [Any<'py>; 4])> {
        let end = end.min(self.map.tuples.len());
        let span = self.map.tuples.get(start..end).unwrap_or_default();
        let indices = span.iter().filter_map(|t| t.1);
        // The original fails to unpack the bbox of no chars.
        let empty = || NativeUnsupported::new_err("raises ValueError");
        if unchanged || dicts.is_none() {
            let rects = indices.clone().filter_map(|i| self.chars.get(i as usize));
            let bbox = rects
                .map(|c| [c.x0, c.top, c.x1, c.bottom])
                .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
                .ok_or_else(empty)?;
            let chars = dicts.map(|dicts| {
                let chars = indices.map(|i| dicts.get_item(i as usize));
                PyList::new(py, chars.collect::<PyResult<Vec<_>>>()?)
            });
            return Ok((chars.transpose()?, bbox.map(|n| num_to_py(py, n))));
        }
        let Some(dicts) = dicts else { return Err(empty()) };
        let chars = PyList::empty(py);
        let mut best = None;
        for i in indices {
            let c = dicts.get_item(i as usize)?;
            let found = bbox_objects(&c)?;
            match &mut best {
                None => best = Some(found),
                Some(cur) => pick(cur, found),
            }
            chars.append(c)?;
        }
        let (_, objects) = best.ok_or_else(empty)?;
        Ok((Some(chars), objects))
    }

    fn entry<'py>(
        &self,
        text: &Bound<'py, PyString>,
        start: usize,
        end: usize,
        dicts: Option<&Bound<'py, PyList>>,
        unchanged: bool,
    ) -> PyResult<(Bound<'py, PyDict>, Option<Bound<'py, PyList>>)> {
        let py = text.py();
        let (chars, [x0, top, x1, bottom]) = self.lookup(py, start, end, dicts, unchanged)?;
        let d = PyDict::new(py);
        d.set_item(intern!(py, "text"), text)?;
        d.set_item(intern!(py, "x0"), x0)?;
        d.set_item(intern!(py, "top"), top)?;
        d.set_item(intern!(py, "x1"), x1)?;
        d.set_item(intern!(py, "bottom"), bottom)?;
        Ok((d, chars))
    }
}

/// The groups of ` *([^\n]+?) *(\n|$)` (strip) or `([^\n]+)` that are not blank, as char ranges.
fn line_spans(text: &str, strip: bool) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        let mut body = line;
        let mut at = start;
        if strip {
            let trimmed = line.trim_start_matches(' ');
            at += line.len() - trimmed.len();
            body = trimmed.trim_end_matches(' ');
        }
        let len = body.chars().count();
        if len > 0 && !isspace(body) {
            out.push((at, at + len, body));
        }
        start += line.chars().count() + 1;
    }
    out
}

#[pymethods]
impl NativeTextMap {
    #[getter]
    fn as_string<'py>(&self, py: Python<'py>) -> Bound<'py, PyString> {
        PyString::new(py, &self.map.as_string)
    }

    /// `TextMap.tuples`
    fn tuples<'py>(
        &self,
        py: Python<'py>,
        dicts: &Bound<'py, PyList>,
    ) -> PyResult<Bound<'py, PyList>> {
        let out = PyList::empty(py);
        for (letter, i) in &self.map.tuples {
            let letter = PyString::new(py, letter.encode_utf8(&mut [0; 4]));
            let char = i.map(|i| dicts.get_item(i as usize)).transpose()?;
            out.append((letter, char))?;
        }
        Ok(out)
    }

    /// `TextMap.match_to_dict` for the group at `start..end`, without "groups" and "chars".
    fn span<'py>(
        &self,
        text: &Bound<'py, PyString>,
        start: usize,
        end: usize,
        dicts: Option<Bound<'py, PyList>>,
    ) -> PyResult<(Bound<'py, PyDict>, Option<Bound<'py, PyList>>)> {
        self.entry(text, start, end, dicts.as_ref(), false)
    }

    /// `TextMap.extract_text_lines`; `unchanged` means that nobody has seen the dicts yet.
    #[pyo3(signature = (strip, return_chars, dicts, unchanged))]
    fn lines<'py>(
        &self,
        py: Python<'py>,
        strip: bool,
        return_chars: bool,
        dicts: Option<Bound<'py, PyList>>,
        unchanged: bool,
    ) -> PyResult<Bound<'py, PyList>> {
        if return_chars && dicts.is_none() {
            return Err(NativeUnsupported::new_err("char dicts"));
        }
        let out = PyList::empty(py);
        for (start, end, text) in line_spans(&self.map.as_string, strip) {
            let text = PyString::new(py, text);
            let (d, chars) = self.entry(&text, start, end, dicts.as_ref(), unchanged)?;
            if return_chars {
                d.set_item(intern!(py, "chars"), chars)?;
            }
            out.append(d)?;
        }
        Ok(out)
    }
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<NativeTextMap>()
}
