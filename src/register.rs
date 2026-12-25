//! Linear observable demands over EAX, ECX, EDX, ESI and EDI.
pub const N:usize=5;
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub struct Demand {pub coeff:[u32;N],pub constant:u32}
#[derive(Clone,Copy,Debug)]
pub enum Op {Mov(usize,usize),Add(usize,usize),Sub(usize,usize),Mul(usize,u32),Imm(usize,u32),Lea(usize,usize,usize,u8,u32)}
impl Demand {
    /// Substitute the exact instruction semantics into the downstream
    /// linear observation. All arithmetic is modulo 2^32.
    pub fn before(mut self,op:Op)->Self {
        match op {
            Op::Mov(d,s)=>{let k=self.coeff[d];self.coeff[d]=0;self.coeff[s]=self.coeff[s].wrapping_add(k);}
            Op::Add(d,s)=>{self.coeff[s]=self.coeff[s].wrapping_add(self.coeff[d]);}
            Op::Sub(d,s)=>{self.coeff[s]=self.coeff[s].wrapping_sub(self.coeff[d]);}
            Op::Mul(d,k)=>self.coeff[d]=self.coeff[d].wrapping_mul(k),
            Op::Imm(d,v)=>{self.constant=self.constant.wrapping_add(self.coeff[d].wrapping_mul(v));self.coeff[d]=0;}
            Op::Lea(d,b,i,s,c)=>{
                let k=self.coeff[d];self.coeff[d]=0;
                self.coeff[b]=self.coeff[b].wrapping_add(k);
                self.coeff[i]=self.coeff[i].wrapping_add(k.wrapping_mul(1u32<<s));
                self.constant=self.constant.wrapping_add(k.wrapping_mul(c));
            }
        }self
    }
    pub fn eval(self,r:[u32;N])->u32 {
        self.coeff.into_iter().zip(r).fold(self.constant,|v,(k,x)|v.wrapping_add(k.wrapping_mul(x)))
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn independent_preimages(){
        let mut seed=123456789u32;
        for _ in 0..128 {
            let mut next=||{seed=seed.wrapping_mul(1664525).wrapping_add(1013904223);seed};
            let r=std::array::from_fn(|_|next());
            let q=Demand{coeff:std::array::from_fn(|_|next()),constant:next()};
            for d in 0..N {for s in 0..N {
                for op in [Op::Mov(d,s),Op::Add(d,s),Op::Sub(d,s),Op::Mul(d,37),Op::Imm(d,42),Op::Lea(d,s,d,3,42)]{
                    let mut out=r;
                    match op {
                        Op::Mov(d,s)=>out[d]=r[s],
                        Op::Add(d,s)=>out[d]=r[d].wrapping_add(r[s]),
                        Op::Sub(d,s)=>out[d]=r[d].wrapping_sub(r[s]),
                        Op::Mul(d,k)=>out[d]=r[d].wrapping_mul(k),
                        Op::Imm(d,v)=>out[d]=v,
                        Op::Lea(d,b,i,s,c)=>out[d]=r[b].wrapping_add(r[i]<<s).wrapping_add(c),
                    }
                    assert_eq!(q.before(op).eval(r),q.eval(out));
                }
            }}
        }
    }
}

/// Exact encodings for the five supported caller-saved registers.
impl Op {
    pub fn bytes(self)->Vec<u8>{
        let r=|i:usize|[0u8,1,2,6,7][i];
        match self {
            Self::Mov(d,s)=>vec![0x89,0xc0|(r(s)<<3)|r(d)],
            Self::Add(d,s)=>vec![0x01,0xc0|(r(s)<<3)|r(d)],
            Self::Sub(d,s)=>vec![0x29,0xc0|(r(s)<<3)|r(d)],
            Self::Mul(d,k)=>{
                let m=0xc0|(r(d)<<3)|r(d);
                if let Ok(v)=i8::try_from(k as i32){vec![0x6b,m,v as u8]}
                else{let mut p=vec![0x69,m];p.extend(k.to_le_bytes());p}
            }
            Self::Imm(d,v)=>{let mut p=vec![0xb8+r(d)];p.extend(v.to_le_bytes());p}
            Self::Lea(d,b,i,s,c)=>{
                assert!(s<4);
                let m=(r(d)<<3)|4;let sib=(s<<6)|(r(i)<<3)|r(b);
                if c==0{vec![0x8d,m,sib]}
                else if let Ok(v)=i8::try_from(c as i32){vec![0x8d,0x40|m,sib,v as u8]}
                else{let mut p=vec![0x8d,0x80|m,sib];p.extend(c.to_le_bytes());p}
            }
        }
    }
}
/// Remove instructions that do not change the final linear observation.
/// Only EAX is live at exit; flags and all other registers are dead.
pub fn eliminate_dead(p:&[Op])->Vec<Op>{
    let mut demand=Demand{coeff:[1,0,0,0,0],constant:0};
    let mut kept=Vec::new();
    for &op in p.iter().rev(){
        let before=demand.before(op);
        if before!=demand {kept.push(op);demand=before;}
    }
    kept.reverse();kept
}
#[cfg(test)]
mod encoding_tests{
    use super::*;
    #[test]fn dead_register_write(){
        let p=[Op::Imm(1,42),Op::Mov(0,4),Op::Add(0,3),Op::Imm(2,99)];
        let q=eliminate_dead(&p);
        assert_eq!(q.len(),2);
        assert_eq!(q.iter().flat_map(|o|o.bytes()).collect::<Vec<_>>(),vec![0x89,0xf8,0x01,0xf0]);
    }
}

