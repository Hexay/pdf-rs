//! Live text boxes and groups during group_textboxes, as columns for fast scans.
use super::plane::{Cells, overlaps};
use super::{pick_max, pick_min};

const BLOCK: usize = 64;
const MIN_COMPACT: usize = 32;
/// Up to here `v + 50` keeps enough precision for exact cell numbers.
const MAX_EXACT: f64 = 1e15;

/// An object known to block pairs of one owner.
///
/// It blocks every pair whose union it overlaps, for as long as both partners live: if the
/// object is merged, the new group covers it. Overlapping boxes also share a grid cell, as long as
/// coordinates are not negative (`int()` rounds those up) and both meet the plane.
#[derive(Clone, Copy)]
pub(super) struct Shield {
    seq: u32,
    bbox: [f64; 4],
}

/// Objects are numbered by insertion (`seq`): boxes first, then groups as they are formed.
pub(super) struct Field {
    plane: [f64; 4],
    n_boxes: u32,
    seq: Vec<u32>,
    id: Vec<u32>,
    cells: Vec<Cells>,
    /// Bbox columns. Removed objects get x0 = x1 = inf: never overlapping, infinitely distant.
    edges: [Vec<f64>; 4],
    area: Vec<f64>,
    removed: usize,
    /// By seq.
    alive: Vec<bool>,
}

