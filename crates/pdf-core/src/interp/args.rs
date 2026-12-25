//! Taking operands off the argument stack.
use super::Device;
use super::convert::safe_float;
use super::env::Env;
use super::exec::Interp;
use crate::num::Num;
use crate::object::Obj;

impl<E: Env, D: Device<E::Font>> Interp<'_, '_, E, D> {
    pub fn drop_args(&mut self, n: usize) {
        for _ in 0..n {
            // Spares numbers the call into drop.
            if let Some(Obj::Int(_) | Obj::Real(_)) = self.args.pop() {}
        }
    }

    pub fn pop<const N: usize>(&mut self) -> Option<[Obj; N]> {
        let Some(base) = self.args.len().checked_sub(N) else {
            self.args.clear();
            return None;
        };
        let mut drained = self.args.drain(base..);
        Some(std::array::from_fn(|_| drained.next().unwrap_or(Obj::Null)))
    }

    /// Operands of an operator that ignores the call unless all are valid floats.
    #[inline]
    pub fn pop_nums<const N: usize>(&mut self) -> Option<[Num; N]> {
        let mut nums = [Num::ZERO; N];
        let mut valid = true;
        for slot in nums.iter_mut().rev() {
            let value = match self.args.pop() {
                Some(Obj::Real(r)) => Some(r),
                Some(Obj::Int(i)) => Some(i as f64),
                Some(other) => safe_float(&other),
                None => None,
            };
            valid &= value.is_some();
            *slot = Num::float(value.unwrap_or(0.0));
        }
        valid.then_some(nums)
    }

    #[inline]
    pub fn pop_floats<const N: usize>(&mut self) -> Option<[Option<f64>; N]> {
        let base = self.args.len().saturating_sub(N);
        let args: Option<&[Obj; N]> = self.args[base..].try_into().ok();
        let floats = args.map(|a| std::array::from_fn(|i| safe_float(&a[i])));
        self.args.truncate(base);
        floats
    }
}
