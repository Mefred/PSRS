//! Bit-routing domain: each output bit is a constant or a possibly inverted input bit.
use crate::work::{Work,Kind::*};
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Bit { Any, Zero, One, Input(u8,bool) }
pub type Routing = [Bit;32];
fn invert(b:Bit)->Bit {
    match b {Bit::Any=>Bit::Any,Bit::Zero=>Bit::One,Bit::One=>Bit::Zero,Bit::Input(i,n)=>Bit::Input(i,!n)}
}
pub fn identity()->Routing {std::array::from_fn(|i|Bit::Input(i as u8,false))}
pub fn compose(outer:&Routing,inner:&Routing)->Routing {
    outer.map(|b|match b {Bit::Input(i,n)=>if n {invert(inner[i as usize])} else {inner[i as usize]}, b=>b})
}
/// Exact preimage for a concrete routing step and symbolic output demands.
/// Any in the returned routing denotes an unconstrained intermediate bit.
pub fn residual(step:&Routing,demand:&Routing)->Option<Routing> {
    let mut out=[Bit::Any;32];
    for (&s,&d) in step.iter().zip(demand) {
        if matches!(d,Bit::Input(i,_) if i>=32){return None}
        if d==Bit::Any {continue}
        match s {
            Bit::Input(i,n)=>{
                let v=if n {invert(d)} else {d};
                let slot=out.get_mut(i as usize)?;
                if *slot!=Bit::Any && *slot!=v {return None}
                *slot=v;
            }
            Bit::Zero|Bit::One=>if s!=d {return None},
            Bit::Any=>return None,
        }
    }
    Some(out)
}
pub fn satisfies(value:&Routing,demand:&Routing)->bool {
    value.iter().zip(demand).all(|(v,d)|*d==Bit::Any || v==d)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exhaustive_two_bit_residuals() {
        let concrete=[Bit::Zero,Bit::One,Bit::Input(0,false),Bit::Input(0,true),Bit::Input(1,false),Bit::Input(1,true)];
        let mut demands=concrete.to_vec(); demands.push(Bit::Any);
        for &s0 in &concrete {for &s1 in &concrete {
            let mut s=[Bit::Zero;32];s[0]=s0;s[1]=s1;
            for &d0 in &demands {for &d1 in &demands {
                let mut d=[Bit::Any;32];d[0]=d0;d[1]=d1;
                let r=residual(&s,&d);
                for &v0 in &concrete {for &v1 in &concrete {
                    let mut v=[Bit::Zero;32];v[0]=v0;v[1]=v1;
                    assert_eq!(satisfies(&compose(&s,&v),&d),r.is_some_and(|r|satisfies(&v,&r)));
                }}
            }}
        }}
    }
}

