//! utils/clustering.py.
use pdf_core::num::Num;

/// `cluster_objects`: groups of indices into `keys`. The caller rules out NaN keys, whose
/// grouping in Python depends on object identity; here each lands in a group of its own.
pub fn cluster_indices(keys: &[Num], tolerance: Num, preserve_order: bool) -> Vec<Vec<u32>> {
    let mut clusterer = Clusterer::default();
    let items: Vec<u32> = (0..keys.len() as u32).collect();
    let key = |i: u32| keys[i as usize].v;
    clusterer.run(&items, key, tolerance.v, preserve_order).iter().map(<[u32]>::to_vec).collect()
}

/// Groups stored back to back: group `g` is `order[ends[g - 1]..ends[g]]`.
#[derive(Default)]
pub(super) struct Clusters {
    order: Vec<u32>,
    ends: Vec<u32>,
}

impl Clusters {
    pub fn iter(&self) -> impl Iterator<Item = &[u32]> {
        let mut start = 0;
        self.ends.iter().map(move |&end| {
            let group = &self.order[start..end as usize];
            start = end as usize;
            group
        })
    }
}

/// `cluster_objects` with reusable buffers. Adjacent items with equal keys are handled as one
/// run, so only the distinct positions of a page get sorted.
#[derive(Default)]
pub(super) struct Clusterer {
    /// (key, run number), sorted by key
    sorted: Vec<(f64, u32)>,
    /// First item of each run.
    starts: Vec<u32>,
    /// Cluster number of each run.
    ids: Vec<u32>,
    out: Clusters,
}

impl Clusterer {
    pub fn run(
        &mut self,
        items: &[u32],
        key: impl Fn(u32) -> f64,
        tolerance: f64,
        preserve_order: bool,
    ) -> &Clusters {
        self.find_runs(items, key);
        let count = self.number_runs(tolerance);
        self.out.order.clear();
        self.out.ends.clear();
        if preserve_order {
            self.emit_in_order(items);
        } else {
            self.emit_by_cluster(items, count);
        }
        &self.out
    }

    fn find_runs(&mut self, items: &[u32], key: impl Fn(u32) -> f64) {
        self.sorted.clear();
        self.starts.clear();
        let mut last = f64::NAN;
        for (pos, &item) in items.iter().enumerate() {
            let k = key(item);
            if k != last {
                self.sorted.push((k, self.starts.len() as u32));
                self.starts.push(pos as u32);
                last = k;
            }
        }
    }

    /// `make_cluster_dict`; returns the number of clusters.
    fn number_runs(&mut self, tolerance: f64) -> usize {
        self.sorted.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        self.ids.clear();
        self.ids.resize(self.sorted.len(), 0);
        let mut id = 0;
        let Some(&(mut last, _)) = self.sorted.first() else {
            return 0;
        };
        // The first run keeps the 0 it was initialised with.
        for &(k, run) in &self.sorted[1..] {
            // Equal values share a cluster even under a negative tolerance: Python dedupes first.
            if !(k == last || k <= last + tolerance) {
                id += 1;
            }
            self.ids[run as usize] = id;
            last = k;
        }
        id as usize + 1
    }

    fn run_end(&self, run: usize, len: usize) -> usize {
        self.starts.get(run + 1).map_or(len, |&s| s as usize)
    }

    fn emit_in_order(&mut self, items: &[u32]) {
        self.out.order.extend_from_slice(items);
        for run in 0..self.ids.len() {
            if self.ids.get(run + 1) != Some(&self.ids[run]) {
                self.out.ends.push(self.run_end(run, items.len()) as u32);
            }
        }
    }

    /// Counting sort of the runs by cluster number, keeping the input order inside a cluster.
    fn emit_by_cluster(&mut self, items: &[u32], count: usize) {
        self.out.order.resize(items.len(), 0);
        self.out.ends.resize(count, 0);
        for run in 0..self.ids.len() {
            let len = self.run_end(run, items.len()) - self.starts[run] as usize;
            self.out.ends[self.ids[run] as usize] += len as u32;
        }
        let mut start = 0;
        for end in &mut self.out.ends {
            start += std::mem::replace(end, start);
        }
        for run in 0..self.ids.len() {
            let source = self.starts[run] as usize..self.run_end(run, items.len());
            let next = &mut self.out.ends[self.ids[run] as usize];
            let at = *next as usize;
            *next += source.len() as u32;
            self.out.order[at..at + source.len()].copy_from_slice(&items[source]);
        }
    }
}
