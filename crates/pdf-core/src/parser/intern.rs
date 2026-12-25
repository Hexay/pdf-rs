//! Small per-parser cache so that repeated operators and names share one allocation. It stays
//! per parser because a global one would make threads contend on the reference counts.
use crate::object::Name;
use std::sync::Arc;

const SLOTS: usize = 128;
const MAX_CACHED_LEN: usize = 32;

#[derive(Default)]
pub(super) struct Interner {
    keywords: Vec<Option<Arc<[u8]>>>,
    names: Vec<Option<Name>>,
}

#[inline(always)]
fn slot(bytes: &[u8]) -> usize {
    let mut h = bytes.len() as u64;
    for chunk in bytes.chunks(8) {
        let mut word = 0u64;
        for &b in chunk {
            word = word << 8 | b as u64;
        }
        h = (h.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    (h >> (64 - SLOTS.trailing_zeros())) as usize
}

/// PSLiteral's name: `str` when the bytes are valid UTF-8, otherwise `bytes`.
fn make_name(bytes: &[u8]) -> Name {
    match std::str::from_utf8(bytes) {
        Ok(s) => Name::Str(s.into()),
        Err(_) => Name::Bytes(bytes.into()),
    }
}

fn name_bytes(name: &Name) -> &[u8] {
    match name {
        Name::Str(s) => s.as_bytes(),
        Name::Bytes(b) => b,
    }
}

impl Interner {
    #[inline]
    pub fn keyword(&mut self, bytes: &[u8]) -> Arc<[u8]> {
        if bytes.len() > MAX_CACHED_LEN {
            return bytes.into();
        }
        if self.keywords.is_empty() {
            self.keywords.resize(SLOTS, None);
        }
        let entry = &mut self.keywords[slot(bytes)];
        match entry {
            Some(k) if **k == *bytes => k.clone(),
            _ => entry.insert(bytes.into()).clone(),
        }
    }

    #[inline]
    pub fn name(&mut self, bytes: &[u8]) -> Name {
        if bytes.len() > MAX_CACHED_LEN {
            return make_name(bytes);
        }
        if self.names.is_empty() {
            self.names.resize(SLOTS, None);
        }
        let entry = &mut self.names[slot(bytes)];
        match entry {
            Some(n) if name_bytes(n) == bytes => n.clone(),
            _ => entry.insert(make_name(bytes)).clone(),
        }
    }
}
