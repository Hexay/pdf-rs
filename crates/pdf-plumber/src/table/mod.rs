//! table.py and the edge helpers of utils/geometry.py.
mod edges;
mod extract;
mod grid;
mod merge;
mod words;

pub use edges::{
    curve_to_edges, explicit_edge, filter_edges, line_to_edge, page_edges, rect_to_edges, Shape,
};
pub use extract::{
    cell_layout, cells_bbox, extract_table, extract_table_with, row_bbox, table_columns,
    table_rows, ExtractOptions,
};
pub use grid::{cells_to_tables, edges_to_intersections, intersections_to_cells, Intersection};
pub use merge::{merge_edges, SumFn};
pub use words::{words_to_edges_h, words_to_edges_v};

use crate::text::Word;
use pdf_core::error::{PdfError, Result};
use pdf_core::num::{Num, Rect};
use pdf_core::pycompat;
use std::cmp::Ordering;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strategy {
    Lines,
    LinesStrict,
    Text,
    Explicit,
}

/// TableSettings after `__post_init__`.
#[derive(Debug, Clone)]
pub struct TableSettings {
    pub vertical_strategy: Strategy,
    pub horizontal_strategy: Strategy,
    pub snap_x_tolerance: Num,
    pub snap_y_tolerance: Num,
    pub join_x_tolerance: Num,
    pub join_y_tolerance: Num,
    pub edge_min_length: Num,
    pub edge_min_length_prefilter: Num,
    pub min_words_vertical: i64,
    pub min_words_horizontal: i64,
    pub intersection_x_tolerance: Num,
    pub intersection_y_tolerance: Num,
}

