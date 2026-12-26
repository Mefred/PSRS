use crate::{Affine,work::{Work,Outcome,Kind::*}};
#[derive(Clone, Copy)]
struct ResidualStep { shift:u32, inverse:u64, offset:u64 }
const fn odd_inverse(odd:u64)->u64 {
    let mut inv=1u64;
    let mut i=0;
    while i<6 { inv=inv.wrapping_mul(2u64.wrapping_sub(odd.wrapping_mul(inv))); i+=1; }
    inv
}
impl ResidualStep {
    const fn new(f:Affine)->Self {
        let shift=f.a.trailing_zeros();
        let inverse=if shift==64 {0} else {odd_inverse(f.a>>shift)};
        Self{shift,inverse,offset:f.b}
    }
    fn apply(self,w:u32,target:Affine)->Option<(u32,Affine)> {
        let t=self.shift.min(w);
        let low=(1u64<<t)-1;
        let b=target.b.wrapping_sub(self.offset) & ((1u64<<w)-1);
        if (target.a|b)&low!=0 {return None}
        let n=w-t;
        let mask=(1u64<<n)-1;
        Some((n,Affine{a:(target.a>>t).wrapping_mul(self.inverse)&mask,
            b:(b>>t).wrapping_mul(self.inverse)&mask}))
    }
}
const fn steps()->[ResidualStep;OPS.len()] {
    let mut out=[ResidualStep::new(Affine{a:0,b:0});OPS.len()];
    let mut i=0;
    while i<OPS.len() {out[i]=ResidualStep::new(OPS[i].affine()); i+=1;}
    out
}
const STEPS:[ResidualStep;OPS.len()]=steps();
// Eliminate globally equivalent instructions only when a no-larger
// encoding exists. Flags are dead and all forms use the same register.
const fn active()->[bool;OPS.len()] {
    let mut out=[true;OPS.len()];
    let mut i=0;
    while i<OPS.len() {
        let a=OPS[i].affine();
        let mut j=0;
        while j<OPS.len() {
            let b=OPS[j].affine();
            if a.a==b.a && a.b==b.b &&
                (OPS[j].len()<OPS[i].len() || (OPS[j].len()==OPS[i].len() && j<i)) {
                out[i]=false;
            }
            j+=1;
        }
        i+=1;
    }
    out
}
const ACTIVE:[bool;OPS.len()]=active();

type Entry = ((u32,u64,u64),usize);
const MEMO_SLOTS: usize = 128;
fn slot(k:(u32,u64,u64))->usize {
    let h=k.1.wrapping_mul(0x9e3779b97f4a7c15) ^ k.2.rotate_left(23) ^ (k.0 as u64).wrapping_mul(0xbf58476d1ce4e5b9);
    ((h ^ (h >> 32)) as usize) & (MEMO_SLOTS-1)
}


