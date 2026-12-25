//! `Table`: rows, columns, bboxes and `extract`.
use super::cmp;
use super::words::merge_bboxes;
use crate::chars::PChar;
use crate::text::{extract_members, members_to_textmap, Dir, TextMapOptions, WordOptions};
use pdf_core::error::Result;
use pdf_core::num::{Num, Rect};

/// `Table.bbox`; None where the original raises on an empty table.
pub fn cells_bbox(cells: &[Rect]) -> Option<Rect> {
    merge_bboxes(cells.iter().copied())
}

/// `CellGroup.bbox` of a row or column.
pub fn row_bbox(cells: &[Option<Rect>]) -> Option<Rect> {
    merge_bboxes(cells.iter().flatten().copied())
}

/// `Table.rows`: cells per row, None where a column is missing.
pub fn table_rows(cells: &[Rect]) -> Vec<Vec<Option<Rect>>> {
    group_cells(cells, 0)
}

/// `Table.columns`: cells per column, None where a row is missing.
pub fn table_columns(cells: &[Rect]) -> Vec<Vec<Option<Rect>>> {
    group_cells(cells, 1)
}

fn group_cells(cells: &[Rect], axis: usize) -> Vec<Vec<Option<Rect>>> {
    let across = 1 - axis;
    let mut sorted: Vec<&Rect> = cells.iter().collect();
    sorted.sort_by(|a, b| cmp(a[across], b[across]).then_with(|| cmp(a[axis], b[axis])));
    let mut positions: Vec<Num> = cells.iter().map(|c| c[axis]).collect();
    positions.sort_unstable_by(|&a, &b| cmp(a, b));
    positions.dedup();

    sorted
        .chunk_by(|a, b| a[across] == b[across])
        .map(|group| {
            let mut row = vec![None; positions.len()];
            for &&cell in group {
                if let Ok(i) = positions.binary_search_by(|&p| cmp(p, cell[axis])) {
                    row[i] = Some(cell);
                }
            }
            row
        })
        .collect()
}

/// `Table.extract` with the text function supplied by the caller. It gets the cell and the
/// indices of the chars whose centre is inside, in page order, and is not called for cells without chars.
pub fn extract_table_with(
    cells: &[Rect],
    chars: &[PChar],
    mut text: impl FnMut(&Rect, &[u32]) -> Result<String>,
) -> Result<Vec<Vec<Option<String>>>> {
    let inside = |&(_, x, y): &(u32, f64, f64), b: &Rect| {
        x >= b[0].v && x < b[2].v && y >= b[1].v && y < b[3].v
    };
    let two = Num::int(2);
    let table_bbox = cells_bbox(cells);
    let mut centres: Vec<(u32, f64, f64)> = chars
        .iter()
        .enumerate()
        .map(|(i, c)| (i as u32, ((c.x0 + c.x1) / two).v, ((c.top + c.bottom) / two).v))
        .filter(|c| table_bbox.is_some_and(|b| inside(c, &b)))
        .collect();
    centres.sort_by(|a, b| a.2.total_cmp(&b.2));

    let mut row_centres: Vec<(u32, f64, f64)> = Vec::new();
    let mut cell_chars: Vec<u32> = Vec::new();
    let mut table = Vec::new();
    for row in table_rows(cells) {
        row_centres.clear();
        if let Some(bbox) = row_bbox(&row) {
            let start = centres.partition_point(|c| c.2 < bbox[1].v);
            let below = centres[start..].iter().take_while(|c| c.2 < bbox[3].v);
            row_centres.extend(below.filter(|c| inside(c, &bbox)));
            row_centres.sort_unstable_by_key(|c| c.0);
        }
        let mut out = Vec::with_capacity(row.len());
        for cell in &row {
            let Some(cell) = cell else {
                out.push(None);
                continue;
            };
            cell_chars.clear();
            let hits = row_centres.iter().filter(|c| inside(c, cell));
            cell_chars.extend(hits.map(|c| c.0));
            out.push(Some(if cell_chars.is_empty() {
                String::new()
            } else {
                text(cell, &cell_chars)?
            }));
        }
        table.push(out);
    }
    Ok(table)
}

/// The kwargs `Table.extract` passes on to `utils.extract_text`.
#[derive(Debug, Clone)]
pub struct ExtractOptions {
    pub words: WordOptions,
    pub x_tolerance: Num,
    pub y_tolerance: Num,
    pub line_dir_render: Dir,
    pub char_dir_render: Dir,
    /// Set when the `layout` kwarg is true; the layout size and bbox are replaced per cell.
    pub layout: Option<TextMapOptions>,
}

/// The per-cell layout kwargs.
pub fn cell_layout(base: &TextMapOptions, cell: &Rect) -> TextMapOptions {
    TextMapOptions {
        layout_width: cell[2] - cell[0],
        layout_height: cell[3] - cell[1],
        layout_bbox: *cell,
        ..base.clone()
    }
}

/// `Table.extract`: one string per cell, None where the row has no cell in that column.
pub fn extract_table(
    cells: &[Rect],
    chars: &[PChar],
    opts: &ExtractOptions,
) -> Result<Vec<Vec<Option<String>>>> {
    extract_table_with(cells, chars, |cell, inside| match &opts.layout {
        Some(base) => members_to_textmap(chars, inside, &opts.words, &cell_layout(base, cell))
            .map(|map| map.as_string),
        None => extract_members(
            chars,
            inside,
            &opts.words,
            opts.x_tolerance,
            opts.y_tolerance,
            (opts.line_dir_render, opts.char_dir_render),
        ),
    })
}
