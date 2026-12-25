//! Lazy replacement for the heap of all pairs in group_textboxes.
//!
//! Pairs pop in the order of their unique key (dist, id1, id2). Every pair belongs to one row, the
//! object that is `obj1` in the original's tuple, and dist never changes, so popping the smallest
//! row head gives heapq's order. A row only holds its next few pairs and rescans the field for
//! more, which keeps memory linear in the number of objects.
use super::field::{Field, Shield};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

const FIRST_BATCH: usize = 4;
const MAX_BATCH: usize = 512;

/// (dist, id2, seq of obj2)
type Entry = (f64, u32, u32);

fn by_key(a: &Entry, b: &Entry) -> Ordering {
    a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal).then(a.1.cmp(&b.1))
}

struct Row {
    bbox: [f64; 4],
    /// Upcoming pairs, largest key first.
    batch: Vec<Entry>,
    batch_size: usize,
    /// Every live pair with a larger key than this is still to come (or in `batch`).
    last: Entry,
    exhausted: bool,
    /// Pairs it blocks are left out of the row.
    shield: Option<Shield>,
}

#[derive(Clone, Copy)]
pub(super) struct Pair {
    dist: f64,
    id1: u32,
    id2: u32,
    pub obj1: u32,
    pub obj2: u32,
    row: u32,
}

/// Reversed, since BinaryHeap pops its maximum.
impl Ord for Pair {
    fn cmp(&self, o: &Pair) -> Ordering {
        let dist = o.dist.partial_cmp(&self.dist).unwrap_or(Ordering::Equal);
        dist.then_with(|| (o.id1, o.id2).cmp(&(self.id1, self.id2)))
    }
}
impl PartialOrd for Pair {
    fn partial_cmp(&self, o: &Pair) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl PartialEq for Pair {
    fn eq(&self, o: &Pair) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Pair {}

#[derive(Default)]
pub(super) struct PairQueue {
    rows: Vec<Row>,
    heads: BinaryHeap<Pair>,
}

impl PairQueue {
    /// Queues all pairs owned by `obj1`.
    pub fn push_row(&mut self, field: &Field, obj1: u32, id1: u32, bbox: [f64; 4]) {
        let row = self.rows.len() as u32;
        self.rows.push(Row {
            bbox,
            batch: Vec::new(),
            batch_size: FIRST_BATCH,
            last: (f64::NEG_INFINITY, 0, 0),
            exhausted: false,
            shield: None,
        });
        self.advance(field, Pair { dist: 0.0, id1, id2: 0, obj1, obj2: 0, row });
    }

    /// Removes the smallest pair of live objects. Call `advance` or `skip_blocked` with it if both
    /// stay alive.
    pub fn pop(&mut self, field: &Field) -> Option<Pair> {
        while let Some(pair) = self.heads.pop() {
            if !field.is_alive(pair.obj1) {
                self.rows[pair.row as usize].batch = Vec::new();
            } else if field.is_alive(pair.obj2) {
                return Some(pair);
            } else {
                self.advance(field, pair);
            }
        }
        None
    }

    /// `advance` after `popped` was found blocked: also drops the pairs that `shield` blocks.
    pub fn skip_blocked(&mut self, field: &Field, popped: Pair, shield: Option<Shield>) {
        let row = &mut self.rows[popped.row as usize];
        row.shield = shield.or(row.shield);
        self.advance(field, popped);
    }

    /// Queues the next live pair in the row of `popped`.
    fn advance(&mut self, field: &Field, popped: Pair) {
        let row = &mut self.rows[popped.row as usize];
        loop {
            while let Some((dist, id2, obj2)) = row.batch.pop() {
                if field.is_alive(obj2) && !row.is_blocked(field, obj2) {
                    self.heads.push(Pair { dist, id2, obj2, ..popped });
                    return;
                }
            }
            if row.exhausted {
                return;
            }
            row.refill(field, popped.obj1);
        }
    }
}

impl Row {
    fn is_blocked(&self, field: &Field, obj2: u32) -> bool {
        self.shield.as_ref().is_some_and(|s| field.is_shielded(s, &self.bbox, obj2))
    }

    fn refill(&mut self, field: &Field, obj1: u32) {
        let k = self.batch_size;
        self.batch_size = (k * 4).min(MAX_BATCH);
        let batch = &mut self.batch;
        let last = self.last;
        // Largest dist worth keeping once k candidates are known.
        let mut limit = f64::INFINITY;
        let mut dropped = false;
        field.for_each_partner(obj1, &self.bbox, self.shield.as_ref(), |dist, id2, obj2| {
            let entry = (dist, id2, obj2);
            if by_key(&entry, &last).is_le() {
                return limit;
            }
            batch.push(entry);
            if batch.len() == 2 * k {
                batch.select_nth_unstable_by(k - 1, by_key);
                batch.truncate(k);
                limit = batch[k - 1].0;
                dropped = true;
            }
            limit
        });
        batch.sort_unstable_by(|a, b| by_key(b, a));
        if batch.len() > k {
            batch.drain(..batch.len() - k);
            dropped = true;
        }
        self.exhausted = !dropped;
        if let Some(largest) = batch.first() {
            self.last = *largest;
        }
    }
}
