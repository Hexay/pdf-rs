//! lzw.py. A table entry is always "previous string + first byte of the next one", which already
//! lies contiguously in the output, so entries are (start, length) pairs into it.
use super::{INDEX_ERROR, TOO_LARGE};
use crate::error::Result;

const CLEAR: usize = 256;
const EOD: usize = 257;
/// Short strings are copied as one fixed block, so the buffer keeps this much slack.
const BLOCK: usize = 16;

struct Output {
    buf: Vec<u8>,
    len: usize,
}

impl Output {
    #[inline]
    fn reserve(&mut self, extra: usize) -> Result<()> {
        let need = self.len + extra + BLOCK;
        if need > self.buf.len() {
            self.grow(need)
        } else {
            Ok(())
        }
    }

    #[cold]
    fn grow(&mut self, need: usize) -> Result<()> {
        let target = need.max(self.buf.len().saturating_mul(2));
        self.buf
            .try_reserve_exact(target - self.buf.len())
            .map_err(|_| TOO_LARGE)?;
        self.buf.resize(target, 0);
        Ok(())
    }

    #[inline]
    fn push(&mut self, b: u8) {
        self.buf[self.len] = b;
        self.len += 1;
    }

    #[inline]
    fn copy(&mut self, start: usize, len: usize) {
        if len <= BLOCK {
            self.buf.copy_within(start..start + BLOCK, self.len);
        } else {
            self.buf.copy_within(start..start + len, self.len);
        }
        self.len += len;
    }
}

struct BitReader<'a> {
    data: &'a [u8],
    acc: u64,
    have: u32,
}

impl BitReader<'_> {
    #[inline]
    fn read(&mut self, bits: u32) -> Option<usize> {
        if self.have < bits {
            if let Some((word, rest)) = self.data.split_first_chunk::<4>() {
                self.acc = self.acc << 32 | u64::from(u32::from_be_bytes(*word));
                self.have += 32;
                self.data = rest;
            } else {
                while self.have < bits {
                    let (&b, rest) = self.data.split_first()?;
                    self.acc = self.acc << 8 | u64::from(b);
                    self.have += 8;
                    self.data = rest;
                }
            }
        }
        self.have -= bits;
        Some((self.acc >> self.have) as usize & ((1 << bits) - 1))
    }
}

pub fn lzw(data: &[u8]) -> Result<Vec<u8>> {
    let mut out = Output {
        buf: Vec::new(),
        len: 0,
    };
    out.reserve(data.len().saturating_mul(3))?;
    let mut reader = BitReader {
        data,
        acc: 0,
        have: 0,
    };
    let mut entries = [(0usize, 0usize); 4096];
    // Stays 0 until the first clear code: the original then fails to index its empty table.
    let mut table_len = 0;
    let mut nbits = 9;
    let (mut prev_start, mut prev_len) = (0, 0);

    while let Some(code) = reader.read(nbits) {
        if code == CLEAR {
            (table_len, nbits, prev_len) = (258, 9, 0);
            continue;
        }
        if code == EOD {
            continue; // not an end marker in the original
        }
        let start = out.len;
        if prev_len == 0 {
            if code >= table_len {
                return Err(INDEX_ERROR);
            }
            out.reserve(1)?;
            out.push(code as u8);
        } else {
            if code > table_len {
                break;
            }
            if code < 256 {
                out.reserve(1)?;
                out.push(code as u8);
            } else if code < table_len {
                let (s, n) = entries[code];
                out.reserve(n)?;
                out.copy(s, n);
            } else {
                out.reserve(prev_len + 1)?;
                out.copy(prev_start, prev_len);
                out.push(out.buf[prev_start]);
            }
            // The original's table grows without bound, but codes stop at 12 bits.
            if let Some(slot) = entries.get_mut(table_len) {
                *slot = (prev_start, prev_len + 1);
            }
            table_len += 1;
            nbits = match table_len {
                511 => 10,
                1023 => 11,
                2047 => 12,
                _ => nbits,
            };
        }
        (prev_start, prev_len) = (start, out.len - start);
    }
    out.buf.truncate(out.len);
    Ok(out.buf)
}
