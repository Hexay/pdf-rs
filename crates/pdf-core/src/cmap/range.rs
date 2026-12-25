//! Byte string arithmetic of cidrange and bfrange.
use super::unicode::UNREACHABLE_CID;
use crate::error::{PdfError, Result};

/// `prefix + struct.pack(">L", base + i)[-vlen:]`
pub(super) struct Counter {
    bytes: Vec<u8>,
    prefix: usize,
    vlen: usize,
    pub base: u32,
}

impl Counter {
    pub fn new(code: &[u8], count: u128) -> Result<Counter> {
        let prefix = code.len().saturating_sub(4);
        let var = &code[prefix..];
        let base = var.iter().fold(0u32, |n, &b| n << 8 | b as u32);
        if base as u128 + count - 1 > u32::MAX as u128 {
            return Err(PdfError::Raises("struct.error"));
        }
        // Python's [-0:] is the whole slice, so an empty code yields all four bytes.
        let vlen = if var.is_empty() { 4 } else { var.len() };
        let mut bytes = code.to_vec();
        bytes.resize(prefix + vlen, 0);
        Ok(Counter { bytes, prefix, vlen, base })
    }

    pub fn at(&mut self, i: u32) -> &[u8] {
        let packed = (self.base + i).to_be_bytes();
        self.bytes[self.prefix..].copy_from_slice(&packed[4 - self.vlen..]);
        &self.bytes
    }
}

/// First value and length of `range(nunpack(start), nunpack(end) + 1)`; None when it is empty.
/// Both have the same length. A first value beyond 15 bytes is replaced by an unreachable one.
pub(super) fn code_range(start: &[u8], end: &[u8]) -> Result<Option<(u128, u128)>> {
    if start > end {
        return Ok(None);
    }
    let split = start.len().saturating_sub(15);
    let (high, low) = start.split_at(split);
    let (Some(first), Some(last)) = (nunpack(low), nunpack(&end[split..])) else {
        return Ok(None);
    };
    if high != &end[..split] {
        return Err(PdfError::Unsupported("cmap range with huge codes"));
    }
    let huge = high.iter().any(|&b| b != 0);
    Ok(Some((if huge { 1 << 120 } else { first }, last - first + 1)))
}

/// `nunpack`; None from 16 significant bytes on.
fn nunpack(bytes: &[u8]) -> Option<u128> {
    let zeros = bytes.iter().take_while(|&&b| b == 0).count();
    let digits = &bytes[zeros..];
    (digits.len() < 16).then(|| digits.iter().fold(0, |n, &b| n << 8 | b as u128))
}

pub(super) fn reachable(cid: u128) -> i64 {
    i64::try_from(cid).unwrap_or(UNREACHABLE_CID)
}

pub(super) fn cid_key(bytes: &[u8]) -> i64 {
    match *bytes {
        [a] => a as i64,
        [a, b] => u16::from_be_bytes([a, b]) as i64,
        _ => nunpack(bytes).map_or(UNREACHABLE_CID, reachable),
    }
}
