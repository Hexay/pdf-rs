//! pdfinterp.py and PDFTextDevice.render_string from pdfdevice.py.
use crate::document::{Document, Page};
use crate::error::{PdfError, Result};
use crate::font::Font;
use crate::num::{Matrix, Num, Rect};
use crate::object::{Dict, Obj, Stream};
use rustc_hash::FxHashMap;
use std::sync::Arc;

mod args;
mod convert;
pub mod env;
mod exec;
mod gstate;
mod ops;
mod resources;
mod text;

pub use exec::run_contents;

#[derive(Debug, Clone, PartialEq)]
pub enum Color {
    Gray(Num),
    Rgb([Num; 3]),
    Cmyk([Num; 4]),
    Pattern(Arc<str>),
    /// Uncolored pattern: (base colour, pattern name)
    Uncolored(Box<Color>, Arc<str>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorSpace {
    pub name: Arc<str>,
    pub ncomponents: i64,
}

/// PDFGraphicState; never mutated once a device has seen it.
#[derive(Debug, Clone)]
pub struct GraphicState {
    pub linewidth: Num,
    pub linecap: Option<Obj>,
    pub linejoin: Option<Obj>,
    pub miterlimit: Option<Obj>,
    pub dash: Option<(Obj, Obj)>,
    pub intent: Option<Obj>,
    pub flatness: Option<Obj>,
    pub scolor: Color,
    pub scs: Arc<ColorSpace>,
    pub ncolor: Color,
    pub ncs: Arc<ColorSpace>,
}

impl Default for GraphicState {
    fn default() -> Self {
        let gray = &resources::predefined()[resources::GRAY];
        GraphicState {
            linewidth: Num::ZERO,
            linecap: None,
            linejoin: None,
            miterlimit: None,
            dash: None,
            intent: None,
            flatness: None,
            scolor: Color::Gray(Num::ZERO),
            scs: gray.clone(),
            ncolor: Color::Gray(Num::ZERO),
            ncs: gray.clone(),
        }
    }
}

/// Coordinates have been through `safe_float`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathOp {
    M([Num; 2]),
    L([Num; 2]),
    C([Num; 6]),
    V([Num; 4]),
    Y([Num; 4]),
    H,
}

/// Arguments of `PDFLayoutAnalyzer.render_char`.
pub struct CharEvent<'a, F = Font> {
    pub matrix: Matrix,
    pub font: &'a Arc<F>,
    pub fontsize: Num,
    pub scaling: Num,
    pub rise: Num,
    pub cid: i64,
    pub gstate: &'a Arc<GraphicState>,
}

/// PDFDevice; `render_char` returns the advance. `F` differs from `Font` only in tests.
pub trait Device<F = Font> {
    fn set_ctm(&mut self, ctm: &Matrix);
    fn begin_page(&mut self, page: &Page, ctm: &Matrix) -> Result<()>;
    fn end_page(&mut self, page: &Page) -> Result<()>;
    fn begin_figure(&mut self, name: &str, bbox: &Rect, matrix: &Matrix) -> Result<()>;
    fn end_figure(&mut self) -> Result<()>;
    fn paint_path(
        &mut self,
        gstate: &Arc<GraphicState>,
        stroke: bool,
        fill: bool,
        evenodd: bool,
        path: &[PathOp],
    ) -> Result<()>;
    fn render_image(&mut self, name: &str, stream: &Arc<Stream>) -> Result<()>;
    fn render_char(&mut self, event: &CharEvent<'_, F>) -> Result<Num>;
    /// False if `paint_path` does nothing, so that paths need not be built.
    fn wants_paths(&self) -> bool {
        true
    }
    /// Offers a horizontal run at height `cross` whose matrix and font size are floats, which makes
    /// every derived number a float. If accepted, its chars go to `run_char` instead.
    fn begin_run(&mut self, _run: &CharEvent<'_, F>, _cross: Num) -> bool {
        false
    }
    /// `render_char` at `pos` in the run last accepted; `run` still has the run's own matrix.
    fn run_char(&mut self, _run: &CharEvent<'_, F>, _cid: i64, _pos: f64) -> Result<f64> {
        Err(PdfError::Unsupported("text run"))
    }
    fn begin_tag(&mut self, _tag: &Obj, _props: Option<&Obj>) -> Result<()> {
        Ok(())
    }
    fn end_tag(&mut self) -> Result<()> {
        Ok(())
    }
}

/// PDFResourceManager: the font cache shared by all pages of a document.
pub struct ResourceManager {
    pub caching: bool,
    pub fonts: FxHashMap<i64, Arc<Font>>,
}

impl Default for ResourceManager {
    fn default() -> Self {
        ResourceManager { caching: true, fonts: FxHashMap::default() }
    }
}

/// The initial CTM that `process_page` derives from the page's box and rotation.
pub fn page_ctm(mediabox: &Rect, rotate: i64) -> Matrix {
    let [x0, y0, x1, y1] = *mediabox;
    const O: Num = Num::ZERO;
    const I: Num = Num::ONE;
    const M: Num = Num::int(-1);
    match rotate {
        90 => [O, M, I, O, -y0, x1],
        180 => [M, O, O, M, x1, y1],
        270 => [O, I, M, O, y1, -x0],
        _ => [I, O, O, I, -x0, -y0],
    }
}

/// `PDFPageInterpreter.process_page`
pub fn process_page<D: Device>(
    doc: &Document,
    rsrc: &mut ResourceManager,
    page: &Page,
    device: &mut D,
) -> Result<()> {
    let ctm = page_ctm(&page.mediabox, page.rotate);
    device.begin_page(page, &ctm)?;
    run_contents(&mut env::DocEnv { doc, rsrc }, device, &page.resources, &page.contents, &ctm)?;
    device.end_page(page)
}

/// `render_contents` for callers that are not processing a page.
pub fn render_contents<D: Device>(
    doc: &Document,
    rsrc: &mut ResourceManager,
    resources: &Arc<Dict>,
    streams: &[Obj],
    ctm: &Matrix,
    device: &mut D,
) -> Result<()> {
    let resources = Obj::Dict(resources.clone());
    run_contents(&mut env::DocEnv { doc, rsrc }, device, &resources, streams, ctm)
}
