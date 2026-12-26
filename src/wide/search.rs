//! Shared work ledger for standalone full-width expressions.
use super::{
    compile_routing, compose_routing, direct6, routing_residual, Affine, Affine2, Bit, Compilation,
    CompileError, Expression, Op,
};
use crate::{
    work::{Kind::*, Outcome, Work},
    Quotient,
};

type Row = [u64; 7];
fn affine_row(f: Affine) -> Row {
    [f.a, 0, 0, 0, 0, 0, f.b]
}
fn pair_row(f: Affine2) -> Row {
    [f.x, f.y, 0, 0, 0, 0, f.c]
}

/// Generate one suffix at a time. Never allocate a candidate set when the
/// budget is zero. The first quotient removes all common trailing zero bits.
fn visit(f: Row, tail: &[u8], depth: u8, base: usize, best: &mut Vec<u8>, w: &mut Work) {
    if depth == 0 || !w.take(Expand, 1) || !w.take(Bound, 1) || tail.len() + 5 >= best.len() {
        return;
    }
    if !w.take(Generate, 7) {
        return;
    }
    let shift = f.iter().fold(0, |v, &k| v | k).trailing_zeros().min(63) as u8;
    let derived = f[..6]
        .iter()
        .copied()
        .find(|&v| v > 1 && i32::try_from(v as i64).is_ok());
    const ODD: [i32; 14] = [3, 5, 7, 9, 11, 13, 17, 23, 31, 63, 127, -3, -5, -7];
    for i in 0..(23 + shift.saturating_sub(1) as usize) {
        if !w.take(Generate, 1) {
            return;
        }
        let op = match i {
            0 if shift != 0 => Op::Shift(shift),
            1 if derived.is_some() => Op::Mul(derived.unwrap() as i32),
            2 => Op::Neg,
            3 => Op::Not,
            4 if f[6] != 0 && i32::try_from(f[6] as i64).is_ok() => Op::Add(f[6] as i32),
            5..=18 => Op::Mul(ODD[i - 5]),
            19..=22 => Op::Add([-128, -1, 1, 127][i - 19]),
            23.. => Op::Shift(shift - (i - 22) as u8),
            _ => continue,
        };
        let mut suffix = op.bytes();
        if !w.take(Bound, 1) {
            return;
        }
        if tail.len() + suffix.len() + 2 >= best.len() {
            continue;
        }
        let step = op.affine();
        if !w.take(Residual, 1) {
            return;
        }
        let q = Quotient::new(64, step.a);
        let mut g = [0; 7];
        let mut valid = true;
        for j in 0..7 {
            if !w.take(Residual, 1) {
                return;
            }
            let value = if j == 6 {
                f[j].wrapping_sub(step.b)
            } else {
                f[j]
            };
            let Some(c) = q.solve(value) else {
                valid = false;
                break;
            };
            // Choose a short signed representative when the unsigned one
            // misses an immediate class. Keep zero/positive scale factors.
            let shift = 64 - c.fixed_bits;
            let signed = (((c.base << shift) as i64) >> shift) as u64;
            g[j] = if c.base > 127 && i8::try_from(signed as i64).is_ok()
                || c.base > i32::MAX as u64 && i32::try_from(signed as i64).is_ok()
            {
                signed
            } else {
                c.base
            };
        }
        if !valid || g == f {
            continue;
        }
        if !w.take(Verify, 7) {
            return;
        }
        for j in 0..7 {
            assert_eq!(
                g[j].wrapping_mul(step.a)
                    .wrapping_add(if j == 6 { step.b } else { 0 }),
                f[j]
            );
        }
        if !w.take(Lower, 7 + tail.len()) {
            return;
        }
        suffix.extend(tail);
        let mut p = direct6(g);
        let cost = p.len();
        if cost + suffix.len() < best.len() {
            p.extend(&suffix);
            *best = p;
        }
        if cost < base {
            visit(g, &suffix, depth - 1, cost, best, w)
        }
    }
}
fn affine(f: Row, w: &mut Work) -> (Vec<u8>, usize) {
    let mut best = direct6(f);
    let baseline = best.len();
    visit(f, &[], 3, baseline, &mut best, w);
    best.push(0xc3);
    (best, baseline + 1)
}
pub(super) fn program(f: Row, budget: usize) -> Compilation {
    let mut work = Work::new(budget);
    let (bytes, baseline_bytes) = affine(f, &mut work);
    Compilation {
        bytes,
        baseline_bytes,
        transitions: work.used(),
    }
}
pub fn compile(f: Affine, budget: usize) -> (Vec<u8>, usize) {
    let p = program(affine_row(f), budget);
    (p.bytes, p.transitions)
}
pub fn compile2(f: Affine2, budget: usize) -> (Vec<u8>, usize) {
    let p = program(pair_row(f), budget);
    (p.bytes, p.transitions)
}
fn candidate(i: usize) -> ([Bit; 64], Vec<u8>) {
    if i == 0 {
        return (
            std::array::from_fn(|j| Bit::Input(j as u8, true)),
            vec![0x48, 0xf7, 0xd0],
        );
    }
    if i == 1 {
        return (
            std::array::from_fn(|j| Bit::Input(((7 - j / 8) * 8 + j % 8) as u8, false)),
            vec![0x48, 0x0f, 0xc8],
        );
    }
    let kind = (i - 2) / 63;
    let k = (i - 2) % 63 + 1;
    let map = std::array::from_fn(|j| match kind {
        0 => Bit::Input(((j + 64 - k) % 64) as u8, false),
        1 => {
            if j >= k {
                Bit::Input((j - k) as u8, false)
            } else {
                Bit::Zero
            }
        }
        _ => {
            if j + k < 64 {
                Bit::Input((j + k) as u8, false)
            } else {
                Bit::Zero
            }
        }
    });
    let (m, r) = match kind {
        0 => {
            if k <= 32 {
                (0xc0, k)
            } else {
                (0xc8, 64 - k)
            }
        }
        1 => (0xe0, k),
        _ => (0xe8, k),
    };
    let bytes = if r == 1 {
        vec![0x48, 0xd1, m]
    } else {
        vec![0x48, 0xc1, m, r as u8]
    };
    (map, bytes)
}
fn bridge(f: Affine, d: &[Bit; 64]) -> Option<[Bit; 64]> {
    // Bridge carry-free affine maps into the routing domain.
    // For a power-of-two coefficient and an offset below that
    // power, addition cannot carry into any input-dependent bit.
    let bridge = if f.a == 0 {
        Some(std::array::from_fn(|i| {
            if (f.b >> i) & 1 == 0 {
                Bit::Zero
            } else {
                Bit::One
            }
        }))
    } else if f.a.is_power_of_two() && f.b < f.a {
        let k = f.a.trailing_zeros() as usize;
        Some(std::array::from_fn(|i| {
            if i >= k {
                Bit::Input((i - k) as u8, false)
            } else if (f.b >> i) & 1 == 0 {
                Bit::Zero
            } else {
                Bit::One
            }
        }))
    } else if f.a == u64::MAX && f.b == u64::MAX {
        Some(std::array::from_fn(|i| Bit::Input(i as u8, true)))
    } else {
        None
    };
    compose_routing(d, &bridge?)
}

