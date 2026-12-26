//! Two-input affine semantics modulo 2^32, SysV EDI/ESI -> EAX.
use crate::{preimage,work::{Work,Kind::*}};
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub struct Affine2 {pub x:u32,pub y:u32,pub c:u32}
impl Affine2 {
    pub fn eval(self,x:u32,y:u32)->u32 {
        self.x.wrapping_mul(x).wrapping_add(self.y.wrapping_mul(y)).wrapping_add(self.c)
    }
    /// Solve s*g+d=self under a low-bit demand.
    pub fn residual(self,w:u32,s:u32,d:u32)->Option<(u32,Self)> {
        let x=preimage(w,s as u64,self.x as u64)?;
        let y=preimage(w,s as u64,self.y as u64)?;
        let c=preimage(w,s as u64,self.c.wrapping_sub(d) as u64)?;
        Some((x.fixed_bits,Self{x:x.base as u32,y:y.base as u32,c:c.base as u32}))
    }
}
fn term(reg:u8,k:u32)->Vec<u8>{
    if k==0{return vec![0x31,0xc0]}
    if k==1{return vec![0x89,0xc0|reg<<3]}
    if let Ok(v)=i8::try_from(k as i32){return vec![0x6b,0xc0|reg,v as u8]}
    let mut p=vec![0x69,0xc0|reg];p.extend(k.to_le_bytes());p
}
fn add(p:&mut Vec<u8>,c:u32){
    if c==0{return}
    if let Ok(v)=i8::try_from(c as i32){p.extend([0x83,0xc0,v as u8]);}
    else{p.push(0x05);p.extend(c.to_le_bytes());}
}
fn term_len(k:u32)->usize{if k<=1{2}else if i8::try_from(k as i32).is_ok(){3}else{6}}
fn add_len(c:u32)->usize{if c==0{0}else if i8::try_from(c as i32).is_ok(){3}else{5}}
fn compile_len(f:Affine2)->usize{
    if f.x==0 && f.y==0{return if f.c==0{3}else{6};}
    let mut n=term_len(f.x)+add_len(f.c);
    if f.y!=0{n+=2+if f.y==1{0}else{term_len(f.y)};}
    for (a,b) in [(f.x,f.y),(f.y,f.x)]{
        if matches!(b,1|2|4|8){
            let disp=if f.c==0{0}else if i8::try_from(f.c as i32).is_ok(){1}else{4};
            n=n.min(if a==1{0}else{term_len(a)}+3+disp);
        }
    }
    if f.x==0{n=n.min(term_len(f.y)+add_len(f.c));}
    n+1
}
pub fn compile(f:Affine2)->Vec<u8>{
    if f.x==0 && f.y==0{
        if f.c==0{return vec![0x31,0xc0,0xc3]}
        let mut p=vec![0xb8];p.extend(f.c.to_le_bytes());p.push(0xc3);return p;
    }
    // General fallback: EAX = x*k, ESI = y*k, then add.
    let mut best=term(7,f.x);
    if f.y!=0 {
        if f.y!=1 {
            if let Ok(v)=i8::try_from(f.y as i32){best.extend([0x6b,0xf6,v as u8]);}
            else{best.extend([0x69,0xf6]);best.extend(f.y.to_le_bytes());}
        }
        best.extend([0x01,0xf0]);
    }
    add(&mut best,f.c);
    let mut consider=|p:Vec<u8>|{if p.len()<best.len(){best=p;}};
    for (a,b,base,index) in [(f.x,f.y,7u8,6u8),(f.y,f.x,6,7)] {
        for scale in 0..4u8 {
            let m=1u32<<scale;
            if b!=m {continue}
            let mut p=if a==1{vec![]}else{term(base,a)};
            let base=if a==1{base}else{0};
            let sib=(scale<<6)|(index<<3)|base;
            if f.c==0{p.extend([0x8d,0x04,sib]);}
            else if let Ok(v)=i8::try_from(f.c as i32){p.extend([0x8d,0x44,sib,v as u8]);}
            else{p.extend([0x8d,0x84,sib]);p.extend(f.c.to_le_bytes());}
            consider(p);
        }
    }
    if f.x==0 {let mut p=term(6,f.y);add(&mut p,f.c);consider(p);}
    best.push(0xc3);best
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn scaled_address(){assert_eq!(compile(Affine2{x:1,y:4,c:42}).len(),5);}
    #[test]fn residual_even(){assert_eq!(Affine2{x:6,y:10,c:14}.residual(32,2,0),Some((31,Affine2{x:3,y:5,c:7})));}
}

