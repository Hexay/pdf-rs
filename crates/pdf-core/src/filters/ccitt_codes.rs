//! Table-driven reader for the code words of ccitt.py.
use super::ccitt_tables::{BLACK, MODE, UNCOMPRESSED, WHITE};
use crate::error::{PdfError, Result};
use std::sync::LazyLock;

/// Modes other than vertical ones, which are stored as their offset.
pub const PASS: i16 = 100;
pub const HORIZ: i16 = 101;
pub const UNCOMP: i16 = 102;
pub const EOFB: i16 = 103;
pub const EXTENSION: i16 = 104;
/// No code word starts like this.
const DEAD: i16 = -1000;
/// The code word is longer than the table: only the 24-bit EOFB is.
const LONG: i16 = -1001;

pub const INVALID_DATA: PdfError = PdfError::Raises("InvalidData");
const PEEK: u32 = 13;
const EOFB_BITS: u32 = 0b000000000001000000000001;

/// (color after the run if it ends uncompressed mode, bits), indexed by `UNCOMPRESSED` value.
pub const UNCOMPRESSED_RUNS: [(Option<bool>, &[u8]); 14] = [
    (Some(true), b"0000"),
    (Some(false), b"0000"),
    (Some(true), b"000"),
    (Some(false), b"000"),
    (Some(true), b"00"),
    (Some(false), b"00"),
    (Some(true), b"0"),
    (Some(false), b"0"),
    (None, b"00000"),
    (None, b"00001"),
    (None, b"0001"),
    (None, b"001"),
    (None, b"01"),
    (None, b"1"),
];

#[derive(Clone, Copy)]
struct Entry {
    value: i16,
    len: u8,
}
pub struct Table(Box<[Entry]>);

pub struct Tables {
    pub mode: Table,
    pub white: Table,
    pub black: Table,
    pub uncompressed: Table,
}

pub static TABLES: LazyLock<Tables> = LazyLock::new(|| Tables {
    mode: build(MODE),
    white: build(WHITE),
    black: build(BLACK),
    uncompressed: build(UNCOMPRESSED),
});

fn build(codes: &[(u32, u8, i16)]) -> Table {
    let mut table = vec![
        Entry {
            value: DEAD,
            len: 0
        };
        1 << PEEK
    ];
    fill(&mut table, codes, 0, 1);
    Table(table.into())
}

fn fill(table: &mut [Entry], codes: &[(u32, u8, i16)], parent: u32, len: u32) {
    for prefix in [parent << 1, parent << 1 | 1] {
        let exact = codes
            .iter()
            .find(|c| u32::from(c.1) == len && c.0 == prefix);
        let longer = codes
            .iter()
            .any(|c| u32::from(c.1) > len && c.0 >> (u32::from(c.1) - len) == prefix);
        let value = match exact {
            Some(code) => code.2,
            None if !longer => DEAD,
            None if len == PEEK => LONG,
            None => {
                fill(table, codes, prefix, len + 1);
                continue;
            }
        };
        let shift = PEEK - len;
        let range = (prefix as usize) << shift..(prefix as usize + 1) << shift;
        table[range].fill(Entry {
            value,
            len: len as u8,
        });
    }
}

pub struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Bits { data, pos: 0 }
    }

    /// Skips the rest of the current byte.
    pub fn align(&mut self) {
        self.pos = self.pos.next_multiple_of(8);
    }

    /// At least 25 bits at the top of the word, zeros past the end of the data.
    #[inline]
    fn peek(&self) -> u32 {
        let rest = self.data.get(self.pos >> 3..).unwrap_or(&[]);
        let word = match rest.first_chunk::<4>() {
            Some(chunk) => u32::from_be_bytes(*chunk),
            None => {
                let mut chunk = [0; 4];
                chunk[..rest.len()].copy_from_slice(rest);
                u32::from_be_bytes(chunk)
            }
        };
        word << (self.pos & 7)
    }

    /// The next code's value; `None` if the data ends before it is decided.
    #[inline]
    pub fn next(&mut self, table: &Table) -> Result<Option<i16>> {
        let word = self.peek();
        let mut entry = table.0[(word >> (32 - PEEK)) as usize];
        if entry.value == LONG {
            let differing = (word >> 8) ^ EOFB_BITS;
            entry = if differing == 0 {
                Entry {
                    value: EOFB,
                    len: 24,
                }
            } else {
                Entry {
                    value: DEAD,
                    len: (differing.leading_zeros() - 8 + 1) as u8,
                }
            };
        }
        let end = self.pos + usize::from(entry.len);
        if end > self.data.len() * 8 {
            return Ok(None);
        }
        self.pos = end;
        if entry.value == DEAD {
            return Err(INVALID_DATA);
        }
        Ok(Some(entry.value))
    }

    /// Sum of the make-up codes and the terminating code of one run.
    pub fn run(&mut self, white: bool) -> Result<Option<usize>> {
        let table = if white { &TABLES.white } else { &TABLES.black };
        let mut total = 0;
        while let Some(n) = self.next(table)? {
            total += n as usize;
            if n < 64 {
                return Ok(Some(total));
            }
        }
        Ok(None)
    }
}
