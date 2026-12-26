//! Project pure I64 definitions, retaining the original SSA identity of
//! every effect and every typed boundary. Assess trials after full layout.
use super::*;
use crate::{
    wide::{
        regions::{explore, Plan, Sink, Stage},
        Ssa,
    },
    work::{Kind::*, Outcome, Work},
};

#[derive(Debug)]
pub struct Optimization {
    pub code: Code,
    pub baseline_bytes: usize,
    pub conventional_bytes: usize,
    pub work: Work,
    pub outcome: Outcome,
    pub accepted: usize,
}

fn operands(op: &mut Inst, mut visit: impl FnMut(&mut Id)) {
    match op {
        Inst::Binary(_, a, b)
        | Inst::Compare(_, a, b)
        | Inst::Offset { base: a, bytes: b }
        | Inst::Store {
            base: a, value: b, ..
        } => {
            visit(a);
            visit(b)
        }
        Inst::Extend { value, .. } | Inst::Truncate(value) | Inst::Load { base: value, .. } => {
            visit(value)
        }
        Inst::Call { args, .. } => args.iter_mut().for_each(visit),
        Inst::I32(_) | Inst::I64(_) => {}
    }
}
fn outputs(exit: &mut Exit, mut visit: impl FnMut(&mut Id)) {
    match exit {
        Exit::Return(x) => visit(x),
        Exit::Jump(e) => e.args.iter_mut().for_each(visit),
        Exit::Branch { condition, yes, no } => {
            visit(condition);
            yes.args.iter_mut().chain(&mut no.args).for_each(visit)
        }
    }
}
fn eliminate(b: &mut Block) {
    let n = b.params.len();
    let mut live = vec![false; n + b.body.len()];
    outputs(&mut b.exit, |x| live[*x] = true);
    for (i, op) in b.body.iter_mut().enumerate().rev() {
        // Loads may trap. Neither stores nor calls are assumed transparent.
        if matches!(
            op,
            Inst::Load { .. } | Inst::Store { .. } | Inst::Call { .. }
        ) {
            live[n + i] = true
        }
        if live[n + i] {
            operands(op, |x| live[*x] = true)
        }
    }
    let mut map: Vec<usize> = (0..n).collect();
    let mut next = n;
    b.body.retain_mut(|op| {
        let keep = live[map.len()];
        if keep {
            operands(op, |x| *x = map[*x])
        }
        map.push(next);
        next += usize::from(keep);
        keep
    });
    outputs(&mut b.exit, |x| *x = map[*x])
}
fn project(b: &mut Block, info: &Info) -> (Vec<Ssa>, Vec<usize>) {
    // Arg is only a placeholder. discover() uses the SSA index as the leaf,
    // never the placeholder argument number.
    let mut p = vec![Ssa::Arg(0); b.params.len()];
    let mut uses = vec![0; info.types.len()];
    outputs(&mut b.exit, |x| uses[*x] += 1);
    for op in &mut b.body {
        operands(op, |x| uses[*x] += 1);
        let v = match *op {
            Inst::I64(k) => Ssa::Const(k),
            Inst::Binary(kind, a, x) if info.types[p.len()] == Type::I64 => match kind {
                Bin::Add => Ssa::Add(a, x),
                Bin::Sub => Ssa::Sub(a, x),
                Bin::Mul => Ssa::Mul(a, x),
                Bin::And => Ssa::And(a, x),
                Bin::Or => Ssa::Or(a, x),
                Bin::Xor => Ssa::Xor(a, x),
            },
            _ => Ssa::Arg(0),
        };
        p.push(v)
    }
    (p, uses)
}
fn rebuild(b: &Block, plans: &[Option<Plan>]) -> Block {
    let mut out = Block {
        params: b.params.clone(),
        body: Vec::new(),
        exit: b.exit.clone(),
    };
    let mut map: Vec<usize> = (0..b.params.len()).collect();
    let mut ssa = vec![Ssa::Arg(0); map.len()];
    for op in &b.body {
        if let Some(plan) = plans[map.len()] {
            let start = ssa.len();
            let id = plan.emit(&mut ssa, &map);
            for &v in &ssa[start..] {
                out.body.push(match v {
                    Ssa::Const(c) => Inst::I64(c),
                    Ssa::Add(a, x) => Inst::Binary(Bin::Add, a, x),
                    Ssa::Mul(a, x) => Inst::Binary(Bin::Mul, a, x),
                    Ssa::And(a, x) => Inst::Binary(Bin::And, a, x),
                    Ssa::Xor(a, x) => Inst::Binary(Bin::Xor, a, x),
                    _ => unreachable!("residual plan emitted an unsupported instruction"),
                })
            }
            map.push(id);
        } else {
            let mut v = op.clone();
            operands(&mut v, |x| *x = map[*x]);
            map.push(ssa.len());
            ssa.push(Ssa::Arg(0));
            out.body.push(v);
        }
    }
    outputs(&mut out.exit, |x| *x = map[*x]);
    eliminate(&mut out);
    out
}
struct Context<'a> {
    original: &'a Block,
    index: usize,
    current: &'a mut Function,
    nodes: usize,
    plans: Vec<Option<Plan>>,
    result: &'a mut Optimization,
    other_nodes: usize,
}
impl Sink for Context<'_> {
    type Error = Error;
    fn work(&mut self) -> &mut Work {
        &mut self.result.work
    }
    fn trial(&mut self, i: usize, plan: Plan) -> Result<(), Error> {
        if !self.work().take(Memo, 1) || self.plans[i] == Some(plan) {
            return Ok(());
        }
        let old = self.plans[i];
        let nodes = self.nodes - old.map_or(1, Plan::nodes) + plan.nodes();
        let cost = self.plans.len() + 3 * nodes + 1;
        if !self.work().take(Translate, cost) {
            return Ok(());
        }
        self.plans[i] = Some(plan);
        let b = rebuild(self.original, &self.plans);
        let n = self.other_nodes + b.params.len() + b.body.len() + 1;
        let blocks = self.current.blocks.len();
        // Reserve typed analysis, allocation, emission, and a worst-case
        // layout scan per edge widening. At most three pieces per block.
        let pieces = 3 * blocks + 1;
        let cost = (5 * n).saturating_add(pieces.saturating_mul(2 * pieces + 4));
        if !self.work().take(Lower, cost) {
            self.plans[i] = old;
            return Ok(());
        }
        let previous = std::mem::replace(&mut self.current.blocks[self.index], b);
        match compile(self.current) {
            Ok(code) if code.bytes.len() < self.result.code.bytes.len() => {
                self.result.code = code;
                self.result.accepted += 1;
                self.nodes = nodes;
            }
            Ok(_) | Err(Error::TooLarge) => {
                self.current.blocks[self.index] = previous;
                self.plans[i] = old;
            }
            Err(e) => return Err(e),
        }
        Ok(())
    }
}
/// Baseline and mandatory effect-preserving DCE are outside the search
/// budget. One shared meter covers all optional block trials and layouts.
pub fn optimize(f: &Function, budget: usize) -> Result<Optimization, Error> {
    let mut code = compile(f)?;
    let baseline_bytes = code.bytes.len();
    let mut current = f.clone();
    current.blocks.iter_mut().for_each(eliminate);
    let simple = compile(&current)?;
    if simple.bytes.len() < baseline_bytes {
        code = simple
    }
    let mut result = Optimization {
        baseline_bytes,
        conventional_bytes: code.bytes.len(),
        code,
        work: Work::new(budget),
        outcome: Outcome::Heuristic,
        accepted: 0,
    };
    let mut total: usize = current
        .blocks
        .iter()
        .map(|b| 1 + b.params.len() + b.body.len())
        .sum();
    if result.work.take(Translate, total) {
        let infos = current.analyze()?;
        for (i, info) in infos.iter().enumerate() {
            let n = info.types.len();
            if !result.work.take(Translate, 2 * n + 1) {
                break;
            }
            let mut original = current.blocks[i].clone();
            let (p, uses) = project(&mut original, info);
            total -= n + 1;
            let mut ctx = Context {
                original: &original,
                index: i,
                current: &mut current,
                nodes: n,
                plans: vec![None; n],
                result: &mut result,
                other_nodes: total,
            };
            explore(&p, &uses, Stage::Mixed, &mut ctx)?;
            total += 1 + current.blocks[i].params.len() + current.blocks[i].body.len();
        }
    }
    if result.work.exhausted() {
        result.outcome = Outcome::Exhausted
    }
    Ok(result)
}
