//! Text and table settings from Python. The original's own classes have validated and defaulted
//! what they check; a value of an unexpected type is declined.
use super::set::rect_from_py;
use crate::objects::{NativeUnsupported, num_from_py};
use pdf_core::num::Num;
use pdf_plumber::table::{ExtractOptions, Strategy, TableSettings};
use pdf_plumber::text::{Dir, TextMapOptions, WordOptions};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyInt, PyString};

type Any<'py> = Bound<'py, PyAny>;

pub fn dir_name(dir: Dir) -> &'static str {
    match dir {
        Dir::Ttb => "ttb",
        Dir::Btt => "btt",
        Dir::Ltr => "ltr",
        Dir::Rtl => "rtl",
    }
}

fn dir_from_py(value: &Any<'_>) -> PyResult<Dir> {
    match value.extract::<&str>()? {
        "ttb" => Ok(Dir::Ttb),
        "btt" => Ok(Dir::Btt),
        "ltr" => Ok(Dir::Ltr),
        "rtl" => Ok(Dir::Rtl),
        _ => Err(NativeUnsupported::new_err("direction")),
    }
}

fn is_vertical(dir: Dir) -> bool {
    matches!(dir, Dir::Ttb | Dir::Btt)
}

fn num(value: &Any<'_>) -> PyResult<Num> {
    let n = num_from_py(value)?;
    if n.v.is_finite() { Ok(n) } else { Err(NativeUnsupported::new_err("non-finite setting")) }
}

fn int(value: &Any<'_>) -> PyResult<i64> {
    if value.is_exact_instance_of::<PyInt>() {
        value.extract()
    } else {
        Err(NativeUnsupported::new_err("integer setting"))
    }
}

/// `kwargs[key]`, or the default of the original's signature.
struct Kwargs<'a, 'py>(&'a Bound<'py, PyDict>);

impl<'py> Kwargs<'_, 'py> {
    fn num(&self, key: &str, default: f64, is_int: bool) -> PyResult<Num> {
        match self.0.get_item(key)? {
            Some(v) => num(&v),
            None => Ok(Num { v: default, int: is_int }),
        }
    }

    fn int(&self, key: &str) -> PyResult<i64> {
        self.0.get_item(key)?.map_or(Ok(0), |v| int(&v))
    }

    fn truthy(&self, key: &str, default: bool) -> PyResult<bool> {
        self.0.get_item(key)?.map_or(Ok(default), |v| v.is_truthy())
    }

    /// `kwargs.get(key) or default`
    fn dir(&self, key: &str, default: Dir) -> PyResult<Dir> {
        match self.0.get_item(key)? {
            Some(v) if v.is_truthy()? => dir_from_py(&v),
            _ => Ok(default),
        }
    }
}

/// From a `WordExtractor` instance.
#[pyclass(frozen, module = "pdfminer_rs._native")]
pub struct WordOpts(pub WordOptions);

#[pymethods]
impl WordOpts {
    #[new]
    fn new(extractor: &Any<'_>) -> PyResult<Self> {
        let get = |name: &str| extractor.getattr(name);
        let ratio = |name: &str| -> PyResult<Option<Num>> {
            let v = get(name)?;
            if v.is_none() { Ok(None) } else { num(&v).map(Some) }
        };
        let split = get("split_at_punctuation")?;
        if !split.is_exact_instance_of::<PyString>() {
            return Err(NativeUnsupported::new_err("split_at_punctuation"));
        }
        Ok(WordOpts(WordOptions {
            x_tolerance: num(&get("x_tolerance")?)?,
            y_tolerance: num(&get("y_tolerance")?)?,
            x_tolerance_ratio: ratio("x_tolerance_ratio")?,
            y_tolerance_ratio: ratio("y_tolerance_ratio")?,
            keep_blank_chars: get("keep_blank_chars")?.is_truthy()?,
            use_text_flow: get("use_text_flow")?.is_truthy()?,
            vertical_ttb: get("vertical_ttb")?.is_truthy()?,
            horizontal_ltr: get("horizontal_ltr")?.is_truthy()?,
            line_dir: dir_from_py(&get("line_dir")?)?,
            char_dir: dir_from_py(&get("char_dir")?)?,
            line_dir_rotated: dir_from_py(&get("line_dir_rotated")?)?,
            char_dir_rotated: dir_from_py(&get("char_dir_rotated")?)?,
            split_at_punctuation: split.extract()?,
            expand_ligatures: get("expansions")?.is_truthy()?,
        }))
    }
}

fn render_dirs(kw: &Kwargs<'_, '_>, line_dir: Dir, char_dir: Dir) -> PyResult<(Dir, Dir)> {
    let line = kw.dir("line_dir_render", line_dir)?;
    let char = kw.dir("char_dir_render", char_dir)?;
    if is_vertical(line) == is_vertical(char) {
        return Err(NativeUnsupported::new_err("render directions"));
    }
    Ok((line, char))
}

