//! `zlib.decompress` with the fallback of `PDFStream.decode`.
use super::TOO_LARGE;
use crate::error::Result;
use flate2::{Decompress, FlushDecompress, Status};
use std::cell::RefCell;

enum End {
    /// End of stream, checksum verified.
    Complete,
    /// Input ran out; everything decodable from it has been output.
    Truncated,
    /// A `zlib.error`.
    Corrupt,
}

thread_local! {
    static INFLATE: RefCell<Decompress> = RefCell::new(Decompress::new(true));
}

fn inflate(z: &mut Decompress, mut input: &[u8], out: &mut Vec<u8>) -> Result<End> {
    loop {
        if out.len() == out.capacity() {
            out.try_reserve(out.len().max(256)).map_err(|_| TOO_LARGE)?;
        }
        let before = z.total_in();
        let status = z.decompress_vec(input, out, FlushDecompress::Sync);
        input = &input[(z.total_in() - before) as usize..];
        match status {
            Err(_) => return Ok(End::Corrupt),
            Ok(Status::StreamEnd) => return Ok(End::Complete),
            // Spare room left means nothing more is pending inside the decoder.
            Ok(_) if input.is_empty() && out.len() < out.capacity() => return Ok(End::Truncated),
            Ok(_) => {}
        }
    }
}

/// `decompress_corrupted(data)`, with its `zlib.error` turned into b"". It feeds single bytes and
/// keeps the output so far if the error is raised by one of the last three.
fn decompress_corrupted(z: &mut Decompress, data: &[u8], out: &mut Vec<u8>) -> Result<()> {
    z.reset(true);
    out.clear();
    let (body, tail) = data.split_at(data.len().saturating_sub(3));
    match inflate(z, body, out)? {
        End::Corrupt => out.clear(),
        End::Complete => {}
        End::Truncated => {
            for byte in tail.chunks(1) {
                let kept = out.len();
                match inflate(z, byte, out)? {
                    End::Truncated => {}
                    End::Complete => break,
                    End::Corrupt => {
                        out.truncate(kept);
                        break;
                    }
                }
            }
        }
    }
    Ok(())
}

/// `zlib.decompress`, then `decompress_corrupted`, then b"", exactly as `PDFStream.decode`.
/// `Unsupported` if the output cannot be allocated.
pub fn try_flate(data: &[u8]) -> Result<Vec<u8>> {
    INFLATE.with_borrow_mut(|z| {
        z.reset(true);
        let mut out = Vec::new();
        out.try_reserve(data.len().saturating_mul(4))
            .map_err(|_| TOO_LARGE)?;
        if let End::Corrupt = inflate(z, data, &mut out)? {
            decompress_corrupted(z, data, &mut out)?;
        }
        Ok(out)
    })
}

/// As `try_flate`, but aborts when out of memory, like any `Vec`.
pub fn flate(data: &[u8]) -> Vec<u8> {
    try_flate(data).unwrap_or_else(|_| {
        std::alloc::handle_alloc_error(std::alloc::Layout::new::<[u8; 1 << 30]>())
    })
}
