//! Mixed search over exact residual constraints. Unsupported bridges are skipped.
use crate::work::{Work,Kind::*};
use crate::{Affine,bridge,routing as r,synthesis as a};
#[derive(Clone,Copy,Debug)]
pub enum Op { Affine(a::Op), Routing(r::Op) }
impl Op {
    pub fn len(self)->usize {match self {Self::Affine(o)=>o.len(),Self::Routing(o)=>o.len()}}
    pub fn bytes(self)->Vec<u8>{match self {Self::Affine(o)=>o.bytes(),Self::Routing(o)=>o.bytes()}}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Demand { Affine(u32,Affine), Routing(r::Routing) }
impl Demand {
    fn identity(self)->bool {match self {Self::Affine(w,f)=>f==a::identity(w),Self::Routing(d)=>r::satisfies(&r::identity(),&d)}}
    fn bridge(self)->Option<Self> {
        match self {
            Self::Affine(w,f) if w>0=>Some(Self::Routing(bridge::affine_to_routing(f,w)?)),
            Self::Affine(..)=>None,
            Self::Routing(d)=>{
                let w=d.iter().position(|b|*b==r::Bit::Any).unwrap_or(32);
                if w==0 || d[w..].iter().any(|b|*b!=r::Bit::Any){return None}
                Some(Self::Affine(w as u32,bridge::routing_to_affine(&d,w as u32)?))
            }
        }
    }
    fn preimage(self,op:Op)->Option<Self> {
        match (self,op) {
            (Self::Affine(w,f),Op::Affine(o)) if w>0=>{
                let (a,b)=f.residual(w,o.affine())?;
                Some(Self::Affine(a.fixed_bits,Affine{a:a.base,b:b.base}))
            }
            (Self::Routing(d),Op::Routing(o))=>Some(Self::Routing(r::residual(&o.routing(),&d)?)),
            _=>None
        }
    }
}
pub struct Search {pub work:Work,pub best:Vec<Op>,pub transitions:usize,pub incomplete:bool}
/// A baseline must have an exact proof in the supported domains.
/// Returns None if the conservative proof checker cannot establish it.
pub fn synth(demand:Demand,baseline:Vec<Op>,budget:usize)->Option<Search> {
    if baseline.iter().any(|o|matches!(o,Op::Affine(a::Op::LeaDisp(n,_)) if *n>3)){return None}
    if baseline.len()>32 || !valid(demand) || baseline.iter().any(|o|matches!(o,Op::Affine(a::Op::Shift(n)) if !(1..=31).contains(n))) || !verify(demand,&baseline){return None}
    let mut s=Search{work:Work::new(budget),best:baseline,transitions:0,incomplete:false};
    let mut path=Vec::new();
    fn visit(s:&mut Search,d:Demand,path:&mut Vec<Op>,used:usize,best:&mut usize) {
        if !s.work.take(Expand,1){return}
        if matches!(d,Demand::Routing(_)) && !s.work.take(Verify,32){return}
        if d.identity() {
            if used<*best && s.work.take(Translate,path.len()){
                *best=used;s.best=path.iter().rev().copied().collect();
            }
            return
        }
        if !s.work.take(Bound,1)||used+2>=*best{return}
        for cross in [false,true]{
            let domain=if cross{
                // Reserve scans for width, two concrete evaluations, symbolic
                // reconstruction and equality in the conservative bridge.
                if !s.work.take(Translate,6*32){return}
                let Some(q)=d.bridge() else{continue};q
            }else{d};
            let ops=a::OPS.iter().copied().map(Op::Affine).chain(r::OPS.iter().copied().map(Op::Routing));
            for op in ops{
                if !s.work.take(Generate,1){return}
                if !matches!((domain,op),(Demand::Affine(..),Op::Affine(_))|(Demand::Routing(_),Op::Routing(_))){continue}
                let n=used+op.len();
                if !s.work.take(Bound,1){return}
                if n>=*best{continue}
                let units=if matches!(domain,Demand::Routing(..)){64}else{3};
                if !s.work.take(Residual,units){return}
                s.transitions+=1;
                if let Some(next)=domain.preimage(op){
                    path.push(op);visit(s,next,path,n,best);path.pop();
                    if s.work.exhausted(){return}
                }
            }
        }
    }
    let mut best=s.best.iter().map(|o|o.len()).sum();
    visit(&mut s,demand,&mut path,0,&mut best);
    s.incomplete=s.work.exhausted();
    assert!(verify(demand,&s.best));
    Some(s)
}
fn valid(d:Demand)->bool {
    match d {
        Demand::Affine(w,f)=>w<=32 && (if w==0 {f==a::identity(0)}else{f==f.project(w)}),
        Demand::Routing(r)=>r.iter().all(|b|!matches!(b,crate::routing::Bit::Input(i,_) if *i>=32))
    }
}
fn verify(d:Demand,p:&[Op])->bool {
    // Keep both possible representations; deduplicate equivalent states.
    let mut states=vec![d];
    for &op in p.iter().rev() {
        let mut next=Vec::new();
        for d in states {
            for q in [Some(d),d.bridge()].into_iter().flatten() {
                if let Some(n)=q.preimage(op) {if !next.contains(&n){next.push(n)}}
            }
        }
        states=next;
    }
    states.into_iter().any(Demand::identity)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_complemented_shift() {
        let d=Demand::Affine(32,Affine{a:0xffff_fffe,b:0xffff_ffff});
        let baseline=vec![Op::Affine(a::Op::Mul(2)),Op::Routing(r::Op::Not)];
        let s=synth(d,baseline,10000).unwrap();
        assert_eq!(s.best.iter().map(|o|o.len()).sum::<usize>(),4);
        assert!(!s.incomplete);
    }
    #[test]
    fn reject_invalid_baseline() {
        assert!(synth(Demand::Affine(8,Affine{a:3,b:0}),vec![],100).is_none());
    }
}

#[cfg(test)]
mod independent_tests {
    use super::*;
    fn execute(p:&[Op],mut x:u32)->u32 {
        for &op in p {
            x=match op {
                Op::Affine(o)=>{let f=o.affine();(f.a.wrapping_mul(x as u64).wrapping_add(f.b)) as u32},
                Op::Routing(o)=>match o {
                    r::Op::Not=>!x,r::Op::Shl(n)=>x.wrapping_shl(n as u32),
                    r::Op::Shr(n)=>x.wrapping_shr(n as u32),
                    r::Op::Rol(n)=>x.rotate_left(n as u32),r::Op::Ror(n)=>x.rotate_right(n as u32),
                    r::Op::And(m)=>x&m,r::Op::Or(m)=>x|m,r::Op::Xor(m)=>x^m
                }
            };
        }
        x
    }
    #[test]
    fn mixed_forward_values() {
        let ops:Vec<_>=a::OPS.iter().copied().map(Op::Affine).chain(r::OPS.iter().copied().map(Op::Routing)).collect();
        for &first in &ops {for &second in &ops {
            let p=vec![first,second];
            let b=execute(&p,0)&255;
            let a=execute(&p,1).wrapping_sub(b)&255;
            let d=Demand::Affine(8,Affine{a:a as u64,b:b as u64});
            if let Some(s)=synth(d,p.clone(),1000) {
                for x in 0..256 {assert_eq!(execute(&p,x)&255,execute(&s.best,x)&255);}
                for x in [0x80000000,0xffffffff,0x12345678,0xabcdef00] {
                    assert_eq!(execute(&p,x)&255,execute(&s.best,x)&255);
                }
            }
        }}
    }
}

/// Emit a native function from a verified mixed-domain demand.
/// For partial demands, only the demanded output bits are specified.
pub fn compile(demand:Demand,baseline:Vec<Op>,budget:usize)->Option<Vec<u8>> {
    Some(compile_metered(demand,baseline,budget)?.0)
}
pub fn compile_metered(demand:Demand,baseline:Vec<Op>,budget:usize)->Option<(Vec<u8>,Work)>{
    let s=synth(demand,baseline,budget)?;
    let mut work=s.work;
    let mut code=vec![0x89,0xf8];
    for op in s.best {code.extend(op.bytes());}
    code.push(0xc3);
    if let Demand::Affine(32,f)=demand {
        let (candidate,remaining)=crate::abi::compile_metered(f,work);
        work=remaining;
        if candidate.len()<code.len(){code=candidate;}
    }
    if let Demand::Routing(d)=demand {
        if let Some(p)=r::derive(&d){
            let mut candidate=vec![0x89,0xf8];
            for op in p {candidate.extend(op.bytes());}
            candidate.push(0xc3);
            if candidate.len()<code.len(){code=candidate;}
        }
    }
    Some((code,work))
}
