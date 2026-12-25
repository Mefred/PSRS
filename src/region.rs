//! Compiler-facing abstract regions. Memory operations are opaque effects:
//! no assumption of non-aliasing, non-faulting access, or dead stores.
use crate::register::{self,Op,N,RegionContract,RegionError};
#[derive(Clone,Copy,Debug)]
pub enum Inst {
    Pure(Op),
    Load {dst:usize,base:usize,offset:i32},
    Store {src:usize,base:usize,offset:i32},
    Fence,
}
/// Preserve all registers and flags at each opaque memory boundary.
/// Memory operations retain their original order and multiplicity.
pub fn optimize(p:&[Inst],contract:RegionContract,budget:usize)->Result<(Vec<Inst>,usize),RegionError>{
    let mut out=Vec::new();let mut pending=Vec::new();let mut work=0;
    for &i in p{
        match i{
            Inst::Pure(o)=>{o.validate()?;pending.push(o);}
            _=>{
                match i{
                    Inst::Load{dst,base,..} if dst>=N||base>=N=>return Err(RegionError::InvalidRegister),
                    Inst::Store{src,base,..} if src>=N||base>=N=>return Err(RegionError::InvalidRegister),
                    _=>{}
                }
                let(q,w)=register::optimize_region(&pending,RegionContract{live_out:[true;N],flags_live:true},budget-work)?;
                out.extend(q.into_iter().map(Inst::Pure));work+=w;pending.clear();out.push(i);
            }
        }
    }
    let(q,w)=register::optimize_region(&pending,contract,budget-work)?;
    out.extend(q.into_iter().map(Inst::Pure));work+=w;
    Ok((out,work))
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn preserves_memory_order(){
    let p=[Inst::Pure(Op::Mov(0,4)),Inst::Store{src:0,base:3,offset:0},Inst::Load{dst:0,base:3,offset:0},Inst::Fence,Inst::Pure(Op::Imm(2,42))];
    let(q,w)=optimize(&p,RegionContract{live_out:[true,false,false,false,false],flags_live:false},100).unwrap();
    assert!(w<=100);assert_eq!(q.len(),4);
    assert!(matches!(q[1],Inst::Store{..}));assert!(matches!(q[2],Inst::Load{..}));assert!(matches!(q[3],Inst::Fence));
 }
 #[test]fn rejects_invalid_memory_operand(){
    assert_eq!(optimize(&[Inst::Load{dst:N,base:0,offset:0}],RegionContract{live_out:[true;N],flags_live:false},0).unwrap_err(),RegionError::InvalidRegister);
 }
}
