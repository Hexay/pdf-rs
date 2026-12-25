//! The bundled CMap database. The data format is described in `tools/gen_cmaps.py`.
use super::index::INDEX;
use super::{CMap, UnicodeMap};
use crate::error::{PdfError, Result};
use std::io::Read;
use std::sync::{Arc, OnceLock};

static BLOB: &[u8] = include_bytes!("cmaps.bin");
const CORRUPT: PdfError = PdfError::Unsupported("corrupt embedded cmap");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Horizontal,
    Vertical,
    Unicode,
}

#[derive(Debug)]
pub(super) struct Entry {
    pub name: &'static str,
    pub kind: Kind,
    offset: usize,
    len: usize,
    raw_len: usize,
    code: OnceLock<Arc<TableCMap>>,
    unicode: [OnceLock<Arc<TableUnicodeMap>>; 2],
}

pub(super) const fn entry(
    name: &'static str,
    kind: Kind,
    offset: usize,
    len: usize,
    raw_len: usize,
) -> Entry {
    Entry {
        name,
        kind,
        offset,
        len,
        raw_len,
        code: OnceLock::new(),
        unicode: [OnceLock::new(), OnceLock::new()],
    }
}

pub(super) fn find(name: &str) -> Option<&'static Entry> {
    INDEX.binary_search_by(|e| e.name.cmp(name)).ok().map(|i| &INDEX[i])
}

pub(super) fn find_ignoring_case(name: &str) -> Option<&'static Entry> {
    INDEX.iter().find(|e| e.name.eq_ignore_ascii_case(name))
}

fn load_once<T>(cell: &OnceLock<Arc<T>>, load: impl FnOnce() -> Result<T>) -> Result<Arc<T>> {
    if let Some(map) = cell.get() {
        return Ok(map.clone());
    }
    let map = Arc::new(load()?);
    Ok(cell.get_or_init(|| map).clone())
}

impl Entry {
    fn inflate(&self) -> Result<Vec<u8>> {
        let packed = BLOB.get(self.offset..self.offset + self.len).ok_or(CORRUPT)?;
        let mut raw = Vec::with_capacity(self.raw_len);
        flate2::read::DeflateDecoder::new(packed).read_to_end(&mut raw).map_err(|_| CORRUPT)?;
        Ok(raw)
    }

    pub fn code_map(&self) -> Result<Arc<TableCMap>> {
        if self.kind == Kind::Unicode {
            return Err(PdfError::Raises("AttributeError"));
        }
        load_once(&self.code, || {
            let nodes = unpack_nodes(&self.inflate()?).ok_or(CORRUPT)?;
            Ok(TableCMap { nodes, vertical: self.kind == Kind::Vertical })
        })
    }

