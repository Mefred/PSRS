//! Greedy overlap resolution in a pure, flags-dead SSA DAG. A rewrite
//! replaces a definition once for all consumers. Keep the old graph until
//! a complete reallocation and encoding proves a strict byte saving.
use super::{
    affine_subregions, compact_ssa, compile_ssa, conventional, lower_ssa, simplify_ssa,
    Compilation, ProgramError,
    Ssa::{self, *},
};
use crate::{
    semantic::{Linear, Route},
    work::{Kind::*, Outcome, Work},
};

#[derive(Clone, Copy, Debug, PartialOrd, Ord, PartialEq, Eq)]
pub enum Stage {
    Conventional,
    /// Conventional code with global allocation and scheduling, no synthesis.
    Control,
    Constructive,
    Search,
    Mixed,
    Global,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub compilation: Compilation,
    pub work: Work,
    pub outcome: Outcome,
    pub trials: usize,
    pub accepted: usize,
}
pub struct Prepared {
    p: Vec<Ssa>,
    initial: Compilation,
}

/// Input validation and conventional lowering. Reusable for optimization-only
/// timing. Includes the old single-use normalization and whole-expression
/// direct encodings, but no recursive search.
pub fn prepare(program: &[Ssa]) -> Result<Prepared, ProgramError> {
    let baseline = compile_ssa(program)?;
    let simple = simplify_ssa(program);
    let normalized = simplify_ssa(&affine_subregions(&simple));
    let p = compact_ssa(&normalized, normalized.len() - 1);
    let initial = conventional(&p, baseline)?;
    Ok(Prepared { p, initial })
}

#[derive(Clone, Copy, Default)]
struct Facts {
    linear: Option<Linear>,
    route: Option<Route>,
    linear_len: usize,
    route_len: usize,
}
fn constant(p: &[Ssa], i: usize) -> Option<u64> {
    if let Const(k) = p[i] {
        Some(k)
    } else {
        None
    }
}
fn split(p: &[Ssa], a: usize, b: usize) -> Option<(usize, u64)> {
    constant(p, b)
        .map(|c| (a, c))
        .or_else(|| constant(p, a).map(|c| (b, c)))
}

