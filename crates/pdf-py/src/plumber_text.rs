//! Words, plain text and dedupe on `Chars`.
use super::build::fontname_to_py;
use super::nums::Numbers;
use super::map::NativeTextMap;
use super::opts::{ExtractOpts, TextMapOpts, WordOpts, dir_name};
use super::items::Item;
use super::set::ObjectSet;
use crate::doc::run;
use crate::objects::{NativeUnsupported, num_from_py, num_to_py};
use pdf_plumber::chars::PChar;
use pdf_plumber::text::{self, Word};
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyList, PyString};
use rustc_hash::FxHashMap;
use std::sync::Arc;

#[pyclass(frozen, module = "pdfminer_rs._native")]
pub struct Chars {
    pub chars: Arc<Vec<PChar>>,
    /// `fontname` by `PChar::extra`; only filled for native chars grouped by font name.
    pub fontnames: Vec<Py<PyString>>,
}

impl Chars {
    /// Group by "fontname" and "size", the attributes known without building dicts.
    pub fn from_set(set: &ObjectSet, extra_attrs: &[String]) -> PyResult<Chars> {
        if extra_attrs.is_empty() {
            return Ok(Chars { chars: set.chars.clone(), fontnames: Vec::new() });
        }
        if extra_attrs.iter().any(|a| a != "fontname" && a != "size") {
            return Err(NativeUnsupported::new_err("extra_attrs"));
        }
        let by_font = extra_attrs.iter().any(|a| a == "fontname");
        let by_size = extra_attrs.iter().any(|a| a == "size");
        Python::attach(|py| {
            let items = set.root.items();
            let mut fonts: FxHashMap<usize, u32> = FxHashMap::default();
            let mut names: FxHashMap<String, u32> = FxHashMap::default();
            let mut groups: FxHashMap<(u32, u64), u32> = FxHashMap::default();
            let mut fontnames = Vec::new();
            let mut chars = Vec::with_capacity(set.chars.len());
            for (c, at) in set.chars.iter().zip(&set.char_refs) {
                let Some(Item::Char(lt)) = items.get(at.item as usize) else {
                    return Err(NativeUnsupported::new_err("item index"));
                };
                let font = Arc::as_ptr(&lt.font) as usize;
                let name = match fonts.get(&font) {
                    _ if !by_font => 0,
                    Some(id) => *id,
                    None => {
                        let name: String = fontname_to_py(py, lt.fontname())?.extract()?;
                        let next = names.len() as u32;
                        let id = *names.entry(name).or_insert(next);
                        fonts.insert(font, id);
                        id
                    }
                };
                if by_size && c.size.v.is_nan() {
                    return Err(NativeUnsupported::new_err("NaN in extra_attrs"));
                }
                // Adding 0.0 merges -0.0 with 0.0, which compare equal.
                let size = if by_size { (c.size.v + 0.0).to_bits() } else { 0 };
                let next = groups.len() as u32;
                let extra = *groups.entry((name, size)).or_insert(next);
                if by_font && extra as usize == fontnames.len() {
                    fontnames.push(fontname_to_py(py, lt.fontname())?.cast_into::<PyString>()?.unbind());
                }
                chars.push(PChar { extra, ..c.clone() });
            }
            Ok(Chars { chars: Arc::new(chars), fontnames })
        })
    }
}

/// `word[key] = ordered_chars[0][key]` for one extra attribute.
fn extra_value<'py>(
    chars: &Chars,
    dicts: Option<&Bound<'py, PyList>>,
    key: &Bound<'py, PyString>,
    first: u32,
) -> PyResult<Bound<'py, PyAny>> {
    let py = key.py();
    let i = first as usize;
    if let Some(dicts) = dicts {
        return dicts.get_item(i)?.get_item(key);
    }
    let c = &chars.chars[i];
    if key.to_cow()? == "size" {
        return Ok(num_to_py(py, c.size));
    }
    match chars.fontnames.get(c.extra as usize) {
        Some(name) => Ok(name.bind(py).clone().into_any()),
        None => Err(NativeUnsupported::new_err("extra_attrs")),
    }
}