#[derive(Clone,Copy,Debug)]
pub enum Op { Not, Shl(u8), Shr(u8), Rol(u8), Ror(u8), And(u32), Or(u32), Xor(u32) }
impl Op {
    pub fn routing(self)->Routing {
        std::array::from_fn(|i| {
            let bit=Bit::Input(i as u8,false);
            match self {
                Self::Not=>invert(bit),
                Self::Shl(n)=>if i>=usize::from(n%32) {Bit::Input((i-usize::from(n%32)) as u8,false)} else {Bit::Zero},
                Self::Shr(n)=>if i+usize::from(n%32)<32 {Bit::Input((i+usize::from(n%32)) as u8,false)} else {Bit::Zero},
                Self::Rol(n)=>Bit::Input(((i+32-usize::from(n%32))%32) as u8,false),
                Self::Ror(n)=>Bit::Input(((i+usize::from(n%32))%32) as u8,false),
                Self::And(m)=>if m>>i&1==0 {Bit::Zero} else {bit},
                Self::Or(m)=>if m>>i&1==1 {Bit::One} else {bit},
                Self::Xor(m)=>if m>>i&1==1 {invert(bit)} else {bit},
            }
        })
    }
    pub fn bytes(self)->Vec<u8> {
        match self {
            Self::Not=>vec![0xf7,0xd0],
            Self::Shl(n)|Self::Shr(n)|Self::Rol(n)|Self::Ror(n)=>{
                let modrm=match self {Self::Shl(_)=>0xe0,Self::Shr(_)=>0xe8,Self::Rol(_)=>0xc0,_=>0xc8};
                if n%32==1 {vec![0xd1,modrm]} else {vec![0xc1,modrm,n%32]}
            }
            Self::And(m)|Self::Or(m)|Self::Xor(m)=>{
                let (short,long)=match self {Self::And(_)=>(0xe0,0x25),Self::Or(_)=>(0xc8,0x0d),_=>(0xf0,0x35)};
                if m==(m as i8 as i32 as u32) {vec![0x83,short,m as u8]}
                else {let mut b=vec![long];b.extend(m.to_le_bytes());b}
            }
        }
    }
    pub fn len(self)->usize {
        match self {
            Self::Not=>2,
            Self::Shl(n)|Self::Shr(n)|Self::Rol(n)|Self::Ror(n)=>if n%32==1 {2}else{3},
            Self::And(m)|Self::Or(m)|Self::Xor(m)=>if m==(m as i8 as i32 as u32){3}else{5},
        }
    }
}
pub const OPS:&[Op]=&[Op::Not,Op::Shl(1),Op::Shl(2),Op::Shr(1),Op::Shr(2),Op::Rol(1),Op::Ror(1),Op::And(15),Op::Or(1),Op::Xor(1)];
pub fn cost(p:&[Op])->usize {p.iter().map(|o|o.len()).sum()}
pub fn evaluate(p:&[Op])->Routing {p.iter().fold(identity(),|v,o|compose(&o.routing(),&v))}
pub struct Search {pub work:Work,pub best:Vec<Op>,pub transitions:usize,pub incomplete:bool}
pub fn synth(baseline:Vec<Op>,mask:u32,budget:usize)->Search {
    assert!(baseline.len()<=32);
    let mut demand=evaluate(&baseline);
    for (i,b) in demand.iter_mut().enumerate(){if mask>>i&1==0 {*b=Bit::Any}}
    let mut best=cost(&baseline);
    let mut s=Search{work:Work::new(budget),best:baseline,transitions:0,incomplete:false};
    fn visit(s:&mut Search,d:&Routing,id:&Routing,path:&mut Vec<Op>,used:usize,best:&mut usize){
        if !s.work.take(Expand,1)||!s.work.take(Verify,32){return}
        if satisfies(id,d){
            if used<*best && s.work.take(Translate,path.len()){
                s.best=path.iter().rev().copied().collect();*best=used;
            }
            return
        }
        if !s.work.take(Bound,1)||used+2>=*best{return}
        for &op in OPS{
            if !s.work.take(Generate,1)||!s.work.take(Bound,1){return}
            let n=used+op.len();
            if n>=*best{continue}
            if !s.work.take(Translate,32)||!s.work.take(Residual,32){return}
            s.transitions+=1;
            if let Some(r)=residual(&op.routing(),d){
                path.push(op);visit(s,&r,id,path,n,best);path.pop();
                if s.work.exhausted(){return}
            }
        }
    }
    visit(&mut s,&demand,&identity(),&mut Vec::new(),0,&mut best);
    s.incomplete=s.work.exhausted();
    assert!(satisfies(&evaluate(&s.best),&demand));
    s
}
#[cfg(test)]
mod synthesis_tests {
    use super::*;
    #[test]
    fn compare_forward_oracle() {
        fn walk(p:&mut Vec<Op>,max:usize,out:&mut Vec<(Routing,usize)>) {
            let c=cost(p);out.push((evaluate(p),c));
            for &op in OPS {if c+op.len()<=max {p.push(op);walk(p,max,out);p.pop();}}
        }
        let mut oracle=Vec::new();walk(&mut Vec::new(),6,&mut oracle);
        for &a in OPS {for &b in OPS {for mask in [15,255,u32::MAX,0x55555555] {
            let baseline=vec![a,b];
            let mut d=evaluate(&baseline);
            for (i,v) in d.iter_mut().enumerate(){if mask>>i&1==0{*v=Bit::Any}}
            let exact=oracle.iter().filter(|(v,_)|satisfies(v,&d)).map(|(_,c)|*c).min().unwrap();
            let s=synth(baseline,mask,10000);
            assert!(!s.incomplete);assert_eq!(cost(&s.best),exact);
        }}}
        for &op in OPS {assert_eq!(op.len(),op.bytes().len());}
    }
}