fn discover(p: &[Ssa], uses: &[usize], mixed: bool, work: &mut Work) -> Option<Vec<Facts>> {
    if !work.take(Translate, p.len()) {
        return None;
    }
    let mut facts: Vec<Facts> = Vec::with_capacity(p.len());
    for &v in p {
        let mut f = Facts::default();
        if let Some((a, b)) = v.operands() {
            // Cut at fan-out. The shared definition remains eligible for its
            // own rewrite, without expanding it in every dependent region.
            let read = |i: usize| {
                if uses[i] == 1 {
                    facts[i]
                } else {
                    Facts::default()
                }
            };
            let (x, y) = (read(a), read(b));
            let lin = |i: usize| {
                constant(p, i)
                    .map(Linear::constant)
                    .or(read(i).linear)
                    .unwrap_or_else(|| Linear::leaf(i))
            };
            let bits = |i: usize| {
                constant(p, i)
                    .map(Route::constant)
                    .or(read(i).route)
                    .unwrap_or_else(|| Route::leaf(i))
            };
            f.linear = match v {
                Add(..) => lin(a).plus(lin(b)),
                Sub(..) => lin(a).plus(lin(b).scale(u64::MAX)),
                Mul(..) => split(p, a, b).map(|(i, k)| lin(i).scale(k)),
                Xor(..) if mixed => {
                    if !work.take(Translate, 1) {
                        return None;
                    }
                    split(p, a, b).and_then(|(i, k)| match k {
                        // NOT x == -x-1. Toggling the top bit is addition.
                        u64::MAX => lin(i).scale(u64::MAX).plus(Linear::constant(k)),
                        _ if k == 1 << 63 => lin(i).plus(Linear::constant(k)),
                        _ => None,
                    })
                }
                _ => None,
            };
            f.route = match v {
                And(..) => bits(a).combine(bits(b), |x, y| x & y),
                Or(..) => bits(a).combine(bits(b), |x, y| x | y),
                Xor(..) => bits(a).combine(bits(b), |x, y| x ^ y),
                _ => None,
            };
            if f.linear.is_some() {
                f.linear_len = 1 + x.linear_len + y.linear_len
            }
            if f.route.is_some() {
                f.route_len = 1 + x.route_len + y.route_len
            }
        }
        facts.push(f)
    }
    Some(facts)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Plan {
    Affine { g: Linear, suffix: u64, mask: u64 },
    Bits { root: usize, keep: u64, flip: u64 },
}
fn push(p: &mut Vec<Ssa>, v: Ssa) -> usize {
    p.push(v);
    p.len() - 1
}
fn imm(p: &mut Vec<Ssa>, op: fn(usize, usize) -> Ssa, x: usize, c: u64) -> usize {
    let k = push(p, Const(c));
    push(p, op(x, k))
}
impl Plan {
    // Count exactly the nodes allocated by emit, including immediates.
    pub(crate) fn nodes(self) -> usize {
        match self {
            Self::Bits { keep, flip, .. } if keep != 0 => {
                2 * usize::from(keep != u64::MAX) + 2 * usize::from(flip != 0)
            }
            Self::Bits { .. } => 1,
            Self::Affine { g, suffix, mask } => {
                let terms = g.k[..2].iter().filter(|&&k| k != 0).count();
                let multiplies = g.k[..2].iter().filter(|&&k| k > 1).count();
                let base = if terms == 0 {
                    1
                } else {
                    terms - 1 + 2 * multiplies + 2 * usize::from(g.k[2] != 0)
                };
                base + 2 * usize::from(suffix != 1) + 2 * usize::from(mask != u64::MAX)
            }
        }
    }

    pub(crate) fn emit(self, p: &mut Vec<Ssa>, map: &[usize]) -> usize {
        match self {
            Self::Bits { root, keep, flip } => {
                if keep == 0 {
                    return push(p, Const(flip));
                }
                let mut r = map[root];
                if keep != u64::MAX {
                    r = imm(p, And, r, keep)
                }
                if flip != 0 {
                    r = imm(p, Xor, r, flip)
                }
                r
            }
            Self::Affine { g, suffix, mask } => {
                let mut sum = None;
                for j in 0..2 {
                    let k = g.k[j];
                    if k == 0 {
                        continue;
                    }
                    let mut x = map[g.roots[j]];
                    if k != 1 {
                        x = imm(p, Mul, x, k)
                    }
                    sum = Some(if let Some(y) = sum {
                        push(p, Add(y, x))
                    } else {
                        x
                    });
                }
                let mut r = match sum {
                    Some(x) if g.k[2] != 0 => imm(p, Add, x, g.k[2]),
                    Some(x) => x,
                    None => push(p, Const(g.k[2])),
                };
                if suffix != 1 {
                    r = imm(p, Mul, r, suffix)
                }
                if mask != u64::MAX {
                    r = imm(p, And, r, mask)
                }
                r
            }
        }
    }
}
fn rebuild(p: &[Ssa], plans: &[Option<Plan>]) -> Vec<Ssa> {
    let mut map = Vec::with_capacity(p.len());
    let mut out = Vec::with_capacity(p.len());
    for (i, &v) in p.iter().enumerate() {
        let r = if let Some(plan) = plans[i] {
            let before = out.len();
            let value = plan.emit(&mut out, &map);
            debug_assert_eq!(out.len() - before, plan.nodes());
            value
        } else {
            push(
                &mut out,
                match v {
                    Add(a, b) => Add(map[a], map[b]),
                    Sub(a, b) => Sub(map[a], map[b]),
                    Mul(a, b) => Mul(map[a], map[b]),
                    And(a, b) => And(map[a], map[b]),
                    Or(a, b) => Or(map[a], map[b]),
                    Xor(a, b) => Xor(map[a], map[b]),
                    _ => v,
                },
            )
        };
        map.push(r)
    }
    compact_ssa(&out, map[p.len() - 1])
}
struct Search<'a> {
    p: &'a [Ssa],
    plans: Vec<Option<Plan>>,
    nodes: usize,
    report: Report,
}
pub(crate) trait Sink {
    type Error;
    fn work(&mut self) -> &mut Work;
    fn trial(&mut self, i: usize, plan: Plan) -> Result<(), Self::Error>;
}
impl Sink for Search<'_> {
    type Error = ProgramError;
    fn work(&mut self) -> &mut Work {
        &mut self.report.work
    }
    fn trial(&mut self, i: usize, plan: Plan) -> Result<(), ProgramError> {
        let r = &mut self.report;
        if !r.work.take(Memo, 1) || self.plans[i] == Some(plan) {
            return Ok(());
        }
        // Each original definition emits at most eleven SSA nodes. Reserve
        // their exact count before expansion, including previously accepted
        // plans. Each lowering unit covers one bounded-fan-in node per pass.
        if !r.work.take(Expand, 1) {
            return Ok(());
        }
        let old = self.plans[i].replace(plan);
        let n = self.nodes - old.map_or(1, Plan::nodes) + plan.nodes();
        if !r.work.take(Translate, self.p.len() + 2 * n) {
            self.plans[i] = old;
            return Ok(());
        }
        let q = rebuild(self.p, &self.plans);
        if !r.work.take(Lower, 5 * q.len()) {
            self.plans[i] = old;
            return Ok(());
        }
        let bytes = compile_ssa(&q)?;
        r.trials += 1;
        if bytes.len() < r.compilation.bytes.len() {
            self.nodes = n;
            r.compilation.bytes = bytes;
            r.accepted += 1;
        } else {
            self.plans[i] = old
        }
        Ok(())
    }
}
/// Schedule the subtree needing more registers first (Sethi-Ullman).
/// Pure operations only. A shared definition is emitted exactly once.
/// Use an explicit stack to handle arbitrarily deep validated input.
fn schedule(p: &[Ssa]) -> Vec<Ssa> {
    let mut need = Vec::with_capacity(p.len());
    for &v in p {
        let rank = match v.operands() {
            None => 1usize,
            Some((a, b)) => {
                let (x, y): (usize, usize) = (need[a], need[b]);
                x.max(y) + usize::from(x == y)
            }
        };
        need.push(rank);
    }
    let mut stack = vec![(p.len() - 1, false)];
    let mut out = Vec::with_capacity(p.len());
    let mut map = vec![usize::MAX; p.len()];
    while let Some((i, ready)) = stack.pop() {
        if map[i] != usize::MAX {
            continue;
        }
        if !ready {
            if let Some((a, b)) = p[i].operands() {
                let (first, last) = if need[a] >= need[b] { (a, b) } else { (b, a) };
                stack.extend([(i, true), (last, false), (first, false)]);
                continue;
            }
        }
        map[i] = out.len();
        out.push(match p[i] {
            Add(a, b) => Add(map[a], map[b]),
            Sub(a, b) => Sub(map[a], map[b]),
            Mul(a, b) => Mul(map[a], map[b]),
            And(a, b) => And(map[a], map[b]),
            Or(a, b) => Or(map[a], map[b]),
            Xor(a, b) => Xor(map[a], map[b]),
            v => v,
        });
    }
    out
}
fn global(p: &[Ssa], report: &mut Report) -> Result<(), ProgramError> {
    let consider = |q: &[Ssa], r: &mut Report| -> Result<(), ProgramError> {
        if !r.work.take(Lower, 5 * q.len()) {
            return Ok(());
        }
        let bytes = lower_ssa(q, true)?;
        r.trials += 1;
        if bytes.len() < r.compilation.bytes.len() {
            r.compilation.bytes = bytes;
            r.accepted += 1;
        }
        Ok(())
    };
    consider(p, report)?;
    // One rank per node and at most three stack entries per definition.
    if report.work.take(Expand, 4 * p.len()) {
        let q = schedule(p);
        if report.work.take(Memo, p.len()) && q != p {
            consider(&q, report)?
        }
    }
    Ok(())
}
impl Search<'_> {
    fn run(&mut self, stage: Stage) -> Result<(), ProgramError> {
        let p = self.p;
        if stage == Stage::Control {
            return global(p, &mut self.report);
        }
        if !self.report.work.take(Expand, p.len()) {
            return Ok(());
        }
        let mut uses = vec![0; p.len()];
        for &v in p {
            if let Some((a, b)) = v.operands() {
                uses[a] += 1;
                uses[b] += 1;
            }
        }
        self.plans = vec![None; p.len()];
        explore(p, &uses, stage, self)?;
        if stage == Stage::Global {
            let rewritten = self.report.accepted != 0;
            global(p, &mut self.report)?;
            if rewritten && self.report.work.take(Translate, p.len() + 2 * self.nodes) {
                let q = rebuild(p, &self.plans);
                global(&q, &mut self.report)?;
            }
        }
        Ok(())
    }
}
impl Prepared {
    pub fn run(&self, stage: Stage, budget: usize) -> Result<Report, ProgramError> {
        let mut search = Search {
            p: &self.p,
            nodes: self.p.len(),
            plans: Vec::new(),
            report: Report {
                compilation: self.initial.clone(),
                work: Work::new(budget),
                outcome: Outcome::Heuristic,
                trials: 0,
                accepted: 0,
            },
        };
        if stage != Stage::Conventional {
            search.run(stage)?
        }
        let mut report = search.report;
        if report.work.exhausted() {
            report.outcome = Outcome::Exhausted
        }
        // Compatibility field on optimize_ssa now reports work units.
        report.compilation.transitions = report.work.used();
        Ok(report)
    }
}

