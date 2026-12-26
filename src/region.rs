//! Compiler-facing abstract regions. Memory operations are opaque effects:
//! no assumption of non-aliasing, non-faulting access, or dead stores.
use crate::register::{self,Op,N,RegionContract,RegionError};
use crate::work::Work;
#[derive(Clone,Copy,Debug)]
pub enum Inst {
    Pure(Op),
    Load {dst:usize,base:usize,offset:i32},
    Store {src:usize,base:usize,offset:i32},
    Fence,
}
fn validate_inst(i:Inst)->Result<(),RegionError>{
    match i{
        Inst::Pure(o)=>o.validate(),
        Inst::Load{dst,base,..} if dst>=N||base>=N=>Err(RegionError::InvalidRegister),
        Inst::Store{src,base,..} if src>=N||base>=N=>Err(RegionError::InvalidRegister),
        _=>Ok(())
    }
}
// Backward transfer for low and high halves, and observable flags.
// Memory effects are never removed, even if their result is dead.
fn transfer(i:Inst,low:&mut [bool;N],high:&mut [bool;N],flags:&mut bool)->bool{
    match i{
        Inst::Fence=>true,
        Inst::Load{dst,base,..}=>{
            low[dst]=false;high[dst]=false;low[base]=true;high[base]=true;true
        }
        Inst::Store{src,base,..}=>{low[src]=true;low[base]=true;high[base]=true;true}
        Inst::Pure(o)=>{
            let (d,writes)=match o{
                Op::Mov(d,_)|Op::Imm(d,_)|Op::Lea(d,..)=>(d,false),
                Op::Add(d,_)|Op::Sub(d,_)|Op::Mul(d,_)=>(d,true),
            };
            let need_value=low[d];let need_flags=writes&&*flags;
            if !need_value&&!high[d]&&!need_flags{return false}
            low[d]=false;high[d]=false;
            // ADD and SUB define all modeled arithmetic flags. IMUL
            // leaves some undefined, so retain conservative propagation.
            if matches!(o,Op::Add(..)|Op::Sub(..)){*flags=false;}
            if need_value||need_flags{
                match o{
                    Op::Mov(_,s)=>low[s]=true,
                    Op::Imm(..)=>{},
                    Op::Lea(_,b,i,..)=>{low[b]=true;low[i]=true;}
                    Op::Add(_,s)|Op::Sub(_,s)=>{low[d]=true;low[s]=true;}
                    Op::Mul(..)=>low[d]=true,
                }
            }
            // Even a high-only live result needs no low inputs, but
            // the retained instruction still reads them. Conservatively
            // preserve those inputs if flags may be observed.
            true
        }
    }
}
/// Eliminate dead writes with full-width address liveness, then synthesize
/// the final pure suffix. Live-out registers describe low 32 bits only.
pub fn optimize(p:&[Inst],contract:RegionContract,budget:usize)->Result<(Vec<Inst>,usize),RegionError>{
    let mut meter=Work::new(budget);
    let q=optimize_metered(p,contract,&mut meter)?;
    Ok((q,meter.used()))
}
fn optimize_metered(p:&[Inst],contract:RegionContract,meter:&mut Work)->Result<Vec<Inst>,RegionError>{
    // Full-width address liveness is separate from low-word liveness.
    // A 32-bit write defines the entire register (zero extends).
    for &i in p{validate_inst(i)?;}
    let mut low=contract.live_out;
    let mut high=[false;N];
    let mut flags=contract.flags_live;
    let mut kept=Vec::new();
    for &i in p.iter().rev(){
        if transfer(i,&mut low,&mut high,&mut flags){kept.push(i);}
    }
    kept.reverse();
    // Synthesize only the final pure suffix: earlier dead writes have
    // already been removed using full-width address dependencies.
    let prefix=kept.iter().rposition(|i|!matches!(i,Inst::Pure(_))).map_or(0,|i|i+1);
    let mut out=kept[..prefix].to_vec();
    let pending:Vec<_>=kept[prefix..].iter().map(|i|match *i{Inst::Pure(o)=>o,_=>unreachable!()}).collect();
    let q=register::optimize_metered(&pending,contract,meter)?;
    out.extend(q.into_iter().map(Inst::Pure));
    Ok(out)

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
    for b in blocks{for &i in &b.instructions{validate_inst(i).map_err(CfgError::Region)?;}}
    type Live=([bool;N],[bool;N],bool);
    let mut live:Vec<Live>=vec![([false;N],[false;N],false);blocks.len()];
    let outgoing=|t:Terminator,live:&[Live]|match t{
        Terminator::Return=>(exit.live_out,[false;N],exit.flags_live),
        Terminator::Jump(t)=>live[t],
        Terminator::Branch{yes,no}=>(
            std::array::from_fn(|i|live[yes].0[i]||live[no].0[i]),
            std::array::from_fn(|i|live[yes].1[i]||live[no].1[i]),true),
    };
    // Worklist propagation visits only predecessors of changed blocks.
    let mut predecessors=vec![Vec::new();blocks.len()];
    for (i,b) in blocks.iter().enumerate(){match b.terminator{
        Terminator::Return=>{},
        Terminator::Jump(t)=>predecessors[t].push(i),
        Terminator::Branch{yes,no}=>{predecessors[yes].push(i);if no!=yes{predecessors[no].push(i);}}
    }}
    let mut queue:Vec<usize>=(0..blocks.len()).collect();
    let mut queued=vec![true;blocks.len()];
    while let Some(i)=queue.pop(){
        queued[i]=false;
        let b=&blocks[i];
        let (mut low,mut high,mut flags)=outgoing(b.terminator,&live);
        for &inst in b.instructions.iter().rev(){transfer(inst,&mut low,&mut high,&mut flags);}
        let l=(low,high,flags);
        if l!=live[i]{
            live[i]=l;
            for &pred in &predecessors[i]{if !queued[pred]{queued[pred]=true;queue.push(pred);}}
        }
    }
    let mut result=Vec::with_capacity(blocks.len());let mut meter=Work::new(budget);
    for b in blocks{
        let (mut low,mut high,mut flags)=outgoing(b.terminator,&live);
        let contract=RegionContract{live_out:low,flags_live:flags};
        let q=if high.iter().any(|&v|v){
            // Low-word synthesis cannot yet guarantee high-half outputs.
            let mut kept=Vec::new();
            for &i in b.instructions.iter().rev(){if transfer(i,&mut low,&mut high,&mut flags){kept.push(i);}}
            kept.reverse();kept
        }else{
            optimize_metered(&b.instructions,contract,&mut meter).map_err(CfgError::Region)?
        };
        result.push(Block{instructions:q,terminator:b.terminator});
    }
    Ok((result,meter.used()))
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
    let mut visiting=vec![false;n];
    for start in 0..n{
        if resolved[start].is_some(){continue}
        let mut path=Vec::new();let mut cur=start;
        let target=loop{
            if let Some(t)=resolved[cur]{break t}
            if visiting[cur]{break cur}
            if !q[cur].instructions.is_empty(){break cur}
            match q[cur].terminator{
                Terminator::Jump(t)=>{visiting[cur]=true;path.push(cur);cur=t;}
                _=>break cur
            }
        };
        resolved[cur]=Some(target);
        for i in path{resolved[i]=Some(target);visiting[i]=false;}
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

/// Emit a raw x86-64 function using the five-register region convention.
/// Branch means ZF=1 selects yes. Memory addresses use 64-bit base registers;
/// loads/stores transfer 32 bits. Caller supplies valid pointers and ABI state.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum EmitError {InvalidGraph,InvalidOperand,TooLarge}
pub fn emit(blocks:&[Block])->Result<Vec<u8>,EmitError>{
    if blocks.is_empty(){return Err(EmitError::InvalidGraph)}
    let mut bodies=Vec::new();
    for b in blocks{
        let mut p=Vec::new();
        for &i in &b.instructions{
            match i{
                Inst::Pure(o)=>{o.validate().map_err(|_|EmitError::InvalidOperand)?;p.extend(o.bytes());}
                Inst::Fence=>p.extend([0x0f,0xae,0xf0]),
                Inst::Load{dst,base,offset}|Inst::Store{src:dst,base,offset}=>{
                    if dst>=N||base>=N{return Err(EmitError::InvalidOperand)}
                    let r=[0u8,1,2,6,7];let m=(r[dst]<<3)|r[base];
                    p.push(if matches!(i,Inst::Load{..}){0x8b}else{0x89});
                    if offset==0{p.push(m);}
                    else if let Ok(d)=i8::try_from(offset){p.extend([0x40|m,d as u8]);}
                    else{p.push(0x80|m);p.extend(offset.to_le_bytes());}
                }
            }
        }
        bodies.push(p);
    }
    // Each edge is represented independently; omit fallthrough jumps.
    let mut edges=Vec::new();
    for (i,b) in blocks.iter().enumerate(){
        let mut e=Vec::new();
        match b.terminator{
            Terminator::Return=>bodies[i].push(0xc3),
            Terminator::Jump(t)=>{if t>=blocks.len(){return Err(EmitError::InvalidGraph)}if t!=i+1{e.push((t,None,false));}}
            Terminator::Branch{yes,no}=>{
                if yes>=blocks.len()||no>=blocks.len(){return Err(EmitError::InvalidGraph)}
                if yes==no{if yes!=i+1{e.push((yes,None,false));}}
                else if yes==i+1{e.push((no,Some(false),false));}
                else{e.push((yes,Some(true),false));if no!=i+1{e.push((no,None,false));}}
            }
        }
        edges.push(e);
    }
    fn size(c:Option<bool>,short:bool)->i64{if short{2}else if c.is_some(){6}else{5}}
    let layout=|edges:&Vec<Vec<(usize,Option<bool>,bool)>>|{
        let mut offsets=Vec::new();let mut pos=0i64;
        for (b,e) in bodies.iter().zip(edges){offsets.push(pos);pos+=b.len() as i64+e.iter().map(|&(_,c,s)|size(c,s)).sum::<i64>();}
        (offsets,pos)
    };
    loop{
        let (offsets,_)=layout(&edges);let mut changed=false;
        // Relax one edge at a time so offsets always match the layout.
        'scan:for i in 0..edges.len(){
            let mut pos=offsets[i]+bodies[i].len() as i64;
            for (t,c,short) in &mut edges[i]{
                let old=size(*c,*short);
                if !*short{
                    let target=offsets[*t]-if *t>i{old-2}else{0};
                    if i8::try_from(target-pos-2).is_ok(){*short=true;changed=true;break 'scan}
                }
                pos+=old;
            }
        }
        if !changed{break}
    }
    let(offsets,total)=layout(&edges);
    if total>i32::MAX as i64{return Err(EmitError::TooLarge)}
    let mut out=Vec::with_capacity(total as usize);
    for (i,b) in bodies.iter().enumerate(){
        out.extend(b);
        for &(t,c,short) in &edges[i]{
            let d=offsets[t]-out.len() as i64-size(c,short);
            if short{out.extend([match c{None=>0xeb,Some(true)=>0x74,Some(false)=>0x75},i8::try_from(d).map_err(|_|EmitError::TooLarge)? as u8]);}
            else{match c{None=>out.push(0xe9),Some(z)=>out.extend([0x0f,if z{0x84}else{0x85}])}out.extend(i32::try_from(d).map_err(|_|EmitError::TooLarge)?.to_le_bytes());}
        }
    }
    Ok(out)
}
#[test]
fn emit_short_branch_and_memory(){
 let p=[
    Block{instructions:vec![],terminator:Terminator::Branch{yes:2,no:1}},
    Block{instructions:vec![Inst::Load{dst:0,base:4,offset:4}],terminator:Terminator::Return},
    Block{instructions:vec![Inst::Store{src:0,base:4,offset:0}],terminator:Terminator::Return}
 ];
 assert_eq!(emit(&p).unwrap(),vec![0x74,4,0x8b,0x47,4,0xc3,0x89,0x07,0xc3]);
}
#[test]
fn emit_backward_loop(){
 let p=[Block{instructions:vec![],terminator:Terminator::Jump(0)}];
 assert_eq!(emit(&p).unwrap(),vec![0xeb,0xfe]);
}
#[test]
fn emit_long_branch(){
 let p=[
    Block{instructions:vec![],terminator:Terminator::Jump(2)},
    Block{instructions:vec![Inst::Fence;50],terminator:Terminator::Return},
    Block{instructions:vec![],terminator:Terminator::Return}
 ];
 assert_eq!(&emit(&p).unwrap()[..5],&[0xe9,151,0,0,0]);
}

/// End-to-end compilation of the supported abstract machine.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum CompileError {Optimize(CfgError),Emit(EmitError)}
#[derive(Clone,Debug)]
pub struct Compiled {pub bytes:Vec<u8>,pub baseline_bytes:usize,pub work:usize}
pub fn compile_function(blocks:&[Block],exit:RegionContract,budget:usize)->Result<Compiled,CompileError>{
    let baseline=emit(blocks).map_err(CompileError::Emit)?;
    let(q,work)=optimize_function(blocks,exit,budget).map_err(CompileError::Optimize)?;
    let candidate=emit(&q).map_err(CompileError::Emit)?;
    let baseline_bytes=baseline.len();
    let bytes=if candidate.len()<baseline_bytes{candidate}else{baseline};
    Ok(Compiled{bytes,baseline_bytes,work})
}
#[test]
fn compile_function_removes_dead_code(){
 let p=[
    Block{instructions:vec![Inst::Pure(Op::Imm(2,42)),Inst::Pure(Op::Mov(0,4))],terminator:Terminator::Jump(1)},
    Block{instructions:vec![],terminator:Terminator::Return}
 ];
 let c=compile_function(&p,RegionContract{live_out:[true,false,false,false,false],flags_live:false},100).unwrap();
 assert_eq!(c.bytes,vec![0x89,0xf8,0xc3]);assert_eq!(c.baseline_bytes,8);assert!(c.work<=100);
}

#[test]
fn long_jump_chain(){
 let mut p:Vec<_>=(0..10000).map(|i|Block{instructions:vec![],terminator:Terminator::Jump(i+1)}).collect();
 p.push(Block{instructions:vec![],terminator:Terminator::Return});
 let q=thread_jumps(&p).unwrap();assert_eq!(q.len(),2);
}

#[test]
fn preserves_address_zero_extension(){
 let p=[Inst::Pure(Op::Mov(4,4)),Inst::Load{dst:0,base:4,offset:0}];
 let c=RegionContract{live_out:[true,false,false,false,false],flags_live:false};
 let(q,_)=optimize(&p,c,100).unwrap();
 assert!(matches!(q[0],Inst::Pure(Op::Mov(4,4))));
}

#[test]
fn preserves_cross_block_address_zero_extension(){
 let p=[
    Block{instructions:vec![Inst::Pure(Op::Mov(4,4))],terminator:Terminator::Jump(1)},
    Block{instructions:vec![Inst::Load{dst:0,base:4,offset:0}],terminator:Terminator::Return}
 ];
 let c=RegionContract{live_out:[true,false,false,false,false],flags_live:false};
 let(q,_)=optimize_function(&p,c,100).unwrap();
 assert!(matches!(q[0].instructions[0],Inst::Pure(Op::Mov(4,4))));
}

#[test]
fn removes_dead_write_before_memory(){
 let p=[Inst::Pure(Op::Imm(2,99)),Inst::Pure(Op::Mov(4,4)),Inst::Load{dst:0,base:4,offset:0}];
 let(q,_)=optimize(&p,RegionContract{live_out:[true,false,false,false,false],flags_live:false},100).unwrap();
 assert_eq!(q.len(),2);assert!(matches!(q[0],Inst::Pure(Op::Mov(4,4))));
}

#[test]
fn cfg_memory_liveness_removes_unrelated_write(){
 let p=[
    Block{instructions:vec![Inst::Pure(Op::Imm(2,99)),Inst::Pure(Op::Mov(4,4))],terminator:Terminator::Jump(1)},
    Block{instructions:vec![Inst::Load{dst:0,base:4,offset:0}],terminator:Terminator::Return}
 ];
 let(q,_)=optimize_cfg(&p,RegionContract{live_out:[true,false,false,false,false],flags_live:false},100).unwrap();
 assert_eq!(q[0].instructions.len(),1);
 assert!(matches!(q[0].instructions[0],Inst::Pure(Op::Mov(4,4))));
}

#[test]
fn worklist_propagates_against_layout(){
 let mut p=vec![Block{instructions:vec![],terminator:Terminator::Return}];
 for i in 1..10001{p.push(Block{instructions:vec![],terminator:Terminator::Jump(i-1)});}
 let(q,w)=optimize_cfg(&p,RegionContract{live_out:[true;N],flags_live:true},0).unwrap();
 assert_eq!(q.len(),p.len());assert_eq!(w,0);
}

#[test]
fn overwritten_flags_do_not_keep_dead_arithmetic(){
 let p=[Inst::Pure(Op::Add(2,3)),Inst::Pure(Op::Sub(0,4))];
 let(q,_)=optimize(&p,RegionContract{live_out:[true,false,false,false,false],flags_live:true},100).unwrap();
 assert_eq!(q.len(),1);assert!(matches!(q[0],Inst::Pure(Op::Sub(0,4))));
}

/// Explicit opt-in memory contract. The caller guarantees that every
/// access in this region is ordinary, nonvolatile, nonfaulting memory,
/// with no concurrent or external modification during execution.
/// Without this contract use optimize(), which preserves all accesses.
#[derive(Clone,Copy,Debug)]
pub struct OrdinaryMemory;
/// Forward exact same-address loads from a preceding load or store.
/// Unknown aliasing, register writes and fences invalidate facts.
pub fn forward_memory(p:&[Inst],_:OrdinaryMemory)->Result<Vec<Inst>,RegionError>{
    for &i in p{validate_inst(i)?;}
    // Bounded cache: (base, displacement, register holding the word).
    // Different bases may alias; same-base disjoint byte ranges cannot.
    const CAP:usize=16;
    let mut facts:Vec<(usize,i32,usize)>=Vec::with_capacity(CAP);
    let mut out=Vec::with_capacity(p.len());
    for &i in p{
        match i{
            Inst::Load{dst,base,offset}=>{
                let source=facts.iter().find(|&&(b,o,_)|b==base&&o==offset).map(|&(_,_,r)|r);
                out.push(match source{Some(r)=>Inst::Pure(Op::Mov(dst,r)),None=>i});
                facts.retain(|&(b,_,r)|b!=dst&&r!=dst);
                if dst!=base{
                    if facts.len()==CAP{facts.remove(0);}
                    facts.push((base,offset,dst));
                }
            }
            Inst::Store{src,base,offset}=>{
                out.push(i);
                facts.retain(|&(b,o,_)|b==base&&(i64::from(o)-i64::from(offset)).abs()>=4);
                if facts.len()==CAP{facts.remove(0);}
                facts.push((base,offset,src));
            }
            Inst::Fence=>{out.push(i);facts.clear();}
            Inst::Pure(o)=>{
                let d=match o{Op::Mov(d,_)|Op::Add(d,_)|Op::Sub(d,_)|Op::Mul(d,_)|Op::Imm(d,_)|Op::Lea(d,..)=>d};
                facts.retain(|&(b,_,r)|d!=b&&d!=r);
                out.push(i);
            }
        }
    }
    Ok(out)
}
/// Opt-in memory optimization followed by ordinary region synthesis.
pub fn optimize_ordinary_memory(p:&[Inst],contract:RegionContract,budget:usize,memory:OrdinaryMemory)->Result<(Vec<Inst>,usize),RegionError>{
    optimize(&eliminate_dead_stores(&forward_memory(p,memory)?,memory)?,contract,budget)
}
#[test]
fn memory_forwarding_contract(){
 let p=[Inst::Store{src:3,base:4,offset:128},Inst::Load{dst:0,base:4,offset:128}];
 let q=forward_memory(&p,OrdinaryMemory).unwrap();
 assert!(matches!(q[1],Inst::Pure(Op::Mov(0,3))));
 let c=RegionContract{live_out:[true,false,false,false,false],flags_live:false};
 assert!(matches!(optimize(&p,c,100).unwrap().0[1],Inst::Load{..}));
}
#[test]
fn memory_forwarding_invalidations(){
 let store=Inst::Store{src:3,base:4,offset:0};
 let load=Inst::Load{dst:0,base:4,offset:0};
 for barrier in [Inst::Fence,Inst::Pure(Op::Mov(4,4)),Inst::Pure(Op::Imm(3,0)),Inst::Store{src:2,base:1,offset:0}]{
    let q=forward_memory(&[store,barrier,load],OrdinaryMemory).unwrap();
    assert!(matches!(q[2],Inst::Load{..}));
 }
 let q=forward_memory(&[Inst::Load{dst:4,base:4,offset:0},load],OrdinaryMemory).unwrap();
 assert!(matches!(q[1],Inst::Load{..}));
}

/// Compile with explicit ordinary-memory assumptions for all blocks.
/// Retain the original encoding if the optimized candidate is larger.
pub fn compile_ordinary_function(blocks:&[Block],exit:RegionContract,budget:usize,memory:OrdinaryMemory)->Result<Compiled,CompileError>{
    let baseline=emit(blocks).map_err(CompileError::Emit)?;
    let merged=merge_linear_blocks(blocks).map_err(CompileError::Optimize)?;
    let mut q=Vec::with_capacity(merged.len());
    for b in &merged{
        let instructions=forward_memory(&b.instructions,memory).and_then(|p|eliminate_dead_stores(&p,memory)).map_err(|e|CompileError::Optimize(CfgError::Region(e)))?;
        q.push(Block{instructions,terminator:b.terminator});
    }
    let mut c=compile_function(&q,exit,budget)?;
    c.baseline_bytes=baseline.len();
    if c.bytes.len()>baseline.len(){c.bytes=baseline;}
    Ok(c)
}
#[test]
fn compile_forwarded_memory(){
 let p=[Block{instructions:vec![Inst::Store{src:3,base:4,offset:128},Inst::Load{dst:0,base:4,offset:128}],terminator:Terminator::Return}];
 let c=compile_ordinary_function(&p,RegionContract{live_out:[true,false,false,false,false],flags_live:false},100,OrdinaryMemory).unwrap();
 assert_eq!(c.baseline_bytes,13);
 assert_eq!(c.bytes.len(),9);
}

#[test]
fn memory_disjoint_and_overlapping_words(){
 let store=Inst::Store{src:3,base:4,offset:0};
 let load=Inst::Load{dst:0,base:4,offset:0};
 for offset in [-8,-4,4,8,128]{
    let q=forward_memory(&[store,Inst::Store{src:2,base:4,offset},load],OrdinaryMemory).unwrap();
    assert!(matches!(q[2],Inst::Pure(Op::Mov(0,3))));
 }
 for offset in [-3,-2,-1,1,2,3]{
    let q=forward_memory(&[store,Inst::Store{src:2,base:4,offset},load],OrdinaryMemory).unwrap();
    assert!(matches!(q[2],Inst::Load{..}));
 }
}

/// Remove earlier stores completely overwritten by a later same-address
/// store, under the ordinary-memory contract. Any intervening potentially
/// aliasing load, fence, or address-register write blocks elimination.
pub fn eliminate_dead_stores(p:&[Inst],_:OrdinaryMemory)->Result<Vec<Inst>,RegionError>{
    for &i in p{validate_inst(i)?;}
    const CAP:usize=16;
    let mut facts:Vec<(usize,i32)>=Vec::with_capacity(CAP);
    let mut out=Vec::with_capacity(p.len());
    for &i in p.iter().rev(){
        match i{
            Inst::Store{base,offset,..}=>{
                if facts.contains(&(base,offset)){continue}
                if facts.len()==CAP{facts.remove(0);}
                facts.push((base,offset));
            }
            Inst::Load{dst,base,offset}=>{
                facts.retain(|&(b,o)|b!=dst&&b==base&&(i64::from(o)-i64::from(offset)).abs()>=4);
            }
            Inst::Fence=>facts.clear(),
            Inst::Pure(o)=>{
                let d=match o{Op::Mov(d,_)|Op::Add(d,_)|Op::Sub(d,_)|Op::Mul(d,_)|Op::Imm(d,_)|Op::Lea(d,..)=>d};
                facts.retain(|&(b,_)|b!=d);
            }
        }
        out.push(i);
    }
    out.reverse();Ok(out)
}
#[test]
fn dead_store_exact_overwrite(){
 let a=Inst::Store{src:3,base:4,offset:0};
 let b=Inst::Store{src:2,base:4,offset:0};
 assert_eq!(eliminate_dead_stores(&[a,b],OrdinaryMemory).unwrap().len(),1);
 for barrier in [Inst::Fence,Inst::Load{dst:0,base:4,offset:1},Inst::Pure(Op::Mov(4,4)),Inst::Load{dst:0,base:1,offset:0}]{
    assert_eq!(eliminate_dead_stores(&[a,barrier,b],OrdinaryMemory).unwrap().len(),3);
 }
 assert_eq!(eliminate_dead_stores(&[a,Inst::Load{dst:0,base:4,offset:4},b],OrdinaryMemory).unwrap().len(),2);
}

/// Merge straight-line edges with a unique incoming edge. Entry block
/// is never absorbed, and cycles retain their original execution.
pub fn merge_linear_blocks(blocks:&[Block])->Result<Vec<Block>,CfgError>{
    let mut p=compact_cfg(blocks)?;
    let n=p.len();
    let mut incoming=vec![0usize;n];
    for b in &p{match b.terminator{
        Terminator::Return=>{},
        Terminator::Jump(t)=>incoming[t]+=1,
        Terminator::Branch{yes,no}=>{incoming[yes]+=1;incoming[no]+=1;}
    }}
    let mut removed=vec![false;n];
    // Start at chain heads, including entry, then handle remaining cycles.
    let mut order:Vec<_>=(0..n).filter(|&i|i==0||incoming[i]!=1).collect();
    order.extend(0..n);
    for i in order{
        if removed[i]{continue}
        while let Terminator::Jump(t)=p[i].terminator{
            if t==0||t==i||removed[t]||incoming[t]!=1{break}
            let tail=std::mem::take(&mut p[t].instructions);
            p[i].instructions.extend(tail);
            p[i].terminator=p[t].terminator;
            removed[t]=true;
        }
    }
    compact_cfg(&p)
}
#[test]
fn merge_enables_cross_block_forwarding(){
 let p=[
    Block{instructions:vec![Inst::Store{src:3,base:4,offset:128}],terminator:Terminator::Jump(1)},
    Block{instructions:vec![Inst::Load{dst:0,base:4,offset:128}],terminator:Terminator::Return}
 ];
 let q=merge_linear_blocks(&p).unwrap();assert_eq!(q.len(),1);
 let c=compile_ordinary_function(&p,RegionContract{live_out:[true,false,false,false,false],flags_live:false},100,OrdinaryMemory).unwrap();
 assert_eq!(c.bytes.len(),9);assert_eq!(c.baseline_bytes,13);
}
#[test]
fn merge_preserves_cycle(){
 let p=[
    Block{instructions:vec![Inst::Pure(Op::Add(0,3))],terminator:Terminator::Jump(1)},
    Block{instructions:vec![Inst::Pure(Op::Sub(0,3))],terminator:Terminator::Jump(0)}
 ];
 let q=merge_linear_blocks(&p).unwrap();
 assert_eq!(q.len(),1);assert_eq!(q[0].instructions.len(),2);assert_eq!(q[0].terminator,Terminator::Jump(0));
}
