//! group_textlines and LTTextLine*.find_neighbors.
use super::plane::Plane;
use super::{EMPTY_BBOX, expand};
use crate::items::LtTextLine;
use crate::params::LaParams;
use pdf_core::num::Rect;

pub(super) struct TextBox {
    pub vertical: bool,
    pub bbox: Rect,
    /// Indices into the text lines, in `_objs` order.
    pub lines: Vec<u32>,
    /// Creation order, standing in for `id()`.
    pub id: u32,
}

impl TextBox {
    /// Takes the box's lines as `analyze` sorts them: by their far edge, from the top.
    pub fn take_lines<L: Line>(&mut self, lines: &[L]) -> Vec<u32> {
        let edge = if self.vertical { 2 } else { 3 };
        let key = |i: &u32| lines[*i as usize].bbox()[edge];
        let mut sorted = std::mem::take(&mut self.lines);
        sorted.sort_by(|a, b| key(b).partial_cmp(&key(a)).unwrap_or(std::cmp::Ordering::Equal));
        sorted
    }
}

/// What grouping needs of a text line.
pub(super) trait Line {
    fn vertical(&self) -> bool;
    fn bbox(&self) -> &Rect;
}

impl Line for LtTextLine {
    fn vertical(&self) -> bool {
        self.vertical
    }
    fn bbox(&self) -> &Rect {
        &self.bbox
    }
}

const NONE: u32 = u32::MAX;

/// Whether `o` is a neighbour of `s`; `lo`/`hi` are the bbox indices of the axis to align on.
#[inline]
fn is_neighbor(s: &[f64; 4], o: &[f64; 4], d: f64, lo: usize, hi: usize) -> bool {
    let (tlo, thi) = (1 - lo, 5 - hi);
    ((o[thi] - o[tlo]) - (s[thi] - s[tlo])).abs() <= d
        && ((o[lo] - s[lo]).abs() <= d
            || (o[hi] - s[hi]).abs() <= d
            || ((o[lo] + o[hi]) / 2.0 - (s[lo] + s[hi]) / 2.0).abs() <= d)
}

fn find_neighbors<L: Line>(
    i: usize,
    lines: &[L],
    boxes: &[[f64; 4]],
    plane: &Plane,
    ratio: f64,
    out: &mut Vec<u32>,
) {
    let s = &boxes[i];
    let vertical = lines[i].vertical();
    let (d, query, lo, hi) = if vertical {
        let d = ratio * (s[2] - s[0]);
        (d, [s[0] - d, s[1], s[2] + d, s[3]], 1, 3)
    } else {
        let d = ratio * (s[3] - s[1]);
        (d, [s[0], s[1] - d, s[2], s[3] + d], 0, 2)
    };
    let keep = |j: usize| lines[j].vertical() == vertical && is_neighbor(s, &boxes[j], d, lo, hi);
    plane.find(&query, keep, out);
}

/// The boxes under construction. A line is in one box at a time, so the boxes' line lists are
/// chained through the lines, and a merged box forwards to the one that took its lines.
struct Boxes {
    /// Every line creates one box, so a box is named by its creating line.
    box_of: Vec<u32>,
    forward: Vec<u32>,
    first: Vec<u32>,
    last: Vec<u32>,
    prev: Vec<u32>,
    next: Vec<u32>,
}

impl Boxes {
    fn new(n: usize) -> Boxes {
        let column = || vec![NONE; n];
        Boxes {
            box_of: column(),
            forward: (0..n as u32).collect(),
            first: column(),
            last: column(),
            prev: column(),
            next: column(),
        }
    }

    /// The box that holds `line` now, if any.
    fn find(&mut self, line: u32) -> Option<u32> {
        let mut b = self.box_of[line as usize];
        if b == NONE {
            return None;
        }
        while self.forward[b as usize] != b {
            let up = self.forward[self.forward[b as usize] as usize];
            self.forward[b as usize] = up;
            b = up;
        }
        self.box_of[line as usize] = b;
        Some(b)
    }

    /// Appends the chain `from..=to`.
    fn append(&mut self, b: u32, from: u32, to: u32) {
        let last = std::mem::replace(&mut self.last[b as usize], to);
        self.prev[from as usize] = last;
        match last {
            NONE => self.first[b as usize] = from,
            _ => self.next[last as usize] = from,
        }
    }

    /// Moves `line` to the end of box `to`, out of its box `from` if it has one.
    fn move_line(&mut self, line: u32, from: Option<u32>, to: u32) {
        if let Some(b) = from {
            let (prev, next) = (self.prev[line as usize], self.next[line as usize]);
            match prev {
                NONE => self.first[b as usize] = next,
                _ => self.next[prev as usize] = next,
            }
            match next {
                NONE => self.last[b as usize] = prev,
                _ => self.prev[next as usize] = prev,
            }
            self.next[line as usize] = NONE;
        } else {
            self.box_of[line as usize] = to;
        }
        self.append(to, line, line);
    }

    /// Moves all lines of box `from` to the end of box `to`.
    fn merge(&mut self, from: u32, to: u32) {
        self.forward[from as usize] = to;
        let (first, last) = (self.first[from as usize], self.last[from as usize]);
        self.first[from as usize] = NONE;
        if first != NONE {
            self.append(to, first, last);
        }
    }

    /// Empties box `b`.
    fn take(&mut self, b: u32) -> Vec<u32> {
        let mut line = std::mem::replace(&mut self.first[b as usize], NONE);
        let mut lines = Vec::new();
        while line != NONE {
            lines.push(line);
            line = self.next[line as usize];
        }
        lines
    }
}

pub(super) fn group_textlines<L: Line>(
    lines: &[L],
    bbox: [f64; 4],
    la: &LaParams,
) -> Vec<TextBox> {
    let n = lines.len();
    let rects: Vec<[f64; 4]> = lines.iter().map(|l| l.bbox().map(|v| v.v)).collect();
    let plane = Plane::new(bbox, &rects);
    let mut boxes = Boxes::new(n);
    let mut neighbors = Vec::new();
    for i in 0..n {
        find_neighbors(i, lines, &rects, &plane, la.line_margin.v, &mut neighbors);
        let i = i as u32;
        // The rest of its old box follows below: whatever is found once also finds itself.
        let old = boxes.find(i);
        boxes.move_line(i, old, i);
        for &j in &neighbors {
            let old = boxes.find(j);
            if old == Some(i) {
                continue;
            }
            if j != i {
                boxes.move_line(j, old, i);
            }
            if let Some(old) = old {
                boxes.merge(old, i);
            }
        }
    }

    let mut out = Vec::new();
    for line in 0..n as u32 {
        let Some(owner) = boxes.find(line) else { continue };
        let members = boxes.take(owner);
        if members.is_empty() {
            continue;
        }
        let mut bbox = EMPTY_BBOX;
        for &line in &members {
            expand(&mut bbox, lines[line as usize].bbox());
        }
        if (bbox[2] - bbox[0]).v <= 0.0 || (bbox[3] - bbox[1]).v <= 0.0 {
            continue;
        }
        let vertical = lines[owner as usize].vertical();
        out.push(TextBox { vertical, bbox, lines: members, id: owner });
    }
    out
}
