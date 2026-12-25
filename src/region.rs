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

/// Explicit CFG with conservative block boundaries. Terminators are
/// preserved verbatim, including conditional flag observations.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Terminator {Return,Jump(usize),Branch{yes:usize,no:usize}}
#[derive(Clone,Debug)]
pub struct Block {pub instructions:Vec<Inst>,pub terminator:Terminator}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum CfgError {InvalidTarget,Region(RegionError)}
pub fn optimize_cfg(blocks:&[Block],exit:RegionContract,budget:usize)->Result<(Vec<Block>,usize),CfgError>{
    for b in blocks{
        match b.terminator{
            Terminator::Jump(t) if t>=blocks.len()=>return Err(CfgError::InvalidTarget),
            Terminator::Branch{yes,no} if yes>=blocks.len()||no>=blocks.len()=>return Err(CfgError::InvalidTarget),
            _=>{}
        }
    }
    // Backward may-liveness fixed point. Opaque memory effects observe
    // every register; pure instructions expose exact register dependencies.
    for b in blocks{for &i in &b.instructions{if let Inst::Pure(o)=i{o.validate().map_err(CfgError::Region)?;}}}
    let mut live=vec![[false;N];blocks.len()];
    let outgoing=|t:Terminator,live:&[[bool;N]]|match t{
        Terminator::Return=>exit.live_out,
        Terminator::Jump(t)=>live[t],
        Terminator::Branch{yes,no}=>std::array::from_fn(|i|live[yes][i]||live[no][i]),
    };
    loop{
        let mut changed=false;
        for (i,b) in blocks.iter().enumerate().rev(){
            let mut l=outgoing(b.terminator,&live);
            for &inst in b.instructions.iter().rev(){
                match inst{
                    Inst::Pure(o)=>{
                        // Flags remain conservatively live at every block boundary.
                        if matches!(o,Op::Add(..)|Op::Sub(..)|Op::Mul(..)){l=[true;N];continue}
                        let mut before=[false;N];
                        for j in 0..N{if l[j]{
                            let mut coeff=[0;N];coeff[j]=1;
                            let d=register::Demand{coeff,constant:0}.before(o);
                            for k in 0..N{before[k]|=d.coeff[k]!=0;}
                        }}
                        l=before;
                    }
                    _=>l=[true;N],
                }
            }
            if l!=live[i]{live[i]=l;changed=true;}
        }
        if !changed{break}
    }
    let mut result=Vec::with_capacity(blocks.len());let mut work=0;
    for b in blocks{
        let contract=match b.terminator{
            Terminator::Return=>exit,
            _=>RegionContract{live_out:outgoing(b.terminator,&live),flags_live:true}
        };
        let(q,w)=optimize(&b.instructions,contract,budget-work).map_err(CfgError::Region)?;
        result.push(Block{instructions:q,terminator:b.terminator});work+=w;
    }
    Ok((result,work))
}
#[test]
fn cfg_preserves_edges_and_return_contract(){
 let blocks=[
    Block{instructions:vec![Inst::Pure(Op::Add(0,3))],terminator:Terminator::Branch{yes:1,no:0}},
    Block{instructions:vec![Inst::Pure(Op::Imm(2,42))],terminator:Terminator::Return}
 ];
 let(q,w)=optimize_cfg(&blocks,RegionContract{live_out:[true,false,false,false,false],flags_live:false},100).unwrap();
 assert!(w<=100);assert_eq!(q[0].terminator,blocks[0].terminator);
 assert_eq!(q[0].instructions.len(),1);assert!(q[1].instructions.is_empty());
}
#[test]
fn cfg_rejects_bad_edges(){
 let p=[Block{instructions:vec![],terminator:Terminator::Jump(1)}];
 assert_eq!(optimize_cfg(&p,RegionContract{live_out:[true;N],flags_live:false},0).unwrap_err(),CfgError::InvalidTarget);
}

#[test]
fn cfg_eliminates_cross_block_dead_values(){
 let p=[
    Block{instructions:vec![Inst::Pure(Op::Imm(2,42)),Inst::Pure(Op::Mov(0,4))],terminator:Terminator::Jump(1)},
    Block{instructions:vec![],terminator:Terminator::Return}
 ];
 let(q,_)=optimize_cfg(&p,RegionContract{live_out:[true,false,false,false,false],flags_live:false},100).unwrap();
 assert_eq!(q[0].instructions.len(),1);
}