pub(crate) fn explore<S: Sink>(
    p: &[Ssa],
    uses: &[usize],
    stage: Stage,
    sink: &mut S,
) -> Result<(), S::Error> {
    let Some(mut facts) = discover(p, uses, false, sink.work()) else {
        return Ok(());
    };
    // Sweep all roots at each depth before exploring more suffixes.
    // No Cartesian product of region alternatives.
    let mut plain = None;
    for pass in [Stage::Constructive, Stage::Search, Stage::Mixed] {
        if pass > stage {
            break;
        }
        if pass == Stage::Mixed {
            let Some(f) = discover(p, uses, true, sink.work()) else {
                return Ok(());
            };
            plain = Some(std::mem::replace(&mut facts, f));
        }
        for i in (0..p.len()).rev() {
            if !sink.work().take(Expand, 1) {
                return Ok(());
            }
            let f = facts[i];
            if pass == Stage::Constructive && f.route_len >= 2 {
                let route = f.route.unwrap();
                if !sink.work().take(Generate, 1) {
                    return Ok(());
                }
                let Some((keep, flip)) = route.masks(sink.work()) else {
                    return Ok(());
                };
                sink.trial(
                    i,
                    Plan::Bits {
                        root: route.root,
                        keep,
                        flip,
                    },
                )?;
            }
            let mut linear = f.linear;
            let mut mask = u64::MAX;
            if pass == Stage::Mixed {
                if let And(a, b) = p[i] {
                    if let Some((j, m)) = split(p, a, b) {
                        if uses[j] == 1 && m != 0 {
                            // Keep the observing mask. All higher bits of
                            // the affine preimage are unconstrained.
                            linear = facts[j].linear;
                            mask = m;
                        }
                    }
                }
            }
            let Some(l) = linear else { continue };
            if let Some(old) = &plain {
                if mask == u64::MAX && old[i].linear == linear {
                    continue;
                }
            }
            if !sink.work().take(Bound, 1) {
                return Ok(());
            }
            let width = 64 - mask.leading_zeros();
            let shift = l.common_shift();
            let scale = 1u64 << shift;
            let factors = match pass {
                Stage::Constructive if f.linear_len >= 2 => [scale, 1, 0, 0, 0, 0, 0, 0],
                Stage::Search if f.linear_len >= 2 || shift != 0 => {
                    [scale, l.k[0].max(1), l.k[1].max(1), 3, 5, 7, 9, u64::MAX]
                }
                Stage::Mixed if mask != u64::MAX || f.linear_len >= 2 => {
                    [1, scale, 0, 0, 0, 0, 0, 0]
                }
                _ => continue,
            };
            for (j, &s) in factors.iter().enumerate() {
                if s == 0 {
                    break;
                }
                if !sink.work().take(Generate, 1) {
                    return Ok(());
                }
                if factors[..j].contains(&s)
                    || (pass == Stage::Search
                        && (s == 1 || i32::try_from(s as i64).is_err() && !s.is_power_of_two()))
                {
                    continue;
                }
                if pass == Stage::Search && j == 0 && (s == 1 || f.linear_len >= 2) {
                    continue;
                }
                let Some(g) = l.residual(width, s, sink.work()) else {
                    continue;
                };
                // Heuristic filter for the exploratory odd factors.
                // Avoid a full allocation when no immediate becomes shorter.
                if pass == Stage::Search && j > 0 {
                    if !sink.work().take(Bound, 3) {
                        return Ok(());
                    }
                    let class = |k: u64| match k {
                        0 | 1 => 0,
                        _ if i8::try_from(k as i64).is_ok() => 1,
                        _ if i32::try_from(k as i64).is_ok() => 2,
                        _ => 3,
                    };
                    if !(0..3).any(|t| class(g.k[t]) < class(l.k[t])) {
                        continue;
                    }
                }
                sink.trial(i, Plan::Affine { g, suffix: s, mask })?;
            }
        }
    }
    Ok(())
}
