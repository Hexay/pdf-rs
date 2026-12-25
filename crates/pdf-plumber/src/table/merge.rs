//! Clustering, `snap_edges`, `join_edge_group` and `merge_edges`.
use super::{cmp, Edge};
use pdf_core::error::{PdfError, Result};
use pdf_core::num::Num;

/// `sum(xs)`; the flag selects CPython 3.12+ compensated summation.
pub type SumFn = fn(&[Num], bool) -> Num;

/// `cluster_objects` result: item indices grouped by cluster, in input order inside each.
pub(super) struct Clusters {
    order: Vec<u32>,
    ends: Vec<u32>,
}

impl Clusters {
    pub(super) fn new(keys: &[Num], tolerance: Num) -> Clusters {
        let mut order: Vec<u32> = (0..keys.len() as u32).collect();
        let key = |i: u32| keys[i as usize];
        order.sort_by(|&a, &b| cmp(key(a), key(b)));

        let chained = tolerance != Num::ZERO;
        let mut ends = Vec::new();
        let mut start = 0;
        for i in 1..=order.len() {
            if i < order.len() {
                let (last, x) = (key(order[i - 1]), key(order[i]));
                if x == last || (chained && x <= last + tolerance) {
                    continue;
                }
            }
            order[start..i].sort_unstable();
            ends.push(i as u32);
            start = i;
        }
        Clusters { order, ends }
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &[u32]> {
        let mut start = 0;
        self.ends.iter().map(move |&end| {
            let group = &self.order[start..end as usize];
            start = end as usize;
            group
        })
    }
}

/// `snap_objects` on "x0" (vertical edges) or "top" (horizontal edges).
fn snap(edges: &mut Vec<Edge>, vertical: bool, tolerance: Num, compensated: bool, sum: SumFn) {
    let keys: Vec<Num> = edges.iter().map(|e| if vertical { e.x0 } else { e.top }).collect();
    let mut values = Vec::new();
    let mut out = Vec::with_capacity(edges.len());
    for group in Clusters::new(&keys, tolerance).iter() {
        values.clear();
        values.extend(group.iter().map(|&i| keys[i as usize]));
        let average = Num::float(sum(&values, compensated).v / values.len() as f64);
        for &i in group {
            let mut e = edges[i as usize];
            let shift = average - keys[i as usize];
            if vertical {
                e.x0 = e.x0 + shift;
                e.x1 = e.x1 + shift;
            } else {
                e.top = e.top + shift;
                e.bottom = e.bottom + shift;
            }
            out.push(e);
        }
    }
    *edges = out;
}

/// Sorts by line position, then joins the edges on each line (`join_edge_group`).
fn join(edges: &mut [Edge], vertical: bool, tolerance: Num, out: &mut Vec<Edge>) -> Result<()> {
    let line = |e: &Edge| if vertical { e.x0 } else { e.top };
    let span = |e: &Edge| if vertical { (e.top, e.bottom) } else { (e.x0, e.x1) };
    edges.sort_by(|a, b| cmp(line(a), line(b)).then_with(|| cmp(span(a).0, span(b).0)));

    let base = out.len();
    for e in edges.iter() {
        let (min, max) = span(e);
        let last = match out[base..].last_mut() {
            Some(last) if line(last) == line(e) && min <= span(last).1 + tolerance => last,
            _ => {
                out.push(*e);
                continue;
            }
        };
        let (last_min, last_max) = span(last);
        if max > last_max {
            if max < last_min {
                return Err(PdfError::Raises("AssertionError"));
            }
            if vertical {
                last.bottom = max;
                last.height = last.height + (max - last_max);
            } else {
                last.x1 = max;
                last.width = max - last_min;
            }
        }
    }
    Ok(())
}

/// Tolerances are [x, y]. As in the original, horizontal edges join by the x tolerance.
pub fn merge_edges(
    edges: &[Edge],
    snap_tolerance: [Num; 2],
    join_tolerance: [Num; 2],
    compensated: bool,
    sum: SumFn,
) -> Result<Vec<Edge>> {
    let (mut v, mut h): (Vec<Edge>, Vec<Edge>) = edges.iter().partition(|e| e.vertical);
    if snap_tolerance.iter().any(|t| *t > Num::ZERO) {
        snap(&mut v, true, snap_tolerance[0], compensated, sum);
        snap(&mut h, false, snap_tolerance[1], compensated, sum);
    }
    let mut out = Vec::with_capacity(edges.len());
    join(&mut h, false, join_tolerance[0], &mut out)?;
    join(&mut v, true, join_tolerance[1], &mut out)?;
    Ok(out)
}
