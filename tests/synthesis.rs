use psrs::synthesis::*;
use psrs::Affine;
use std::collections::HashMap;
// Independent forward enumeration of all paths within byte bound.
fn oracle(w:u32,max:usize)->HashMap<(u64,u64),usize> {
    fn walk(w:u32,max:usize,used:usize,v:Affine,out:&mut HashMap<(u64,u64),usize>) {
        let key=(v.a,v.b);
        if out.get(&key).is_some_and(|&old|old<=used) {return}
        out.insert(key,used);
        for &o in OPS {
            let n=used+o.bytes().len();
            if n<=max {walk(w,max,n,compose(o.affine(),v,w),out);}
        }
    }
    let mut out=HashMap::new();
    walk(w,max,0,identity(w),&mut out);
    out
}
#[test]
fn compare_to_forward_oracle() {
    for w in 1..=8 {
        let exact=oracle(w,9);
        for &a in OPS {for &b in OPS {for &c in OPS {
            let baseline=vec![a,b,c];
            let target=baseline.iter().fold(identity(w),|v,o|compose(o.affine(),v,w));
            for memo in [false,true] {
            let s=synth_with_memo(w,baseline.clone(),100_000,memo);
            assert!(!s.incomplete);
            assert_eq!(cost(&s.best),exact[&(target.a,target.b)]);
            }
        }}}
    }
}
#[test]
fn budget_and_projection() {
    let baseline=vec![Op::Shift(1),Op::Shift(1),Op::Shift(1)];
    let s=synth(8,baseline.clone(),0);
    assert!(s.incomplete);
    assert_eq!(cost(&s.best),cost(&baseline));
    assert_eq!(cost(&synth(8,baseline,1000).best),3);
    assert_eq!(cost(&synth(1,vec![Op::Mul(3)],0).best),0);
}

#[test]
fn encoding_cost_agrees() { for &op in OPS { assert_eq!(op.len(),op.bytes().len()); } }

#[test]
fn work_and_proofs_are_separate_from_transitions() {
    use psrs::work::{Kind::*, Outcome};
    let p = vec![Op::Add(3), Op::Mul(7), Op::Not];
    let done = synth_with_memo(8, p.clone(), usize::MAX, true);
    assert_eq!(done.outcome, Outcome::Optimal);
    assert!(done.work.count(Memo) > 0);
    assert!(done.work.used() > done.transitions);
    assert_eq!(done.meets_limit(cost(&done.best) - 1), Outcome::Infeasible);
    for budget in [0, 1, 2, 17, 100, done.work.used()-1, done.work.used()] {
        let s = synth_with_memo(8, p.clone(), budget, true);
        assert_eq!(s.work.used() + s.left, budget);
        assert_eq!(s.work.used(), [Expand, Generate, Residual, Translate, Verify, Memo, Bound, Lower]
            .iter().map(|&k| s.work.count(k)).sum::<usize>());
        assert_eq!(s.incomplete, budget < done.work.used());
        assert_eq!(s.work, synth_with_memo(8, p.clone(), budget, true).work);
        if s.incomplete { assert_eq!(s.meets_limit(0), Outcome::Exhausted); }
    }
    let s = synth(32, vec![Op::Mov(42)], 100000);
    assert_eq!(s.outcome, Outcome::Heuristic);
    assert_eq!(s.meets_limit(0), Outcome::Heuristic);
}
