//! Byte classes used by the tokenizer.

pub(super) const SPACE: u8 = 1;
/// END_LITERAL and END_KEYWORD, which are the same set.
pub(super) const DELIM: u8 = 2;
pub(super) const DIGIT: u8 = 4;
pub(super) const ALPHA: u8 = 8;
pub(super) const HEX: u8 = 16;
/// END_STRING
pub(super) const STRING_END: u8 = 32;

pub(super) static CLASS: [u8; 256] = build();

const fn build() -> [u8; 256] {
    let mut table = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let c = i as u8;
        let mut class = 0;
        if matches!(c, b' ' | 0x09..=0x0d) {
            class |= SPACE | DELIM;
        }
        if matches!(c, b'#' | b'/' | b'%' | b'[' | b']' | b'(' | b')' | b'<' | b'>' | b'{' | b'}') {
            class |= DELIM;
        }
        if c.is_ascii_digit() {
            class |= DIGIT;
        }
        if c.is_ascii_alphabetic() {
            class |= ALPHA;
        }
        if c.is_ascii_hexdigit() {
            class |= HEX;
        }
        if matches!(c, b'(' | b')' | b'\\') {
            class |= STRING_END;
        }
        table[i] = class;
        i += 1;
    }
    table
}

#[inline(always)]
pub(super) fn is(c: u8, class: u8) -> bool {
    CLASS[c as usize] & class != 0
}

/// First index at or after `i` whose byte is in `class`, or `s.len()`.
#[inline(always)]
pub(super) fn find(s: &[u8], mut i: usize, class: u8) -> usize {
    while i < s.len() && !is(s[i], class) {
        i += 1;
    }
    i
}

/// First index at or after `i` whose byte is not in `class`, or `s.len()`.
#[inline(always)]
pub(super) fn skip(s: &[u8], mut i: usize, class: u8) -> usize {
    while i < s.len() && is(s[i], class) {
        i += 1;
    }
    i
}

#[inline(always)]
pub(super) fn hex_value(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        _ => c.wrapping_sub(b'A').wrapping_add(10),
    }
}

/// ESC_STRING
#[inline]
pub(super) fn escape(c: u8) -> Option<u8> {
    Some(match c {
        b'b' => 8,
        b't' => 9,
        b'n' => 10,
        b'f' => 12,
        b'r' => 13,
        b'(' | b')' | b'\\' => c,
        _ => return None,
    })
}

const BUFSIZ: usize = 4096;

/// Whether `i` is the last byte of one of the original's buffers. Buffers start at the last seek
/// position (`base`); there the original cannot see the LF of an escaped CR LF and keeps it.
#[inline]
pub(super) fn at_buffer_end(base: usize, i: usize) -> bool {
    (i + 1 - base) % BUFSIZ == 0
}

/// Decodes the digits of a hex string, whitespace removed; a lone last digit is its own value.
pub(super) fn unhex(digits: &[u8], out: &mut Vec<u8>) {
    let (pairs, _) = digits.as_chunks::<2>();
    let plain = pairs.iter().take_while(|p| !is(p[0], SPACE) && !is(p[1], SPACE)).count();
    out.extend(pairs[..plain].iter().map(|p| hex_value(p[0]) << 4 | hex_value(p[1])));
    let mut high: Option<u8> = None;
    for &c in &digits[2 * plain..] {
        if is(c, SPACE) {
            continue;
        }
        let v = hex_value(c);
        high = match high {
            Some(h) => {
                out.push(h << 4 | v);
                None
            }
            None => Some(v),
        };
    }
    out.extend(high);
}
