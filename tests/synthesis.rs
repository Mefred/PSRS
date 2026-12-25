use psrs::{Affine, preimage};
use std::collections::HashMap;

// Fixed EAX input/output, low 1..32 bits demanded, flags dead.
// This experimental grammar is deliberately finite.
#[derive(Clone, Copy, Debug)]
enum Op { Add(i8), Mul(i8), Shift(u8), Neg, Zero }
impl Op {
    fn affine(self) -> Affine {
        match self {
            Self::Add(d) => Affine { a:1,b:d as i64 as u64 },
            Self::Mul(s) => Affine { a:s as i64 as u64,b:0 },
            Self::Shift(s) => Affine { a:1u64<<s,b:0 },
            Self::Neg => Affine { a:u64::MAX,b:0 },
            Self::Zero => Affine { a:0,b:0 },
        }
    }
    fn bytes(self) -> Vec<u8> {
        match self {
            Self::Add(d) => vec![0x83,0xc0,d as u8],
            Self::Mul(s) => vec![0x6b,0xc0,s as u8],
            Self::Shift(1) => vec![0xd1,0xe0],
            Self::Shift(s) => vec![0xc1,0xe0,s],
            Self::Neg => vec![0xf7,0xd8],
            Self::Zero => vec![0x31,0xc0],
        }
    }
}
const OPS: &[Op] = &[Op::Zero,Op::Neg,Op::Shift(1),Op::Shift(2),Op::Shift(3),
    Op::Add(1),Op::Add(-1),Op::Add(3),Op::Mul(3),Op::Mul(5),Op::Mul(7)];
fn compose(outer: Affine, inner: Affine, w:u32) -> Affine {
    if w==0 { return Affine{a:0,b:0}; }
    Affine { a:outer.a.wrapping_mul(inner.a),
        b:outer.a.wrapping_mul(inner.b).wrapping_add(outer.b) }.project(w)
}
fn identity(w:u32)->Affine {
    if w==0 { Affine{a:0,b:0} } else { Affine{a:1,b:0}.project(w) }
}
fn cost(p:&[Op])->usize { p.iter().map(|o|o.bytes().len()).sum() }
struct Search { left:usize, incomplete:bool, best:Vec<Op> }
impl Search {
    fn visit(&mut self,w:u32,target:Affine,used:usize,path:&mut Vec<Op>) {
        if target==identity(w) {
            if used<cost(&self.best) { self.best=path.iter().rev().copied().collect(); }
            return;
        }
        for &op in OPS {
            let c=op.bytes().len();
            if used+c>=cost(&self.best) { continue; }
            if self.left==0 { self.incomplete=true; return; }
            self.left-=1;
            let f=op.affine();
            let Some(a)=preimage(w,f.a,target.a) else {continue};
            let Some(b)=preimage(w,f.a,target.b.wrapping_sub(f.b)) else {continue};
            // Both coefficients have the same residual modulus. All high
            // bits are free, so no preimage enumeration is needed.
            debug_assert_eq!(a.fixed_bits,b.fixed_bits);
            path.push(op);
            self.visit(a.fixed_bits,Affine{a:a.base,b:b.base},used+c,path);
            path.pop();
        }
    }
}
fn synth(w:u32,baseline:Vec<Op>,budget:usize)->Search {
    let target=baseline.iter().fold(identity(w),|v,o|compose(o.affine(),v,w));
    let mut s=Search{left:budget,incomplete:false,best:baseline};
    s.visit(w,target,0,&mut Vec::new());
    assert_eq!(s.best.iter().fold(identity(w),|v,o|compose(o.affine(),v,w)),target);
    s
}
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
            let s=synth(w,baseline,100_000);
            assert!(!s.incomplete);
            assert_eq!(cost(&s.best),exact[&(target.a,target.b)]);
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
