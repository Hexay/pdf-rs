//! group_objects and the LTTextLine classes.
use super::{EMPTY_BBOX, expand, pick_max, pick_min};
use crate::items::{LineItem, LtChar, LtTextLine};
use crate::params::LaParams;
use pdf_core::num::Rect;

/// Plain floats suffice for comparisons: `check_box` rejects ints that could lose precision.
#[derive(Clone, Copy)]
pub(crate) struct CharBox {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    w: f64,
    h: f64,
}

impl CharBox {
    #[inline(always)]
    pub fn new([x0, y0, x1, y1]: [f64; 4], w: f64, h: f64) -> CharBox {
        CharBox { x0, y0, x1, y1, w, h }
    }
}

/// LTComponent's overlap test, overlap and distance along one axis, for spans a and b.
#[inline(always)]
fn span_gap(a: (f64, f64), b: (f64, f64)) -> (bool, f64) {
    let overlap = b.0 <= a.1 && a.0 <= b.1;
    (overlap, pick_min((a.0 - b.1).abs(), (a.1 - b.0).abs()))
}

/// halign, or valign with the axes swapped.
#[inline(always)]
fn aligned(
    across: (bool, f64),
    along: (bool, f64),
    min_thickness: f64,
    max_length: f64,
    la: &LaParams,
) -> bool {
    let distance = if along.0 { 0.0 } else { along.1 };
    across.0
        && min_thickness * la.line_overlap.v < across.1
        && distance < max_length * la.char_margin.v
}

/// The bbox of a line while it grows. Plain floats do if nobody asks for the int flags.
pub(crate) trait Bounds: Copy {
    const EMPTY: Self;
    fn expand(&mut self, obj: &Self);
}

impl Bounds for Rect {
    const EMPTY: Rect = EMPTY_BBOX;
    fn expand(&mut self, obj: &Rect) {
        expand(self, obj);
    }
}

impl Bounds for [f64; 4] {
    const EMPTY: [f64; 4] = [EMPTY_BBOX[0].v, EMPTY_BBOX[1].v, EMPTY_BBOX[2].v, EMPTY_BBOX[3].v];
    #[inline(always)]
    fn expand(&mut self, obj: &[f64; 4]) {
        for i in 0..2 {
            self[i] = pick_min(self[i], obj[i]);
            self[i + 2] = pick_max(self[i + 2], obj[i + 2]);
        }
    }
}

