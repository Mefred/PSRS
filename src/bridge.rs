//! Exact, conservative bridge between the two symbolic domains.
use crate::{Affine,routing::{Bit,Routing}};
/// Recognize a constant, shifted input, or complemented shifted input.
/// Unobserved high bits are represented by Any.
pub fn affine_to_routing(f:Affine,w:u32)->Option<Routing> {
    assert!((1..=32).contains(&w));
    let f=f.project(w);
    let mask=(1u64<<w)-1;
    let mut out=[Bit::Any;32];
    if f.a==0 {
        for i in 0..w {out[i as usize]=if f.b>>i&1==0 {Bit::Zero}else{Bit::One};}
        return Some(out)
    }
    for neg in [false,true] {
        let a=if neg {f.a.wrapping_neg()&mask}else{f.a};
        let b=if neg {!f.b&mask}else{f.b};
        if !a.is_power_of_two(){continue}
        let t=a.trailing_zeros();
        if b>=a {continue}
        for i in 0..w {
            out[i as usize]=if i<t {
                if ((b>>i&1)!=0)^neg {Bit::One}else{Bit::Zero}
            }else{Bit::Input((i-t) as u8,neg)};
        }
        return Some(out)
    }
    None
}
/// Recognize a concrete low-width routing as an affine function by
/// deriving coefficients at zero and one and checking every symbolic bit.
pub fn routing_to_affine(r:&Routing,w:u32)->Option<Affine> {
    assert!((1..=32).contains(&w));
    let eval=|x:u64|->Option<u64>{
        let mut v=0;
        for i in 0..w {
            let bit=match r[i as usize] {
                Bit::Zero=>false,Bit::One=>true,
                Bit::Input(j,n) if j<32=>((x>>j&1)!=0)^n,
                _=>return None
            };
            v|=(bit as u64)<<i;
        }
        Some(v)
    };
    let b=eval(0)?;
    let f=Affine{a:eval(1)?.wrapping_sub(b),b}.project(w);
    let candidate=affine_to_routing(f,w)?;
    if candidate[..w as usize]==r[..w as usize] {Some(f)}else{None}
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exhaustive_bridge_soundness() {
        for w in 1..=6 {
            let m=1u64<<w;
            for a in 0..m {for b in 0..m {
                let f=Affine{a,b};
                if let Some(r)=affine_to_routing(f,w) {
                    assert_eq!(routing_to_affine(&r,w),Some(f));
                    for x in 0..m {
                        let mut y=0;
                        for i in 0..w {
                            let v=match r[i as usize] {
                                Bit::Zero=>false,Bit::One=>true,
                                Bit::Input(j,n)=>((x>>j&1)!=0)^n,
                                Bit::Any=>panic!("missing demanded bit")
                            };
                            y|=(v as u64)<<i;
                        }
                        assert_eq!(y,(a*x+b)%m);
                    }
                }
            }}
        }
    }
}