// Fixed EAX input/output, low 1..32 bits demanded, flags dead.
// This experimental grammar is deliberately finite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op { Add(i8), Mul(i8), Shift(u8), Neg, Zero, Inc, Dec, Not, Lea3, Lea5, Lea9, AddWide(i32), MulWide(i32), Mov(u32), LeaDisp(u8,i8) }
impl Op {
    pub const fn affine(self) -> Affine {
        match self {
            Self::LeaDisp(scale,d) => Affine{a:1+(1u64<<scale),b:d as i64 as u64},
            Self::Mov(v) => Affine{a:0,b:v as u64},
            Self::AddWide(d) => Affine{a:1,b:d as i64 as u64},
            Self::MulWide(s) => Affine{a:s as i64 as u64,b:0},
            Self::Add(d) => Affine { a:1,b:d as i64 as u64 },
            Self::Mul(s) => Affine { a:s as i64 as u64,b:0 },
            Self::Shift(s) => Affine { a:1u64<<s,b:0 },
            Self::Neg => Affine { a:u64::MAX,b:0 },
            Self::Zero => Affine { a:0,b:0 },
            Self::Inc => Affine{a:1,b:1}, Self::Dec => Affine{a:1,b:u64::MAX},
            Self::Not => Affine{a:u64::MAX,b:u64::MAX},
            Self::Lea3 => Affine{a:3,b:0}, Self::Lea5 => Affine{a:5,b:0}, Self::Lea9 => Affine{a:9,b:0},
        }
    }
    pub const fn len(self) -> usize { match self { Self::Shift(1)|Self::Neg|Self::Zero|Self::Inc|Self::Dec|Self::Not => 2, Self::LeaDisp(_,_) => 4, Self::AddWide(_) | Self::Mov(_) => 5, Self::MulWide(_) => 6, _ => 3 } }
    pub fn bytes(self) -> Vec<u8> {
        match self {
            Self::LeaDisp(scale,d) => vec![0x8d,0x44,scale<<6,d as u8],
            Self::Mov(v) => {let mut b=vec![0xb8];b.extend(v.to_le_bytes());b},
            Self::AddWide(d) => {let mut b=vec![0x05];b.extend(d.to_le_bytes());b},
            Self::MulWide(d) => {let mut b=vec![0x69,0xc0];b.extend(d.to_le_bytes());b},
            Self::Add(d) => vec![0x83,0xc0,d as u8],
            Self::Mul(s) => vec![0x6b,0xc0,s as u8],
            Self::Shift(1) => vec![0xd1,0xe0],
            Self::Shift(s) => vec![0xc1,0xe0,s],
            Self::Neg => vec![0xf7,0xd8],
            Self::Zero => vec![0x31,0xc0],
            Self::Inc => vec![0xff,0xc0], Self::Dec => vec![0xff,0xc8], Self::Not => vec![0xf7,0xd0],
            Self::Lea3 => vec![0x8d,0x04,0x40], Self::Lea5 => vec![0x8d,0x04,0x80], Self::Lea9 => vec![0x8d,0x04,0xc0],
        }
    }
}
pub const OPS: &[Op] = &[Op::Zero,Op::Neg,Op::Shift(1),Op::Shift(2),Op::Shift(3),
    Op::Add(1),Op::Add(-1),Op::Add(3),Op::Mul(3),Op::Mul(5),Op::Mul(7),Op::Inc,Op::Dec,Op::Not,Op::Lea3,Op::Lea5,Op::Lea9];
pub fn compose(outer: Affine, inner: Affine, w:u32) -> Affine {
    if w==0 { return Affine{a:0,b:0}; }
    Affine { a:outer.a.wrapping_mul(inner.a),
        b:outer.a.wrapping_mul(inner.b).wrapping_add(outer.b) }.project(w)
}
pub fn identity(w:u32)->Affine {
    if w==0 { Affine{a:0,b:0} } else { Affine{a:1,b:0}.project(w) }
}
pub fn cost(p:&[Op])->usize { p.iter().map(|o|o.len()).sum() }
pub struct Search {
    pub left:usize, pub incomplete:bool, pub best:Vec<Op>,
    pub transitions:usize, pub rejected:usize, pub visited:usize,
    pub work: Work, pub outcome: Outcome,
    best_cost:usize, seen:[Option<Entry>;MEMO_SLOTS], memo:bool, pub dominated:usize
}
impl Search {
    /// Size-constrained query. Infeasibility requires a completed proof
    /// over OPS with an incumbent belonging to that same grammar.
    pub fn meets_limit(&self,bytes:usize)->Outcome {
        if self.outcome==Outcome::Optimal && self.best_cost>bytes {
            Outcome::Infeasible
        } else {self.outcome}
    }

