//! Shortcut for the bulk of a ToUnicode map: a section holding nothing but hex strings.

/// Strings of one section, stored back to back.
#[derive(Default)]
pub(super) struct HexStrings {
    bytes: Vec<u8>,
    ends: Vec<usize>,
}

impl HexStrings {
    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn get(&self, i: usize) -> &[u8] {
        let start = if i == 0 { 0 } else { self.ends[i - 1] };
        &self.bytes[start..self.ends[i]]
    }

    /// Reads `<hex> <hex> ... end_keyword` from `pos` and returns the position after the keyword.
    /// None if anything else is in the way; the caller then uses the tokenizer from `pos`.
    pub fn scan(&mut self, data: &[u8], mut pos: usize, end_keyword: &[u8]) -> Option<usize> {
        self.bytes.clear();
        self.ends.clear();
        loop {
            while is_space(*data.get(pos)?) {
                pos += 1;
            }
            if data[pos] != b'<' {
                let end = pos + end_keyword.len();
                let found = data.get(pos..end)? == end_keyword
                    && data.get(end).is_none_or(|&b| ends_keyword(b));
                return found.then_some(end);
            }
            pos = self.hex_string(data, pos + 1)?;
        }
    }

    fn hex_string(&mut self, data: &[u8], mut pos: usize) -> Option<usize> {
        // "<" at the start and ">" after the end would form dictionary brackets.
        if data.get(pos) == Some(&b'<') {
            return None;
        }
        let mut high = None;
        loop {
            let byte = *data.get(pos)?;
            pos += 1;
            let digit = HEX[byte as usize];
            if digit < 16 {
                high = match high {
                    None => Some(digit),
                    Some(h) => {
                        self.bytes.push(h << 4 | digit);
                        None
                    }
                };
            } else if byte == b'>' {
                break;
            } else if !is_space(byte) {
                return None;
            }
        }
        if data.get(pos) == Some(&b'>') {
            return None;
        }
        // A last odd digit is a byte of its own value, not a high nibble.
        self.bytes.extend(high);
        self.ends.push(self.bytes.len());
        Some(pos)
    }
}

static HEX: [u8; 256] = {
    let mut table = [0xFF; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = match i as u8 {
            b @ b'0'..=b'9' => b - b'0',
            b @ b'a'..=b'f' => b - b'a' + 10,
            b @ b'A'..=b'F' => b - b'A' + 10,
            _ => 0xFF,
        };
        i += 1;
    }
    table
};

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t'..=b'\r')
}

/// END_KEYWORD
fn ends_keyword(b: u8) -> bool {
    is_space(b) || b"#/%[]()<>{}".contains(&b)
}
