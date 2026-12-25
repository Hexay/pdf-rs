//! `apply_tiff_predictor` and `apply_png_predictor` from utils.py.
use super::{INDEX_ERROR, PDF_VALUE_ERROR, TOO_LARGE, VALUE_ERROR};
use crate::error::Result;

/// The step of `range(0, len, step)`, or `None` if the range is empty.
fn range_step(step: i128, len: usize) -> Result<Option<usize>> {
    match step {
        0 => Err(VALUE_ERROR),
        _ if step < 0 || len == 0 => Ok(None),
        _ => Ok(Some(usize::try_from(step).unwrap_or(usize::MAX))),
    }
}

fn undo_sub(row: &mut [u8], bpp: usize) {
    if bpp == 1 {
        let mut left = 0u8;
        for b in row {
            left = left.wrapping_add(*b);
            *b = left;
        }
        return;
    }
    for i in bpp..row.len() {
        row[i] = row[i].wrapping_add(row[i - bpp]);
    }
}

fn undo_average(row: &mut [u8], above: &[u8], bpp: usize) {
    let above = &above[..row.len()];
    for i in 0..row.len() {
        let left = if i < bpp { 0 } else { row[i - bpp] };
        let mean = (u16::from(left) + u16::from(above[i])) / 2;
        row[i] = row[i].wrapping_add(mean as u8);
    }
}

fn paeth(left: u8, above: u8, upper_left: u8) -> u8 {
    let (a, b, c) = (i16::from(left), i16::from(above), i16::from(upper_left));
    let (pa, pb, pc) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
    if pa <= pb && pa <= pc {
        left
    } else if pb <= pc {
        above
    } else {
        upper_left
    }
}

fn undo_paeth(row: &mut [u8], above: &[u8], bpp: usize) {
    let above = &above[..row.len()];
    for i in 0..row.len().min(bpp) {
        row[i] = row[i].wrapping_add(above[i]);
    }
    for i in bpp..row.len() {
        row[i] = row[i].wrapping_add(paeth(row[i - bpp], above[i], above[i - bpp]));
    }
}

pub fn tiff_predictor(colors: i64, columns: i64, bpc: i64, data: &[u8]) -> Result<Vec<u8>> {
    if bpc != 8 {
        return Err(PDF_VALUE_ERROR);
    }
    let nbytes = i128::from(columns) * i128::from(colors);
    let Some(nbytes) = range_step(nbytes, data.len())? else {
        return Ok(Vec::new());
    };
    // A negative pixel size and a short last row both index past the end.
    let bpp = usize::try_from(colors).map_err(|_| INDEX_ERROR)?;
    if !data.len().is_multiple_of(nbytes) {
        return Err(INDEX_ERROR);
    }
    let mut out = data.to_vec();
    for row in out.chunks_exact_mut(nbytes) {
        undo_sub(row, bpp);
    }
    Ok(out)
}

pub fn png_predictor(colors: i64, columns: i64, bpc: i64, data: &[u8]) -> Result<Vec<u8>> {
    let samples = i128::from(colors) * i128::from(columns);
    let (nbytes, bpp) = match bpc {
        8 => (samples, colors),
        1 => (samples.div_euclid(8), colors.div_euclid(8)),
        _ => return Err(PDF_VALUE_ERROR),
    };
    if columns > 1 << 28 {
        return Err(TOO_LARGE); // the original allocates `columns` bytes even for empty data
    }
    let Some(step) = range_step(nbytes.saturating_add(1), data.len())? else {
        return Ok(Vec::new());
    };

    // The original's first "line above" has `columns` bytes, not `nbytes`: with colors > 1, Up
    // cuts the first row short, while Average and Paeth index past the end.
    let first_above = vec![0u8; usize::try_from(columns).unwrap_or(0).min(data.len())];
    let mut above_start = None;
    let mut out: Vec<u8> = Vec::with_capacity(data.len());
    for line in data.chunks(step) {
        let (filter, line) = (line[0], &line[1..]);
        let row_start = out.len();
        let above_len = above_start.map_or(first_above.len(), |s| row_start - s);
        let keep = if filter == 2 {
            line.len().min(above_len)
        } else {
            line.len()
        };
        out.extend_from_slice(&line[..keep]);
        let (done, row) = out.split_at_mut(row_start);
        let above = above_start.map_or(&first_above[..], |s| &done[s..]);

        // A pixel size of 0 (bpc 1) or less makes `raw[j - bpp]` index past the end.
        let pixel = || {
            let bpp = usize::try_from(bpp).unwrap_or(0);
            if bpp == 0 { Err(INDEX_ERROR) } else { Ok(bpp) }
        };
        match filter {
            0 => {}
            1..=4 if row.is_empty() => {}
            1 => undo_sub(row, pixel()?),
            2 => row
                .iter_mut()
                .zip(above)
                .for_each(|(r, a)| *r = r.wrapping_add(*a)),
            3 | 4 if row.len() > above.len() => return Err(INDEX_ERROR),
            3 => undo_average(row, above, pixel()?),
            4 => undo_paeth(row, above, pixel()?),
            _ => return Err(PDF_VALUE_ERROR),
        }
        above_start = Some(row_start);
    }
    Ok(out)
}