fn union(a: &[f64; 4], b: &[f64; 4]) -> [f64; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

pub(super) fn area(b: &[f64; 4]) -> f64 {
    (b[2] - b[0]) * (b[3] - b[1])
}

impl Field {
    pub fn new(plane: [f64; 4], n_boxes: usize) -> Field {
        let column = || Vec::with_capacity(n_boxes);
        Field {
            plane,
            n_boxes: n_boxes as u32,
            seq: Vec::with_capacity(n_boxes),
            id: Vec::with_capacity(n_boxes),
            cells: Vec::with_capacity(n_boxes),
            edges: [column(), column(), column(), column()],
            area: column(),
            removed: 0,
            alive: Vec::with_capacity(2 * n_boxes),
        }
    }

    /// Adds the object with the next seq.
    pub fn push(&mut self, id: u32, bbox: &[f64; 4]) {
        self.seq.push(self.alive.len() as u32);
        self.id.push(id);
        self.cells.push(Cells::new(&self.plane, bbox));
        for (column, v) in self.edges.iter_mut().zip(bbox) {
            column.push(*v);
        }
        self.area.push(area(bbox));
        self.alive.push(true);
    }

    pub fn next_seq(&self) -> u32 {
        self.alive.len() as u32
    }

    pub fn is_alive(&self, seq: u32) -> bool {
        self.alive[seq as usize]
    }

    pub fn alive_seqs(&self) -> impl Iterator<Item = u32> + '_ {
        self.seq.iter().copied().filter(|&s| self.is_alive(s))
    }

    pub fn remove(&mut self, seq: u32) {
        self.alive[seq as usize] = false;
        if let Ok(pos) = self.seq.binary_search(&seq) {
            self.edges[0][pos] = f64::INFINITY;
            self.edges[2][pos] = f64::INFINITY;
            self.area[pos] = 0.0;
            self.removed += 1;
        }
        if self.removed * 2 > self.seq.len() && self.seq.len() > MIN_COMPACT {
            self.compact();
        }
    }

    fn compact(&mut self) {
        let mut to = 0;
        for from in 0..self.seq.len() {
            if self.alive[self.seq[from] as usize] {
                self.seq[to] = self.seq[from];
                self.id[to] = self.id[from];
                self.cells[to] = self.cells[from];
                self.area[to] = self.area[from];
                for column in &mut self.edges {
                    column[to] = column[from];
                }
                to += 1;
            }
        }
        self.seq.truncate(to);
        self.id.truncate(to);
        self.cells.truncate(to);
        self.area.truncate(to);
        for column in &mut self.edges {
            column.truncate(to);
        }
        self.removed = 0;
    }

    /// Calls `visit(dist(owner, other), id, seq)` for each live partner whose pair `owner` owns and
    /// `shield` does not block: a box owns its pairs with later boxes, a group those with
    /// everything older than itself. `visit` returns the largest dist it still wants to see, and
    /// some larger ones are left out.
    pub fn for_each_partner(
        &self,
        owner: u32,
        bbox: &[f64; 4],
        shield: Option<&Shield>,
        mut visit: impl FnMut(f64, u32, u32) -> f64,
    ) {
        let at = |s: u32| self.seq.partition_point(|&x| x < s);
        let (start, end) = if owner < self.n_boxes {
            (at(owner + 1), at(self.n_boxes))
        } else {
            (0, at(owner))
        };
        let own_area = area(bbox);
        // Without a shield, this one overlaps nothing.
        let cover = shield.map_or([f64::INFINITY; 4], |s| s.bbox);
        let spared = shield.and_then(|s| self.seq.binary_search(&s.seq).ok());
        let [x0, y0, x1, y1] = &self.edges;
        let mut dist = [0.0f64; BLOCK];
        let mut limit = f64::INFINITY;
        let mut from = start;
        while from < end {
            let to = end.min(from + BLOCK);
            let len = to - from;
            let (x0, y0) = (&x0[from..to], &y0[from..to]);
            let (x1, y1) = (&x1[from..to], &y1[from..to]);
            let areas = &self.area[from..to];
            for i in 0..len {
                let (qx0, qy0) = (pick_min(bbox[0], x0[i]), pick_min(bbox[1], y0[i]));
                let (qx1, qy1) = (pick_max(bbox[2], x1[i]), pick_max(bbox[3], y1[i]));
                let d = (qx1 - qx0) * (qy1 - qy0) - own_area - areas[i];
                let blocked =
                    (cover[2] > qx0) & (qx1 > cover[0]) & (cover[3] > qy0) & (qy1 > cover[1]);
                dist[i] = if blocked { f64::INFINITY } else { d };
            }
            if let Some(i) = spared.and_then(|i| i.checked_sub(from)).filter(|&i| i < len) {
                let q = union(bbox, &[x0[i], y0[i], x1[i], y1[i]]);
                dist[i] = area(&q) - own_area - areas[i];
            }
            if dist[..len].iter().fold(false, |any, &d| any | (d <= limit)) {
                for (i, &d) in dist[..len].iter().enumerate() {
                    if d <= limit && d < f64::INFINITY {
                        limit = visit(d, self.id[from + i], self.seq[from + i]);
                    }
                }
            }
            from = to;
        }
    }

    /// `isany`: position of some third object that `Plane.find` would return for the union of a
    /// and b.
    pub fn blocker(
        &self,
        (a, abox): (u32, &[f64; 4]),
        (b, bbox): (u32, &[f64; 4]),
    ) -> Option<usize> {
        let query = union(abox, bbox);
        let cells = Cells::new(&self.plane, &query);
        let blocks = |i: usize| {
            let seq = self.seq[i];
            overlaps(&self.rect(i), &query) && seq != a && seq != b && self.cells[i].meets(&cells)
        };
        let [x0, y0, x1, y1] = &self.edges;
        let mut from = 0;
        while from < self.seq.len() {
            let to = self.seq.len().min(from + BLOCK);
            let (x0, y0) = (&x0[from..to], &y0[from..to]);
            let (x1, y1) = (&x1[from..to], &y1[from..to]);
            let mut hits = 0u32;
            for i in 0..to - from {
                hits += ((x1[i] > query[0])
                    & (query[2] > x0[i])
                    & (y1[i] > query[1])
                    & (query[3] > y0[i])) as u32;
            }
            if hits > 0
                && let Some(i) = (from..to).find(|&i| blocks(i))
            {
                return Some(i);
            }
            from = to;
        }
        None
    }

    /// Turns the `blocker` at `pos` into a shield for the pairs owned by the object at `owner`,
    /// unless cell rounding could make `Plane.find` miss it, see `Shield`.
    pub fn shield(&self, pos: usize, owner: &[f64; 4]) -> Option<Shield> {
        let [x0, y0, x1, y1] = self.plane;
        let exact_cells = x0 >= 0.0 && y0 >= 0.0 && x1 <= MAX_EXACT && y1 <= MAX_EXACT;
        (exact_cells && overlaps(owner, &self.plane))
            .then(|| Shield { seq: self.seq[pos], bbox: self.rect(pos) })
    }

    /// Whether the shield blocks the pair of `owner` and the live object `seq`.
    pub fn is_shielded(&self, shield: &Shield, owner: &[f64; 4], seq: u32) -> bool {
        seq != shield.seq
            && self
                .seq
                .binary_search(&seq)
                .is_ok_and(|i| overlaps(&shield.bbox, &union(owner, &self.rect(i))))
    }

    fn rect(&self, i: usize) -> [f64; 4] {
        [self.edges[0][i], self.edges[1][i], self.edges[2][i], self.edges[3][i]]
    }
}

