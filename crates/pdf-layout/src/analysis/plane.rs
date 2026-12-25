//! utils.Plane without its grid.
//!
//! `Plane.find` walks the query's grid cells row by row and yields each object the first time it
//! meets it; a cell lists its objects in insertion order. So an object is met in the first cell
//! shared by its own cell range and the query's, and the result is ordered by
//! (cell row, cell column, insertion order). Cell ranges alone therefore reproduce it.

const GRID: f64 = 50.0;

/// Half-open cell ranges covered by a bbox; all zero when it covers none.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Cells {
    pub x0: i64,
    pub x1: i64,
    pub y0: i64,
    pub y1: i64,
}

impl Cells {
    /// `Plane._getrange`. The plane is finite, which bounds every value cast here.
    pub fn new(plane: &[f64; 4], b: &[f64; 4]) -> Cells {
        if b[2] <= plane[0] || plane[2] <= b[0] || b[3] <= plane[1] || plane[3] <= b[1] {
            return Cells::default();
        }
        let (x0, x1) = drange(plane[0].max(b[0]), plane[2].min(b[2]));
        let (y0, y1) = drange(plane[1].max(b[1]), plane[3].min(b[3]));
        if x0 >= x1 || y0 >= y1 {
            return Cells::default();
        }
        Cells { x0, x1, y0, y1 }
    }

    #[inline]
    pub fn meets(&self, o: &Cells) -> bool {
        self.x0.max(o.x0) < self.x1.min(o.x1) && self.y0.max(o.y0) < self.y1.min(o.y1)
    }
}

/// Truncates towards zero before the floor division, as `int(v) // d` does.
fn drange(v0: f64, v1: f64) -> (i64, i64) {
    let cell = |v: f64| (v as i64).div_euclid(GRID as i64);
    (cell(v0), cell(v1 + GRID))
}

/// The strict overlap test at the end of `Plane.find`.
#[inline(always)]
pub(super) fn overlaps(o: &[f64; 4], q: &[f64; 4]) -> bool {
    !(o[2] <= q[0] || q[2] <= o[0] || o[3] <= q[1] || q[3] <= o[1])
}

/// Immutable plane with ordered `find`, bucketed by cell row.
pub(super) struct Plane<'a> {
    bbox: [f64; 4],
    objs: &'a [[f64; 4]],
    cells: Vec<Cells>,
    first_row: i64,
    /// `ids[starts[r]..starts[r + 1]]` are the objects in row `first_row + r`, in order.
    starts: Vec<u32>,
    ids: Vec<u32>,
}

impl<'a> Plane<'a> {
    pub fn new(bbox: [f64; 4], objs: &'a [[f64; 4]]) -> Plane<'a> {
        let cells: Vec<Cells> = objs.iter().map(|o| Cells::new(&bbox, o)).collect();
        let used = || cells.iter().filter(|c| c.y0 < c.y1);
        let first_row = used().map(|c| c.y0).min().unwrap_or(0);
        let last_row = used().map(|c| c.y1).max().unwrap_or(0);
        let mut plane =
            Plane { bbox, objs, first_row, starts: Vec::new(), ids: Vec::new(), cells: Vec::new() };
        // Huge planes would need huge tables; without them `find` scans every object.
        let budget = 1024 + 64 * objs.len() as i128;
        let entries: i128 = used().map(|c| (c.y1 - c.y0) as i128).sum();
        let rows = last_row as i128 - first_row as i128;
        if entries <= budget && rows <= budget {
            let mut starts = vec![0u32; rows as usize + 1];
            for c in used() {
                for row in c.y0..c.y1 {
                    starts[(row - first_row) as usize + 1] += 1;
                }
            }
            for r in 1..starts.len() {
                starts[r] += starts[r - 1];
            }
            let mut next = starts.clone();
            plane.ids = vec![0; entries as usize];
            for (i, c) in cells.iter().enumerate() {
                for row in c.y0..c.y1 {
                    let slot = &mut next[(row - first_row) as usize];
                    plane.ids[*slot as usize] = i as u32;
                    *slot += 1;
                }
            }
            plane.starts = starts;
        }
        plane.cells = cells;
        plane
    }

    /// Objects found in `q` that satisfy `keep`, in `Plane.find` order.
    pub fn find(&self, q: &[f64; 4], keep: impl Fn(usize) -> bool, out: &mut Vec<u32>) {
        out.clear();
        let qc = Cells::new(&self.bbox, q);
        let hit = |i: u32| {
            let i = i as usize;
            self.cells[i].meets(&qc) && overlaps(&self.objs[i], q) && keep(i)
        };
        let column = |i: &u32| self.cells[*i as usize].x0.max(qc.x0);
        let row_of = |i: &u32| self.cells[*i as usize].y0.max(qc.y0);
        if self.starts.is_empty() {
            out.extend((0..self.objs.len() as u32).filter(|&i| hit(i)));
            out.sort_by_key(|i| (row_of(i), column(i)));
            return;
        }
        let rows = self.starts.len() as i64 - 1;
        for r in (qc.y0 - self.first_row).max(0)..(qc.y1 - self.first_row).min(rows) {
            let range = self.starts[r as usize] as usize..self.starts[r as usize + 1] as usize;
            let row_start = out.len();
            let row = r + self.first_row;
            out.extend(self.ids[range].iter().filter(|i| row_of(i) == row && hit(**i)));
            out[row_start..].sort_by_key(column);
        }
    }
}
