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
