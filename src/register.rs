//! Linear observable demands over EAX, ECX, EDX, ESI and EDI.
pub const N:usize=5;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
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