/// Remove unreachable blocks from a graph whose entry is block zero.
/// Returns a compact graph with every surviving edge remapped.
pub fn compact_cfg(blocks:&[Block])->Result<Vec<Block>,CfgError>{
    for b in blocks{match b.terminator{
        Terminator::Jump(t) if t>=blocks.len()=>return Err(CfgError::InvalidTarget),
        Terminator::Branch{yes,no} if yes>=blocks.len()||no>=blocks.len()=>return Err(CfgError::InvalidTarget),
        _=>{}
    }}
    if blocks.is_empty(){return Ok(Vec::new())}
    let mut reachable=vec![false;blocks.len()];let mut stack=vec![0];
    while let Some(i)=stack.pop(){
        if reachable[i]{continue}reachable[i]=true;
        match blocks[i].terminator{
            Terminator::Return=>{},
            Terminator::Jump(t)=>stack.push(t),
            Terminator::Branch{yes,no}=>{stack.push(yes);stack.push(no);}
        }
    }
    let mut map=vec![0;blocks.len()];let mut result=Vec::new();
    for (i,b) in blocks.iter().enumerate(){if reachable[i]{map[i]=result.len();result.push(b.clone());}}
    for b in &mut result{
        b.terminator=match b.terminator{
            Terminator::Return=>Terminator::Return,
            Terminator::Jump(t)=>Terminator::Jump(map[t]),
            Terminator::Branch{yes,no} if yes==no=>Terminator::Jump(map[yes]),
            Terminator::Branch{yes,no}=>Terminator::Branch{yes:map[yes],no:map[no]},
        };
    }
    Ok(result)
}
#[test]
fn compact_remaps_loop_and_dead_blocks(){
 let p=[
    Block{instructions:vec![],terminator:Terminator::Jump(2)},
    Block{instructions:vec![],terminator:Terminator::Return},
    Block{instructions:vec![],terminator:Terminator::Branch{yes:2,no:3}},
    Block{instructions:vec![],terminator:Terminator::Return}
 ];
 let q=compact_cfg(&p).unwrap();assert_eq!(q.len(),3);
 assert_eq!(q[0].terminator,Terminator::Jump(1));
 assert_eq!(q[1].terminator,Terminator::Branch{yes:1,no:2});
}

/// Thread empty unconditional jump blocks. Cycles are retained rather
/// than incorrectly replacing nontermination with a return.
pub fn thread_jumps(blocks:&[Block])->Result<Vec<Block>,CfgError>{
    let mut q=compact_cfg(blocks)?;
    let n=q.len();
    let mut resolved=vec![None;n];
    for start in 0..n{
        if resolved[start].is_some(){continue}
        let mut path=Vec::new();let mut cur=start;
        let target=loop{
            if let Some(t)=resolved[cur]{break t}
            if path.contains(&cur){break cur}
            if !q[cur].instructions.is_empty(){break cur}
            match q[cur].terminator{
                Terminator::Jump(t)=>{path.push(cur);cur=t;}
                _=>break cur
            }
        };
        resolved[cur]=Some(target);
        for i in path{resolved[i]=Some(target);}
    }
    for b in &mut q{
        let resolve=|t:usize|resolved[t].unwrap_or(t);
        b.terminator=match b.terminator{
            Terminator::Return=>Terminator::Return,
            Terminator::Jump(t)=>Terminator::Jump(resolve(t)),
            Terminator::Branch{yes,no}=>{
                let yes=resolve(yes);let no=resolve(no);
                if yes==no{Terminator::Jump(yes)}else{Terminator::Branch{yes,no}}
            }
        };
    }
    compact_cfg(&q)
}
/// Compiler entry point: simplify control flow, optimize regions, then
/// simplify again to exploit newly empty blocks.
pub fn optimize_function(blocks:&[Block],exit:RegionContract,budget:usize)->Result<(Vec<Block>,usize),CfgError>{
    let q=thread_jumps(blocks)?;
    let(q,w)=optimize_cfg(&q,exit,budget)?;
    Ok((thread_jumps(&q)?,w))
}
#[test]
fn thread_empty_chain(){
 let p=[
    Block{instructions:vec![],terminator:Terminator::Jump(1)},
    Block{instructions:vec![],terminator:Terminator::Jump(2)},
    Block{instructions:vec![],terminator:Terminator::Return}
 ];
 let q=thread_jumps(&p).unwrap();assert_eq!(q.len(),2);
 assert_eq!(q[0].terminator,Terminator::Jump(1));
 assert_eq!(q[1].terminator,Terminator::Return);
}
#[test]
fn thread_preserves_nontermination(){
 let p=[
    Block{instructions:vec![],terminator:Terminator::Jump(1)},
    Block{instructions:vec![],terminator:Terminator::Jump(0)}
 ];
 let q=thread_jumps(&p).unwrap();assert_eq!(q.len(),1);
 assert_eq!(q[0].terminator,Terminator::Jump(0));
}