/// Optimize a pure straight-line region with EAX as its only live output.
/// Search backward from the output observation to the original entry
/// observation, preserving all five possible incoming register values.
pub fn synth(p:&[Op],budget:usize)->(Vec<Op>,usize){
    let exit=Demand{coeff:[1,0,0,0,0],constant:0};
    let target=p.iter().rev().fold(exit,|d,&o|d.before(o));
    let mut best=eliminate_dead(p);
    let mut best_cost=best.iter().map(|o|o.bytes().len()).sum::<usize>();
    let mut grammar=Vec::new();
    for d in 0..N {for s in 0..N {
        if d!=s {grammar.push(Op::Mov(d,s));}
        grammar.push(Op::Add(d,s));grammar.push(Op::Sub(d,s));
        for scale in 0..4 {grammar.push(Op::Lea(d,d,s,scale,0));}
    }}
    // Derive direct LEA operands and constants from the entry demand.
    // These candidates are exact one-instruction completions when
    // their backward observation equals the target.
    for b in 0..N {for i in 0..N {for scale in 0..4 {
        let op=Op::Lea(0,b,i,scale,target.constant);
        if exit.before(op)==target {grammar.insert(0,op);}
    }}}
    if target.coeff==[0;N]{grammar.insert(0,Op::Imm(0,target.constant));}
    grammar.extend_from_slice(p);
    let grammar:Vec<_>=grammar.into_iter().map(|o|(o,o.bytes().len())).collect();
    let mut work=0;
    let mut seen=std::collections::HashMap::new();
    fn visit(d:Demand,target:Demand,g:&[(Op,usize)],path:&mut Vec<Op>,used:usize,best:&mut Vec<Op>,cost:&mut usize,work:&mut usize,budget:usize,seen:&mut std::collections::HashMap<Demand,usize>){
        if d==target {if used<*cost {*cost=used;*best=path.iter().rev().copied().collect();}return}
        if seen.get(&d).is_some_and(|&old|old<=used){return}
        if seen.len()<4096 {seen.insert(d,used);}
        if used+2>=*cost{return}
        // Solve immediate operands from the current residual, not just the root.
        for dreg in 0..N {
            if d.coeff[dreg]==0 {continue}
            if *work>=budget{return}
            *work+=1;
            if let Some(k)=crate::preimage(32,d.coeff[dreg] as u64,target.coeff[dreg] as u64){
                let op=Op::Mul(dreg,k.base as u32);
                let n=op.bytes().len();
                if used+n<*cost && d.before(op)==target {
                    *cost=used+n;*best=std::iter::once(op).chain(path.iter().rev().copied()).collect();
                }
            }
            if *work>=budget{return}
            *work+=1;
            if let Some(k)=crate::preimage(32,d.coeff[dreg] as u64,target.constant.wrapping_sub(d.constant) as u64){
                let op=Op::Imm(dreg,k.base as u32);
                let n=op.bytes().len();
                if used+n<*cost && d.before(op)==target {
                    *cost=used+n;*best=std::iter::once(op).chain(path.iter().rev().copied()).collect();
                }
            }
        }
        for &(o,n) in g {
            if used+n>=*cost {continue}
            if *work>=budget{return}
            *work+=1;
            let q=d.before(o);
            if q==d{continue}
            path.push(o);visit(q,target,g,path,used+n,best,cost,work,budget,seen);path.pop();
        }
    }
    visit(exit,target,&grammar,&mut Vec::new(),0,&mut best,&mut best_cost,&mut work,budget,&mut seen);
    assert_eq!(best.iter().rev().fold(exit,|d,&o|d.before(o)),target);
    (best,work)
}
#[cfg(test)]
mod search_tests{
    use super::*;
    #[test]fn redundant_register_transfer(){
        let p=[Op::Mov(1,4),Op::Mov(0,1)];
        let (q,w)=synth(&p,10000);
        assert!(w<=10000);
        assert_eq!(q.iter().flat_map(|o|o.bytes()).collect::<Vec<_>>(),vec![0x89,0xf8]);
    }
}