/// Collects the contents of the lines that a `Grouper` forms. Every char is either appended to the
/// open line or held, and a held char opens the next line.
pub(crate) trait Sink {
    type Char<'a>;
    type Bounds: Bounds;
    fn hold(&mut self, char: Self::Char<'_>);
    /// Opens a line with the held char, after a space if `gap` is set.
    fn open(&mut self, gap: bool);
    fn append(&mut self, gap: bool, char: Self::Char<'_>);
    fn close(&mut self, vertical: bool, bbox: Self::Bounds);
}

struct OpenLine<B> {
    vertical: bool,
    bbox: B,
    /// `_x1` of a horizontal line, `_y0` of a vertical one.
    edge: f64,
}

impl<B: Bounds> OpenLine<B> {
    fn new(vertical: bool) -> OpenLine<B> {
        let edge = if vertical { EMPTY_BBOX[2].v } else { EMPTY_BBOX[0].v };
        OpenLine { vertical, bbox: B::EMPTY, edge }
    }

    /// `add`; returns whether a space goes before the char.
    #[inline(always)]
    fn add(&mut self, c: &CharBox, bbox: &B, word_margin: f64) -> bool {
        let margin = word_margin * pick_max(c.w, c.h);
        let gap = word_margin != 0.0
            && if self.vertical { c.y1 + margin < self.edge } else { self.edge < c.x0 - margin };
        self.edge = if self.vertical { c.y0 } else { c.x1 };
        self.bbox.expand(bbox);
        gap
    }
}

/// group_objects, fed one char at a time in `_objs` order.
pub(crate) struct Grouper<S: Sink> {
    la: LaParams,
    prev: Option<CharBox>,
    held: S::Bounds,
    line: Option<OpenLine<S::Bounds>>,
    pub sink: S,
}

impl<S: Sink> Grouper<S> {
    pub fn new(la: &LaParams, sink: S) -> Grouper<S> {
        Grouper { la: *la, prev: None, held: S::Bounds::EMPTY, line: None, sink }
    }

    #[inline]
    pub fn feed(&mut self, c1: CharBox, bbox: &S::Bounds, char: S::Char<'_>) {
        let la = &self.la;
        let word_margin = la.word_margin.v;
        let Some(c0) = self.prev.replace(c1) else {
            self.held = *bbox;
            return self.sink.hold(char);
        };
        let h = span_gap((c0.x0, c0.x1), (c1.x0, c1.x1));
        let v = span_gap((c0.y0, c0.y1), (c1.y0, c1.y1));
        let halign = aligned(v, h, pick_min(c0.h, c1.h), pick_max(c0.w, c1.w), la);
        let valign = la.detect_vertical
            && aligned(h, v, pick_min(c0.w, c1.w), pick_max(c0.h, c1.h), la);
        let joins = match &mut self.line {
            Some(line) => if line.vertical { valign } else { halign },
            None => {
                let mut line = OpenLine::new(valign && !halign);
                self.sink.open(line.add(&c0, &self.held, word_margin));
                self.line = Some(line);
                halign != valign
            }
        };
        if joins && let Some(line) = &mut self.line {
            let gap = line.add(&c1, bbox, word_margin);
            self.sink.append(gap, char);
        } else {
            self.close();
            self.held = *bbox;
            self.sink.hold(char);
        }
    }

    fn close(&mut self) {
        if let Some(line) = self.line.take() {
            self.sink.close(line.vertical, line.bbox);
        }
    }

    pub fn finish(mut self) -> S {
        if self.line.is_none()
            && let Some(c) = &self.prev
        {
            let mut line = OpenLine::new(false);
            self.sink.open(line.add(c, &self.held, self.la.word_margin.v));
            self.line = Some(line);
        }
        self.close();
        self.sink
    }
}

/// Builds LtTextLines out of char indices.
#[derive(Default)]
struct LineItems {
    held: u32,
    items: Vec<LineItem>,
    lines: Vec<LtTextLine>,
}

impl Sink for LineItems {
    type Char<'a> = u32;
    type Bounds = Rect;

    fn hold(&mut self, char: u32) {
        self.held = char;
    }
    fn open(&mut self, gap: bool) {
        self.append(gap, self.held);
    }
    fn append(&mut self, gap: bool, char: u32) {
        if gap {
            self.items.push(LineItem::Anno(' '));
        }
        self.items.push(LineItem::Char(char));
    }
    fn close(&mut self, vertical: bool, bbox: Rect) {
        // One spare place for the line end that analyze adds.
        let mut items = Vec::with_capacity(self.items.len() + 1);
        items.append(&mut self.items);
        self.lines.push(LtTextLine { vertical, bbox, items });
    }
}

/// `order` lists the container's chars in `_objs` order.
pub(super) fn group_objects(chars: &[LtChar], order: &[u32], la: &LaParams) -> Vec<LtTextLine> {
    let mut grouper = Grouper::new(la, LineItems::default());
    for &i in order {
        let char = &chars[i as usize];
        let c = CharBox::new(char.bbox.map(|n| n.v), char.width.v, char.height.v);
        grouper.feed(c, &char.bbox, i);
    }
    grouper.finish().lines
}

/// No width or no height, which makes a line empty whatever it holds.
pub(super) fn is_flat([x0, y0, x1, y1]: &Rect) -> bool {
    (*x1 - *x0).v <= 0.0 || (*y1 - *y0).v <= 0.0
}

/// LTTextLine.is_empty
pub(super) fn is_empty(line: &LtTextLine, chars: &[LtChar], isspace: fn(&str) -> bool) -> bool {
    if is_flat(&line.bbox) {
        return true;
    }
    let mut any_text = false;
    for item in &line.items {
        if let LineItem::Char(i) = item {
            let text = &*chars[*i as usize].text;
            if text.is_empty() {
                continue;
            }
            if !isspace(text) {
                return false;
            }
        }
        any_text = true;
    }
    any_text
}
