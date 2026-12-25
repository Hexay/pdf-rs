//! `page.objects`: one list of dicts per kind.
use super::build::Builder;
use super::chars::CharBuilder;
use super::items::{Item, Kind};
use super::set::{ObjRef, ObjectSet, char_geo};
use crate::doc::NativeDocument;
use crate::objects::NativeUnsupported;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyString, PyTuple};

type Any<'py> = Bound<'py, PyAny>;

impl ObjectSet {
    pub fn build_dicts<'py>(
        &self,
        doc: &Bound<'py, NativeDocument>,
        page_number: &Any<'py>,
        normalize: Option<&Any<'py>>,
    ) -> PyResult<Bound<'py, PyDict>> {
        let b = Builder::new(self, doc, page_number, normalize)?;
        let mut chars = CharBuilder::new(page_number)?;
        let items = self.root.items();
        let item = |at: ObjRef| {
            items.get(at.item as usize).ok_or_else(|| NativeUnsupported::new_err("item index"))
        };
        let out = self.collect(doc.py(), |i| {
            let c = &self.chars[i];
            match item(self.char_refs[i])? {
                Item::Char(lt) => chars.build(&b, lt, &c.text, &char_geo(c)),
                _ => Err(NativeUnsupported::new_err("shape among chars")),
            }
        })?;
        for (kind, list) in self.lists(&out)? {
            for s in self.shapes.iter().filter(|s| s.kind == kind) {
                list.append(b.shape(item(s.at)?, &s.geo)?)?;
            }
        }
        Ok(out)
    }

    pub fn select_dicts<'py>(
        &self,
        owner: &Bound<'py, PyDict>,
    ) -> PyResult<Bound<'py, PyDict>> {
        let py = owner.py();
        let list_of = |kind: Kind| -> PyResult<Any<'py>> {
            let known = owner.get_item(kind.name())?;
            Ok(known.unwrap_or_else(|| PyTuple::empty(py).into_any()))
        };
        let chars = list_of(Kind::Char)?;
        let out = self.collect(py, |i| chars.get_item(self.char_refs[i].id))?;
        for (kind, list) in self.lists(&out)? {
            let from = list_of(kind)?;
            for s in self.shapes.iter().filter(|s| s.kind == kind) {
                list.append(from.get_item(s.at.id)?)?;
            }
        }
        Ok(out)
    }

    /// One list per kind, with only the chars filled in.
    fn collect<'py>(
        &self,
        py: Python<'py>,
        mut char: impl FnMut(usize) -> PyResult<Any<'py>>,
    ) -> PyResult<Bound<'py, PyDict>> {
        let out = PyDict::new(py);
        for kind in &self.kinds {
            let list = PyList::empty(py);
            if *kind == Kind::Char {
                for i in 0..self.chars.len() {
                    list.append(char(i)?)?;
                }
            }
            out.set_item(PyString::intern(py, kind.name()), list)?;
        }
        Ok(out)
    }

    fn lists<'py>(
        &self,
        out: &Bound<'py, PyDict>,
    ) -> PyResult<Vec<(Kind, Bound<'py, PyList>)>> {
        let mut lists = Vec::new();
        for &kind in self.kinds.iter().filter(|k| **k != Kind::Char) {
            if let Some(list) = out.get_item(kind.name())? {
                lists.push((kind, list.cast_into::<PyList>()?));
            }
        }
        Ok(lists)
    }
}