/// Explore a bounded frontier. Generate the rotation implied by the first
/// input bit before trying other distances. All maps use per-bit charges.
fn routes(d: &[Bit; 64], tail: &[u8], best: &mut Vec<u8>, w: &mut Work) {
    if !w.take(Expand, 1) || !w.take(Bound, 1) || tail.len() + 6 >= best.len() {
        return;
    }
    if !w.take(Translate, 64) {
        return;
    }
    let rotation = d
        .iter()
        .enumerate()
        .find_map(|(i, b)| match *b {
            Bit::Input(j, _) => Some((i + 64 - j as usize) % 64),
            _ => None,
        })
        .unwrap_or(0);
    let mut frontier = Vec::new();
    for i in 0..192 {
        if !w.take(Generate, 1) {
            return;
        }
        let index = match i {
            0 | 1 => i,
            2 if rotation == 0 => continue,
            2 => rotation + 1,
            _ if rotation != 0 && i == rotation + 2 => continue,
            _ => i - 1,
        };
        if !w.take(Generate, 64) || !w.take(Residual, 64) {
            return;
        }
        let (map, mut suffix) = candidate(index);
        let Some(res) = routing_residual(d, &map) else {
            continue;
        };
        if !w.take(Verify, 128) {
            return;
        }
        let actual = compose_routing(&map, &res).unwrap();
        assert!(actual.iter().zip(d).all(|(a, b)| *b == Bit::Any || a == b));
        // At most 64 rotation groups, each lowered by a bounded template.
        if !w.take(Lower, 4 * 64 + tail.len()) {
            return;
        }
        let mut p = compile_routing(&res).unwrap();
        let cost = p.len();
        suffix.extend(tail);
        if cost + suffix.len() < best.len() {
            p.pop();
            p.extend(&suffix);
            p.push(0xc3);
            *best = p;
        }
        if tail.is_empty() && cost < best.len() {
            if !w.take(Memo, 64 + frontier.len()) {
                return;
            }
            if res != *d {
                let slot = frontier.partition_point(|(k, _, _)| *k <= cost);
                if slot < 8 {
                    frontier.insert(slot, (cost, res, suffix));
                    frontier.truncate(8)
                }
            }
        }
    }
    for (_, res, suffix) in frontier {
        if w.exhausted() {
            return;
        }
        routes(&res, &suffix, best, w);
    }
}
pub fn synth_routing(d: &[Bit; 64], budget: usize) -> Option<(Vec<u8>, usize)> {
    let mut best = compile_routing(d)?;
    let mut w = Work::new(budget);
    routes(d, &[], &mut best, &mut w);
    Some((best, w.used()))
}