    fn start(best:Vec<Op>,budget:usize,memo:bool)->Self{
        Self{best_cost:cost(&best),best,left:budget,incomplete:false,transitions:0,rejected:0,
             visited:0,seen:[None;MEMO_SLOTS],memo,dominated:0,work:Work::new(budget),outcome:Outcome::Heuristic}
    }
    fn finish(mut self,w:u32,target:Affine,exact:bool)->Self{
        self.left=self.work.remaining();
        self.incomplete=self.work.exhausted();
        self.outcome=if self.incomplete{Outcome::Exhausted}else if exact{Outcome::Optimal}else{Outcome::Heuristic};
        // Mandatory validation of the returned program, including at budget zero.
        assert_eq!(self.best.iter().fold(identity(w),|v,o|compose(o.affine(),v,w)),target);
        self
    }
    fn visit(&mut self,w:u32,target:Affine,used:usize,path:&mut Vec<Op>) {
        if !self.work.take(Expand,1){return}
        self.visited+=1;
        if target==identity(w) {
            if used<self.best_cost && self.work.take(Verify,path.len()) {
                self.best=path.iter().rev().copied().collect(); self.best_cost=used;
            }
            return;
        }
        if !self.work.take(Bound,1)||used+2>=self.best_cost{return}
        let key=(w,target.a,target.b);
        if self.memo {
            if !self.work.take(Memo,1){return}
            if self.seen[slot(key)].is_some_and(|(k,old)|k==key && old<=used) { self.dominated+=1; return; }
        }
        for (i,&op) in OPS.iter().enumerate() {
            if !self.work.take(Generate,1){return}
            if !ACTIVE[i] {continue;}
            let c=op.len();
            if used+c>=self.best_cost { continue; }
            if !self.work.take(Residual,1){return}
            self.transitions+=1;
            let Some((n,residual))=STEPS[i].apply(w,target) else {self.rejected+=1; continue};
            path.push(op);
            self.visit(n,residual,used+c,path);
            path.pop();
            if self.work.exhausted() { return; }
        }
        // Same demanded width and residual imply identical continuations in
        // this one-register, flags-dead grammar. Never cache interrupted work.
        if self.memo && self.work.take(Memo,1) { self.seen[slot(key)]=Some((key,used)); }
    }
}
pub fn synth(w:u32,baseline:Vec<Op>,budget:usize)->Search {
    synth_with_memo(w,baseline,budget,false)
}
/// Experimental direct-mapped memoization; collisions only evict entries.
pub fn synth_with_memo(w:u32,baseline:Vec<Op>,budget:usize,memo:bool)->Search {
    assert!((1..=32).contains(&w));
    assert!(baseline.len() <= 32);
    assert!(baseline.iter().all(|o| match o { Op::Shift(s) => (1..=31).contains(s), Op::LeaDisp(s,_)=>*s<=3, _ => true }));
    let target=baseline.iter().fold(identity(w),|v,o|compose(o.affine(),v,w));
    let exact=baseline.iter().all(|op|OPS.contains(op));
    let mut s=Search::start(baseline,budget,memo);
    if target==identity(w){s.best.clear();s.best_cost=0;}
    else{s.visit(w,target,0,&mut Vec::new());}
    s.finish(w,target,exact)

}

#[cfg(test)]
mod residual_tests {
    use super::*;
    #[test]
    fn specialized_matches_general() {
        for w in 1..=6 {
            for a in 0..(1u64<<w) { for b in 0..(1u64<<w) {
                let f=Affine{a,b};
                for (i,&op) in OPS.iter().enumerate() {
                    let expected=f.residual(w,op.affine()).map(|(a,b)|(a.fixed_bits,Affine{a:a.base,b:b.base}));
                    assert_eq!(STEPS[i].apply(w,f),expected);
                }
            }}
        }
    }
}

/** Derive a direct affine realization without enumerating immediate operands.
 * This is a constructive incumbent, not a proof of global optimality.
 */
