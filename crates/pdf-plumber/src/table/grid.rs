//! `edges_to_intersections`, `intersections_to_cells` and `cells_to_tables`.
use super::{cmp, Edge};
use pdf_core::error::{PdfError, Result};
use pdf_core::num::{Num, Point, Rect};
use rustc_hash::FxHashMap;
use std::cmp::Ordering;

/// A point with its (vertical, horizontal) edge indices, one pair per crossing.
pub type Intersection = (Point, Vec<u32>, Vec<u32>);

/// Past this many crossings the original needs minutes and gigabytes too.
const MAX_CROSSINGS: usize = 1 << 25;

fn cmp_point(a: Point, b: Point) -> Ordering {
    cmp(a.0, b.0).then_with(|| cmp(a.1, b.1))
}

/// For values in sorted order, numbers each run of equal ones.
fn ranks<T>(sorted: impl Iterator<Item = T>, same: impl Fn(&T, &T) -> bool) -> Vec<u32> {
    let mut last: Option<T> = None;
    let mut rank = 0;
    sorted
        .map(|x| {
            if last.as_ref().is_some_and(|l| !same(l, &x)) {
                rank += 1;
            }
            last = Some(x);
            rank
        })
        .collect()
}

pub fn edges_to_intersections(
    edges: &[Edge],
    x_tolerance: Num,
    y_tolerance: Num,
) -> Result<Vec<Intersection>> {
    let edge = |i: u32| &edges[i as usize];
    let (mut vs, mut hs): (Vec<u32>, Vec<u32>) =
        (0..edges.len() as u32).partition(|&i| edge(i).vertical);
    vs.sort_by(|&a, &b| cmp_point((edge(a).x0, edge(a).top), (edge(b).x0, edge(b).top)));
    hs.sort_by(|&a, &b| cmp_point((edge(a).top, edge(a).x0), (edge(b).top, edge(b).x0)));

    let rows = ranks(hs.iter().map(|&h| edge(h).top), |a, b| a == b);
    // Per row: 1 + the row's latest point. It is current only if made since `column` began.
    let mut latest = vec![0usize; hs.len()];
    let mut points: Vec<Intersection> = Vec::new();
    let mut column = 0;
    let mut crossings = 0usize;
    let mut previous_x: Option<Num> = None;
    for &vi in &vs {
        let v = edge(vi);
        if previous_x != Some(v.x0) {
            column = points.len();
            previous_x = Some(v.x0);
        }
        // Rounding is monotonic, so both y tests split the sorted rows in two.
        let start = hs.partition_point(|&h| v.top > edge(h).top + y_tolerance);
        let end = hs.partition_point(|&h| v.bottom >= edge(h).top - y_tolerance);
        for i in start..end {
            let hi = hs[i];
            let h = edge(hi);
            if !(v.x0 >= h.x0 - x_tolerance && v.x0 <= h.x1 + x_tolerance) {
                continue;
            }
            crossings += 1;
            if crossings > MAX_CROSSINGS {
                return Err(PdfError::Unsupported("too many edge crossings"));
            }
            let slot = &mut latest[rows[i] as usize];
            if *slot > column {
                let point = &mut points[*slot - 1];
                point.1.push(vi);
                point.2.push(hi);
            } else {
                points.push(((v.x0, h.top), vec![vi], vec![hi]));
                *slot = points.len();
            }
        }
    }
    Ok(points)
}

/// For each point, the sorted distinct bboxes (as class numbers) of its edges on one axis.
struct EdgeSets {
    classes: Vec<u32>,
    ends: Vec<u32>,
}

impl EdgeSets {
    fn new<'a>(class_of: &[u32], lists: impl Iterator<Item = &'a Vec<u32>>) -> EdgeSets {
        let mut sets = EdgeSets { classes: Vec::new(), ends: vec![0] };
        let mut scratch = Vec::new();
        for list in lists {
            scratch.clear();
            scratch.extend(list.iter().map(|&e| class_of[e as usize]));
            scratch.sort_unstable();
            scratch.dedup();
            sets.classes.extend_from_slice(&scratch);
            sets.ends.push(sets.classes.len() as u32);
        }
        sets
    }

    fn get(&self, i: usize) -> &[u32] {
        &self.classes[self.ends[i] as usize..self.ends[i + 1] as usize]
    }

    fn connected(&self, a: usize, b: usize) -> bool {
        let (mut a, mut b) = (self.get(a), self.get(b));
        while let (Some(x), Some(y)) = (a.first(), b.first()) {
            match x.cmp(y) {
                Ordering::Less => a = &a[1..],
                Ordering::Greater => b = &b[1..],
                Ordering::Equal => return true,
            }
        }
        false
    }
}

/// Numbers edges so that two share a number exactly when their bboxes are equal.
fn bbox_classes(edges: &[Edge]) -> Vec<u32> {
    let bbox = |i: u32| {
        let e = &edges[i as usize];
        [e.x0, e.top, e.x1, e.bottom]
    };
    let mut order: Vec<u32> = (0..edges.len() as u32).collect();
    order.sort_unstable_by(|&a, &b| {
        let pairs = bbox(a).into_iter().zip(bbox(b));
        pairs.map(|(x, y)| cmp(x, y)).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
    });
    let ranked = ranks(order.iter().map(|&i| bbox(i)), |a, b| a == b);
    let mut classes = vec![0; edges.len()];
    for (&i, rank) in order.iter().zip(ranked) {
        classes[i as usize] = rank;
    }
    classes
}