fn specialized(f:Affine2,w:u32,shift:u32,inverse:u32,offset:u32)->Option<(u32,Affine2)>{
    let t=shift.min(w);
    let low=((1u64<<t)-1) as u32;
    let c=f.c.wrapping_sub(offset);
    if (f.x|f.y|c)&low!=0{return None}
    let nw=w-t;
    let mask=((1u64<<nw)-1) as u32;
    let solve=|v:u32| ((v as u64>>t) as u32).wrapping_mul(inverse)&mask;
    Some((nw,Affine2{x:solve(f.x),y:solve(f.y),c:solve(c)}))
}
/// Fixed constructive incumbent, including short divisors and signed factors.
pub fn constructive(f:Affine2)->Vec<u8>{
    let mut best=compile(f);
    // Construct a common-factor suffix without traversing instruction sequences.
    fn gcd(mut a:u32,mut b:u32)->u32{while b!=0{let r=a%b;a=b;b=r;}a}
    let common=gcd(gcd(f.x,f.y),f.c);
    let mut factors=vec![3u32,5,7,9,11,13,17,31,63,127];
    if common>1{
        if common<=127{factors.push(common);}
        // Only divisors representable by the short positive immediate encoding.
        for k in 2..=127 {if common%k==0{factors.push(k);}}
    }
    factors.sort_unstable();factors.dedup();
    for k in factors {
        if f.x%k!=0 || f.y%k!=0 || f.c%k!=0 {continue}
        let g=Affine2{x:f.x/k,y:f.y/k,c:f.c/k};
        let mut p=compile(g);p.pop();
        p.extend([0x6b,0xc0,k as u8,0xc3]);
        if p.len()<best.len(){best=p;}
    }
    // Extract powers of two; choose signed representatives of the
    // reduced-width coefficients to exploit sign-extended immediates.
    let shift=(f.x|f.y|f.c).trailing_zeros().min(31);
    for t in 1..=shift {
        let signed=|v:u32| ((v as i32)>>t) as u32;
        let g=Affine2{x:signed(f.x),y:signed(f.y),c:signed(f.c)};
        let suffix=if t==1{2}else{3};
        if compile_len(g)+suffix<best.len(){
            let mut p=compile(g);p.pop();
            if t==1{p.extend([0xd1,0xe0]);}else{p.extend([0xc1,0xe0,t as u8]);}
            p.push(0xc3);best=p;
        }
    }
    // Signed integer common factors also cover negative modular coefficients.
    let magnitude=|v:u32|(v as i32).unsigned_abs();
    let signed_common=gcd(gcd(magnitude(f.x),magnitude(f.y)),magnitude(f.c));
    if signed_common>1{
        for k in 2..=127i32 {
            if signed_common%(k as u32)!=0{continue}
            for factor in [k,-k]{
                let divide=|v:u32| ((v as i32 as i64)/(factor as i64)) as u32;
                let g=Affine2{x:divide(f.x),y:divide(f.y),c:divide(f.c)};
                if compile_len(g)+3<best.len(){
                    let mut p=compile(g);p.pop();
                    p.extend([0x6b,0xc0,factor as u8,0xc3]);best=p;
                }
            }
        }
    }
    // Odd multipliers are invertible modulo 2^32. Derive candidates
    // from each coefficient's short signed representative, not a sequence search.
    let mut modular=Vec::new();
    for v in [f.x,f.y,f.c]{
        let k=v as i32;
        if k!=0 && k!=1 && k != -1 && k&1!=0 && i8::try_from(k).is_ok(){modular.push(k);}
    }
    modular.sort_unstable();modular.dedup();
    for k in modular{
        let inv=preimage(32,k as u32 as u64,1).unwrap().base as u32;
        let g=Affine2{x:f.x.wrapping_mul(inv),y:f.y.wrapping_mul(inv),c:f.c.wrapping_mul(inv)};
        if compile_len(g)+3<best.len(){
            let mut p=compile(g);p.pop();p.extend([0x6b,0xc0,k as u8,0xc3]);best=p;
        }
    }
    // Derive a common short multiplier and an independent additive suffix.
    // The constant need not share the factor of the variable coefficients.
    let variable_common=gcd(magnitude(f.x),magnitude(f.y));
    if variable_common>1{
        for k in 2..=127i32{
            if variable_common%(k as u32)!=0{continue}
            for factor in [k,-k]{
                let divide=|v:u32| ((v as i32 as i64)/(factor as i64)) as u32;
                // Choose the nearest signed quotient and preserve the remainder.
                let q=divide(f.c);
                let r=f.c.wrapping_sub(q.wrapping_mul(factor as u32));
                let g=Affine2{x:divide(f.x),y:divide(f.y),c:q};
                if compile_len(g)+3+add_len(r)<best.len(){
                    let mut p=compile(g);p.pop();p.extend([0x6b,0xc0,factor as u8]);
                    add(&mut p,r);p.push(0xc3);best=p;
                }
            }
        }
    }
    best
}
pub fn synth(f:Affine2,budget:usize)->(Vec<u8>,usize){
    let (p,w)=synth_metered(f,budget);
    (p,w.used())
}
pub fn synth_metered(f:Affine2,budget:usize)->(Vec<u8>,Work){
    let mut best=constructive(f);
    let mut work=Work::new(budget);
    type Memo=[Option<(u32,Affine2,usize)>;128];
    fn visit(f:Affine2,w:u32,path:&mut Vec<crate::synthesis::Op>,used:usize,best:&mut Vec<u8>,work:&mut Work,seen:&mut Memo){
        if !work.take(Expand,1)||!work.take(Bound,1)||used+3>=best.len(){return}
        if !work.take(Memo,1){return}
        let slot=((w^f.x.rotate_left(11)^f.y.rotate_left(21)^f.c).wrapping_mul(0x9e3779b9)>>25) as usize;
        if seen[slot].is_some_and(|(width,key,n)|width==w && key==f && n<=used){return}
        if !work.take(Bound,1){return}
        if compile_len(f)+used<best.len(){
            if !work.take(Lower,1+path.len()){return}
            let mut p=compile(f);p.pop();
            for &o in path.iter().rev(){p.extend(o.bytes());}
            p.push(0xc3);
            debug_assert_eq!(p.len(),compile_len(f)+used);
            *best=p;
        }
        if w==0{return}
        for &o in crate::synthesis::OPS {
            if !work.take(Generate,1)||!work.take(Bound,1){return}
            let n=used+o.len();
            if n+3>=best.len(){continue}
            if !work.take(Residual,4){return}
            let a=o.affine();
            let k=a.a as u32;
            let shift=k.trailing_zeros();
            let inverse=if k==0{0}else{preimage(32,(k>>shift) as u64,1).unwrap().base as u32};
            if let Some((nw,g))=specialized(f,w,shift,inverse,a.b as u32){
                if !work.take(Verify,3){return}
                let mask=((1u64<<w)-1) as u32;
                assert_eq!(g.x.wrapping_mul(k)&mask,f.x);
                assert_eq!(g.y.wrapping_mul(k)&mask,f.y);
                assert_eq!(g.c.wrapping_mul(k).wrapping_add(a.b as u32)&mask,f.c);
                path.push(o);visit(g,nw,path,n,best,work,seen);path.pop();
                if work.exhausted(){return}
            }
        }
        if work.take(Memo,1){seen[slot]=Some((w,f,used))}
    }
    visit(f,32,&mut Vec::new(),0,&mut best,&mut work,&mut [None;128]);
    (best,work)
}