pub fn derive(w:u32,target:Affine)->Vec<Op> {
    assert!((1..=32).contains(&w));
    let f=target.project(w);
    let signed=|v:u64| ((v << (64-w)) as i64 >> (64-w)) as i32;
    let mut p=Vec::new();
    if f.a!=1 {
        let k=signed(f.a);
        p.push(if f.a==0 {Op::Zero}
            else if k == -1 {Op::Neg}
            else if f.a.is_power_of_two() {Op::Shift(f.a.trailing_zeros() as u8)}
            else if let Ok(k)=i8::try_from(k){Op::Mul(k)}
            else {Op::MulWide(k)});
    }
    let b=signed(f.b);
    if b!=0 {
        p.push(match b {1=>Op::Inc,-1=>Op::Dec,_=>if let Ok(b)=i8::try_from(b){Op::Add(b)}else{Op::AddWide(b)}});
    }
    for scale in 0..=3 {
        if let Ok(d)=i8::try_from(b) {
            let op=Op::LeaDisp(scale,d);
            if op.affine().project(w)==f && op.len()<cost(&p){p=vec![op];}
        }
    }
    if f.a==0 && cost(&p)>5 {p=vec![Op::Mov(f.b as u32)];}
    // NOT is a compact special case of -x-1.
    if f== (Affine{a:u64::MAX,b:u64::MAX}).project(w) && cost(&p)>2 {p=vec![Op::Not];}
    assert_eq!(p.iter().fold(identity(w),|v,o|compose(o.affine(),v,w)),f);
    p
}
/// Optimize a derived incumbent using the existing finite residual grammar.
pub fn synth_affine(w:u32,target:Affine,budget:usize)->Search {
    synth(w,derive(w,target),budget)
}
#[cfg(test)]
mod derived_tests {
    use super::*;
    #[test]
    fn all_small_affine_targets() {
        for w in 1..=8 {for a in 0..(1u64<<w) {for b in 0..(1u64<<w) {
            let p=derive(w,Affine{a,b});
            assert!(cost(&p)<=11);
            assert!(p.iter().all(|o|o.len()==o.bytes().len()));
        }}}
    }
    #[test]
    fn wide_immediates() {
        let p=derive(32,Affine{a:0x12345678,b:0xabcdef01});
        assert_eq!(cost(&p),11);
        assert_eq!(p[0].bytes(),vec![0x69,0xc0,0x78,0x56,0x34,0x12]);
        assert_eq!(p[1].bytes(),vec![0x05,1,0xef,0xcd,0xab]);
    }
}

/// Admissible lower bound for the affine instruction grammar, including
/// derived immediate instructions. Not a bound for unrestricted x86.
pub fn lower_bound(w:u32,f:Affine)->usize {
    metered_bound(w,f,&mut Work::new(usize::MAX)).unwrap()
}
fn metered_bound(w:u32,f:Affine,work:&mut Work)->Option<usize> {
    if f==identity(w){return Some(0)}
    // A sequence shorter than four bytes must be a single instruction.
    // Check all two-byte forms, then all possible three-byte forms
    // algebraically, without enumerating their immediate operands.
    for op in [Op::Zero,Op::Neg,Op::Inc,Op::Dec,Op::Not,Op::Shift(1)] {
        if !work.take(Bound,1){return None}
        if op.affine().project(w)==f{return Some(2)}
    }
    if !work.take(Bound,2){return None}
    let signed=|v:u64| ((v << (64-w)) as i64 >> (64-w)) as i32;
    if (f.a==1 && i8::try_from(signed(f.b)).is_ok()) ||
       (f.b==0 && (i8::try_from(signed(f.a)).is_ok() || f.a.is_power_of_two() || [3,5,9].contains(&f.a))) {return Some(3)}
    if [2,3,5,9].iter().any(|&a| (a & ((1u64<<w)-1))==f.a) && i8::try_from(signed(f.b)).is_ok(){return Some(4)}
    // Remaining four-byte forms are two two-byte instructions.
    // If neither composition matches, five bytes is an admissible bound.
    let short=[Op::Zero,Op::Neg,Op::Inc,Op::Dec,Op::Not,Op::Shift(1)];
    for a in short {for b in short {
        if !work.take(Bound,1){return None}
        if compose(b.affine(),a.affine(),w)==f{return Some(4)}
    }}
    Some(5)
}

