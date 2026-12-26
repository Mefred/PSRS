//! Target-independent two-leaf affine cuts and pointwise bit routes.
//! Leaf IDs name arbitrary values, including products or effectful results.
//! A cut is a function of *independent* leaves, so aliasing them is safe.
use crate::{
    mask,
    work::{Kind::*, Work},
    Quotient,
};

pub(crate) const EMPTY: usize = usize::MAX;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Linear {
    pub roots: [usize; 2],
    pub k: [u64; 3], // two coefficients and the offset
}
impl Linear {
    pub fn leaf(i: usize) -> Self {
        Self {
            roots: [i, EMPTY],
            k: [1, 0, 0],
        }
    }
    pub fn constant(c: u64) -> Self {
        Self {
            roots: [EMPTY; 2],
            k: [0, 0, c],
        }
    }
    pub fn scale(mut self, s: u64) -> Self {
        self.k = self.k.map(|k| k.wrapping_mul(s));
        self
    }
    pub fn plus(mut self, r: Self) -> Option<Self> {
        self.k[2] = self.k[2].wrapping_add(r.k[2]);
        for j in 0..2 {
            if r.k[j] == 0 {
                continue;
            }
            let i = self
                .roots
                .iter()
                .position(|&x| x == r.roots[j])
                .or_else(|| self.k[..2].iter().position(|&x| x == 0))?;
            self.roots[i] = r.roots[j];
            self.k[i] = self.k[i].wrapping_add(r.k[j]);
        }
        Some(self)
    }
    /// Quotient all three congruences by the same non-injective suffix.
    /// Signed representatives often fit a short immediate. The verification
    /// is forward multiplication in the original demanded ring.
    pub fn residual(self, width: u32, s: u64, work: &mut Work) -> Option<Self> {
        if !work.take(Residual, 1) {
            return None;
        }
        let q = Quotient::new(width, s);
        let mut g = self;
        for v in &mut g.k {
            if !work.take(Residual, 1) {
                return None;
            }
            let c = q.solve(*v)?;
            *v = if c.fixed_bits == 0 {
                0
            } else {
                let shift = 64 - c.fixed_bits;
                (((c.base << shift) as i64) >> shift) as u64
            };
        }
        if !work.take(Verify, 3) {
            return None;
        }
        assert!((0..3).all(|i| (g.k[i].wrapping_mul(s) ^ self.k[i]) & mask(width) == 0));
        Some(g)
    }
    pub fn common_shift(self) -> u32 {
        (self.k[0] | self.k[1] | self.k[2]).trailing_zeros().min(63)
    }
}

/// Parallel truth tables for 64 independent one-bit functions.
/// A bit can be a constant, identity, or complement of its input.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Route {
    pub root: usize,
    pub zero: u64,
    pub one: u64,
}
impl Route {
    pub fn leaf(i: usize) -> Self {
        Self {
            root: i,
            zero: 0,
            one: u64::MAX,
        }
    }
    pub fn constant(c: u64) -> Self {
        Self {
            root: EMPTY,
            zero: c,
            one: c,
        }
    }
    pub fn combine(self, r: Self, op: fn(u64, u64) -> u64) -> Option<Self> {
        if self.root != r.root && self.root != EMPTY && r.root != EMPTY {
            return None;
        }
        Some(Self {
            root: self.root.min(r.root),
            zero: op(self.zero, r.zero),
            one: op(self.one, r.one),
        })
    }
    pub fn masks(self, work: &mut Work) -> Option<(u64, u64)> {
        if !work.take(Residual, 1) {
            return None;
        }
        let keep = self.zero ^ self.one;
        let flip = self.zero;
        if !work.take(Verify, 2) {
            return None;
        }
        assert_eq!((flip, keep ^ flip), (self.zero, self.one));
        Some((keep, flip))
    }
}