#[cfg(test)]
mod specialized_tests{
 use super::*;
 #[test]fn matches_general(){
  for w in 1..=4 {let n=1u32<<w;
   for &o in crate::synthesis::OPS {
    let a=o.affine();let k=a.a as u32;let shift=k.trailing_zeros();
    let inv=if k==0{0}else{preimage(32,(k>>shift) as u64,1).unwrap().base as u32};
    for x in 0..n{for y in 0..n{for c in 0..n{
      let f=Affine2{x,y,c};
      assert_eq!(specialized(f,w,shift,inv,a.b as u32),f.residual(w,k,a.b as u32));
    }}}
   }
  }
 }
}

#[test]
fn allocation_free_cost_matches_emission(){
 for x in [0,1,2,3,4,8,37,127,128,u32::MAX,0xffffff80,0x12345678]{
  for y in [0,1,2,3,4,8,37,127,128,u32::MAX,0xffffff80,0x12345678]{
   for c in [0,1,127,128,u32::MAX,0xffffff80,0x12345678]{
    let f=Affine2{x,y,c};assert_eq!(compile_len(f),compile(f).len());
   }
  }
 }
}

#[test]
fn constructive_common_factor(){
 let f=Affine2{x:381,y:762,c:381};
 let (p,w)=synth(f,0);
 assert_eq!(w,0);
 assert!(p.len()<compile(f).len());
}

#[test]
fn derived_factor_23(){
 let f=Affine2{x:23*11,y:23*8,c:23*7};
 let (p,w)=synth(f,0);assert_eq!(w,0);assert!(p.len()<compile(f).len());
}

#[test]
fn constructive_signed_shift(){
 let f=Affine2{x:0xffffff00,y:0xfffffe00,c:0xffffff00};
 let (p,w)=synth(f,0);
 assert_eq!(w,0);assert!(p.len()<compile(f).len());
}

#[test]
fn constructive_negative_factor(){
 let f=Affine2{x:(-381i32) as u32,y:(-762i32) as u32,c:(-381i32) as u32};
 let (p,w)=synth(f,0);assert_eq!(w,0);assert!(p.len()<compile(f).len());
}

#[test]
fn constructive_factor_with_remainder(){
 let f=Affine2{x:381,y:762,c:382};
 let (p,w)=synth(f,0);assert_eq!(w,0);assert!(p.len()<compile(f).len());
}

#[test]
fn constant_direct_emission(){
 assert_eq!(compile(Affine2{x:0,y:0,c:0x12345678}),vec![0xb8,0x78,0x56,0x34,0x12,0xc3]);
}
