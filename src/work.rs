//! Deterministic work units. Charge before performing the operation. A failed
//! reservation is sticky, including when some units remain. No partial result
//! from a failed reservation may replace the incumbent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// Only relative to the explicitly documented grammar and observations.
    Optimal,
    Infeasible,
    Heuristic,
    Exhausted,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub enum Kind {
    Expand,
    Generate,
    Residual,
    Translate,
    Verify,
    Memo,
    Bound,
    Lower,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Work {
    limit: usize,
    used: usize,
    counts: [usize; 8],
    failed: bool,
}
impl Work {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            used: 0,
            counts: [0; 8],
            failed: false,
        }
    }
    pub fn used(&self) -> usize {
        self.used
    }
    pub fn remaining(&self) -> usize {
        self.limit - self.used
    }
    pub fn count(&self, k: Kind) -> usize {
        self.counts[k as usize]
    }
    pub fn exhausted(&self) -> bool {
        self.failed
    }
    pub(crate) fn take(&mut self, k: Kind, n: usize) -> bool {
        if self.failed || n > self.remaining() {
            self.failed = true;
            return false;
        }
        self.used += n;
        self.counts[k as usize] += n;
        true
    }
}
