//! chars_to_textmap, extract_text and extract_text_simple.
use super::cluster::Clusterer;
use super::textmap::{WordSpans, render, to_textmap};
use super::words::{for_each_word, merge_extent, push_text};
use super::{Dir, TextMap, TextMapOptions, WordOptions};
use crate::chars::{PChar, all_indices, check_chars, check_nums};
use pdf_core::error::Result;
use pdf_core::num::Num;

/// `chars_to_textmap`; forces `presorted` as the original does.
pub fn chars_to_textmap(
    chars: &[PChar],
    words: &WordOptions,
    map: &TextMapOptions,
) -> Result<TextMap> {
    members_to_textmap(chars, &all_indices(chars), words, map)
}

/// `chars_to_textmap` for the chars at `members`.
pub(crate) fn members_to_textmap(
    chars: &[PChar],
    members: &[u32],
    words: &WordOptions,
    map: &TextMapOptions,
) -> Result<TextMap> {
    let mut spans = WordSpans::default();
    let push = |word: &[u32]| spans.push(merge_extent(chars, word), word);
    for_each_word(chars, members, words, push)?;
    to_textmap(chars, &spans, &TextMapOptions { presorted: true, ..map.clone() })
}

/// `utils.extract_text(chars, layout=False)`; `x_tol`/`y_tol` are its raw kwargs.
pub fn extract_text(
    chars: &[PChar],
    words: &WordOptions,
    x_tol: Num,
    y_tol: Num,
    line_dir_render: Dir,
    char_dir_render: Dir,
) -> Result<String> {
    let render_dirs = (line_dir_render, char_dir_render);
    extract_members(chars, &all_indices(chars), words, x_tol, y_tol, render_dirs)
}

/// `extract_text` for the chars at `members`.
pub(crate) fn extract_members(
    chars: &[PChar],
    members: &[u32],
    words: &WordOptions,
    x_tol: Num,
    y_tol: Num,
    (line_dir_render, char_dir_render): (Dir, Dir),
) -> Result<String> {
    check_nums(&[x_tol, y_tol])?;
    let mut text = String::with_capacity(members.len());
    // (line cluster key, end of the word in `text`)
    let mut spans: Vec<(f64, usize)> = Vec::new();
    for_each_word(chars, members, words, |word| {
        push_text(&mut text, chars, words, word);
        spans.push((merge_extent(chars, word).line_key(words.line_dir), text.len()));
    })?;

    let tolerance = match line_dir_render {
        Dir::Ttb | Dir::Btt => y_tol,
        Dir::Ltr | Dir::Rtl => x_tol,
    };
    let order: Vec<u32> = (0..spans.len() as u32).collect();
    let mut clusterer = Clusterer::default();
    let lines = clusterer.run(&order, |w| spans[w as usize].0, tolerance.v, false);
    let mut base = String::with_capacity(text.len() + spans.len());
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            base.push('\n');
        }
        for (j, &word) in line.iter().enumerate() {
            if j > 0 {
                base.push(' ');
            }
            let start = if word == 0 { 0 } else { spans[word as usize - 1].1 };
            base.push_str(&text[start..spans[word as usize].1]);
        }
    }
    render(base, line_dir_render, char_dir_render)
}

pub fn extract_text_simple(chars: &[PChar], x_tol: Num, y_tol: Num) -> Result<String> {
    check_chars(chars)?;
    check_nums(&[x_tol, y_tol])?;
    let order = all_indices(chars);
    let mut clusterer = Clusterer::default();
    let lines = clusterer.run(&order, |i| chars[i as usize].doctop.v, y_tol.v, false);
    let mut out = String::with_capacity(chars.len() + chars.len() / 4);
    let mut line = Vec::new();
    for (i, members) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        line.clear();
        line.extend(members.iter().map(|&i| &chars[i as usize]));
        collate_line(&mut out, &mut line, x_tol);
    }
    Ok(out)
}

fn collate_line(out: &mut String, line: &mut [&PChar], tolerance: Num) {
    // Adding 0.0 makes -0.0 and 0.0 tie, as they do in Python.
    line.sort_by(|a, b| (a.x0.v + 0.0).total_cmp(&(b.x0.v + 0.0)));
    let mut last_x1 = f64::INFINITY;
    for c in line {
        if c.x0.v > last_x1 + tolerance.v {
            out.push(' ');
        }
        last_x1 = c.x1.v;
        out.push_str(&c.text);
    }
}