/// Construct a routing realization from a rotation or shift followed by
/// independently derived inversion, clearing and setting masks.
pub fn derive(demand:&Routing)->Option<Vec<Op>> {
    let mut best:Option<Vec<Op>>=None;
    for shift in 0..32u8 {
        for op in [Op::Rol(shift),Op::Shl(shift),Op::Shr(shift)] {
            let base=op.routing();
            let mut xor=0u32;let mut and=u32::MAX;let mut or=0u32;
            let mut valid=true;
            for i in 0..32 {
                let m=1u32<<i;
                match demand[i] {
                    Bit::Any=>{},
                    Bit::Zero=>if base[i]!=Bit::Zero {and&=!m;},
                    Bit::One=>if base[i]!=Bit::One {or|=m;},
                    Bit::Input(j,n)=>match base[i] {
                        Bit::Input(k,p) if j==k=>if n!=p {xor|=m;},
                        _=>{valid=false;break}
                    }
                }
            }
            if !valid {continue}
            let mut p=Vec::new();
            if shift!=0 {p.push(op);}
            if xor!=0 {p.push(if xor==u32::MAX {Op::Not}else{Op::Xor(xor)});}
            if and!=u32::MAX {p.push(Op::And(and));}
            if or!=0 {p.push(Op::Or(or));}
            assert!(satisfies(&evaluate(&p),demand));
            if best.as_ref().is_none_or(|b|cost(&p)<cost(b)){best=Some(p);}
        }
    }
    best
}
/// Emit a complete SysV function for a routing sequence.
pub fn compile(baseline:Vec<Op>,budget:usize)->Vec<u8>{
    let d=evaluate(&baseline);
    let mut p=synth(baseline,u32::MAX,budget).best;
    if let Some(q)=derive(&d){if cost(&q)<cost(&p){p=q;}}
    let mut bytes=vec![0x97];
    for &op in &p {bytes.extend(op.bytes());}
    // One-byte XCHG EAX,EDI is legal at this SysV boundary: both
    // registers are caller-saved. Byte-immediate AL operations
    // preserve upper bits and can replace full-width masks.
    let mut short=vec![0x97];
    for &op in &p {
        match op {
            Op::And(m) if m&0xffffff00==0xffffff00=>short.extend([0x24,m as u8]),
            Op::Or(m) if m<=255=>short.extend([0x0c,m as u8]),
            Op::Xor(m) if m<=255=>short.extend([0x34,m as u8]),
            Op::And(255)=>short.extend([0x0f,0xb6,0xc0]),
            Op::And(65535)=>short.extend([0x0f,0xb7,0xc0]),
            _=>short.extend(op.bytes()),
        }
    }
    if short.len()<bytes.len(){bytes=short;}
    // Push/pop is a two-byte register transfer, but the default
    // policy avoids stack traffic. Instead use MOVZX directly from
    // the incoming argument for low-byte/word extraction.
    if let Some(Op::And(m))=p.first().copied(){
        if m==255||m==65535 {
            let mut q=vec![0x0f,if m==255{0xb6}else{0xb7},0xc7];
            if m==255 {q.insert(0,0x40);}
            for &op in &p[1..]{q.extend(op.bytes());}
            if q.len()<bytes.len(){bytes=q;}
        }
    }
    // Optional stack transfer is deliberately not used. Instead,
    // fold constant outputs and recognize direct input identities.
    if d.iter().all(|b|matches!(b,Bit::Zero|Bit::One)) {
        let value=d.iter().enumerate().fold(0u32,|v,(i,b)|v|(((*b==Bit::One) as u32)<<i));
        let mut q=if value==0 {vec![0x31,0xc0]} else {let mut q=vec![0xb8];q.extend(value.to_le_bytes());q};
        if q.len()<bytes.len(){std::mem::swap(&mut q,&mut bytes);}
    }
    // A complemented masked input can be realized with AND followed
    // by NOT, rather than a full-width XOR immediate.
    for invert_all in [false,true] {
        let mut mask=0u32;let mut valid=true;
        for (i,b) in d.iter().enumerate(){
            match *b {
                Bit::Input(j,n) if j as usize==i && n==invert_all=>mask|=1u32<<i,
                Bit::Zero if !invert_all=>{},
                Bit::One if invert_all=>{},
                _=>{valid=false;break}
            }
        }
        if valid {
            let mut q=vec![0x97];
            if mask!=u32::MAX {q.extend(Op::And(mask).bytes());}
            if invert_all {q.extend(Op::Not.bytes());}
            if q.len()<bytes.len(){bytes=q;}
        }
    }
    bytes.push(0xc3);bytes
}
#[cfg(test)]
mod derived_routing_tests {
    use super::*;
    #[test]
    fn arbitrary_masks_and_shifts(){
        for n in 0..32 {for m in [0,1,0x12345678,0x80000000,u32::MAX] {
            let p=vec![Op::Rol(n),Op::And(m),Op::Xor(!m)];
            let d=evaluate(&p);
            let q=derive(&d).unwrap();
            assert!(satisfies(&evaluate(&q),&d));
            assert!(cost(&q)<=cost(&p));
        }}
        let p=vec![Op::And(0x12345678),Op::And(0x00ffffff)];
        assert_eq!(cost(&derive(&evaluate(&p)).unwrap()),5);
    }
}

#[cfg(test)]
mod transfer_tests {
 use super::*;
 #[test]fn one_byte_transfer(){assert_eq!(compile(vec![],0),vec![0x97,0xc3]);}
}

 /// Constructive-only policy; callers can request residual search via compile.
 pub fn compile_fast(baseline:Vec<Op>)->Vec<u8>{compile(baseline,0)}
