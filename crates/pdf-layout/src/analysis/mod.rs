//! LTLayoutContainer.analyze: group_objects, group_textlines, group_textboxes.
//!
//! Unsupported inputs: NaN or infinite coordinates, coordinates beyond 1e18, unordered char
//! boxes, int coordinates beyond 2^24 or int parameters beyond 2^27 (their products could exceed
//! 2^53), and nesting that comes near Python's recursion limit.
use crate::items::{Container, GroupNode, LineItem, LtChar, LtItem, LtTextBox, LtTextLine};
use crate::params::LaParams;
use pdf_core::error::{PdfError, Result};
use pdf_core::num::{Num, Rect};
use pdf_core::pycompat;

mod boxes;
mod field;
mod groups;
mod lines;
mod pairs;
mod plane;
mod text;

pub(crate) use text::{TextContainer, push_text};

/// utils.INF
const INF: i32 = i32::MAX;
/// The initial bbox of an LTExpandableContainer.
const EMPTY_BBOX: Rect = [Num::int(INF), Num::int(INF), Num::int(-INF), Num::int(-INF)];

const MAX_COORD: f64 = 1e18;
const MAX_INT_COORD: f64 = (1u32 << 24) as f64;
const MAX_INT_PARAM: f64 = (1u32 << 27) as f64;

/// The original spends two Python frames per nested figure or group and raises RecursionError
/// near 1000 frames; staying below leaves room for the caller's own stack.
const MAX_NESTING: u32 = 400;

/// LTExpandableContainer.add
fn expand(bbox: &mut Rect, obj: &Rect) {
    bbox[0] = bbox[0].min(obj[0]);
    bbox[1] = bbox[1].min(obj[1]);
    bbox[2] = bbox[2].max(obj[2]);
    bbox[3] = bbox[3].max(obj[3]);
}

// Python's min and max; `f64::min`/`max` treat NaN differently and compile to more than minsd.
#[inline(always)]
pub(crate) fn pick_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}
#[inline(always)]
pub(crate) fn pick_max(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

/// Analyze a page or figure body in place. `bbox` is the container's own box (used by Plane).
/// Nested figures are analyzed only when `laparams.all_texts` is set.
pub fn analyze(body: &mut Container, bbox: &Rect, laparams: &LaParams) -> Result<()> {
    analyze_with(body, bbox, laparams, pycompat::isspace)
}

/// `analyze` with a given `str.isspace`, so that tests do not depend on `pycompat`.
#[doc(hidden)]
pub fn analyze_with(
    body: &mut Container,
    bbox: &Rect,
    la: &LaParams,
    isspace: fn(&str) -> bool,
) -> Result<()> {
    check_params(la)?;
    analyze_nested(body, bbox, la, isspace, MAX_NESTING)
}

fn analyze_nested(
    body: &mut Container,
    bbox: &Rect,
    la: &LaParams,
    isspace: fn(&str) -> bool,
    nesting_left: u32,
) -> Result<()> {
    let mut textobjs = Vec::with_capacity(body.chars.len());
    for item in &mut body.items {
        match item {
            LtItem::Char(i) => textobjs.push(*i),
            LtItem::Figure(figure) if la.all_texts => {
                if nesting_left == 0 {
                    return Err(PdfError::Unsupported("figures nested too deeply"));
                }
                let (body, bbox) = (&mut figure.body, &figure.bbox);
                analyze_nested(body, bbox, la, isspace, nesting_left - 1)?;
            }
            LtItem::Curve(_) | LtItem::Image(_) | LtItem::Figure(_) => {}
            LtItem::TextBox(_) | LtItem::TextLine(_) => {
                return Err(PdfError::Unsupported("container already analyzed"));
            }
        }
    }
    if textobjs.is_empty() {
        return Ok(());
    }
    check_input(&body.chars, &textobjs, bbox)?;
    let lines = lines::group_objects(&body.chars, &textobjs, la);
    let (empties, mut lines): (Vec<_>, Vec<_>) =
        lines.into_iter().partition(|l| lines::is_empty(l, &body.chars, isspace));
    let Layout { mut boxes, order, groups } = arrange(&lines, bbox, la, nesting_left, true)?;
    body.groups = groups.or(body.groups.take());

    let indexed = la.boxes_flow.is_some();
    let others = std::mem::take(&mut body.items);
    body.items.reserve(order.len() + others.len() - textobjs.len() + empties.len());
    for (position, &b) in order.iter().enumerate() {
        let index = if indexed { position as i64 } else { -1 };
        let text_box = finish_box(&mut boxes[b as usize], index, &mut lines);
        body.items.push(LtItem::TextBox(Box::new(text_box)));
    }
    body.items.extend(others.into_iter().filter(|item| !matches!(item, LtItem::Char(_))));
    body.items.extend(empties.into_iter().map(|mut line| {
        line.items.push(LineItem::Anno('\n'));
        LtItem::TextLine(Box::new(line))
    }));
    Ok(())
}

struct Layout {
    boxes: Vec<boxes::TextBox>,
    /// Positions in `boxes`, in output order.
    order: Vec<u32>,
    /// None for `boxes_flow=None`.
    groups: Option<Vec<GroupNode>>,
}

/// group_textlines and group_textboxes. The groups themselves are left empty without
/// `want_groups`.
fn arrange<L: boxes::Line>(
    lines: &[L],
    bbox: &Rect,
    la: &LaParams,
    nesting_left: u32,
    want_groups: bool,
) -> Result<Layout> {
    let plane = bbox.map(|n| n.v);
    let boxes = boxes::group_textlines(lines, plane, la);
    let Some(flow) = la.boxes_flow else {
        return Ok(Layout { order: plain_order(&boxes), boxes, groups: None });
    };
    let grouped = groups::group_textboxes(&boxes, plane, flow.v, nesting_left, want_groups)?;
    Ok(Layout { boxes, order: grouped.order, groups: Some(grouped.groups) })
}

/// Box order for `boxes_flow=None`: vertical boxes first, then top to bottom.
fn plain_order(boxes: &[boxes::TextBox]) -> Vec<u32> {
    let key = |i: u32| {
        let b = &boxes[i as usize];
        let [x0, y0, x1, _] = b.bbox.map(|n| n.v);
        if b.vertical { (0, -x1, -y0) } else { (1, -y0, x0) }
    };
    let mut order: Vec<u32> = (0..boxes.len() as u32).collect();
    order.sort_by(|&a, &b| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal));
    order
}