/// The arguments `chars_to_textmap` passes to `WordMap.to_textmap`; `layout_bbox` must be set.
fn textmap_options(kwargs: &Bound<'_, PyDict>, words: &WordOptions) -> PyResult<TextMapOptions> {
    let kw = Kwargs(kwargs);
    let (line_dir_render, char_dir_render) = render_dirs(&kw, words.line_dir, words.char_dir)?;
    let layout_bbox = match kwargs.get_item("layout_bbox")? {
        Some(v) if v.is_truthy()? => rect_from_py(&v)?,
        _ => return Err(NativeUnsupported::new_err("layout_bbox")),
    };
    Ok(TextMapOptions {
        layout: kw.truthy("layout", false)?,
        layout_width: kw.num("layout_width", 0.0, true)?,
        layout_height: kw.num("layout_height", 0.0, true)?,
        layout_width_chars: kw.int("layout_width_chars")?,
        layout_height_chars: kw.int("layout_height_chars")?,
        layout_bbox,
        x_density: kw.num("x_density", 7.25, false)?,
        y_density: kw.num("y_density", 13.0, true)?,
        x_shift: kw.num("x_shift", 0.0, true)?,
        y_shift: kw.num("y_shift", 0.0, true)?,
        y_tolerance: kw.num("y_tolerance", 3.0, true)?,
        line_dir: words.line_dir,
        char_dir: words.char_dir,
        line_dir_render,
        char_dir_render,
        use_text_flow: kw.truthy("use_text_flow", false)?,
        presorted: true,
        expand_ligatures: kw.truthy("expand_ligatures", true)?,
    })
}

#[pyclass(frozen, module = "pdfminer_rs._native")]
pub struct TextMapOpts(pub TextMapOptions);

#[pymethods]
impl TextMapOpts {
    #[new]
    fn new(kwargs: &Bound<'_, PyDict>, words: &WordOpts) -> PyResult<Self> {
        textmap_options(kwargs, &words.0).map(TextMapOpts)
    }
}

/// The kwargs `Table.extract` passes to `utils.extract_text`.
#[pyclass(frozen, module = "pdfminer_rs._native")]
pub struct ExtractOpts(pub ExtractOptions);

#[pymethods]
impl ExtractOpts {
    /// `kwargs["layout_bbox"]` may hold any box: each cell replaces the layout size and bbox.
    #[new]
    fn new(kwargs: &Bound<'_, PyDict>, words: &WordOpts) -> PyResult<Self> {
        let kw = Kwargs(kwargs);
        let (line_dir_render, char_dir_render) =
            render_dirs(&kw, words.0.line_dir, words.0.char_dir)?;
        let layout = kw.truthy("layout", false)?;
        Ok(ExtractOpts(ExtractOptions {
            words: words.0.clone(),
            x_tolerance: kw.num("x_tolerance", 3.0, true)?,
            y_tolerance: kw.num("y_tolerance", 3.0, true)?,
            line_dir_render,
            char_dir_render,
            layout: layout.then(|| textmap_options(kwargs, &words.0)).transpose()?,
        }))
    }
}

/// From a resolved `TableSettings`.
pub fn table_settings(settings: &Any<'_>) -> PyResult<TableSettings> {
    let strategy = |name: &str| -> PyResult<Strategy> {
        match settings.getattr(name)?.extract::<&str>()? {
            "lines" => Ok(Strategy::Lines),
            "lines_strict" => Ok(Strategy::LinesStrict),
            "text" => Ok(Strategy::Text),
            "explicit" => Ok(Strategy::Explicit),
            _ => Err(NativeUnsupported::new_err("table strategy")),
        }
    };
    let get = |name: &str| num(&settings.getattr(name)?);
    let count = |name: &str| int(&settings.getattr(name)?);
    Ok(TableSettings {
        vertical_strategy: strategy("vertical_strategy")?,
        horizontal_strategy: strategy("horizontal_strategy")?,
        snap_x_tolerance: get("snap_x_tolerance")?,
        snap_y_tolerance: get("snap_y_tolerance")?,
        join_x_tolerance: get("join_x_tolerance")?,
        join_y_tolerance: get("join_y_tolerance")?,
        edge_min_length: get("edge_min_length")?,
        edge_min_length_prefilter: get("edge_min_length_prefilter")?,
        min_words_vertical: count("min_words_vertical")?,
        min_words_horizontal: count("min_words_horizontal")?,
        intersection_x_tolerance: get("intersection_x_tolerance")?,
        intersection_y_tolerance: get("intersection_y_tolerance")?,
    })
}
