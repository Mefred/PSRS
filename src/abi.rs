//! SysV x86-64: input EDI, output EAX, flags dead.
use crate::{Affine,synthesis::{self,Op}};
pub fn compile(target:Affine,budget:usize)->Vec<u8>{
    compile_metered(target,crate::work::Work::new(budget)).0
}
pub fn compile_metered(target:Affine,work:crate::work::Work)->(Vec<u8>,crate::work::Work){
    let f=target.project(32);
    let s=synthesis::dynamic_with_work(32,f,work);
    let mut best=vec![0x97]; // Both EAX and EDI are caller-saved.
    for op in &s.best {best.extend(op.bytes());}
    let mut consider=|p:Vec<u8>|{if p.len()<best.len(){best=p;}};
    // Direct register transfer is unnecessary for constant materialization.
    if f.a==0 {
        let mut p=vec![0xb8];p.extend((f.b as u32).to_le_bytes());consider(p);
        if f.b==0 {consider(vec![0x31,0xc0]);}
    }
    // Fuse argument transfer with the first multiplication.
    if let Some((first,rest))=s.best.split_first(){
        let p=match *first {
            Op::Mul(k)=>Some(vec![0x6b,0xc7,k as u8]),
            Op::MulWide(k)=>{let mut p=vec![0x69,0xc7];p.extend(k.to_le_bytes());Some(p)},
            Op::Lea3=>Some(vec![0x8d,0x04,0x7f]),
            Op::Lea5=>Some(vec![0x8d,0x04,0xbf]),
            Op::Lea9=>Some(vec![0x8d,0x04,0xff]),
            Op::LeaDisp(k,d)=>Some(vec![0x8d,0x44,(k<<6)|0x3f,d as u8]),
            Op::Zero|Op::Mov(_)=>Some(first.bytes()),
            _=>None
        };
        if let Some(mut p)=p {for op in rest {p.extend(op.bytes());}consider(p);}
    }
    // LEA with EDI as base; no separate move needed.
    if f.a==1 {
        let d=f.b as i32;
        if let Ok(k)=i8::try_from(d){consider(vec![0x8d,0x47,k as u8]);}
        else {let mut p=vec![0x8d,0x87];p.extend(d.to_le_bytes());consider(p);}
    }
    for k in 0..=3 {
        if f.a==1+(1u64<<k) {
            let sib=(k<<6)|0x3f;
            if f.b==0 {consider(vec![0x8d,0x04,sib]);}
            else if let Ok(d)=i8::try_from(f.b as i32){consider(vec![0x8d,0x44,sib,d as u8]);}
            else {let mut p=vec![0x8d,0x84,sib];p.extend((f.b as u32).to_le_bytes());consider(p);}
        }
    }
    // Retain the original input in EDI while building a coefficient in EAX.
    // Solve a = 2^s*k + 1 or a = k + 2^s directly.
    // Both forms use a three-byte SIB LEA, without a scratch register.
    for scale in 0..=3u8 {
        let m=1u32<<scale;
        let a=f.a as u32;
        let mut candidates=Vec::new();
        if a.wrapping_sub(1)%m==0 {
            candidates.push((a.wrapping_sub(1)/m,(scale<<6)|7));
        }
        candidates.push((a.wrapping_sub(m),(scale<<6)|0x38));
        for (k,sib) in candidates {
            if let Ok(k)=i8::try_from(k as i32) {
                let mut p=vec![0x6b,0xc7,k as u8];
                let d=f.b as i32;
                if d==0 {p.extend([0x8d,0x04,sib]);}
                else if let Ok(d)=i8::try_from(d){p.extend([0x8d,0x44,sib,d as u8]);}
                else {p.extend([0x8d,0x84,sib]);p.extend(d.to_le_bytes());}
                consider(p);
            }
        }
    }
    // A scaled index without a base can encode a power-of-two
    // coefficient and arbitrary displacement in one instruction.
    for scale in 0..=3u8 {
        if f.a==1u64<<scale {
            let mut p=vec![0x8d,0x04,(scale<<6)|0x3d];
            p.extend((f.b as u32).to_le_bytes());consider(p);
        }
    }
    // For even coefficients, solve the modular preimage of a shift.
    // A signed representative of the reduced-width coefficient may fit
    // an imm8 even when the original coefficient does not.
    for shift in 1..=31u32 {
        let mask=(1u32<<shift)-1;
        if ((f.a|f.b) as u32)&mask!=0 {continue}
        let n=32-shift;
        let k=(((f.a as u32>>shift)<<(32-n)) as i32)>>(32-n);
        let d=(((f.b as u32>>shift)<<(32-n)) as i32)>>(32-n);
        if let Ok(k)=i8::try_from(k) {
            let mut p=vec![0x6b,0xc7,k as u8];
            if d!=0 {
                if let Ok(d)=i8::try_from(d){p.extend([0x83,0xc0,d as u8]);}
                else {p.push(0x05);p.extend(d.to_le_bytes());}
            }
            if shift==1 {p.extend([0xd1,0xe0]);}
            else {p.extend([0xc1,0xe0,shift as u8]);}
            consider(p);
        }
    }
    best.push(0xc3);(best,s.work)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_entries(){
        assert_eq!(compile(Affine{a:5,b:42},100),vec![0x8d,0x44,0xbf,42,0xc3]);
        assert_eq!(compile(Affine{a:37,b:0},100),vec![0x6b,0xc7,37,0xc3]);
        assert_eq!(compile(Affine{a:1,b:42},100),vec![0x8d,0x47,42,0xc3]);
        assert_eq!(compile(Affine{a:0,b:0},100),vec![0x31,0xc0,0xc3]);
    }
}

#[cfg(test)]
mod two_register_tests {
    use super::*;
    #[test]
    fn scaled_coefficient_with_displacement(){
        // 1001*x+42 = 8*(125*x)+x+42.
        assert_eq!(compile(Affine{a:1001,b:42},1000).len(),8);
    }
}

#[cfg(test)]
mod modular_entry_tests {
    use super::*;
    #[test]
    fn scaled_index_and_signed_preimage(){
        assert!(compile(Affine{a:4,b:0x12345678},1000).len()<=8);
        assert!(compile(Affine{a:0xffffff02,b:0},1000).len()<=6);
    }
}

#[cfg(test)]
mod exchange_tests { use super::*; #[test]fn identity(){assert_eq!(compile(Affine{a:1,b:0},100),vec![0x97,0xc3]);} }

 /// Fast size-oriented policy calibrated on the synthetic ablation corpus.
 /// Explicit compile budgets remain available for other workloads.
 pub fn compile_fast(target:Affine)->Vec<u8>{
     compile(target,100)
 }
