//! Edges from page objects: utils/geometry.py's `*_to_edge(s)`, `filter_edges`, `Container.edges`.
use super::{Edge, EdgeKind};
use pdf_core::num::{Num, Point, Rect};

/// The rect or line object fields that edges are built from.
#[derive(Debug, Clone, Copy)]
pub struct Shape {
    pub x0: Num,
    pub x1: Num,
    pub top: Num,
    pub bottom: Num,
    pub width: Num,
    pub height: Num,
}

/// Top, bottom, left, right; `source` numbers them from the given index.
pub fn rect_to_edges(r: &Shape, source: u32) -> [Edge; 4] {
    let edge = |vertical: bool, i: u32| Edge {
        vertical,
        kind: EdgeKind::RectEdge,
        x0: r.x0,
        x1: r.x1,
        top: r.top,
        bottom: r.bottom,
        width: if vertical { Num::ZERO } else { r.width },
        height: if vertical { r.height } else { Num::ZERO },
        source: Some(source + i),
    };
    [
        Edge { bottom: r.top, ..edge(false, 0) },
        // `bottom` keeps the rect's own value, which can differ from top + height in the last bit.
        Edge { top: r.top + r.height, ..edge(false, 1) },
        Edge { x1: r.x0, ..edge(true, 2) },
        Edge { x0: r.x1, ..edge(true, 3) },
    ]
}

/// Any line that is not exactly horizontal counts as vertical, as in the original.
pub fn line_to_edge(l: &Shape, source: u32) -> Edge {
    Edge {
        vertical: l.top != l.bottom,
        kind: EdgeKind::Line,
        x0: l.x0,
        x1: l.x1,
        top: l.top,
        bottom: l.bottom,
        width: l.width,
        height: l.height,
        source: Some(source),
    }
}

/// Appends the edges of a curve's `pts`. Diagonal segments have orientation None in the original
/// and never reach table finding, so they are skipped but still counted in `source`.
/// Returns the next free source index.
pub fn curve_to_edges(pts: &[Point], source: u32, out: &mut Vec<Edge>) -> u32 {
    let mut next = source;
    for pair in pts.windows(2) {
        let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
        let vertical = ax == bx;
        if vertical || ay == by {
            out.push(Edge {
                vertical,
                kind: EdgeKind::CurveEdge,
                x0: ax.min(bx),
                x1: ax.max(bx),
                top: ay.min(by),
                bottom: ay.max(by),
                width: (ax - bx).abs(),
                height: (ay - by).abs(),
                source: Some(next),
            });
        }
        next = next.saturating_add(1);
    }
    next
}

/// `Container.edges` without the None-oriented ones; `source` is the index in the original list.
pub fn page_edges<P: AsRef<[Point]>>(lines: &[Shape], rects: &[Shape], curves: &[P]) -> Vec<Edge> {
    let mut out = Vec::with_capacity(lines.len() + rects.len() * 4);
    let mut next = 0u32;
    for line in lines {
        out.push(line_to_edge(line, next));
        next += 1;
    }
    for rect in rects {
        out.extend(rect_to_edges(rect, next));
        next += 4;
    }
    for curve in curves {
        next = curve_to_edges(curve.as_ref(), next, &mut out);
    }
    out
}

/// The edge for a number in `explicit_vertical_lines` / `explicit_horizontal_lines`.
pub fn explicit_edge(position: Num, vertical: bool, page_bbox: &Rect, source: u32) -> Edge {
    let [left, top, right, bottom] = *page_bbox;
    let (x0, x1, top, bottom) = if vertical {
        (position, position, top, bottom)
    } else {
        (left, right, position, position)
    };
    Edge {
        vertical,
        kind: EdgeKind::Explicit,
        x0,
        x1,
        top,
        bottom,
        width: x1 - x0,
        height: bottom - top,
        source: Some(source),
    }
}

#[inline]
pub(super) fn length(e: &Edge) -> Num {
    if e.vertical { e.height } else { e.width }
}

/// `orientation`: Some(true) keeps "v", Some(false) keeps "h".
pub fn filter_edges(
    edges: &[Edge],
    orientation: Option<bool>,
    kind: Option<EdgeKind>,
    min_length: Num,
) -> Vec<Edge> {
    let keep = |e: &&Edge| {
        kind.is_none_or(|k| e.kind == k)
            && orientation.is_none_or(|v| e.vertical == v)
            && length(e) >= min_length
    };
    edges.iter().filter(keep).copied().collect()
}
