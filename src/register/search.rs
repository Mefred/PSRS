//! Five-register backward synthesis. A state may dominate another only
//! when it has both a no-larger byte cost and at least as much depth left.
use super::{eliminate_dead, Demand, Op, N};
use crate::work::{Kind::*, Work};
const DEPTH: usize = 16;
struct Search<'a> {
    target: Demand,
    best: Vec<Op>,
    cost: usize,
    seen: [Option<(Demand, usize, usize)>; 128],
    work: &'a mut Work,
}
fn slot(d: Demand) -> usize {
    (d.coeff
        .iter()
        .fold(d.constant, |x, &v| x.rotate_left(5).wrapping_add(v))
        .wrapping_mul(0x9e3779b9)
        >> 25) as usize
}
impl Search<'_> {
    fn complete(&mut self, d: Demand, op: Op, path: &[Op], used: usize) {
        if !self.work.take(Lower, 1) || !self.work.take(Bound, 1) {
            return;
        }
        let size = used + op.bytes().len();
        if size < self.cost
            && self.work.take(Verify, 1)
            && d.before(op) == self.target
            && self.work.take(Translate, path.len() + 1)
        {
            self.cost = size;
            self.best = std::iter::once(op)
                .chain(path.iter().rev().copied())
                .collect()
        }
    }
    fn visit(&mut self, d: Demand, p: &[Op], path: &mut Vec<Op>, used: usize) {
        if !self.work.take(Expand, 1) {
            return;
        }
        if d == self.target {
            if used < self.cost && self.work.take(Verify, path.len()) {
                self.cost = used;
                self.best = path.iter().rev().copied().collect();
            }
            return;
        }
        if !self.work.take(Bound, 1) || used + 2 >= self.cost || path.len() == DEPTH {
            return;
        }
        if !self.work.take(Memo, 1) {
            return;
        }
        let index = slot(d);
        if self.seen[index]
            .is_some_and(|(key, old, len)| key == d && old <= used && len <= path.len())
        {
            return;
        }
        // Direct multiplicative and constant completions.
        for r in 0..N {
            if !self.work.take(Generate, 1) {
                return;
            }
            if d.coeff[r] == 0 {
                continue;
            }
            for imm in [false, true] {
                if !self.work.take(Residual, 1) {
                    return;
                }
                let a = if imm {
                    self.target.constant.wrapping_sub(d.constant)
                } else {
                    self.target.coeff[r]
                };
                if let Some(k) = crate::preimage(32, d.coeff[r] as u64, a as u64) {
                    let op = if imm {
                        Op::Imm(r, k.base as u32)
                    } else {
                        Op::Mul(r, k.base as u32)
                    };
                    self.complete(d, op, path, used);
                }
            }
        }
        if path.is_empty() {
            // Subtract a unit base and read the one remaining nonzero
            // coefficient as the SIB index/scale. Includes base == index.
            for base in 0..N {
                if !self.work.take(Generate, N) {
                    return;
                }
                let mut row = self.target.coeff;
                if row[base] == 0 {
                    continue;
                }
                row[base] -= 1;
                if let Some(i) = row.iter().position(|&k| k != 0) {
                    let k = row[i];
                    if k.is_power_of_two() && k <= 8 {
                        self.complete(
                            d,
                            Op::Lea(0, base, i, k.trailing_zeros() as u8, self.target.constant),
                            path,
                            used,
                        )
                    }
                } else {
                    self.complete(d, Op::Mov(0, base), path, used)
                }
            }
        }
        // Generate lazily. The caller's program can be much larger than
        // the remaining work allowance.
        let ops = (0..N)
            .flat_map(|dst| {
                (0..N).flat_map(move |src| {
                    [
                        Op::Mov(dst, src),
                        Op::Add(dst, src),
                        Op::Sub(dst, src),
                        Op::Lea(dst, dst, src, 0, 0),
                        Op::Lea(dst, dst, src, 1, 0),
                        Op::Lea(dst, dst, src, 2, 0),
                        Op::Lea(dst, dst, src, 3, 0),
                    ]
                })
            })
            .chain(p.iter().copied());
        for op in ops {
            if !self.work.take(Generate, 1)
                || !self.work.take(Lower, 1)
                || !self.work.take(Bound, 1)
            {
                return;
            }
            let cost = used + op.bytes().len();
            if cost >= self.cost {
                continue;
            }
            if !self.work.take(Residual, 1) {
                return;
            }
            let next = d.before(op);
            if next != d {
                path.push(op);
                self.visit(next, p, path, cost);
                path.pop();
                if self.work.exhausted() {
                    return;
                }
            }
        }
        if self.work.take(Memo, 1) {
            self.seen[index] = Some((d, used, path.len()))
        }
    }
}
pub(super) fn synth(p: &[Op], work: &mut Work) -> Vec<Op> {
    let exit = Demand {
        coeff: [1, 0, 0, 0, 0],
        constant: 0,
    };
    let target = p.iter().rev().fold(exit, |d, &o| d.before(o));
    let best = eliminate_dead(p);
    if target == exit {
        return Vec::new();
    }
    let cost = best.iter().map(|o| o.bytes().len()).sum();
    let mut s = Search {
        target,
        best,
        cost,
        seen: [None; 128],
        work,
    };
    s.visit(exit, p, &mut Vec::new(), 0);
    assert_eq!(s.best.iter().rev().fold(exit, |d, &o| d.before(o)), target);
    s.best
}
