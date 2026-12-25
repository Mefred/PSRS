//! Bit-routing domain: each output bit is a constant or a possibly inverted input bit.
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
        if d==Bit::Any {continue}
        match s {
            Bit::Input(i,n)=>{
                let v=if n {invert(d)} else {d};
                let slot=&mut out[i as usize];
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
pub struct Search {pub best:Vec<Op>,pub transitions:usize,pub incomplete:bool}
pub fn synth(baseline:Vec<Op>,mask:u32,budget:usize)->Search {
    assert!(baseline.len()<=32);
    let mut demand=evaluate(&baseline);
    for (i,b) in demand.iter_mut().enumerate(){if mask>>i&1==0 {*b=Bit::Any}}
    let mut s=Search{best:baseline,transitions:0,incomplete:false};
    let id=identity();
    let steps:Vec<_>=OPS.iter().map(|o|o.routing()).collect();
    fn visit(s:&mut Search,d:&Routing,id:&Routing,steps:&[Routing],path:&mut Vec<Op>,used:usize,budget:usize) {
        if satisfies(id,d) {
            if used<cost(&s.best){s.best=path.iter().rev().copied().collect();}
            return
        }
        for (&op,step) in OPS.iter().zip(steps) {
            let n=used+op.len();
            if n>=cost(&s.best){continue}
            if s.transitions==budget {s.incomplete=true;return}
            s.transitions+=1;
            if let Some(r)=residual(step,d) {
                path.push(op);visit(s,&r,id,steps,path,n,budget);path.pop();
                if s.incomplete{return}
            }
        }
    }
    visit(&mut s,&demand,&id,&steps,&mut Vec::new(),0,budget);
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
