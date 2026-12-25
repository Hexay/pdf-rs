//! WordExtractor.
use super::cluster::Clusterer;
use super::{Dir, Extent, Word, WordOptions, expand, sort_by_char_key};
use crate::chars::{PChar, all_indices, check_members, check_nums};
use pdf_core::error::Result;
use pdf_core::num::Num;
use pdf_core::pycompat::isspace;

pub fn extract_words(chars: &[PChar], opts: &WordOptions) -> Result<Vec<Word>> {
    let mut words = Vec::new();
    for_each_word(chars, &all_indices(chars), opts, |members| words.push(merge_chars(chars, opts, members)))?;
    Ok(words)
}

/// `iter_extract_tuples` of the chars at `all`: calls `emit` with the (never empty) char indices of each word.
pub(super) fn for_each_word(
    chars: &[PChar],
    all: &[u32],
    opts: &WordOptions,
    mut emit: impl FnMut(&[u32]),
) -> Result<()> {
    check_members(chars, all)?;
    let ratios = [opts.x_tolerance_ratio, opts.y_tolerance_ratio].map(|r| r.unwrap_or(Num::ZERO));
    check_nums(&[opts.x_tolerance, opts.y_tolerance, ratios[0], ratios[1]])?;

    let splitter = Splitter::new(chars, opts);
    let mut clusterer = Clusterer::default();
    let mut line = Vec::new();
    let same_group = |a: &u32, b: &u32| {
        let (a, b) = (&chars[*a as usize], &chars[*b as usize]);
        a.upright == b.upright && a.extra == b.extra
    };
    for group in all.chunk_by(same_group) {
        if opts.use_text_flow {
            splitter.split(group, opts.char_dir, &mut emit);
            continue;
        }
        let upright = chars[group[0] as usize].upright;
        let line_dir = if upright { opts.line_dir } else { opts.line_dir_rotated };
        let char_dir = get_char_dir(opts, upright);
        let tolerance = match line_dir {
            Dir::Ttb | Dir::Btt => opts.y_tolerance,
            Dir::Ltr | Dir::Rtl => opts.x_tolerance,
        };
        let key = |i: u32| chars[i as usize].extent().line_key(line_dir);
        for members in clusterer.run(group, key, tolerance.v, false).iter() {
            line.clear();
            line.extend_from_slice(members);
            sort_by_char_key(&mut line, char_dir, |i| chars[i as usize].extent());
            splitter.split(&line, char_dir, &mut emit);
        }
    }
    Ok(())
}

fn get_char_dir(opts: &WordOptions, upright: bool) -> Dir {
    if !upright && !opts.vertical_ttb {
        Dir::Btt
    } else if upright && !opts.horizontal_ltr {
        Dir::Rtl
    } else if upright {
        opts.char_dir
    } else {
        opts.char_dir_rotated
    }
}

/// `objects_to_bbox` plus the word height.
pub(super) fn merge_extent(chars: &[PChar], members: &[u32]) -> Extent {
    let mut e = chars[members[0] as usize].extent();
    for &i in &members[1..] {
        let c = &chars[i as usize];
        e.x0 = e.x0.min(c.x0);
        e.top = e.top.min(c.top);
        e.x1 = e.x1.max(c.x1);
        e.bottom = e.bottom.max(c.bottom);
    }
    e.height = e.bottom - e.top;
    e
}

pub(super) fn push_text(out: &mut String, chars: &[PChar], opts: &WordOptions, members: &[u32]) {
    for &i in members {
        out.push_str(expand(&chars[i as usize].text, opts.expand_ligatures));
    }
}

fn merge_chars(chars: &[PChar], opts: &WordOptions, members: &[u32]) -> Word {
    let first = &chars[members[0] as usize];
    let Extent { x0, x1, top, bottom, height } = merge_extent(chars, members);
    let mut text = String::with_capacity(members.len());
    push_text(&mut text, chars, opts, members);
    Word {
        text,
        x0,
        x1,
        top,
        doctop: top + (first.doctop - first.top),
        bottom,
        upright: first.upright,
        height,
        width: x1 - x0,
        direction: get_char_dir(opts, first.upright),
        chars: members.to_vec(),
    }
}

/// `iter_chars_to_words`
struct Splitter<'a> {
    chars: &'a [PChar],
    opts: &'a WordOptions,
    /// Bit per ASCII char that `split_at_punctuation` contains.
    ascii_split: u128,
}

impl<'a> Splitter<'a> {
    fn new(chars: &'a [PChar], opts: &'a WordOptions) -> Self {
        let ascii = opts.split_at_punctuation.bytes().filter(u8::is_ascii);
        Splitter { chars, opts, ascii_split: ascii.fold(0, |mask, b| mask | 1 << b) }
    }

    /// Python's `text in split_at_punctuation`
    #[inline]
    fn splits_at(&self, text: &str) -> bool {
        match text.as_bytes() {
            [b] => self.ascii_split >> (b & 0x7F) & 1 == 1,
            _ => self.opts.split_at_punctuation.contains(text),
        }
    }

    /// Words are contiguous slices of `line`: blanks end a word without joining the next one.
    fn split(&self, line: &[u32], direction: Dir, emit: &mut impl FnMut(&[u32])) {
        let mut start = 0;
        for (pos, &i) in line.iter().enumerate() {
            let char = &self.chars[i as usize];
            if !self.opts.keep_blank_chars && isspace(&char.text) {
                if start < pos {
                    emit(&line[start..pos]);
                }
                start = pos + 1;
            } else if self.splits_at(&char.text) {
                if start < pos {
                    emit(&line[start..pos]);
                }
                emit(&line[pos..=pos]);
                start = pos + 1;
            } else if start < pos
                && self.begins_new_word(&self.chars[line[pos - 1] as usize], char, direction)
            {
                emit(&line[start..pos]);
                start = pos;
            }
        }
        if start < line.len() {
            emit(&line[start..]);
        }
    }

    /// `char_begins_new_word`
    #[inline]
    fn begins_new_word(&self, prev: &PChar, curr: &PChar, direction: Dir) -> bool {
        let tolerance = |fixed: Num, ratio: Option<Num>| match ratio {
            None => fixed.v,
            Some(r) => r.v * prev.size.v,
        };
        let xt = tolerance(self.opts.x_tolerance, self.opts.x_tolerance_ratio);
        let yt = tolerance(self.opts.y_tolerance, self.opts.y_tolerance_ratio);
        let (x, y, ay, cy) = match direction {
            Dir::Ltr | Dir::Rtl => (xt, yt, prev.top.v, curr.top.v),
            Dir::Ttb | Dir::Btt => (yt, xt, prev.x0.v, curr.x0.v),
        };
        let (ax, bx, cx) = match direction {
            Dir::Ltr => (prev.x0.v, prev.x1.v, curr.x0.v),
            Dir::Rtl => (-prev.x1.v, -prev.x0.v, -curr.x1.v),
            Dir::Ttb => (prev.top.v, prev.bottom.v, curr.top.v),
            Dir::Btt => (-prev.bottom.v, -prev.top.v, -curr.bottom.v),
        };
        cx < ax || cx > bx + x || (cy - ay).abs() > y
    }
}
