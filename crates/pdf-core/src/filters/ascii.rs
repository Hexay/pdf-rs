//! ascii85.py, including `base64.a85decode` and `binascii.unhexlify`.
use super::VALUE_ERROR;
use crate::error::{PdfError, Result};

/// `\s` in a bytes pattern.
fn is_space(b: u8) -> bool {
    matches!(b, b' ' | 0x09..=0x0d)
}

fn trim_start(data: &[u8]) -> &[u8] {
    let skip = data.iter().take_while(|&&b| is_space(b)).count();
    &data[skip..]
}

fn trim_end(data: &[u8]) -> &[u8] {
    let keep = data
        .iter()
        .rposition(|&b| !is_space(b))
        .map_or(0, |i| i + 1);
    &data[..keep]
}

/// `start_re.sub(b"", data)`
fn strip_start_marker(data: &[u8]) -> &[u8] {
    let rest = trim_start(data);
    let rest = trim_start(rest.strip_prefix(b"<").unwrap_or(rest));
    rest.strip_prefix(b"~").map_or(data, trim_start)
}

/// `end_re.sub(b"", data)`
fn strip_end_marker(data: &[u8]) -> &[u8] {
    let rest = trim_end(data);
    let rest = trim_end(rest.strip_suffix(b">").unwrap_or(rest));
    rest.strip_suffix(b"~").map_or(data, trim_end)
}

pub fn ascii85(data: &[u8]) -> Result<Vec<u8>> {
    let data = strip_end_marker(strip_start_marker(data));
    let mut out = Vec::with_capacity(data.len() / 5 * 4 + 8);
    let (mut acc, mut count) = (0u64, 0usize);
    for &b in data.iter().chain(b"uuuu") {
        match b {
            b'!'..=b'u' => {
                acc = acc * 85 + u64::from(b - b'!');
                count += 1;
                if count == 5 {
                    let word = u32::try_from(acc).map_err(|_| VALUE_ERROR)?;
                    out.extend_from_slice(&word.to_be_bytes());
                    (acc, count) = (0, 0);
                }
            }
            b'z' if count == 0 => out.extend_from_slice(&[0; 4]),
            // Unlike `\s`, a85decode's ignorechars lack form feed.
            b' ' | b'\t' | b'\n' | b'\r' | 0x0b => {}
            _ => return Err(VALUE_ERROR),
        }
    }
    out.truncate(out.len().saturating_sub(4 - count));
    Ok(out)
}

const fn hex_table() -> [u8; 256] {
    let mut table = [0xff; 256];
    let mut i = 0;
    while i < 16 {
        table[b"0123456789abcdef"[i] as usize] = i as u8;
        table[b"0123456789ABCDEF"[i] as usize] = i as u8;
        i += 1;
    }
    table
}
static HEX: [u8; 256] = hex_table();

pub fn asciihex(data: &[u8]) -> Result<Vec<u8>> {
    // binascii.Error
    const ERROR: PdfError = PdfError::Raises("Error");
    let eod = memchr::memchr(b'>', data);
    let mut out = Vec::with_capacity(data.len() / 2 + 1);
    let mut high = None;
    for &b in &data[..eod.unwrap_or(data.len())] {
        let digit = HEX[usize::from(b)];
        if digit == 0xff {
            if is_space(b) {
                continue;
            }
            return Err(ERROR);
        }
        match high.take() {
            None => high = Some(digit << 4),
            Some(h) => out.push(h | digit),
        }
    }
    match high {
        Some(_) if eod.is_none() => return Err(ERROR),
        Some(h) => out.push(h),
        None => {}
    }
    Ok(out)
}