#[cfg(test)]
mod derived_tests {
    use super::*;
    #[test]fn fuse_scaled_displacement(){
        let p=[Op::Mov(0,3),Op::Mul(0,4),Op::Add(0,4),Op::Imm(1,42),Op::Add(0,1)];
        let (q,w)=synth(&p,100);
        assert!(w<=100);
        assert_eq!(q.iter().flat_map(|o|o.bytes()).collect::<Vec<_>>(),vec![0x8d,0x44,0xb7,42]);
    }
}

#[cfg(test)]
mod dynamic_operand_tests {
 use super::*;
 #[test]fn derive_product(){let p=[Op::Mul(0,7),Op::Mul(0,11)];let(q,w)=synth(&p,100);assert!(w<=100);assert_eq!(q.iter().flat_map(|o|o.bytes()).collect::<Vec<_>>(),vec![0x6b,0xc0,77]);}
}

#[cfg(test)]
mod oracle_tests {
    use super::*;
    #[test]
    fn small_forward_oracle(){
        let ops=[Op::Mov(0,3),Op::Mov(0,4),Op::Mov(1,3),Op::Mov(0,1),Op::Add(0,3),Op::Sub(0,4),Op::Mul(0,3),Op::Lea(0,3,4,1,0)];
        // Independent forward symbolic execution: each register is an
        // affine expression in the five entry registers.
        fn forward(p:&[Op])->Demand{
            let mut r:[Demand;N]=std::array::from_fn(|i|{let mut c=[0;N];c[i]=1;Demand{coeff:c,constant:0}});
            fn combine(a:Demand,b:Demand,k:u32,c:u32)->Demand{
                Demand{coeff:std::array::from_fn(|i|a.coeff[i].wrapping_add(b.coeff[i].wrapping_mul(k))),constant:a.constant.wrapping_add(b.constant.wrapping_mul(k)).wrapping_add(c)}
            }
            let zero=Demand{coeff:[0;N],constant:0};
            for &o in p{match o{
                Op::Mov(d,s)=>r[d]=r[s],
                Op::Add(d,s)=>r[d]=combine(r[d],r[s],1,0),
                Op::Sub(d,s)=>r[d]=combine(r[d],r[s],u32::MAX,0),
                Op::Mul(d,k)=>r[d]=combine(zero,r[d],k,0),
                Op::Imm(d,v)=>r[d]=Demand{coeff:[0;N],constant:v},
                Op::Lea(d,b,i,s,c)=>r[d]=combine(r[b],r[i],1<<s,c),
            }}
            r[0]
        }
        let mut oracle=std::collections::HashMap::new();
        let mut record=|p:&[Op]|{let d=forward(p);let n=p.iter().map(|o|o.bytes().len()).sum::<usize>();oracle.entry(d).and_modify(|v:&mut usize|*v=(*v).min(n)).or_insert(n);};
        record(&[]);
        for &a in &ops{record(&[a]);for &b in &ops{record(&[a,b]);}}
        for &a in &ops{for &b in &ops{
            let p=[a,b];let d=forward(&p);
            let(q,w)=synth(&p,20000);
            assert!(w<=20000);assert_eq!(forward(&q),d);
            assert!(q.iter().map(|o|o.bytes().len()).sum::<usize>()<=oracle[&d]);
        }}
    }
}

