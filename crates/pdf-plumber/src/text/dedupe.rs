//! dedupe_chars.
use super::cluster::Clusterer;
use crate::chars::{PChar, check_chars, check_nums};
use pdf_core::error::Result;
use pdf_core::num::Num;
use rustc_hash::FxHashMap;

/// Indices of the kept chars in input order; `extra` carries the extra_attrs grouping.
///
/// The original's sort by (upright, text, extras) only serves its groupby: group order cannot
/// reach the output, which is re-sorted by input position.
pub fn dedupe_chars(chars: &[PChar], tolerance: Num) -> Result<Vec<u32>> {
    check_chars(chars)?;
    check_nums(&[tolerance])?;
    let mut group_of: FxHashMap<(&str, bool, u32), u32> = FxHashMap::default();
    let mut groups: Vec<Vec<u32>> = Vec::new();
    for (i, c) in chars.iter().enumerate() {
        let group = *group_of.entry((&c.text, c.upright, c.extra)).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() as u32 - 1
        });
        groups[group as usize].push(i as u32);
    }

    let doctop = |i: u32| chars[i as usize].doctop.v;
    let x0 = |i: u32| chars[i as usize].x0.v;
    let mut keep = Vec::with_capacity(chars.len());
    let (mut by_y, mut by_x) = (Clusterer::default(), Clusterer::default());
    for group in &groups {
        for y_cluster in by_y.run(group, doctop, tolerance.v, false).iter() {
            for x_cluster in by_x.run(y_cluster, x0, tolerance.v, false).iter() {
                // First minimum, like `sorted(...)[0]`.
                keep.extend(x_cluster.iter().copied().reduce(|best, i| {
                    if (doctop(i), x0(i)) < (doctop(best), x0(best)) { i } else { best }
                }));
            }
        }
    }
    keep.sort_unstable();
    Ok(keep)
}
