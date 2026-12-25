//! `PDFLayoutAnalyzer.paint_path`: subpath splitting and line/rect/curve classification.
use super::geometry::{bound, matrix_pt};
use crate::items::{CurveKind, LtCurve, LtItem, PathSeg};
use pdf_core::error::Result;
use pdf_core::interp::{GraphicState, PathOp};
use pdf_core::num::{Matrix, Num, Point};

pub struct Paint<'a> {
    pub ctm: &'a Matrix,
    pub gstate: &'a GraphicState,
    pub stroke: bool,
    pub fill: bool,
    pub evenodd: bool,
    pub mark: Option<u32>,
}

fn is_move(op: &PathOp) -> bool {
    matches!(op, PathOp::M(_))
}

impl Paint<'_> {
    /// Append one item per painted subpath.
    pub fn paint(&self, path: &[PathOp], out: &mut Vec<LtItem>) -> Result<()> {
        let Some((PathOp::M(_), rest)) = path.split_first() else {
            return Ok(());
        };
        if !rest.iter().any(is_move) {
            out.push(LtItem::Curve(Box::new(self.subpath(path)?)));
            return Ok(());
        }
        let mut start = 0;
        while start < path.len() {
            let next = path[start + 1..].iter().position(is_move);
            let end = next.map_or(path.len(), |n| start + 1 + n);
            // The original's regex `m[^m]+` skips an m that nothing follows.
            if end - start > 1 {
                out.push(LtItem::Curve(Box::new(self.subpath(&path[start..end])?)));
            }
            start = end;
        }
        Ok(())
    }

    /// `path` starts with its only `m`.
    fn subpath(&self, path: &[PathOp]) -> Result<LtCurve> {
        let mut pts: Vec<Point> = Vec::with_capacity(path.len());
        let mut original_path = Vec::with_capacity(path.len());
        for op in path {
            let (letter, coords): (u8, &[Num]) = match op {
                PathOp::M(p) => (b'm', p),
                PathOp::L(p) => (b'l', p),
                PathOp::C(p) => (b'c', p),
                PathOp::V(p) => (b'v', p),
                PathOp::Y(p) => (b'y', p),
                PathOp::H => (b'h', &[]),
            };
            let mut seg = Vec::with_capacity(coords.len() / 2);
            for &[x, y] in coords.as_chunks::<2>().0 {
                seg.push(matrix_pt(self.ctm, (Num::float(x.v), Num::float(y.v)))?);
            }
            pts.push(match (coords, seg.last()) {
                ([.., x, y], _) if x.int || y.int => matrix_pt(self.ctm, (*x, *y))?,
                (_, Some(&last)) => last,
                // `h` ends at the subpath's start.
                _ => pts[0],
            });
            original_path.push(PathSeg {
                op: letter,
                pts: seg,
            });
        }
        let kind = classify(path, &mut pts);
        Ok(LtCurve {
            kind,
            bbox: bound(&pts),
            pts,
            linewidth: self.gstate.linewidth,
            stroke: self.stroke,
            fill: self.fill,
            evenodd: self.evenodd,
            stroking_color: self.gstate.scolor.clone(),
            non_stroking_color: self.gstate.ncolor.clone(),
            original_path,
            dashing_style: self.gstate.dash.clone(),
            mark: self.mark,
        })
    }
}

/// Pick the class for a subpath and reduce `pts` to what its constructor keeps.
fn classify(path: &[PathOp], pts: &mut Vec<Point>) -> CurveKind {
    let is_line = |op: &PathOp| matches!(op, PathOp::L(_));
    let closed = matches!(path.last(), Some(PathOp::H));
    let n = path.len();
    // A redundant "l" back to the start of a path closed with "h".
    let redundant = n > 3 && closed && is_line(&path[n - 2]) && pts[n - 2] == pts[0];
    if redundant {
        pts.pop();
    }
    // Between the `m` and the closing `h`, if any.
    let middle = &path[1..n - usize::from(closed) - usize::from(redundant)];
    if !middle.iter().all(is_line) {
        return CurveKind::Curve;
    }
    match (middle.len(), closed) {
        (1, _) => {
            pts.truncate(2);
            CurveKind::Line
        }
        (3, true) | (4, false) if is_rect(pts) => {
            let ((x0, y0), (x1, y1)) = (pts[0], pts[2]);
            pts.clear();
            pts.extend([(x0, y0), (x1, y0), (x1, y1), (x0, y1)]);
            CurveKind::Rect
        }
        _ => CurveKind::Curve,
    }
}

fn is_rect(pts: &[Point]) -> bool {
    let &[(x0, y0), (x1, y1), (x2, y2), (x3, y3), end] = pts else {
        return false;
    };
    (x0, y0) == end
        && ((x0 == x1 && y1 == y2 && x2 == x3 && y3 == y0)
            || (y0 == y1 && x1 == x2 && y2 == y3 && x3 == x0))
}