impl Default for TableSettings {
    fn default() -> Self {
        let three = Num::int(3);
        TableSettings {
            vertical_strategy: Strategy::Lines,
            horizontal_strategy: Strategy::Lines,
            snap_x_tolerance: three,
            snap_y_tolerance: three,
            join_x_tolerance: three,
            join_y_tolerance: three,
            edge_min_length: three,
            edge_min_length_prefilter: Num::ONE,
            min_words_vertical: 3,
            min_words_horizontal: 1,
            intersection_x_tolerance: three,
            intersection_y_tolerance: three,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeKind {
    Line,
    RectEdge,
    CurveEdge,
    Explicit,
    Word,
}

/// Edge dicts reduced to the fields table finding reads.
#[derive(Debug, Clone, Copy)]
pub struct Edge {
    pub vertical: bool,
    pub kind: EdgeKind,
    pub x0: Num,
    pub x1: Num,
    pub top: Num,
    pub bottom: Num,
    /// Meaningful for horizontal edges; the original may lack the key on vertical ones.
    pub width: Num,
    /// Meaningful for vertical edges; the original may lack the key on horizontal ones.
    pub height: Num,
    /// Index into the caller's edge list.
    pub source: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct TableFinder {
    pub edges: Vec<Edge>,
    /// Points in insertion order with their (vertical, horizontal) edge indices.
    pub intersections: Vec<Intersection>,
    pub cells: Vec<Rect>,
    pub tables: Vec<Vec<Rect>>,
}

/// `explicit_v`/`explicit_h` are the edges built from the explicit settings, in the original's
/// order. `compensated_sum` mirrors `sum()` on CPython 3.12+.
///
/// The caller raises the original's ValueError when an explicit strategy has under two lines.
pub fn find_tables(
    page_edges: &[Edge],
    words: &[Word],
    explicit_v: &[Edge],
    explicit_h: &[Edge],
    settings: &TableSettings,
    compensated_sum: bool,
) -> Result<TableFinder> {
    let sum: SumFn = |xs, compensated| pycompat::py_sum(xs.iter().copied(), compensated);
    find_tables_with(page_edges, words, explicit_v, explicit_h, settings, compensated_sum, sum)
}

/// `find_tables` with the `sum()` implementation supplied by the caller.
pub fn find_tables_with(
    page_edges: &[Edge],
    words: &[Word],
    explicit_v: &[Edge],
    explicit_h: &[Edge],
    settings: &TableSettings,
    compensated_sum: bool,
    sum: SumFn,
) -> Result<TableFinder> {
    check_settings(settings)?;
    let edges = get_edges(page_edges, words, explicit_v, explicit_h, settings)?;
    check_edges(&edges)?;
    let mut edges = merge_edges(
        &edges,
        [settings.snap_x_tolerance, settings.snap_y_tolerance],
        [settings.join_x_tolerance, settings.join_y_tolerance],
        compensated_sum,
        sum,
    )?;
    edges.retain(|e| edges::length(e) >= settings.edge_min_length);
    let intersections = edges_to_intersections(
        &edges,
        settings.intersection_x_tolerance,
        settings.intersection_y_tolerance,
    )?;
    let cells = intersections_to_cells(&edges, &intersections);
    let tables = cells_to_tables(&cells);
    Ok(TableFinder { edges, intersections, cells, tables })
}

/// `TableFinder.get_edges` up to the merge.
fn get_edges(
    page_edges: &[Edge],
    words: &[Word],
    explicit_v: &[Edge],
    explicit_h: &[Edge],
    s: &TableSettings,
) -> Result<Vec<Edge>> {
    if s.vertical_strategy == Strategy::Text || s.horizontal_strategy == Strategy::Text {
        check_words(words)?;
    }
    let base = |strategy: Strategy, vertical: bool| -> Vec<Edge> {
        let min = s.edge_min_length_prefilter;
        match strategy {
            Strategy::Lines => filter_edges(page_edges, Some(vertical), None, min),
            Strategy::LinesStrict => {
                filter_edges(page_edges, Some(vertical), Some(EdgeKind::Line), min)
            }
            Strategy::Text if vertical => words_to_edges_v(words, s.min_words_vertical),
            Strategy::Text => words_to_edges_h(words, s.min_words_horizontal),
            Strategy::Explicit => Vec::new(),
        }
    };
    let mut edges = base(s.vertical_strategy, true);
    edges.extend_from_slice(explicit_v);
    edges.extend(base(s.horizontal_strategy, false));
    edges.extend_from_slice(explicit_h);
    Ok(edges)
}

/// Total order that agrees with Python's `<` on non-NaN values.
#[inline]
pub(crate) fn cmp(a: Num, b: Num) -> Ordering {
    a.v.partial_cmp(&b.v).unwrap_or_else(|| a.v.is_nan().cmp(&b.v.is_nan()))
}

// These limits keep every sum of ints exact and every sum of floats finite.
const MAX_COORD_INT: f64 = (1u64 << 31) as f64;
const MAX_COORD_FLOAT: f64 = 1e300;
const MAX_ITEMS: usize = 1 << 21;
const MAX_TOLERANCE_INT: f64 = (1u64 << 51) as f64;

/// NaN makes Python's sort order depend on its algorithm; infinities turn into NaN when snapped.
fn check_coords(values: &[Num]) -> Result<()> {
    let ok = |n: &Num| n.v.abs() <= if n.int { MAX_COORD_INT } else { MAX_COORD_FLOAT };
    if values.iter().all(ok) {
        Ok(())
    } else {
        Err(PdfError::Unsupported("table coordinate not finite or too large"))
    }
}

fn check_edges(edges: &[Edge]) -> Result<()> {
    if edges.len() > MAX_ITEMS {
        return Err(PdfError::Unsupported("too many table edges"));
    }
    edges.iter().try_for_each(|e| {
        let length = if e.vertical { e.height } else { e.width };
        check_coords(&[e.x0, e.x1, e.top, e.bottom, length])
    })
}

fn check_words(words: &[Word]) -> Result<()> {
    if words.len() > MAX_ITEMS {
        return Err(PdfError::Unsupported("too many words for table finding"));
    }
    words.iter().try_for_each(|w| check_coords(&[w.x0, w.x1, w.top, w.bottom]))
}

fn check_settings(s: &TableSettings) -> Result<()> {
    let all = [
        s.snap_x_tolerance,
        s.snap_y_tolerance,
        s.join_x_tolerance,
        s.join_y_tolerance,
        s.edge_min_length,
        s.edge_min_length_prefilter,
        s.intersection_x_tolerance,
        s.intersection_y_tolerance,
    ];
    if all.iter().any(|t| t.int && t.v.abs() > MAX_TOLERANCE_INT) {
        return Err(PdfError::Unsupported("table tolerance too large"));
    }
    Ok(())
}
