//! Two-level glyph table: a page of slots is allocated when its first cid is shown.
use super::Glyph;
use std::sync::OnceLock;

const PAGE_BITS: u32 = 6;
const PAGE: usize = 1 << PAGE_BITS;

type Page = Box<[OnceLock<Glyph>; PAGE]>;

pub struct GlyphCache {
    pages: Box<[OnceLock<Page>]>,
}

impl std::fmt::Debug for GlyphCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlyphCache").field("pages", &self.pages.len()).finish()
    }
}

impl GlyphCache {
    pub fn new(max_cid: i64) -> GlyphCache {
        let pages = (max_cid as usize >> PAGE_BITS) + 1;
        GlyphCache { pages: (0..pages).map(|_| OnceLock::new()).collect() }
    }

    /// None when the cid is outside the table.
    #[inline]
    pub fn slot(&self, cid: i64) -> Option<&OnceLock<Glyph>> {
        let cid = usize::try_from(cid).ok()?;
        let page = self.pages.get(cid >> PAGE_BITS)?;
        let page = page.get_or_init(|| Box::new([const { OnceLock::new() }; PAGE]));
        Some(&page[cid & (PAGE - 1)])
    }

    pub fn insert(&self, cid: usize, glyph: Glyph) {
        if let Some(slot) = self.slot(cid as i64) {
            slot.get_or_init(|| glyph);
        }
    }
}