/** Dynamic constructive completion at each residual state.
 * Exhaustiveness is relative to the fixed grammar plus these completions,
 * not the entire x86 instruction set.
 */
pub fn synth_dynamic(w:u32,target:Affine,budget:usize)->Search {
    dynamic_with_work(w,target,Work::new(budget))
}
pub(crate) fn dynamic_with_work(w:u32,target:Affine,work:Work)->Search {
    let baseline=derive(w,target);
    let target=target.project(w);
    let mut s=Search::start(baseline,work.remaining(),false);
    s.work=work;
    fn visit(s:&mut Search,w:u32,f:Affine,used:usize,path:&mut Vec<Op>) {
        if !s.work.take(Expand,1){return}
        s.visited+=1;
        if f==identity(w) {
            if used<s.best_cost && s.work.take(Verify,path.len()) {s.best=path.iter().rev().copied().collect();s.best_cost=used;}
            return
        }
        let Some(bound)=metered_bound(w,f,&mut s.work) else{return};
        if used+bound>=s.best_cost{return}
        // Charge constructive completion separately from fixed transitions.
        if !s.work.take(Generate,5)||!s.work.take(Verify,2){return}
        s.transitions+=1;
        let prefix=derive(w,f);
        let c=used+cost(&prefix);
        if c<s.best_cost && s.work.take(Verify,path.len()+prefix.len()+1) {
            s.best=prefix.into_iter().chain(path.iter().rev().copied()).collect();
            s.best_cost=c;
        }
        // Derive a suffix that removes the additive coefficient exactly.
        // This is one candidate, not an enumeration of the immediate space.
        let signed=((f.b << (64-w)) as i64 >> (64-w)) as i32;
        if signed!=0 {
            let op=match signed {1=>Op::Inc,-1=>Op::Dec,
                _=>if let Ok(k)=i8::try_from(signed){Op::Add(k)}else{Op::AddWide(signed)}};
            if used+op.len()+2<s.best_cost {
                if !s.work.take(Residual,1)||!s.work.take(Generate,5)||!s.work.take(Verify,2){return}
                s.transitions+=1;
                let prefix=derive(w,Affine{a:f.a,b:0});
                let c=used+op.len()+cost(&prefix);
                if c<s.best_cost && s.work.take(Verify,path.len()+prefix.len()+1) {
                    s.best=prefix.into_iter().chain(std::iter::once(op)).chain(path.iter().rev().copied()).collect();
                    s.best_cost=c;
                }
            }
        }
        // Derive a multiplicative suffix when the constant is divisible by
        // the coefficient modulo the demanded width. Try the canonical
        // preimage, and its signed representative through derive().
        if f.a!=0 && f.a!=1 {
            if !s.work.take(Generate,5)||!s.work.take(Verify,2){return}
            let op=derive(w,Affine{a:f.a,b:0})[0];
            if used+op.len()+2<s.best_cost {
                if !s.work.take(Residual,1)||!s.work.take(Generate,5)||!s.work.take(Verify,2){return}
                s.transitions+=1;
                if let Some((n,r))=ResidualStep::new(op.affine()).apply(w,f) {
                    let prefix=if n==0 {Vec::new()}else{derive(n,r)};
                    let c=used+op.len()+cost(&prefix);
                    if c<s.best_cost && s.work.take(Verify,path.len()+prefix.len()+1) {
                        s.best=prefix.into_iter().chain(std::iter::once(op)).chain(path.iter().rev().copied()).collect();
                        s.best_cost=c;
                    }
                }
            }
        }
        // Every nonidentity continuation needs at least one two-byte instruction.
        if used+2>=s.best_cost{return}
        for (i,&op) in OPS.iter().enumerate() {
            if !s.work.take(Generate,1){return}
            if !ACTIVE[i] || used+op.len()>=s.best_cost {continue}
            if !s.work.take(Residual,1){return}
            s.transitions+=1;
            if let Some((n,r))=STEPS[i].apply(w,f) {
                path.push(op);visit(s,n,r,used+op.len(),path);path.pop();
                if s.work.exhausted(){return}
            }else{s.rejected+=1;}
        }
    }
    visit(&mut s,w,target,0,&mut Vec::new());
    s.finish(w,target,false)
}
#[cfg(test)]
mod dynamic_tests {
    use super::*;
    #[test]
    fn derived_residual_immediate() {
        // 254*x = (127*x)<<1; 5 bytes rather than a 6-byte imm32 multiply.
        let s=synth_dynamic(32,Affine{a:254,b:0},10000);
        assert!(cost(&s.best)<=5);
        assert!(s.transitions<=10000);
    }
    #[test]
    fn factor_additive_constant() {
        // 37*(x+100) uses two imm8 instructions rather than an imm32 add.
        let f=Affine{a:37,b:3700};
        assert_eq!(cost(&derive(32,f)),8);
        let s=synth_dynamic(32,f,1000);
        assert!(cost(&s.best)<=6);
    }
    #[test]
    fn bounded_dynamic_targets() {
        let mut x=1u64;
        for w in [8,16,32] {for _ in 0..256 {
            x=x.wrapping_mul(6364136223846793005).wrapping_add(1);
            let f=Affine{a:x>>32,b:x&0xffff_ffff}.project(w);
            for budget in [0,10,100] {
                let s=synth_dynamic(w,f,budget);
                assert!(s.transitions<=budget);
                assert!(cost(&s.best)<=cost(&derive(w,f)));
            }
        }}
    }
}

