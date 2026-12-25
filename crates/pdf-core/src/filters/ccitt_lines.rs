//! Line state of ccitt.py's `CCITTG4Parser`, as packed bits (1 = white, unused low bits 0).
use super::{INDEX_ERROR, TOO_LARGE};
use crate::error::Result;

/// First position in `start..width` whose bit is `value`, else `width`.
fn find(row: &[u8], start: usize, width: usize, value: bool) -> usize {
    let flip = if value { 0 } else { 0xff };
    let mut i = start >> 3;
    let Some(&first) = row.get(i) else {
        return width;
    };
    let mut byte = (first ^ flip) & (0xff >> (start & 7));
    while byte == 0 {
        i += 1;
        while row.get(i..i + 8).is_some_and(|chunk| chunk == [flip; 8]) {
            i += 8;
        }
        let Some(&next) = row.get(i) else {
            return width;
        };
        byte = next ^ flip;
    }
    (i * 8 + byte.leading_zeros() as usize).min(width)
}

/// First `x >= start` (>= 1) where the row changes from `color` to the other one, else `width`.
fn next_change(row: &[u8], start: usize, width: usize, color: bool) -> usize {
    let run = find(row, start - 1, width, color);
    find(row, run + 1, width, !color)
}

fn paint(row: &mut [u8], from: usize, to: usize, value: bool) {
    if from >= to {
        return;
    }
    let mut apply = |i: usize, mask: u8| {
        if value {
            row[i] |= mask;
        } else {
            row[i] &= !mask;
        }
    };
    let (first, last) = (from >> 3, (to - 1) >> 3);
    let head = 0xff >> (from & 7);
    let tail = 0xff << (7 - ((to - 1) & 7));
    if first == last {
        return apply(first, head & tail);
    }
    apply(first, head);
    apply(last, tail);
    row[first + 1..last].fill(if value { 0xff } else { 0 });
}

pub struct Lines {
    width: usize,
    reference: Vec<u8>,
    current: Vec<u8>,
    /// `None` is the original's -1; the color is then always white.
    pos: Option<usize>,
    pub white: bool,
    invert: bool,
    last_mask: u8,
    pub out: Vec<u8>,
}

impl Lines {
    pub fn new(width: usize, invert: bool) -> Self {
        let last_mask = 0xff << (width.wrapping_neg() & 7);
        let mut blank = vec![0xff; width.div_ceil(8)];
        if let Some(last) = blank.last_mut() {
            *last = last_mask;
        }
        Lines {
            width,
            reference: blank.clone(),
            current: blank,
            pos: None,
            white: true,
            invert,
            last_mask,
            out: Vec::new(),
        }
    }

    /// `_flush_line`; true if the line was complete.
    pub fn flush(&mut self) -> Result<bool> {
        if self.pos.is_none_or(|p| p < self.width) {
            return Ok(false);
        }
        self.pos = None;
        self.white = true;
        let Some(&last) = self.current.last() else {
            return Ok(true);
        };
        self.out
            .try_reserve(self.current.len())
            .map_err(|_| TOO_LARGE)?;
        if self.invert {
            self.out.extend(self.current.iter().map(|b| !b));
            self.out.pop();
            self.out.push(!last & self.last_mask);
        } else {
            self.out.extend_from_slice(&self.current);
        }
        std::mem::swap(&mut self.reference, &mut self.current);
        self.current.fill(0xff);
        if let Some(last) = self.current.last_mut() {
            *last = self.last_mask;
        }
        Ok(true)
    }

    /// The first search loop of `_do_vertical` and `_do_pass`.
    fn first_change(&self) -> Result<usize> {
        let first = *self.reference.first().ok_or(INDEX_ERROR)?;
        if self.pos.is_none() && self.white && first & 0x80 == 0 {
            return Ok(0);
        }
        let start = self.pos.map_or(1, |p| p + 1);
        Ok(next_change(&self.reference, start, self.width, self.white))
    }

    pub fn vertical(&mut self, dx: i16) -> Result<()> {
        let change = self.first_change()?;
        let target = change
            .saturating_add_signed(isize::from(dx))
            .min(self.width);
        let from = self.pos.unwrap_or(0);
        paint(
            &mut self.current,
            from.min(target),
            from.max(target),
            self.white,
        );
        self.pos = Some(target);
        self.white = !self.white;
        Ok(())
    }

    pub fn pass(&mut self) -> Result<()> {
        let change = self.first_change()?.max(1);
        let target = next_change(&self.reference, change, self.width, !self.white);
        // From -1 the original also writes white to the last pixel, which is white already.
        paint(&mut self.current, self.pos.unwrap_or(0), target, self.white);
        self.pos = Some(target);
        Ok(())
    }

    pub fn horizontal(&mut self, n1: usize, n2: usize) {
        let start = self.pos.unwrap_or(0);
        let middle = start.saturating_add(n1).min(self.width);
        let end = middle.saturating_add(n2).min(self.width);
        paint(&mut self.current, start, middle, self.white);
        paint(&mut self.current, middle, end, !self.white);
        self.pos = Some(end);
    }

    /// True if a line ended and `byte_align` makes the original drop the remaining bits.
    pub fn uncompressed(&mut self, bits: &[u8], byte_align: bool) -> Result<bool> {
        for &bit in bits {
            // Index -1 is the last pixel.
            let last = self.width.checked_sub(1).ok_or(INDEX_ERROR)?;
            let x = self.pos.unwrap_or(last);
            paint(&mut self.current, x, x + 1, bit == b'1');
            self.pos = Some(self.pos.map_or(0, |p| p + 1));
            if self.flush()? && byte_align {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
