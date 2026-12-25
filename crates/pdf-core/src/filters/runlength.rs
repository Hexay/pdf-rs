//! runlength.py
use crate::error::{PdfError, Result};

pub fn runlength(data: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len().saturating_mul(2));
    let mut rest = data;
    while let Some((&length, tail)) = rest.split_first() {
        let n = usize::from(length);
        if n < 128 {
            // Exhausted inside a generator expression, hence not StopIteration.
            let literal = tail.get(..n + 1).ok_or(PdfError::Raises("RuntimeError"))?;
            out.extend_from_slice(literal);
            rest = &tail[n + 1..];
        } else if n > 128 {
            let (&b, tail) = tail
                .split_first()
                .ok_or(PdfError::Raises("StopIteration"))?;
            out.resize(out.len() + 257 - n, b);
            rest = tail;
        } else {
            break;
        }
    }
    Ok(out)
}