/// Explicit region contract. Every selected register
/// is preserved as an independent observable output.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct RegionContract {pub live_out:[bool;N],pub flags_live:bool}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum RegionError {InvalidRegister,InvalidScale,LiveFlags}
impl Op {
    pub fn validate(self)->Result<(),RegionError>{
        let valid=match self{
            Self::Mov(d,s)|Self::Add(d,s)|Self::Sub(d,s)=>d<N&&s<N,
            Self::Mul(d,_)|Self::Imm(d,_)=>d<N,
            Self::Lea(d,b,i,s,_)=>{if s>=4{return Err(RegionError::InvalidScale)}d<N&&b<N&&i<N}
        };
        if valid{Ok(())}else{Err(RegionError::InvalidRegister)}
    }
}
fn observations(c:RegionContract)->[Demand;N]{
    std::array::from_fn(|i|{let mut coeff=[0;N];if c.live_out[i]{coeff[i]=1;}Demand{coeff,constant:0}})
}
/// Exact dead-write elimination for any subset of live registers.
/// Live flags are preserved through conservative flag-writing barriers.
pub fn optimize_region(p:&[Op],c:RegionContract,budget:usize)->Result<(Vec<Op>,usize),RegionError>{
    for &o in p{o.validate()?;}
    if c.flags_live{
        // Preserve every flag-writing instruction and its register inputs.
        // Optimize only flag-neutral stretches, with all registers live at
        // each barrier. This conservatively preserves even undefined flags.
        let mut result=Vec::new();let mut start=0;let mut work=0;
        for (i,&o) in p.iter().enumerate(){
            if matches!(o,Op::Add(..)|Op::Sub(..)|Op::Mul(..)){
                let(q,w)=optimize_region(&p[start..i],RegionContract{live_out:[true;N],flags_live:false},budget-work)?;
                if q.iter().any(|o|matches!(o,Op::Add(..)|Op::Sub(..)|Op::Mul(..))){result.extend_from_slice(&p[start..i]);}else{result.extend(q);}
                result.push(o);work+=w;start=i+1;
            }
        }
        let(q,w)=optimize_region(&p[start..],RegionContract{flags_live:false,..c},budget-work)?;
        if q.iter().any(|o|matches!(o,Op::Add(..)|Op::Sub(..)|Op::Mul(..))){result.extend_from_slice(&p[start..]);}else{result.extend(q);}
        work+=w;
        return Ok((result,work))
    }
    if c.live_out==[true,false,false,false,false]{return Ok(synth(p,budget))}
    let exit=observations(c);
    let mut demand=exit;
    let mut kept=Vec::new();
    for &o in p.iter().rev(){
        let before=demand.map(|d|d.before(o));
        if before!=demand{kept.push(o);demand=before;}
    }
    kept.reverse();
    // Try replacing adjacent pairs by a single instruction, checking
    // all downstream observations before accepting the replacement.
    let mut work=0;
    let mut i=kept.len();
    let mut downstream=exit;
    while i>=2 && work<budget{
        let end=i;
        let a=kept[end-2];let b=kept[end-1];
        let target=downstream.map(|d|d.before(b).before(a));
        let cost=a.bytes().len()+b.bytes().len();
        let mut candidate=None;
        // Construct exact pair compositions before trying the small grammar.
        let derived=match (a,b){
            (Op::Mov(t,s),Op::Mov(d,u)) if t==u=>Some(Op::Mov(d,s)),
            (Op::Mul(d,k),Op::Mul(e,l)) if d==e=>Some(Op::Mul(d,k.wrapping_mul(l))),
            (Op::Imm(d,k),Op::Mul(e,l)) if d==e=>Some(Op::Imm(d,k.wrapping_mul(l))),
            (Op::Mov(t,s),Op::Lea(d,b,i,k,c))=>Some(Op::Lea(d,if b==t{s}else{b},if i==t{s}else{i},k,c)),
            _=>None
        };
        if let Some(o)=derived{
            work+=1;
            if o.bytes().len()<cost && downstream.map(|d|d.before(o))==target{candidate=Some(o);}
        }
        'outer: for dst in 0..N{for src in 0..N{
            if candidate.is_some(){break 'outer}
            for o in [Op::Mov(dst,src),Op::Add(dst,src),Op::Sub(dst,src)]{
                if work>=budget{break 'outer}
                work+=1;
                if o.bytes().len()<cost && downstream.map(|d|d.before(o))==target{
                    candidate=Some(o);break 'outer
                }
            }
        }}
        if let Some(o)=candidate{kept.splice(end-2..end,[o]);i-=1;}
        else{downstream=downstream.map(|d|d.before(b));i-=1;}
    }
    assert_eq!(kept.iter().rev().fold(exit,|ds,&o|ds.map(|d|d.before(o))),demand);
    Ok((kept,work))
}
#[cfg(test)]
mod region_contract_tests{
 use super::*;
 #[test]fn multiple_outputs(){
    let p=[Op::Mov(0,4),Op::Mov(1,3),Op::Imm(2,42)];
    let c=RegionContract{live_out:[true,true,false,false,false],flags_live:false};
    let(q,w)=optimize_region(&p,c,100).unwrap();assert_eq!(q.len(),2);assert!(w<=100);
    let exit=observations(c);
    assert_eq!(p.iter().rev().fold(exit,|ds,&o|ds.map(|d|d.before(o))),q.iter().rev().fold(exit,|ds,&o|ds.map(|d|d.before(o))));
 }
 #[test]fn rejects_invalid_contracts(){
    let c=RegionContract{live_out:[true;N],flags_live:false};
    assert_eq!(optimize_region(&[Op::Mov(N,0)],c,0).unwrap_err(),RegionError::InvalidRegister);
    assert_eq!(optimize_region(&[Op::Lea(0,1,2,4,0)],c,0).unwrap_err(),RegionError::InvalidScale);
    assert!(optimize_region(&[],RegionContract{flags_live:true,..c},0).unwrap().0.is_empty());
 }
}

