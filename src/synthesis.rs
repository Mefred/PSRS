use crate::{Affine, preimage};
type Entry = ((u32,u64,u64),usize);
const MEMO_SLOTS: usize = 128;
fn slot(k:(u32,u64,u64))->usize {
    let h=k.1.wrapping_mul(0x9e3779b97f4a7c15) ^ k.2.rotate_left(23) ^ (k.0 as u64).wrapping_mul(0xbf58476d1ce4e5b9);
    ((h ^ (h >> 32)) as usize) & (MEMO_SLOTS-1)
}


// Fixed EAX input/output, low 1..32 bits demanded, flags dead.
// This experimental grammar is deliberately finite.
#[derive(Clone, Copy, Debug)]
pub enum Op { Add(i8), Mul(i8), Shift(u8), Neg, Zero }
impl Op {
    pub fn affine(self) -> Affine {
        match self {
            Self::Add(d) => Affine { a:1,b:d as i64 as u64 },
            Self::Mul(s) => Affine { a:s as i64 as u64,b:0 },
            Self::Shift(s) => Affine { a:1u64<<s,b:0 },
            Self::Neg => Affine { a:u64::MAX,b:0 },
            Self::Zero => Affine { a:0,b:0 },
        }
    }
    pub fn len(self) -> usize { match self { Self::Shift(1)|Self::Neg|Self::Zero => 2, _ => 3 } }
    pub fn bytes(self) -> Vec<u8> {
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
pub const OPS: &[Op] = &[Op::Zero,Op::Neg,Op::Shift(1),Op::Shift(2),Op::Shift(3),
    Op::Add(1),Op::Add(-1),Op::Add(3),Op::Mul(3),Op::Mul(5),Op::Mul(7)];
pub fn compose(outer: Affine, inner: Affine, w:u32) -> Affine {
    if w==0 { return Affine{a:0,b:0}; }
    Affine { a:outer.a.wrapping_mul(inner.a),
        b:outer.a.wrapping_mul(inner.b).wrapping_add(outer.b) }.project(w)
}
pub fn identity(w:u32)->Affine {
    if w==0 { Affine{a:0,b:0} } else { Affine{a:1,b:0}.project(w) }
}
pub fn cost(p:&[Op])->usize { p.iter().map(|o|o.len()).sum() }
pub struct Search { pub left:usize, pub incomplete:bool, pub best:Vec<Op>, pub transitions:usize, pub rejected:usize, pub visited:usize, best_cost:usize, seen:[Option<Entry>;MEMO_SLOTS], memo:bool, pub dominated:usize }
impl Search {
    fn visit(&mut self,w:u32,target:Affine,used:usize,path:&mut Vec<Op>) {
        self.visited+=1;
        if target==identity(w) {
            if used<self.best_cost { self.best=path.iter().rev().copied().collect(); self.best_cost=used; }
            return;
        }
        let key=(w,target.a,target.b);
        if self.memo && self.seen[slot(key)].is_some_and(|(k,old)|k==key && old<=used) { self.dominated+=1; return; }
        // Only record a state after complete exploration. Incomplete states
        // must never be used as proofs of infeasibility.
        for &op in OPS {
            let c=op.len();
            if used+c>=self.best_cost { continue; }
            if self.left==0 { self.incomplete=true; return; }
            self.left-=1;
            self.transitions+=1;
            let f=op.affine();
            let Some(a)=preimage(w,f.a,target.a) else {self.rejected+=1; continue};
            let Some(b)=preimage(w,f.a,target.b.wrapping_sub(f.b)) else {self.rejected+=1; continue};
            // Both coefficients have the same residual modulus. All high
            // bits are free, so no preimage enumeration is needed.
            debug_assert_eq!(a.fixed_bits,b.fixed_bits);
            path.push(op);
            self.visit(a.fixed_bits,Affine{a:a.base,b:b.base},used+c,path);
            path.pop();
            if self.incomplete { return; }
        }
        if self.memo { self.seen[slot(key)]=Some((key,used)); }
    }
}
pub fn synth(w:u32,baseline:Vec<Op>,budget:usize)->Search {
    synth_with_memo(w,baseline,budget,false)
}
/// Experimental direct-mapped memoization; collisions only evict entries.
pub fn synth_with_memo(w:u32,baseline:Vec<Op>,budget:usize,memo:bool)->Search {
    assert!((1..=32).contains(&w));
    assert!(baseline.len() <= 32);
    assert!(baseline.iter().all(|o| match o { Op::Shift(s) => (1..=31).contains(s), _ => true }));
    let target=baseline.iter().fold(identity(w),|v,o|compose(o.affine(),v,w));
    let best_cost=cost(&baseline);
    let mut s=Search{left:budget,incomplete:false,best:baseline,transitions:0,rejected:0,visited:0,best_cost,seen:[None;MEMO_SLOTS],memo,dominated:0};
    s.visit(w,target,0,&mut Vec::new());
    assert_eq!(s.best.iter().fold(identity(w),|v,o|compose(o.affine(),v,w)),target);
    s
}
