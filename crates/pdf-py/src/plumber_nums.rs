//! Numbers and tuples for dicts made in bulk. Equal numbers share one Python object where that
//! saves an allocation.
use crate::objects::num_to_py;
use pdf_core::num::Num;
use pyo3::ffi;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyString, PyTuple};

type Any<'py> = Bound<'py, PyAny>;

/// Equal to nothing, itself included.
pub const UNSET: Num = Num::float(f64::NAN);

#[inline]
pub fn same(a: Num, b: Num) -> bool {
    a == b && a.int == b.int && a.v.to_bits() == b.v.to_bits()
}

/// The numbers of a dict that is reused as the template of the next one.
pub struct Numbers<'py, const N: usize> {
    keys: [Bound<'py, PyString>; N],
    last: [Num; N],
}

impl<'py, const N: usize> Numbers<'py, N> {
    pub fn new(py: Python<'py>, keys: [&str; N]) -> Self {
        Numbers { keys: keys.map(|key| PyString::intern(py, key)), last: [UNSET; N] }
    }

    pub fn set(&mut self, d: &Bound<'py, PyDict>, new: [Num; N]) -> PyResult<()> {
        for ((last, new), key) in self.last.iter_mut().zip(new).zip(&self.keys) {
            if !same(*last, new) {
                d.set_item(key, num_to_py(key.py(), new))?;
                *last = new;
            }
        }
        Ok(())
    }
}

const SLOTS: usize = 512;

/// Recently made numbers: the points of a path come up twice and share coordinates.
pub struct NumCache<'py>(Vec<Option<(Num, Any<'py>)>>);

impl<'py> NumCache<'py> {
    pub fn new() -> Self {
        NumCache(std::iter::repeat_with(|| None).take(SLOTS).collect())
    }

    pub fn get(&mut self, py: Python<'py>, n: Num) -> Any<'py> {
        let hash = n.v.to_bits().wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 55;
        let slot = &mut self.0[hash as usize % SLOTS];
        match slot {
            Some((known, value)) if same(*known, n) => value.clone(),
            _ => slot.insert((n, num_to_py(py, n))).1.clone(),
        }
    }
}

/// `PyTuple::new` for numbers, strings and tuples from this function only. While the collector
/// tracks a tuple, it also has to track, and visit again and again, every dict that holds it.
pub fn atomic_tuple<'py, T: IntoPyObject<'py>>(
    py: Python<'py>,
    items: impl ExactSizeIterator<Item = T>,
) -> PyResult<Any<'py>> {
    let tuple = PyTuple::new(py, items)?;
    // SAFETY: a live tuple that can be in no cycle; the collector itself untracks these.
    unsafe { ffi::PyObject_GC_UnTrack(tuple.as_ptr().cast()) };
    Ok(tuple.into_any())
}