    pub fn unicode_map(&self, vertical: bool) -> Result<Arc<TableUnicodeMap>> {
        if self.kind != Kind::Unicode {
            return Err(PdfError::Raises("AttributeError"));
        }
        load_once(&self.unicode[vertical as usize], || {
            let raw = self.inflate()?;
            let mut reader = Reader(&raw);
            let mut chars = Vec::new();
            for _ in 0..=vertical as usize {
                unpack_chars(&mut reader, &mut chars).ok_or(CORRUPT)?;
            }
            Ok(TableUnicodeMap { chars })
        })
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    #[inline]
    fn uint(&mut self) -> Option<usize> {
        let mut value = 0;
        for shift in [0, 7, 14, 21] {
            let (&byte, rest) = self.0.split_first()?;
            self.0 = rest;
            value |= ((byte & 0x7F) as usize) << shift;
            if byte < 0x80 {
                return Some(value);
            }
        }
        None
    }

    #[inline]
    fn int(&mut self) -> Option<i32> {
        let v = self.uint()? as i32;
        Some((v >> 1) ^ -(v & 1))
    }
}

/// No entry. Other slots are a cid (< CHILD) or CHILD + node number.
const NONE: u16 = 0xFFFF;
const CHILD: u16 = 0x8000;

type Node = [u16; 256];

fn unpack_nodes(raw: &[u8]) -> Option<Box<[Node]>> {
    let mut r = Reader(raw);
    let count = r.uint().filter(|&n| n > 0 && n < CHILD as usize)?;
    let mut nodes = vec![[NONE; 256]; count];
    let mut next_child = 1;
    let mut expected = 0;
    for i in 0..count {
        let mut end = 0;
        for _ in 0..r.uint()? {
            let start = end + r.uint()?;
            let head = r.uint()?;
            let len = (head >> 1) + 1;
            end = start + len;
            let first = if head & 1 == 1 {
                let cid = expected + r.int()?;
                expected = cid + len as i32;
                u16::try_from(cid).ok().filter(|&c| c as usize + len <= CHILD as usize)?
            } else {
                let child = next_child;
                next_child += len;
                if next_child > count {
                    return None;
                }
                CHILD + child as u16
            };
            for (slot, value) in nodes[i].get_mut(start..end)?.iter_mut().zip(first..) {
                *slot = value;
            }
        }
    }
    Some(nodes.into_boxed_slice())
}

fn unpack_chars(r: &mut Reader, chars: &mut Vec<u16>) -> Option<()> {
    let (mut end, mut expected) = (0, 0);
    for _ in 0..r.uint()? {
        let start = end + r.uint()?;
        let len = r.uint()? + 1;
        let first = expected + r.int()?;
        end = start + len;
        expected = first + len as i32;
        if end > 0x1_0000 || first < 0 || expected > 0x1_0000 {
            return None;
        }
        if chars.len() < end {
            chars.resize(end, 0);
        }
        for (slot, value) in chars[start..end].iter_mut().zip(first..) {
            *slot = value as u16;
        }
    }
    Some(())
}

/// PyCMap: a byte trie flattened to 256-entry nodes; node 0 is the root.
pub struct TableCMap {
    nodes: Box<[Node]>,
    vertical: bool,
}

pub(super) enum Slot {
    Cid(i64),
    Child(usize),
}

impl TableCMap {
    /// The entries of one node, for `use_cmap`.
    pub(super) fn slots(&self, node: usize) -> impl Iterator<Item = (u32, Slot)> + '_ {
        self.nodes[node].iter().zip(0u32..).filter(|(v, _)| **v != NONE).map(|(&v, byte)| {
            let slot = match v < CHILD {
                true => Slot::Cid(v as i64),
                false => Slot::Child((v - CHILD) as usize),
            };
            (byte, slot)
        })
    }
}

impl CMap for TableCMap {
    fn is_vertical(&self) -> bool {
        self.vertical
    }

    fn decode(&self, code: &[u8], out: &mut Vec<i64>) -> Result<()> {
        out.reserve(code.len() / 2);
        let root = &self.nodes[0];
        let mut node = root;
        for &byte in code {
            let v = node[byte as usize];
            node = root;
            if v < CHILD {
                out.push(v as i64);
            } else if v != NONE {
                node = &self.nodes[(v - CHILD) as usize];
            }
        }
        Ok(())
    }
}

impl std::fmt::Debug for TableCMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TableCMap({} nodes, vertical: {})", self.nodes.len(), self.vertical)
    }
}

/// PyUnicodeMap. Every bundled value is one BMP character; 0 marks a missing cid.
pub struct TableUnicodeMap {
    chars: Vec<u16>,
}

impl UnicodeMap for TableUnicodeMap {
    fn get(&self, cid: i64) -> Option<Arc<str>> {
        let unit = *self.chars.get(usize::try_from(cid).ok()?)?;
        let c = char::from_u32(unit as u32).filter(|&c| c != '\0')?;
        Some(super::unicode::char_text(c))
    }
}

impl std::fmt::Debug for TableUnicodeMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TableUnicodeMap({} cids)", self.chars.len())
    }
}