/// `WordExtractor.extract_words`. `dicts` holds the char dicts, index for index with `chars`.
#[pyfunction]
fn extract_words<'py>(
    py: Python<'py>,
    chars: &Chars,
    opts: &WordOpts,
    extra_attrs: Vec<Bound<'py, PyString>>,
    dicts: Option<Bound<'py, PyList>>,
    return_chars: bool,
) -> PyResult<Bound<'py, PyList>> {
    if dicts.as_ref().map_or(return_chars, |d| d.len() != chars.chars.len()) {
        return Err(NativeUnsupported::new_err("char dicts"));
    }
    let words = run(py, || text::extract_words(&chars.chars, &opts.0))?;
    let mut template = WordTemplate::new(py)?;
    let out = PyList::empty(py);
    for word in &words {
        let d = template.fill(word)?;
        if let Some(&first) = word.chars.first() {
            for key in &extra_attrs {
                d.set_item(key, extra_value(chars, dicts.as_ref(), key, first)?)?;
            }
        }
        if let (true, Some(dicts)) = (return_chars, &dicts) {
            let list = PyList::empty(py);
            for &i in &word.chars {
                list.append(dicts.get_item(i as usize)?)?;
            }
            d.set_item(intern!(py, "chars"), list)?;
        }
        out.append(d)?;
    }
    Ok(out)
}

/// The dict of the latest word; the next one is a copy of it with the changes.
struct WordTemplate<'py> {
    dict: Bound<'py, PyDict>,
    numbers: Numbers<'py, 7>,
}

impl<'py> WordTemplate<'py> {
    fn new(py: Python<'py>) -> PyResult<Self> {
        let dict = PyDict::new(py);
        for key in [
            "text", "x0", "x1", "top", "doctop", "bottom", "upright", "height", "width", "direction",
        ] {
            dict.set_item(PyString::intern(py, key), py.None())?;
        }
        let numbers =
            Numbers::new(py, ["x0", "x1", "top", "doctop", "bottom", "height", "width"]);
        Ok(WordTemplate { dict, numbers })
    }

    fn fill(&mut self, w: &Word) -> PyResult<Bound<'py, PyDict>> {
        let (py, d) = (self.dict.py(), &self.dict);
        d.set_item(intern!(py, "text"), PyString::new(py, &w.text))?;
        self.numbers.set(d, [w.x0, w.x1, w.top, w.doctop, w.bottom, w.height, w.width])?;
        d.set_item(intern!(py, "upright"), PyBool::new(py, w.upright))?;
        d.set_item(intern!(py, "direction"), PyString::intern(py, dir_name(w.direction)))?;
        d.copy()
    }
}

/// `utils.chars_to_textmap`
#[pyfunction]
fn chars_to_textmap(
    py: Python<'_>,
    chars: &Chars,
    words: &WordOpts,
    map: &TextMapOpts,
) -> PyResult<NativeTextMap> {
    let map = run(py, || text::chars_to_textmap(&chars.chars, &words.0, &map.0))?;
    Ok(NativeTextMap { map, chars: chars.chars.clone() })
}

/// `utils.extract_text_simple`
#[pyfunction]
fn extract_text_simple(
    py: Python<'_>,
    chars: &Chars,
    x_tolerance: &Bound<'_, PyAny>,
    y_tolerance: &Bound<'_, PyAny>,
) -> PyResult<String> {
    let (x, y) = (num_from_py(x_tolerance)?, num_from_py(y_tolerance)?);
    run(py, || text::extract_text_simple(&chars.chars, x, y))
}

/// `utils.dedupe_chars`: indices of the kept chars.
#[pyfunction]
fn dedupe_chars(
    py: Python<'_>,
    chars: &Chars,
    tolerance: &Bound<'_, PyAny>,
) -> PyResult<Vec<u32>> {
    let tolerance = num_from_py(tolerance)?;
    run(py, || text::dedupe_chars(&chars.chars, tolerance))
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Chars>()?;
    m.add_class::<WordOpts>()?;
    m.add_class::<TextMapOpts>()?;
    m.add_class::<ExtractOpts>()?;
    m.add_function(wrap_pyfunction!(extract_words, m)?)?;
    m.add_function(wrap_pyfunction!(chars_to_textmap, m)?)?;
    m.add_function(wrap_pyfunction!(extract_text_simple, m)?)?;
    m.add_function(wrap_pyfunction!(dedupe_chars, m)?)
}