/// `intersections` must come from `edges_to_intersections` on the same `edges`.
pub fn intersections_to_cells(edges: &[Edge], intersections: &[Intersection]) -> Vec<Rect> {
    let mut sorted: Vec<&Intersection> = intersections.iter().collect();
    sorted.sort_unstable_by(|a, b| cmp_point(a.0, b.0));
    let points: Vec<Point> = sorted.iter().map(|p| p.0).collect();
    let n = points.len();

    let class_of = bbox_classes(edges);
    let vertical = EdgeSets::new(&class_of, sorted.iter().map(|p| &p.1));
    let horizontal = EdgeSets::new(&class_of, sorted.iter().map(|p| &p.2));

    let mut column_end = vec![n; n];
    for i in (0..n.saturating_sub(1)).rev() {
        column_end[i] =
            if points[i].0 == points[i + 1].0 { column_end[i + 1] } else { i + 1 };
    }

    let mut by_row: Vec<u32> = (0..n as u32).collect();
    by_row.sort_by(|&a, &b| cmp(points[a as usize].1, points[b as usize].1));
    let row_ranks = ranks(by_row.iter().map(|&i| points[i as usize].1), |a, b| a == b);
    let mut row = vec![0u32; n];
    let mut next_in_row = vec![usize::MAX; n];
    for (i, &p) in by_row.iter().enumerate() {
        row[p as usize] = row_ranks[i];
        if i + 1 < n && row_ranks[i + 1] == row_ranks[i] {
            next_in_row[p as usize] = by_row[i + 1] as usize;
        }
    }

    let mut cells = Vec::new();
    let mut rights: Vec<usize> = Vec::new();
    for i in 0..n {
        rights.clear();
        let mut right = next_in_row[i];
        while right != usize::MAX {
            if horizontal.connected(i, right) {
                rights.push(right);
            }
            right = next_in_row[right];
        }
        if rights.is_empty() {
            continue;
        }
        let cell = (i + 1..column_end[i])
            .filter(|&below| vertical.connected(i, below))
            .find_map(|below| {
                rights.iter().find_map(|&right| {
                    // Points under `right` in its column are sorted by row.
                    let column = &row[right..column_end[right]];
                    let corner = right + column.binary_search(&row[below]).ok()?;
                    (vertical.connected(corner, right) && horizontal.connected(corner, below))
                        .then(|| [points[i].0, points[i].1, points[right].0, points[below].1])
                })
            });
        cells.extend(cell);
    }
    cells
}

/// Numbers the corners of all cells so that equal points share a number.
fn corner_ids(cells: &[Rect]) -> Vec<[u32; 4]> {
    let mut known: FxHashMap<(u64, u64), u32> = FxHashMap::default();
    let mut id = |x: Num, y: Num| {
        let next = known.len() as u32;
        // Adding 0.0 merges -0.0 with 0.0, which compare equal.
        *known.entry(((x.v + 0.0).to_bits(), (y.v + 0.0).to_bits())).or_insert(next)
    };
    cells
        .iter()
        .map(|&[x0, top, x1, bottom]| [id(x0, top), id(x0, bottom), id(x1, top), id(x1, bottom)])
        .collect()
}

/// `cells` must be distinct, which `intersections_to_cells` guarantees.
pub fn cells_to_tables(cells: &[Rect]) -> Vec<Vec<Rect>> {
    let corners = corner_ids(cells);
    // The number of the last table that touched each corner; 0 for none.
    let mut owner = vec![0u32; cells.len() * 4];
    let mut table = 1;
    let mut remaining: Vec<u32> = (0..cells.len() as u32).collect();
    let mut current: Vec<Rect> = Vec::new();
    let mut tables: Vec<Vec<Rect>> = Vec::new();
    while !remaining.is_empty() {
        let before = current.len();
        remaining.retain(|&c| {
            let ids = corners[c as usize].map(|i| i as usize);
            if !current.is_empty() && ids.iter().all(|&i| owner[i] != table) {
                return true;
            }
            for i in ids {
                owner[i] = table;
            }
            current.push(cells[c as usize]);
            false
        });
        if current.len() == before {
            tables.push(std::mem::take(&mut current));
            table += 1;
        }
    }
    tables.push(current);

    tables.retain(|t| t.len() > 1);
    let first = |t: &Vec<Rect>| t.iter().map(|c| (c[1], c[0])).min_by(|&a, &b| cmp_point(a, b));
    tables.sort_by_cached_key(|t| first(t).map(SortPoint));
    tables
}

struct SortPoint(Point);

impl Ord for SortPoint {
    fn cmp(&self, other: &Self) -> Ordering {
        cmp_point(self.0, other.0)
    }
}
impl PartialOrd for SortPoint {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for SortPoint {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl Eq for SortPoint {}
