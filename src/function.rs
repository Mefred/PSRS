//! Typed block-local SSA. Params are simultaneous phi definitions. Value IDs
//! start at 0 in every block and number parameters followed by instructions.
//! All effects execute in source order, including loads whose result is dead.
//! Machine code follows x86-64 System V, for trusted callers supplying valid
//! pointers and function addresses. There is no sandbox or unwind metadata.
mod x86;
pub use x86::compile;

pub type Id = usize;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    I32,
    I64,
    Ptr,
    Bool,
    Unit,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bin {
    Add,
    Sub,
    Mul,
    And,
    Or,
    Xor,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cond {
    Eq,
    Ne,
    Less,
    UnsignedLess,
}
#[derive(Debug, Clone)]
pub enum Inst {
    I64(u64),
    I32(u32),
    Binary(Bin, Id, Id),
    Compare(Cond, Id, Id),
    Extend {
        value: Id,
        signed: bool,
    },
    Truncate(Id),
    Offset {
        base: Id,
        bytes: Id,
    },
    Load {
        base: Id,
        disp: i32,
        ty: Type,
    },
    Store {
        base: Id,
        disp: i32,
        value: Id,
    },
    /// Fixed-signature integer call, 0..=6 I64 / Ptr arguments, I64 result.
    /// Address is a process-local, non-variadic SysV function pointer.
    Call {
        address: u64,
        args: Vec<Id>,
    },
}
#[derive(Debug, Clone)]
pub struct Edge {
    pub block: usize,
    pub args: Vec<Id>,
}
#[derive(Debug, Clone)]
pub enum Exit {
    Return(Id),
    Jump(Edge),
    Branch { condition: Id, yes: Edge, no: Edge },
}
#[derive(Debug, Clone)]
pub struct Block {
    pub params: Vec<Type>,
    pub body: Vec<Inst>,
    pub exit: Exit,
}
#[derive(Debug, Clone)]
pub struct Function {
    pub blocks: Vec<Block>,
    pub result: Type,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Empty,
    InvalidType,
    InvalidRef,
    InvalidEdge,
    InvalidCall,
    TooLarge,
}
#[derive(Debug)]
pub struct Code {
    pub bytes: Vec<u8>,
    pub frame_bytes: usize,
    pub short_branches: usize,
    pub long_branches: usize,
}

struct Info {
    types: Vec<Type>,
    last: Vec<usize>,
    uses: Vec<usize>,
    calls: Vec<usize>,
}
impl Function {
    pub fn validate(&self) -> Result<(), Error> {
        self.analyze().map(drop)
    }
    fn analyze(&self) -> Result<Vec<Info>, Error> {
        use Error::*;
        use Type::*;
        if self.blocks.is_empty() {
            return Err(Empty);
        }
        let mut all = Vec::new();
        if !matches!(self.result, I32 | I64 | Ptr) {
            return Err(InvalidType);
        }
        for (b, block) in self.blocks.iter().enumerate() {
            let mut types = block.params.clone();
            if types.len() > 6 || types.contains(&Unit) || (b == 0 && types.contains(&Bool)) {
                return Err(InvalidType);
            }
            let mut last = vec![0; types.len()];
            let mut uses = vec![0; types.len() + block.body.len()];
            let mut calls = Vec::new();
            for op in &block.body {
                let i = types.len();
                let mut get = |x: Id| -> Result<Type, Error> {
                    if x >= i || types[x] == Unit {
                        return Err(InvalidRef);
                    }
                    uses[x] += 1;
                    last[x] = i;
                    Ok(types[x])
                };
                let ty = match *op {
                    Inst::I64(_) => I64,
                    Inst::I32(_) => I32,
                    Inst::Binary(_, a, b) | Inst::Compare(_, a, b) => {
                        let t = get(a)?;
                        if !matches!(t, I32 | I64) || t != get(b)? {
                            return Err(InvalidType);
                        }
                        if matches!(op, Inst::Compare(..)) {
                            Bool
                        } else {
                            t
                        }
                    }
                    Inst::Extend { value, .. } if get(value)? == I32 => I64,
                    Inst::Truncate(value) if get(value)? == I64 => I32,
                    Inst::Offset { base, bytes } if get(base)? == Ptr && get(bytes)? == I64 => Ptr,
                    Inst::Load { base, ty, .. } if get(base)? == Ptr && matches!(ty, I32 | I64) => {
                        ty
                    }
                    Inst::Store { base, value, .. }
                        if get(base)? == Ptr && matches!(get(value)?, I32 | I64) =>
                    {
                        Unit
                    }
                    Inst::Call { address, ref args } => {
                        if address == 0 || args.len() > 6 {
                            return Err(InvalidCall);
                        }
                        for &a in args {
                            if !matches!(get(a)?, I64 | Ptr) {
                                return Err(InvalidType);
                            }
                        }
                        calls.push(i);
                        I64
                    }
                    _ => return Err(InvalidType),
                };
                types.push(ty);
                last.push(i);
            }
            let mut read = |x: Id| -> Result<Type, Error> {
                let t = *types.get(x).ok_or(InvalidRef)?;
                if t == Unit {
                    return Err(InvalidRef);
                }
                uses[x] += 1;
                last[x] = types.len();
                Ok(t)
            };
            let edges = match &block.exit {
                Exit::Return(x) => {
                    if read(*x)? != self.result {
                        return Err(InvalidType);
                    }
                    vec![]
                }
                Exit::Jump(e) => vec![e],
                Exit::Branch { condition, yes, no } => {
                    if read(*condition)? != Bool {
                        return Err(InvalidType);
                    }
                    vec![yes, no]
                }
            };
            for edge in edges {
                let params = &self.blocks.get(edge.block).ok_or(InvalidEdge)?.params;
                if params.len() != edge.args.len() {
                    return Err(InvalidEdge);
                }
                for (&a, &t) in edge.args.iter().zip(params) {
                    if read(a)? != t {
                        return Err(InvalidType);
                    }
                }
            }
            all.push(Info {
                types,
                last,
                uses,
                calls,
            });
        }
        Ok(all)
    }
}
mod opt;
pub use opt::{optimize, Optimization};