#[test]
fn multi_output_pair_fusion(){
 let p=[Op::Mov(2,4),Op::Mov(0,2),Op::Mov(1,3)];
 let c=RegionContract{live_out:[true,true,false,false,false],flags_live:false};
 let(q,w)=optimize_region(&p,c,1000).unwrap();
 assert_eq!(q.len(),2);assert!(w<=1000);
}

#[test]
fn multi_output_constructive_product(){
 let p=[Op::Mul(0,7),Op::Mul(0,11),Op::Mov(1,3)];
 let c=RegionContract{live_out:[true,true,false,false,false],flags_live:false};
 let(q,w)=optimize_region(&p,c,1000).unwrap();
 assert_eq!(q.len(),2);assert!(w<=1000);
 assert_eq!(q[0].bytes(),vec![0x6b,0xc0,77]);
}

#[test]
fn live_flags_preserve_writers(){
 let p=[Op::Mov(0,4),Op::Add(0,3),Op::Imm(2,42),Op::Mov(1,0)];
 let c=RegionContract{live_out:[true,true,false,false,false],flags_live:true};
 let(q,w)=optimize_region(&p,c,1000).unwrap();
 assert!(w<=1000);assert_eq!(q.len(),3);
 assert_eq!(q[1].bytes(),p[1].bytes());
}

#[test]
fn randomized_region_contracts(){
 fn execute(p:&[Op],mut r:[u32;N])->[u32;N]{
    for &o in p{match o{
        Op::Mov(d,s)=>r[d]=r[s],
        Op::Add(d,s)=>r[d]=r[d].wrapping_add(r[s]),
        Op::Sub(d,s)=>r[d]=r[d].wrapping_sub(r[s]),
        Op::Mul(d,k)=>r[d]=r[d].wrapping_mul(k),
        Op::Imm(d,v)=>r[d]=v,
        Op::Lea(d,b,i,s,c)=>r[d]=r[b].wrapping_add(r[i]<<s).wrapping_add(c),
    }}r
 }
 let mut seed=0x12345678u32;
 let mut next=||{seed=seed.wrapping_mul(1664525).wrapping_add(1013904223);seed};
 for _ in 0..256{
    let mut p=Vec::new();
    for _ in 0..24{
        let d=next() as usize%N;let s=next() as usize%N;
        p.push(match next()%6{
            0=>Op::Mov(d,s),1=>Op::Add(d,s),2=>Op::Sub(d,s),
            3=>Op::Mul(d,next()),4=>Op::Imm(d,next()),
            _=>Op::Lea(d,s,d,(next()%4) as u8,next())
        });
    }
    let live_out=std::array::from_fn(|i|next()&(1<<i)!=0);
    for flags_live in [false,true]{
      let c=RegionContract{live_out,flags_live};
      let(q,w)=optimize_region(&p,c,200).unwrap();assert!(w<=200);
      assert!(q.iter().map(|o|o.bytes().len()).sum::<usize>()<=p.iter().map(|o|o.bytes().len()).sum::<usize>());
      for _ in 0..16{
        let r=std::array::from_fn(|_|next());let a=execute(&p,r);let b=execute(&q,r);
        for i in 0..N{if live_out[i]{assert_eq!(a[i],b[i]);}}
      }
    }
 }
}
