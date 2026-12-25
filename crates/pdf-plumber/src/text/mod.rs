//! utils/text.py and utils/clustering.py.
use crate::chars::PChar;
use pdf_core::num::{Num, Rect};

mod cluster;
mod dedupe;
mod extract;
mod textmap;
mod words;

pub use cluster::cluster_indices;
pub use dedupe::dedupe_chars;
pub use extract::{chars_to_textmap, extract_text, extract_text_simple};
pub(crate) use extract::{extract_members, members_to_textmap};
pub use textmap::{render, wordmap_to_textmap};
pub use words::extract_words;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Ttb,
    Btt,
    Ltr,
    Rtl,
}

/// WordExtractor arguments; directions are validated in Python.
#[derive(Debug, Clone)]
pub struct WordOptions {
    pub x_tolerance: Num,
    pub y_tolerance: Num,
    pub x_tolerance_ratio: Option<Num>,
    pub y_tolerance_ratio: Option<Num>,
    pub keep_blank_chars: bool,
    pub use_text_flow: bool,
    pub vertical_ttb: bool,
    pub horizontal_ltr: bool,
    pub line_dir: Dir,
    pub char_dir: Dir,
    pub line_dir_rotated: Dir,
    pub char_dir_rotated: Dir,
    /// Resolved punctuation string. Membership is Python substring search, so "" always matches.
    pub split_at_punctuation: String,
    pub expand_ligatures: bool,
}

#[derive(Debug, Clone)]
pub struct Word {
    pub text: String,
    pub x0: Num,
    pub x1: Num,
    pub top: Num,
    pub doctop: Num,
    pub bottom: Num,
    pub upright: bool,
    pub height: Num,
    pub width: Num,
    pub direction: Dir,
    /// Indices into the input chars, in reading order.
    pub chars: Vec<u32>,
}

/// WordMap.to_textmap arguments.
#[derive(Debug, Clone)]
pub struct TextMapOptions {
    pub layout: bool,
    pub layout_width: Num,
    pub layout_height: Num,
    pub layout_width_chars: i64,
    pub layout_height_chars: i64,
    pub layout_bbox: Rect,
    pub x_density: Num,
    pub y_density: Num,
    pub x_shift: Num,
    pub y_shift: Num,
    pub y_tolerance: Num,
    pub line_dir: Dir,
    pub char_dir: Dir,
    pub line_dir_render: Dir,
    pub char_dir_render: Dir,
    pub use_text_flow: bool,
    pub presorted: bool,
    pub expand_ligatures: bool,
}

#[derive(Debug, Clone)]
pub struct TextMap {
    /// (letter, index of the source char or None)
    pub tuples: Vec<(char, Option<u32>)>,
    pub as_string: String,
}

/// The fields the direction-dependent keys read, shared by chars and words.
#[derive(Debug, Clone, Copy)]
struct Extent {
    x0: Num,
    x1: Num,
    top: Num,
    bottom: Num,
    height: Num,
}

impl PChar {
    #[inline(always)]
    fn extent(&self) -> Extent {
        Extent {
            x0: self.x0,
            x1: self.x1,
            top: self.top,
            bottom: self.bottom,
            height: self.height,
        }
    }
}

impl Extent {
    /// `get_line_cluster_key`
    #[inline(always)]
    fn line_key(&self, line_dir: Dir) -> f64 {
        match line_dir {
            Dir::Ttb => self.top.v,
            Dir::Btt => -self.bottom.v,
            Dir::Ltr => self.x0.v,
            Dir::Rtl => -self.x1.v,
        }
    }

    /// `get_char_sort_key`
    #[inline(always)]
    fn char_key(&self, char_dir: Dir) -> (f64, f64) {
        match char_dir {
            Dir::Ttb => (self.top.v, self.bottom.v),
            Dir::Btt => (-(self.top.v + self.height.v), -self.top.v),
            Dir::Ltr => (self.x0.v, self.x0.v),
            Dir::Rtl => (-self.x1.v, -self.x0.v),
        }
    }

    /// `POSITION_KEYS`
    fn position(&self, dir: Dir) -> Num {
        match dir {
            Dir::Ttb => self.top,
            Dir::Btt => self.bottom,
            Dir::Ltr => self.x0,
            Dir::Rtl => self.x1,
        }
    }
}

/// Stable `sorted(items, key=char_sort_key)`.
fn sort_by_char_key(items: &mut [u32], char_dir: Dir, extent: impl Fn(u32) -> Extent) {
    use std::cmp::Ordering::Equal;
    items.sort_by(|&a, &b| {
        let (a, b) = (extent(a).char_key(char_dir), extent(b).char_key(char_dir));
        a.partial_cmp(&b).unwrap_or(Equal)
    });
}

/// `LIGATURES.get(text, text)`: only a text that is exactly one ligature expands.
#[inline]
fn expand(text: &str, expand_ligatures: bool) -> &str {
    const LIGATURES: [&str; 7] = ["ff", "fi", "fl", "ffi", "ffl", "st", "st"];
    match text.as_bytes() {
        // U+FB00..U+FB06
        [0xEF, 0xAC, last] if expand_ligatures => {
            LIGATURES.get((last - 0x80) as usize).copied().unwrap_or(text)
        }
        _ => text,
    }
}