#[cfg(test)]
mod constant_tests {
    use super::*;
    #[test]
    fn constant_encoding() {
        let p=derive(32,Affine{a:0,b:0x12345678});
        assert_eq!(cost(&p),5);
        assert_eq!(p[0].bytes(),vec![0xb8,0x78,0x56,0x34,0x12]);
        assert_eq!(cost(&derive(32,Affine{a:0,b:0})),2);
    }
}

#[cfg(test)]
mod bound_tests {
    use super::*;
    #[test]
    fn single_instruction_bounds() {
        for w in 1..=32 {
            for op in OPS.iter().copied().chain((-128i16..=127).flat_map(|k|[Op::Add(k as i8),Op::Mul(k as i8)])).chain((1..32).map(Op::Shift)) {
                assert!(lower_bound(w,op.affine().project(w))<=op.len());
            }
        }
    }
    #[test]
    fn two_instruction_bounds() {
        for w in 1..=8 {for &a in OPS {for &b in OPS {
            let f=compose(b.affine(),a.affine(),w);
            assert!(lower_bound(w,f)<=a.len()+b.len());
        }}}
    }
}

#[cfg(test)]
mod stronger_bound_tests {
    use super::*;
    #[test]
    fn wide_bound() {
        assert_eq!(lower_bound(32,Affine{a:0x12345678,b:0xabcdef01}),5);
        assert_eq!(lower_bound(32,Affine{a:2,b:1}),4);
        assert!(lower_bound(32,Op::Mov(0x12345678).affine())<=5);
    }
}

#[cfg(test)]
mod lea_disp_tests {
    use super::*;
    #[test]
    fn fused_scaled_add() {
        for scale in 0..=3 {for d in -128i16..=127 {
            let op=Op::LeaDisp(scale,d as i8);
            let f=op.affine().project(32);
            assert!(cost(&derive(32,f))<=4);
            assert!(lower_bound(32,f)<=4);
            assert_eq!(op.bytes().len(),4);
        }}
        assert_eq!(derive(32,Affine{a:5,b:42})[0].bytes(),vec![0x8d,0x44,0x80,42]);
    }
}
