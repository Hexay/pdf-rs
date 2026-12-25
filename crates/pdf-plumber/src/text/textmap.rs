//! WordMap.to_textmap and TextMap.to_string.
use super::cluster::Clusterer;
use super::{Dir, Extent, TextMap, TextMapOptions, Word, expand, sort_by_char_key};
use crate::chars::{PChar, check_chars, check_nums};
use pdf_core::error::{PdfError, Result};
use pdf_core::num::{Num, Rect};

/// Layout padding is unbounded in the original; larger maps are left to it.
const MAX_LETTERS: usize = 1 << 24;
const TOO_LARGE: PdfError = PdfError::Unsupported("text map too large");

/// `WordMap(words).to_textmap(...)`
pub fn wordmap_to_textmap(
    chars: &[PChar],
    words: &[Word],
    opts: &TextMapOptions,
) -> Result<TextMap> {
    check_chars(chars)?;
    let mut map = WordSpans::default();
    for w in words {
        check_nums(&[w.x0, w.x1, w.top, w.bottom, w.height])?;
        if w.chars.iter().any(|&c| c as usize >= chars.len()) {
            return Err(PdfError::Unsupported("char index out of range"));
        }
        let Word { x0, x1, top, bottom, height, .. } = *w;
        map.push(Extent { x0, x1, top, bottom, height }, &w.chars);
    }
    to_textmap(chars, &map, opts)
}

/// Words with their char indices stored back to back.
#[derive(Default)]
pub(super) struct WordSpans {
    words: Vec<(Extent, u32)>,
    members: Vec<u32>,
}

impl WordSpans {
    pub fn push(&mut self, extent: Extent, members: &[u32]) {
        self.members.extend_from_slice(members);
        self.words.push((extent, self.members.len() as u32));
    }

    fn extent(&self, word: u32) -> Extent {
        self.words[word as usize].0
    }

    fn members(&self, word: u32) -> &[u32] {
        let start = match word {
            0 => 0,
            _ => self.words[word as usize - 1].1 as usize,
        };
        &self.members[start..self.words[word as usize].1 as usize]
    }
}

pub(super) fn to_textmap(
    chars: &[PChar],
    map: &WordSpans,
    opts: &TextMapOptions,
) -> Result<TextMap> {
    let mut letters = Letters(Vec::with_capacity(map.members.len() + 2 * map.words.len()));
    if !map.words.is_empty() {
        fill(&mut letters, chars, map, opts)?;
    }
    let base = letters.0.iter().map(|t| t.0).collect();
    let as_string = render(base, opts.line_dir_render, opts.char_dir_render)?;
    Ok(TextMap { tuples: letters.0, as_string })
}

fn fill(
    letters: &mut Letters,
    chars: &[PChar],
    map: &WordSpans,
    opts: &TextMapOptions,
) -> Result<()> {
    let grid = if opts.layout { Some(Grid::new(opts)?) } else { None };
    let blank_line = grid.as_ref().map_or(0, |g| g.width_chars);
    let keep_order = opts.presorted || opts.use_text_flow;
    let key = |w: u32| map.extent(w).line_key(opts.line_dir);

    let mut words: Vec<u32> = (0..map.words.len() as u32).collect();
    if !keep_order {
        // Adding 0.0 makes -0.0 and 0.0 tie, as they do in Python.
        words.sort_by(|&a, &b| (key(a) + 0.0).total_cmp(&(key(b) + 0.0)));
    }
    check_nums(&[opts.y_tolerance])?;
    let mut clusterer = Clusterer::default();
    let mut num_newlines = 0i64;
    let mut line = Vec::new();
    for (i, members) in clusterer.run(&words, key, opts.y_tolerance.v, keep_order).iter().enumerate()
    {
        let y_dist = match &grid {
            Some(g) => g.y.distance(map.extent(members[0]))?,
            None => 0,
        };
        let prepend = (y_dist - num_newlines).max((i > 0) as i64);
        for _ in 0..prepend {
            if letters.0.last().is_none_or(|t| t.0 == '\n') {
                letters.pad(' ', blank_line)?;
            }
            letters.pad('\n', 1)?;
        }
        num_newlines += prepend;

        line.clear();
        line.extend_from_slice(members);
        if !keep_order {
            sort_by_char_key(&mut line, opts.char_dir, |w| map.extent(w));
        }
        let line_start = letters.0.len();
        for &word in &line {
            let x_dist = match &grid {
                Some(g) => g.x.distance(map.extent(word))?,
                None => 0,
            };
            let line_len = (letters.0.len() - line_start) as i64;
            letters.pad(' ', (x_dist - line_len).max(line_len.min(1)))?;
            for &c in map.members(word) {
                let text = expand(&chars[c as usize].text, opts.expand_ligatures);
                letters.0.extend(text.chars().map(|letter| (letter, Some(c))));
            }
        }
        if grid.is_some() {
            let line_len = (letters.0.len() - line_start) as i64;
            letters.pad(' ', blank_line.saturating_sub(line_len))?;
        }
    }
    match grid {
        Some(g) => finish_page(letters, &g, num_newlines),
        None => Ok(()),
    }
}