/// Analyzes a box, moving its text lines out of `lines`.
fn finish_box(b: &mut boxes::TextBox, index: i64, lines: &mut [LtTextLine]) -> LtTextBox {
    let mut members = Vec::with_capacity(b.lines.len());
    for i in b.take_lines(lines) {
        let line = &mut lines[i as usize];
        let mut items = std::mem::take(&mut line.items);
        items.push(LineItem::Anno('\n'));
        members.push(LtTextLine { vertical: line.vertical, bbox: line.bbox, items });
    }
    LtTextBox { vertical: b.vertical, bbox: b.bbox, index, lines: members }
}

fn check_params(la: &LaParams) -> Result<()> {
    let flow = la.boxes_flow.unwrap_or(Num::ZERO);
    if !(-1.0..=1.0).contains(&flow.v) {
        return Err(PdfError::Unsupported("boxes_flow out of range"));
    }
    for p in [la.line_overlap, la.char_margin, la.line_margin, la.word_margin] {
        if p.v.is_nan() || (p.int && p.v.abs() > MAX_INT_PARAM) {
            return Err(PdfError::Unsupported("layout parameter out of range"));
        }
        if p.v.is_finite() && p.v.abs() > 1e100 {
            return Err(PdfError::Unsupported("layout parameter out of range"));
        }
    }
    Ok(())
}

fn check_container(bbox: &Rect) -> Result<()> {
    if !bbox.iter().all(|n| n.v.abs() <= MAX_COORD) {
        return Err(PdfError::Unsupported("container bbox out of range"));
    }
    Ok(())
}

/// `check_box` for a box without ints.
#[inline(always)]
pub(crate) fn check_floats([x0, y0, x1, y1]: &[f64; 4]) -> bool {
    (*x0 <= *x1) & (*y0 <= *y1)
        & (*x0 >= -MAX_COORD) & (*y0 >= -MAX_COORD)
        & (*x1 <= MAX_COORD) & (*y1 <= MAX_COORD)
}

pub(crate) fn check_box(b: &Rect) -> bool {
    let in_range = |n: &Num| n.v.abs() <= if n.int { MAX_INT_COORD } else { MAX_COORD };
    b.iter().all(in_range) && b[0].v <= b[2].v && b[1].v <= b[3].v
}

fn check_input(chars: &[LtChar], textobjs: &[u32], bbox: &Rect) -> Result<()> {
    check_container(bbox)?;
    for &i in textobjs {
        let Some(char) = chars.get(i as usize) else {
            return Err(PdfError::Unsupported("char index out of range"));
        };
        if !check_box(&char.bbox) {
            return Err(PdfError::Unsupported("char bbox out of range"));
        }
    }
    Ok(())
}
