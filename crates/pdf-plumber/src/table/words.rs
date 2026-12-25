//! The "text" strategy: `words_to_edges_h` and `words_to_edges_v`.
use super::merge::Clusters;
use super::{cmp, Edge, EdgeKind};
use crate::text::Word;
use pdf_core::num::{Num, Rect};
use std::cmp::Reverse;

pub(super) fn merge_bboxes(mut boxes: impl Iterator<Item = Rect>) -> Option<Rect> {
    let first = boxes.next()?;
    Some(boxes.fold(first, |a, b| {
        [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
    }))
}

fn cluster_bbox(words: &[Word], cluster: &[u32]) -> Option<Rect> {
    merge_bboxes(cluster.iter().map(|&i| {
        let w = &words[i as usize];
        [w.x0, w.top, w.x1, w.bottom]
    }))
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    let width = a[2].min(b[2]) - a[0].max(b[0]);
    let height = a[3].min(b[3]) - a[1].max(b[1]);
    height >= Num::ZERO && width >= Num::ZERO && height + width > Num::ZERO
}

fn word_edge(vertical: bool, [x0, top, x1, bottom]: Rect) -> Edge {
    Edge {
        vertical,
        kind: EdgeKind::Word,
        x0,
        x1,
        top,
        bottom,
        width: x1 - x0,
        height: bottom - top,
        source: None,
    }
}

pub fn words_to_edges_h(words: &[Word], word_threshold: i64) -> Vec<Edge> {
    let tops: Vec<Num> = words.iter().map(|w| w.top).collect();
    let rects: Vec<Rect> = Clusters::new(&tops, Num::ONE)
        .iter()
        .filter(|c| c.len() as i64 >= word_threshold)
        .filter_map(|c| cluster_bbox(words, c))
        .collect();
    let Some([x0, _, x1, _]) = merge_bboxes(rects.iter().copied()) else {
        return Vec::new();
    };
    rects
        .iter()
        .flat_map(|r| [r[1], r[3]])
        .map(|y| word_edge(false, [x0, y, x1, y]))
        .collect()
}

pub fn words_to_edges_v(words: &[Word], word_threshold: i64) -> Vec<Edge> {
    let two = Num::int(2);
    let positions: [fn(&Word, Num) -> Num; 3] =
        [|w, _| w.x0, |w, _| w.x1, |w, two| (w.x0 + w.x1) / two];
    let by_position = positions.map(|position| {
        let keys: Vec<Num> = words.iter().map(|w| position(w, two)).collect();
        Clusters::new(&keys, Num::ONE)
    });
    let mut clusters: Vec<&[u32]> = by_position
        .iter()
        .flat_map(Clusters::iter)
        .filter(|c| c.len() as i64 >= word_threshold)
        .collect();
    clusters.sort_by_key(|c| Reverse(c.len()));

    let mut condensed: Vec<Rect> = Vec::new();
    for bbox in clusters.iter().filter_map(|c| cluster_bbox(words, c)) {
        if !condensed.iter().any(|c| overlaps(&bbox, c)) {
            condensed.push(bbox);
        }
    }
    condensed.sort_by(|a, b| cmp(a[0], b[0]));

    let Some([_, top, x1, bottom]) = merge_bboxes(condensed.iter().copied()) else {
        return Vec::new();
    };
    condensed
        .iter()
        .map(|b| b[0])
        .chain([x1])
        .map(|x| word_edge(true, [x, top, x, bottom]))
        .collect()
}
