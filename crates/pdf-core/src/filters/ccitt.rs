//! ccitt.py. Codes are looked up 13 bits at a time (see `ccitt_codes`), but every decision falls
//! on the same input bit as in the original's bit-by-bit parser.
use super::ccitt_codes::UNCOMPRESSED_RUNS;
use super::ccitt_codes::{Bits, EOFB, EXTENSION, HORIZ, INVALID_DATA, PASS, TABLES, UNCOMP};
use super::ccitt_lines::Lines;
use super::{PDF_VALUE_ERROR, TOO_LARGE};
use crate::error::Result;

#[derive(Debug, Clone, Copy)]
pub struct CcittParams {
    pub k: i64,
    pub columns: i64,
    pub encoded_byte_align: bool,
    pub black_is_1: bool,
}

const MAX_WIDTH: i64 = 1 << 24;

pub fn ccitt(data: &[u8], params: CcittParams) -> Result<Vec<u8>> {
    if params.k != -1 {
        return Err(PDF_VALUE_ERROR);
    }
    if params.columns > MAX_WIDTH {
        return Err(TOO_LARGE);
    }
    let mut lines = Lines::new(params.columns.max(0) as usize, params.black_is_1);
    decode(&mut Bits::new(data), &mut lines, params.encoded_byte_align)?;
    Ok(lines.out)
}

fn decode(bits: &mut Bits, lines: &mut Lines, byte_align: bool) -> Result<()> {
    let tables = &*TABLES;
    while let Some(mode) = bits.next(&tables.mode)? {
        match mode {
            EOFB => break,
            PASS => lines.pass()?,
            HORIZ => {
                let Some(n1) = bits.run(lines.white)? else {
                    break;
                };
                let Some(n2) = bits.run(!lines.white)? else {
                    break;
                };
                lines.horizontal(n1, n2);
            }
            UNCOMP => loop {
                let Some(i) = bits.next(&tables.uncompressed)? else {
                    return Ok(());
                };
                let (color, run) = UNCOMPRESSED_RUNS[i as usize];
                lines.white = color.unwrap_or(lines.white);
                if lines.uncompressed(run, byte_align)? {
                    bits.align();
                    break;
                }
                if color.is_some() {
                    break;
                }
            },
            EXTENSION => return Err(INVALID_DATA),
            dx => lines.vertical(dx)?,
        }
        if lines.flush()? && byte_align {
            bits.align();
        }
    }
    Ok(())
}