/// Blank lines at the end of the text, minus the terminal newline.
fn finish_page(letters: &mut Letters, grid: &Grid, num_newlines: i64) -> Result<()> {
    for i in 0..grid.height_chars.saturating_sub(num_newlines + 1) {
        if i > 0 {
            letters.pad(' ', grid.width_chars)?;
        }
        letters.pad('\n', 1)?;
    }
    match letters.0.last() {
        None => return Err(PdfError::Raises("IndexError")),
        Some(('\n', None)) => {
            letters.0.pop();
        }
        Some(_) => {}
    }
    Ok(())
}

struct Letters(Vec<(char, Option<u32>)>);

impl Letters {
    fn pad(&mut self, letter: char, count: i64) -> Result<()> {
        if count > 0 {
            let len = usize::try_from(count).ok().and_then(|n| n.checked_add(self.0.len()));
            let len = len.filter(|&n| n <= MAX_LETTERS).ok_or(TOO_LARGE)?;
            self.0.resize(len, (letter, None));
        }
        Ok(())
    }
}

/// Maps page positions to character cells along one direction.
struct Axis {
    dir: Dir,
    /// `origin + shift`
    origin: Num,
    density: Num,
}

impl Axis {
    fn new(dir: Dir, bbox: &Rect, shift: Num, density: Num) -> Result<Axis> {
        let origin = match dir {
            Dir::Ttb => bbox[1],
            Dir::Btt => bbox[3],
            Dir::Ltr => bbox[0],
            Dir::Rtl => bbox[2],
        };
        check_nums(&[origin, shift, density])?;
        Ok(Axis { dir, origin: origin + shift, density })
    }

    fn distance(&self, word: Extent) -> Result<i64> {
        let raw = word.position(self.dir) - self.origin;
        let adjusted = match self.dir {
            Dir::Btt | Dir::Rtl => -raw,
            Dir::Ttb | Dir::Ltr => raw,
        };
        round_ratio(adjusted, self.density)
    }
}

struct Grid {
    x: Axis,
    y: Axis,
    width_chars: i64,
    height_chars: i64,
}

impl Grid {
    fn new(opts: &TextMapOptions) -> Result<Grid> {
        let size = |chars: i64, extent: Num, density: Num| {
            check_nums(&[extent, density])?;
            match (chars, extent.v != 0.0) {
                (0, _) => round_ratio(extent, density),
                (_, true) => Err(PdfError::Raises("ValueError")),
                (_, false) => Ok(chars),
            }
        };
        Ok(Grid {
            width_chars: size(opts.layout_width_chars, opts.layout_width, opts.x_density)?,
            height_chars: size(opts.layout_height_chars, opts.layout_height, opts.y_density)?,
            x: Axis::new(opts.char_dir, &opts.layout_bbox, opts.x_shift, opts.x_density)?,
            y: Axis::new(opts.line_dir, &opts.layout_bbox, opts.y_shift, opts.y_density)?,
        })
    }
}

/// `round(value / density)`
fn round_ratio(value: Num, density: Num) -> Result<i64> {
    if density.v == 0.0 {
        return Err(PdfError::Raises("ZeroDivisionError"));
    }
    let ratio = (value / density).v.round_ties_even();
    // Far beyond MAX_LETTERS, yet small enough that sums of these cannot overflow.
    if ratio.abs() < (1u64 << 53) as f64 { Ok(ratio as i64) } else { Err(TOO_LARGE) }
}

/// `TextMap.to_string` applied to the joined letters.
pub fn render(base: String, line_dir: Dir, char_dir: Dir) -> Result<String> {
    if char_dir == Dir::Ltr && line_dir == Dir::Ttb {
        return Ok(base);
    }
    let mut lines: Vec<Vec<char>> = base.split('\n').map(|line| line.chars().collect()).collect();
    if matches!(line_dir, Dir::Btt | Dir::Rtl) {
        lines.reverse();
    }
    if char_dir == Dir::Rtl {
        lines.iter_mut().for_each(|line| line.reverse());
    }
    let mut out = String::with_capacity(base.len());
    if matches!(line_dir, Dir::Ttb | Dir::Btt) {
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.extend(line);
        }
        return Ok(out);
    }

    let longest = lines.iter().map(Vec::len).max().unwrap_or(0);
    if longest.saturating_mul(lines.len()) > MAX_LETTERS {
        return Err(TOO_LARGE);
    }
    for column in 0..longest {
        if column > 0 {
            out.push('\n');
        }
        for line in &lines {
            let index = match char_dir {
                Dir::Btt => (column + line.len()).checked_sub(longest),
                _ => Some(column),
            };
            out.push(index.and_then(|i| line.get(i)).copied().unwrap_or(' '));
        }
    }
    Ok(out)
}
