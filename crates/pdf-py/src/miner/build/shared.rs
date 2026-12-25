//! One Python object for equal numbers close together: most of a character's fourteen numbers
//! repeat its neighbour's, and a float takes 32 bytes.
use super::{Any, untracked};
use crate::objects::num_to_py;
use pdf_core::num::Num;
use pyo3::prelude::*;
use pyo3::types::PyTuple;

const SLOT_BITS: u32 = 10;

#[derive(Clone)]
struct Slot<'py> {
    bits: u64,
    int: bool,
    reusable: bool,
    value: Any<'py>,
}

pub struct Numbers<'py> {
    py: Python<'py>,
    slots: Box<[Slot<'py>]>,
}

impl<'py> Numbers<'py> {
    pub fn new(py: Python<'py>) -> Self {
        let empty = Slot { bits: 0, int: false, reusable: false, value: py.None().into_bound(py) };
        Numbers { py, slots: vec![empty; 1 << SLOT_BITS].into_boxed_slice() }
    }

    #[inline]
    pub fn get(&mut self, n: Num) -> &Any<'py> {
        let bits = n.v.to_bits();
        let index = bits.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - SLOT_BITS);
        let slot = &mut self.slots[index as usize];
        if slot.bits != bits || slot.int != n.int || !slot.reusable {
            // Containers compare NaN by identity, so a shared one would make them equal.
            let reusable = !n.v.is_nan();
            *slot = Slot { bits, int: n.int, reusable, value: num_to_py(self.py, n) };
        }
        &slot.value
    }

    pub fn tuple(&mut self, nums: &[Num]) -> PyResult<Any<'py>> {
        let py = self.py;
        let nums = nums.iter().map(|n| self.get(*n).clone());
        Ok(untracked(PyTuple::new(py, nums)?).into_any())
    }
}
