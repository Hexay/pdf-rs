//! CMaps that are not in the database: the identity maps and the mutable FileCMap.
use super::embedded::{Slot, TableCMap};
use super::parser::CMapSink;
use super::{CMap, Found};
use crate::error::{PdfError, Result};
use crate::object::Obj;
use rustc_hash::FxHashMap;

/// IdentityCMap (two bytes per cid) and IdentityCMapByte.
#[derive(Debug)]
pub struct IdentityCMap {
    pub vertical: bool,
    pub single_byte: bool,
}

impl CMap for IdentityCMap {
    fn is_vertical(&self) -> bool {
        self.vertical
    }

    fn decode(&self, code: &[u8], out: &mut Vec<i64>) -> Result<()> {
        if self.single_byte {
            out.extend(code.iter().map(|&b| b as i64));
        } else {
            out.extend(code.chunks_exact(2).map(|p| u16::from_be_bytes([p[0], p[1]]) as i64));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
enum Link {
    Cid(i64),
    Node(usize),
}

/// FileCMap; empty it is the plain `CMap()`. Keys are `ord()` of the code's characters.
#[derive(Debug)]
pub struct FileCMap {
    nodes: Vec<FxHashMap<u32, Link>>,
    vertical: bool,
}

impl Default for FileCMap {
    fn default() -> Self {
        FileCMap { nodes: vec![FxHashMap::default()], vertical: false }
    }
}

impl FileCMap {
    fn new_node(&mut self) -> usize {
        self.nodes.push(FxHashMap::default());
        self.nodes.len() - 1
    }

    pub fn add_code2cid(&mut self, code: &str, cid: i64) -> Result<()> {
        let mut node = 0;
        let mut chars = code.chars().map(|c| c as u32).peekable();
        while let Some(c) = chars.next() {
            if chars.peek().is_none() {
                self.nodes[node].insert(c, Link::Cid(cid));
                return Ok(());
            }
            node = match self.nodes[node].get(&c) {
                Some(&Link::Node(child)) => child,
                Some(Link::Cid(_)) => return Err(PdfError::Raises("TypeError")),
                None => {
                    let child = self.new_node();
                    self.nodes[node].insert(c, Link::Node(child));
                    child
                }
            };
        }
        Err(PdfError::Raises("IndexError"))
    }

    /// Copied subtrees replace existing ones; they are not merged.
    fn copy_node(&mut self, dst: usize, src: &TableCMap, src_node: usize) {
        for (byte, slot) in src.slots(src_node) {
            let link = match slot {
                Slot::Cid(cid) => Link::Cid(cid),
                Slot::Child(child) => {
                    let node = self.new_node();
                    self.copy_node(node, src, child);
                    Link::Node(node)
                }
            };
            self.nodes[dst].insert(byte, link);
        }
    }
}

impl CMap for FileCMap {
    fn is_vertical(&self) -> bool {
        self.vertical
    }

    fn decode(&self, code: &[u8], out: &mut Vec<i64>) -> Result<()> {
        let mut node = 0;
        for &byte in code {
            match self.nodes[node].get(&(byte as u32)) {
                Some(&Link::Node(child)) => node = child,
                Some(&Link::Cid(cid)) => {
                    out.push(cid);
                    node = 0;
                }
                None => node = 0,
            }
        }
        Ok(())
    }
}

impl CMapSink for FileCMap {
    fn set_wmode(&mut self, value: &Obj) {
        self.vertical = match value {
            Obj::Int(v) => *v != 0,
            Obj::Bool(v) => *v,
            Obj::Real(v) => *v != 0.0,
            _ => true,
        };
    }

    fn use_cmap(&mut self, found: Found) -> Result<()> {
        let Found::Bundled(entry) = found else {
            return Err(PdfError::Raises("AssertionError"));
        };
        self.copy_node(0, &*entry.code_map()?, 0);
        Ok(())
    }
}