fn mixed(f: Affine, d: &[Bit; 64], w: &mut Work) -> Option<(Vec<u8>, usize)> {
    let mut q = compile_routing(d)?;
    if d.iter().all(|b| !matches!(b, Bit::Input(..))) {
        return Some((q.clone(), q.len()));
    }
    if d.iter()
        .enumerate()
        .all(|(i, b)| *b == Bit::Any || *b == Bit::Input(i as u8, false))
    {
        return Some(affine(affine_row(f), w));
    }
    // Include the direct carry-free translation in the conventional
    // incumbent at every budget, even zero.
    let mut fused = bridge(f, d).map(|m| (m, compile_routing(&m).unwrap()));
    let (mut p, base) = affine(affine_row(f), w);
    let mut baseline = base + 2 + q.len();
    if let Some((m, bytes)) = &mut fused {
        baseline = baseline.min(bytes.len());
        routes(m, &[], bytes, w);
    }
    routes(d, &[], &mut q, w);
    p.pop();
    p.extend([0x48, 0x89, 0xc7]);
    p.extend(q);
    if let Some((_, bytes)) = fused {
        if bytes.len() < p.len() {
            p = bytes
        }
    }
    Some((p, baseline))
}
pub fn compile_mixed(f: Affine, d: &[Bit; 64], budget: usize) -> Option<(Vec<u8>, usize)> {
    let mut w = Work::new(budget);
    Some((mixed(f, d, &mut w)?.0, w.used()))
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpressionReport {
    pub compilation: Compilation,
    pub work: Work,
    pub outcome: Outcome,
}
pub fn expression_report(e: &Expression, budget: usize) -> Result<ExpressionReport, CompileError> {
    let mut work = Work::new(budget);
    let (bytes, baseline_bytes) = match e {
        Expression::Affine(f) => affine(affine_row(*f), &mut work),
        Expression::Affine2(f) => affine(pair_row(*f), &mut work),
        Expression::Mixed(f, d) => mixed(*f, d, &mut work).ok_or(CompileError::InvalidRouting)?,
        Expression::Routing(d) => {
            let mut p = compile_routing(d).ok_or(CompileError::InvalidRouting)?;
            let n = p.len();
            routes(d, &[], &mut p, &mut work);
            (p, n)
        }
    };
    let outcome = if work.exhausted() {
        Outcome::Exhausted
    } else {
        Outcome::Heuristic
    };
    let compilation = Compilation {
        bytes,
        baseline_bytes,
        transitions: work.used(),
    };
    Ok(ExpressionReport {
        compilation,
        work,
        outcome,
    })
}
pub fn compile_expression(e: &Expression, budget: usize) -> Result<Compilation, CompileError> {
    Ok(expression_report(e, budget)?.compilation)
}
