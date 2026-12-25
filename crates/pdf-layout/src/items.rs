//! LT* objects from layout.py.
use pdf_core::font::{Font, PyText};
use pdf_core::interp::{Color, ColorSpace, GraphicState};
use pdf_core::num::{Matrix, Num, Point, Rect};
use pdf_core::object::{Obj, Stream};
use std::sync::Arc;

/// Marked-content info added by pdfplumber's aggregator (`cur_mcid`, `cur_tag`).
#[derive(Debug, Clone, Default)]
pub struct Mark {
    pub mcid: Option<Obj>,
    pub tag: Option<Arc<str>>,
}

#[derive(Debug, Clone)]
pub struct LtChar {
    pub bbox: Rect,
    pub width: Num,
    pub height: Num,
    pub size: Num,
    pub adv: Num,
    pub matrix: Matrix,
    pub upright: bool,
    pub text: Arc<str>,
    pub font: Arc<Font>,
    pub gstate: Arc<GraphicState>,
    /// Index into `LtPage::marks`; None when marks are not tracked.
    pub mark: Option<u32>,
}

impl LtChar {
    pub fn fontname(&self) -> &PyText {
        &self.font.fontname
    }
    /// do_TJ always passes the graphic state's own ncs.
    pub fn ncs(&self) -> &Arc<ColorSpace> {
        &self.gstate.ncs
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveKind {
    Line,
    Rect,
    Curve,
}

/// One transformed `original_path` segment: operator letter and its points.
#[derive(Debug, Clone)]
pub struct PathSeg {
    pub op: u8,
    pub pts: Vec<Point>,
}

#[derive(Debug, Clone)]
pub struct LtCurve {
    pub kind: CurveKind,
    pub bbox: Rect,
    pub pts: Vec<Point>,
    pub linewidth: Num,
    pub stroke: bool,
    pub fill: bool,
    pub evenodd: bool,
    pub stroking_color: Color,
    pub non_stroking_color: Color,
    pub original_path: Vec<PathSeg>,
    pub dashing_style: Option<(Obj, Obj)>,
    pub mark: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct LtImage {
    pub name: String,
    pub bbox: Rect,
    pub stream: Arc<Stream>,
    pub mark: Option<u32>,
}

#[derive(Debug, Clone)]
pub enum LineItem {
    /// Index into the owning container's `chars`.
    Char(u32),
    /// LTAnno: ' ' or '\n'
    Anno(char),
}

#[derive(Debug, Clone)]
pub struct LtTextLine {
    pub vertical: bool,
    pub bbox: Rect,
    pub items: Vec<LineItem>,
}

#[derive(Debug, Clone)]
pub struct LtTextBox {
    pub vertical: bool,
    pub bbox: Rect,
    pub index: i64,
    pub lines: Vec<LtTextLine>,
}

/// LTTextGroup tree, needed by the XML and HTML output. Boxes are referenced by `index`.
#[derive(Debug, Clone)]
pub enum GroupNode {
    Box(i64),
    Group { vertical: bool, bbox: Rect, children: Vec<GroupNode> },
}

#[derive(Debug, Clone)]
pub enum LtItem {
    Char(u32),
    Curve(Box<LtCurve>),
    Image(Box<LtImage>),
    Figure(Box<LtFigure>),
    TextBox(Box<LtTextBox>),
    /// Empty lines are appended to the container directly.
    TextLine(Box<LtTextLine>),
}

/// Shared part of LTPage and LTFigure (LTLayoutContainer).
#[derive(Debug, Clone, Default)]
pub struct Container {
    /// Every LTChar of this container in render order; items refer to it by index.
    pub chars: Vec<LtChar>,
    /// `_objs`, in the original's order (before or after analysis).
    pub items: Vec<LtItem>,
    pub groups: Option<Vec<GroupNode>>,
}

#[derive(Debug, Clone)]
pub struct LtFigure {
    pub name: String,
    pub bbox: Rect,
    pub matrix: Matrix,
    pub body: Container,
    /// None unless pdfplumber's `tag_cur_item` hit the figure (a path that painted nothing).
    pub mark: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct LtPage {
    pub pageid: i64,
    pub bbox: Rect,
    pub rotate: Num,
    pub body: Container,
    pub marks: Vec<Mark>,
}
