//! cmapdb.py: CMaps, unicode maps, the embedded CMap database and CMapParser.
use crate::error::Result;
use crate::parser::Lexer;
use std::sync::{Arc, LazyLock};

mod code;
mod embedded;
#[rustfmt::skip]
mod index;
mod lookup;
pub mod parser;
mod range;
mod section;
mod unicode;

pub use code::{FileCMap, IdentityCMap};
pub use unicode::{FileUnicodeMap, IdentityUnicodeMap};

pub trait CMap: Send + Sync + std::fmt::Debug {
    fn is_vertical(&self) -> bool;
    fn decode(&self, code: &[u8], out: &mut Vec<i64>) -> Result<()>;
}

pub trait UnicodeMap: Send + Sync + std::fmt::Debug {
    /// None is KeyError.
    fn get(&self, cid: i64) -> Option<Arc<str>>;

    /// `get_unichr` including its other failures: the identity map's `chr(cid)` raises ValueError
    /// out of range and yields lone surrogates, which are Unsupported.
    fn try_get(&self, cid: i64) -> Result<Option<Arc<str>>> {
        Ok(self.get(cid))
    }
}

/// Result of a successful `CMapDB.get_cmap`, before the map is unpacked.
#[derive(Clone, Copy)]
pub enum Found {
    Identity(usize),
    Bundled(BundledMap),
}

#[derive(Clone, Copy)]
pub struct BundledMap(&'static embedded::Entry);

impl BundledMap {
    fn code_map(&self) -> Result<Arc<embedded::TableCMap>> {
        self.0.code_map()
    }
}

const IDENTITY_NAMES: [&str; 4] =
    ["Identity-H", "Identity-V", "OneByteIdentityH", "OneByteIdentityV"];

static IDENTITY_CMAPS: LazyLock<[Arc<dyn CMap>; 4]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        Arc::new(IdentityCMap { vertical: i % 2 == 1, single_byte: i >= 2 }) as Arc<dyn CMap>
    })
});

fn find_cmap(name: &str) -> Result<Option<Found>> {
    if let Some(i) = IDENTITY_NAMES.iter().position(|n| *n == name) {
        return Ok(Some(Found::Identity(i)));
    }
    let Some(entry) = lookup::load_data(name)? else { return Ok(None) };
    if entry.kind == embedded::Kind::Unicode {
        return Err(crate::error::PdfError::Raises("AttributeError"));
    }
    Ok(Some(Found::Bundled(BundledMap(entry))))
}

/// `CMapDB.get_cmap`; Ok(None) is CMapNotFound.
pub fn get_cmap(name: &str) -> Result<Option<Arc<dyn CMap>>> {
    Ok(match find_cmap(name)? {
        Some(Found::Identity(i)) => Some(IDENTITY_CMAPS[i].clone()),
        Some(Found::Bundled(map)) => Some(map.code_map()?),
        None => None,
    })
}

/// `CMapDB.get_unicode_map`; Ok(None) is CMapNotFound.
pub fn get_unicode_map(name: &str, vertical: bool) -> Result<Option<Arc<dyn UnicodeMap>>> {
    match lookup::load_data(&format!("to-unicode-{name}"))? {
        Some(entry) => Ok(Some(entry.unicode_map(vertical)?)),
        None => Ok(None),
    }
}

/// The empty `CMap()` used when a lookup fails.
pub fn empty_cmap() -> Arc<dyn CMap> {
    static EMPTY: LazyLock<Arc<FileCMap>> = LazyLock::new(Arc::default);
    EMPTY.clone()
}

pub fn identity_unicode_map() -> Arc<dyn UnicodeMap> {
    static IDENTITY: LazyLock<Arc<IdentityUnicodeMap>> =
        LazyLock::new(|| Arc::new(IdentityUnicodeMap));
    IDENTITY.clone()
}

/// `CMapParser(FileUnicodeMap(), data).run()`
pub fn parse_to_unicode(data: &[u8]) -> Result<Arc<dyn UnicodeMap>> {
    let mut map = FileUnicodeMap::default();
    parser::run(&mut Lexer::new(data, 0), &mut map)?;
    Ok(Arc::new(map))
}
