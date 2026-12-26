//! Initial affine residual algebra. No external dependencies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Congruence {
    /// All solutions are base + k * 2^fixed_bits modulo 2^width.
    pub base: u64,
    pub fixed_bits: u32,
}
fn mask(w: u32) -> u64 {
    if w == 64 { u64::MAX } else { (1u64 << w) - 1 }
}
/// Solve s*z = a modulo 2^width, retaining every preimage.
pub fn preimage(width: u32, s: u64, a: u64) -> Option<Congruence> {
    assert!((1..=64).contains(&width));
    let s = s & mask(width);
    let a = a & mask(width);
    let t = s.trailing_zeros().min(width);
    if a & mask(t) != 0 { return None; }
    let n = width - t;
    if n == 0 { return Some(Congruence { base: 0, fixed_bits: 0 }); }
    let odd = s >> t;
    // Newton lifting: each iteration doubles the number of correct bits.
    let mut inv = 1u64;
    for _ in 0..6 {
        inv = inv.wrapping_mul(2u64.wrapping_sub(odd.wrapping_mul(inv)));
    }
    Some(Congruence { base: (a >> t).wrapping_mul(inv) & mask(n), fixed_bits: n })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Affine { pub a: u64, pub b: u64 }
impl Affine {
    pub fn project(self, width: u32) -> Self {
        assert!((1..=64).contains(&width));
        Self { a: self.a & mask(width), b: self.b & mask(width) }
    }
    pub fn residual(self, width: u32, step: Self) -> Option<(Congruence, Congruence)> {
        Some((preimage(width, step.a, self.a)?, preimage(width, step.a, self.b.wrapping_sub(step.b))?))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exhaustive_small_preimages() {
        for w in 1..=6 {
            let m = 1u64 << w;
            for s in 0..m {
                for a in 0..m {
                    let r = preimage(w,s,a);
                    for z in 0..m {
                        let predicted = r.is_some_and(|r| z & mask(r.fixed_bits) == r.base);
                        assert_eq!(predicted, s*z % m == a, "w={w} s={s} a={a} z={z}");
                    }
                }
            }
        }
    }
    #[test]
    fn full_width() {
        assert_eq!(preimage(64, 0, 0), Some(Congruence { base: 0, fixed_bits: 0 }));
        assert_eq!(preimage(64, 4, 3), None);
        let r = preimage(64, 3, u64::MAX).unwrap();
        assert_eq!(r.base.wrapping_mul(3), u64::MAX);
        assert_eq!(r.fixed_bits, 64);
    }
    #[test]
    fn affine_projection_and_residual() {
        assert_eq!(Affine { a:257,b:256 }.project(8), Affine { a:1,b:0 });
        let (a,b) = Affine { a:10,b:7 }.residual(8, Affine { a:5,b:7 }).unwrap();
        assert_eq!((a.base,b.base),(2,0));
    }
}

pub mod synthesis;

pub mod routing;

pub mod bridge;

pub mod mixed;

pub mod abi;

pub mod multi;

pub mod register;

pub mod region;

mod semantic;
pub mod wide {
    //! Full-width affine SysV x86-64 synthesis, modulo 2^64.
    use super::{Affine,preimage};
    pub mod regions;
    #[derive(Clone,Copy,Debug)]
    enum Op { Add(i32), Mul(i32), Shift(u8), Neg, Not }
    impl Op {
        fn affine(self)->Affine {match self{
            Self::Add(k)=>Affine{a:1,b:k as i64 as u64},
            Self::Mul(k)=>Affine{a:k as i64 as u64,b:0},
            Self::Shift(k)=>Affine{a:1u64<<k,b:0},
            Self::Neg=>Affine{a:u64::MAX,b:0},
            Self::Not=>Affine{a:u64::MAX,b:u64::MAX},
        }}
        fn bytes(self)->Vec<u8>{match self{
            Self::Add(k) if i8::try_from(k).is_ok()=>vec![0x48,0x83,0xc0,k as u8],
            Self::Add(k)=>{let mut p=vec![0x48,0x05];p.extend(k.to_le_bytes());p},
            Self::Mul(k) if i8::try_from(k).is_ok()=>vec![0x48,0x6b,0xc0,k as u8],
            Self::Mul(k)=>{let mut p=vec![0x48,0x69,0xc0];p.extend(k.to_le_bytes());p},
            Self::Shift(1)=>vec![0x48,0xd1,0xe0],
            Self::Shift(k)=>vec![0x48,0xc1,0xe0,k],
            Self::Neg=>vec![0x48,0xf7,0xd8],
            Self::Not=>vec![0x48,0xf7,0xd0],
        }}
    }
    fn constant(v:u64)->Vec<u8>{
        if v==0{return vec![0x31,0xc0]}
        if let Ok(k)=u32::try_from(v){let mut p=vec![0xb8];p.extend(k.to_le_bytes());return p}
        if let Ok(k)=i32::try_from(v as i64){let mut p=vec![0x48,0xc7,0xc0];p.extend(k.to_le_bytes());return p}
        let mut p=vec![0x48,0xb8];p.extend(v.to_le_bytes());p
    }
    fn direct(f:Affine)->Vec<u8>{
        if f.a==0{return constant(f.b)}
        let mut p=vec![0x48,0x89,0xf8];
        if f.a!=1{
            if f.a==u64::MAX{p.extend(Op::Neg.bytes());}
            else if f.a.is_power_of_two(){p.extend(Op::Shift(f.a.trailing_zeros() as u8).bytes());}
            else if let Ok(k)=i32::try_from(f.a as i64){p.extend(Op::Mul(k).bytes());}
            else{p=constant(f.a);p.extend([0x48,0x0f,0xaf,0xc7]);}
        }
        if f.b!=0{
            if let Ok(k)=i32::try_from(f.b as i64){p.extend(Op::Add(k).bytes());}
            else{
                // Wide constants require movabs RCX, then ADD RAX,RCX.
                p.extend([0x48,0xb9]);p.extend(f.b.to_le_bytes());p.extend([0x48,0x01,0xc8]);}
        }
        if f.a==u64::MAX&&f.b==u64::MAX{p=vec![0x48,0x89,0xf8];p.extend(Op::Not.bytes());}
        // Fuse input transfer and multiplication into a single IMUL.
        if f.b==0&&f.a!=1{
            if let Ok(k)=i32::try_from(f.a as i64){
                let mut q=if i8::try_from(k).is_ok(){vec![0x48,0x6b,0xc7,k as u8]}else{let mut q=vec![0x48,0x69,0xc7];q.extend(k.to_le_bytes());q};
                if q.len()<p.len(){std::mem::swap(&mut p,&mut q);}
            }
        }
        // LEA can express x+d, (1+scale)*x+d, or scale*x+d.
        if let Ok(d)=i32::try_from(f.b as i64){
            let mut candidates=Vec::new();
            if f.a==1{
                let mut q=vec![0x48,0x8d];
                if d==0{q.push(0x07);}else if i8::try_from(d).is_ok(){q.extend([0x47,d as u8]);}else{q.push(0x87);q.extend(d.to_le_bytes());}
                candidates.push(q);
            }
            for scale in 0..4u8{
                if f.a==1+(1u64<<scale){
                    let mut q=vec![0x48,0x8d];
                    let sib=(scale<<6)|0x3f;
                    if d==0{q.extend([0x04,sib]);}else if i8::try_from(d).is_ok(){q.extend([0x44,sib,d as u8]);}else{q.extend([0x84,sib]);q.extend(d.to_le_bytes());}
                    candidates.push(q);
                }
                if f.a==1u64<<scale{
                    let mut q=vec![0x48,0x8d,0x04,(scale<<6)|0x3d];q.extend(d.to_le_bytes());candidates.push(q);
                }
            }
            for q in candidates{if q.len()<p.len(){p=q;}}
        }
        p
    }
    /// Bounded depth-three residual search. Each attempted suffix costs one
    /// transition; direct lowering is always available. Flags are dead.
    pub fn compile(f:Affine,budget:usize)->(Vec<u8>,usize){
        let mut best=direct(f);let mut work=0;
        // Constructive suffixes first: derive shifts and odd factors
        // from the target instead of enumerating irrelevant shifts.
        fn suffixes(f:Affine)->Vec<Op>{
            let mut ops=Vec::new();
            let shift=(f.a|f.b).trailing_zeros().min(63);
            for k in (1..=shift).rev(){ops.push(Op::Shift(k as u8));}
            ops.extend([Op::Neg,Op::Not]);
            for k in [3,5,7,9,11,13,17,23,31,63,127,-3,-5,-7]{ops.push(Op::Mul(k));}
            if let Ok(k)=i32::try_from(f.b as i64){if k!=0{ops.push(Op::Add(k));}}
            for k in [-128,-1,1,127]{ops.push(Op::Add(k));}
            ops
        }
        fn search(f:Affine,tail:&[u8],depth:u8,budget:usize,work:&mut usize,best:&mut Vec<u8>){
            if depth==0||tail.len()+2>=best.len(){return}
            for o in suffixes(f){
                if *work>=budget{return}
                *work+=1;
                let step=o.affine();
                let Some(a)=preimage(64,step.a,f.a) else{continue};
                let Some(b)=preimage(64,step.a,f.b.wrapping_sub(step.b)) else{continue};
                let g=Affine{a:a.base,b:b.base};
                if g==f{continue}
                assert_eq!(step.a.wrapping_mul(g.a),f.a);
                assert_eq!(step.a.wrapping_mul(g.b).wrapping_add(step.b),f.b);
                let mut suffix=o.bytes();suffix.extend(tail);
                if suffix.len()+2>=best.len(){continue}
                let mut p=direct(g);p.extend(&suffix);
                if p.len()<best.len(){*best=p;}
                // Restrict deeper exploration to residuals that reduce
                // direct encoding cost; no unbounded search.
                if direct(g).len()<direct(f).len(){search(g,&suffix,depth-1,budget,work,best);}
            }
        }
        search(f,&[],3,budget,&mut work,&mut best);
        best.push(0xc3);(best,work)
    }
    #[test]
    fn wide_lea_and_imul(){
        assert_eq!(compile(Affine{a:5,b:7},0).0,vec![0x48,0x8d,0x44,0xbf,7,0xc3]);
        assert_eq!(compile(Affine{a:7,b:0},0).0,vec![0x48,0x6b,0xc7,7,0xc3]);
    }
    #[test]
    fn wide_factor(){
        let f=Affine{a:3u64<<40,b:7u64<<40};
        let (p,w)=compile(f,100);
        assert!(p.len()<compile(f,0).0.len());assert!(w<=100);
    }
    /// Compile a full-width bitwise mask/rotate transformation.
    /// Semantics: ((x.rotate_left(rotation) & keep) ^ flip).
    /// All constants are exact, flags dead, SysV RDI -> RAX.
    pub fn compile_bits(rotation:u32,keep:u64,flip:u64)->Vec<u8>{
        if keep==0{let mut p=constant(flip);p.push(0xc3);return p}
        let mut p=vec![0x48,0x89,0xf8];
        let r=(rotation%64) as u8;
        if r!=0{
            let (modrm,k)=if r<=32{(0xc0,r)}else{(0xc8,64-r)};
            if k==1{p.extend([0x48,0xd1,modrm]);}
            else{p.extend([0x48,0xc1,modrm,k]);}
        }
        fn mask_op(p:&mut Vec<u8>,v:u64,and:bool){
            if (and&&v==u64::MAX)||(!and&&v==0){return}
            if !and&&v==u64::MAX{p.extend([0x48,0xf7,0xd0]);return}
            if let Ok(k)=i8::try_from(v as i64){p.extend([0x48,0x83,if and{0xe0}else{0xf0},k as u8]);}
            else if let Ok(k)=i32::try_from(v as i64){p.extend([0x48,if and{0x25}else{0x35}]);p.extend(k.to_le_bytes());}
            else if and&&v<=u32::MAX as u64{
                if v==u32::MAX as u64{p.extend([0x89,0xc0]);}
                else{p.push(0x25);p.extend((v as u32).to_le_bytes());}
            }else{
                p.extend([0x48,0xb9]);p.extend(v.to_le_bytes());p.extend([0x48,if and{0x21}else{0x31},0xc8]);
            }
        }
        mask_op(&mut p,keep,true);mask_op(&mut p,flip,false);
        p.push(0xc3);p
    }
    #[test]
    fn wide_bits_encodings(){
        assert_eq!(compile_bits(0,0,0),vec![0x31,0xc0,0xc3]);
        assert_eq!(compile_bits(63,u64::MAX,0),vec![0x48,0x89,0xf8,0x48,0xd1,0xc8,0xc3]);
    }
    /// Exact bit-routing demand. None denotes an unobserved output bit.
    #[derive(Clone,Copy,Debug,PartialEq,Eq)]
    pub enum Bit { Any, Zero, One, Input(u8,bool) }
    /// Construct an exact realization of arbitrary bit routes using
    /// disjoint rotation groups. Returns None for invalid input indices.
    pub fn compile_routing(demand:&[Bit;64])->Option<Vec<u8>>{
        // Recognize whole-register byte reversal before generic routing.
        if demand.iter().enumerate().all(|(i,&b)|b==Bit::Input(((7-i/8)*8+i%8) as u8,false)){
            return Some(vec![0x48,0x89,0xf8,0x48,0x0f,0xc8,0xc3]);
        }
        // Partition independent bit routes by rotation. Each group
        // occupies disjoint output bits, so OR combines them exactly.
        let mut masks=[0u64;64];let mut flip=0u64;
        for (i,&bit) in demand.iter().enumerate(){
            match bit{
                Bit::Any|Bit::Zero=>{},
                Bit::One=>flip|=1u64<<i,
                Bit::Input(j,invert)=>{
                    if j>=64{return None}
                    let r=(i+64-j as usize)%64;
                    masks[r]|=1u64<<i;
                    if invert{flip|=1u64<<i;}
                }
            }
        }
        let mut groups=masks.iter().enumerate().filter(|&(_,m)|*m!=0);
        let Some((r,&m))=groups.next() else{return Some(compile_bits(0,0,flip))};
        if groups.clone().next().is_none(){return Some(compile_bits(r as u32,m,flip))}
        // RDX accumulates groups; RDI remains the original input.
        let mut p=compile_bits(r as u32,m,flip&m);p.pop();
        p.extend([0x48,0x89,0xc2]);
        let mut covered=m;
        for (r,&m) in groups{
            let mut q=compile_bits(r as u32,m,flip&m);q.pop();p.extend(q);
            p.extend([0x48,0x09,0xc2]);covered|=m;
        }
        let remaining=flip&!covered;
        if remaining!=0{
            p.extend(constant(remaining));p.extend([0x48,0x09,0xc2]);
        }
        p.extend([0x48,0x89,0xd0,0xc3]);Some(p)
    }
    #[test]
    fn routing_wide_demands(){
        let mut d=[Bit::Any;64];d[63]=Bit::Input(0,true);d[0]=Bit::One;
        assert_eq!(compile_routing(&d),Some(compile_bits(63,1<<63,(1<<63)|1)));
        d[1]=Bit::Input(1,false);assert!(compile_routing(&d).is_some());
        d[1]=Bit::Input(64,false);assert!(compile_routing(&d).is_none());
    }
    /// Compose routing maps, retaining constants and inverted inputs.
    pub fn compose_routing(outer:&[Bit;64],inner:&[Bit;64])->Option<[Bit;64]>{
        let mut out=[Bit::Any;64];
        for (i,&b) in outer.iter().enumerate(){
            out[i]=match b{
                Bit::Input(j,inv)=>{
                    let v=*inner.get(j as usize)?;
                    match v{Bit::Any=>Bit::Any,Bit::Zero=>if inv{Bit::One}else{Bit::Zero},Bit::One=>if inv{Bit::Zero}else{Bit::One},Bit::Input(k,n)=>{if k>=64{return None}Bit::Input(k,n^inv)}}
                }
                _=>b,
            };
        }
        Some(out)
    }
    /// Pull an output demand backwards through a routing operation.
    /// Conflicting requirements or incompatible constants have no residual.
    pub fn routing_residual(demand:&[Bit;64],step:&[Bit;64])->Option<[Bit;64]>{
        let mut out=[Bit::Any;64];
        for (&d,&s) in demand.iter().zip(step){
            if d==Bit::Any{continue}
            if matches!(d,Bit::Input(k,_) if k>=64){return None}
            match s{
                Bit::Input(j,inv)=>{
                    let slot=out.get_mut(j as usize)?;
                    let v=match d{Bit::Zero if inv=>Bit::One,Bit::One if inv=>Bit::Zero,Bit::Input(k,n)=>Bit::Input(k,n^inv),_=>d};
                    if *slot!=Bit::Any&&*slot!=v{return None}
                    *slot=v;
                }
                _=>if s!=d{return None},
            }
        }
        Some(out)
    }
    #[test]
    fn wide_routing_algebra(){
        let rev=std::array::from_fn(|i|Bit::Input(((7-i/8)*8+i%8) as u8,false));
        let id=std::array::from_fn(|i|Bit::Input(i as u8,false));
        assert_eq!(compose_routing(&rev,&rev),Some(id));
        assert_eq!(routing_residual(&id,&rev),Some(rev));
        assert_eq!(compile_routing(&rev).unwrap().len(),7);
        let mut step=id;step[1]=step[0];
        assert!(routing_residual(&id,&step).is_none());
    }
    /// Bounded backward routing synthesis. The generic constructive
    /// realization is the incumbent; suffixes preserve the full demand.
    pub fn synth_routing(demand:&[Bit;64],budget:usize)->Option<(Vec<u8>,usize)>{
        let mut best=compile_routing(demand)?;let mut work=0;
        if budget==0{return Some((best,0))}
        fn candidate(i:usize)->([Bit;64],Vec<u8>){
            if i==0{return (std::array::from_fn(|j|Bit::Input(j as u8,true)),vec![0x48,0xf7,0xd0])}
            if i==1{return (std::array::from_fn(|j|Bit::Input(((7-j/8)*8+j%8) as u8,false)),vec![0x48,0x0f,0xc8])}
            let kind=(i-2)/63;let k=(i-2)%63+1;
            let map=std::array::from_fn(|j|match kind{
                0=>Bit::Input(((j+64-k)%64) as u8,false),
                1=>if j>=k{Bit::Input((j-k) as u8,false)}else{Bit::Zero},
                _=>if j+k<64{Bit::Input((j+k) as u8,false)}else{Bit::Zero},
            });
            let (m,r)=match kind{0=>if k<=32{(0xc0,k)}else{(0xc8,64-k)},1=>(0xe0,k),_=>(0xe8,k)};
            let bytes=if r==1{vec![0x48,0xd1,m]}else{vec![0x48,0xc1,m,r as u8]};
            (map,bytes)
        }
        // First examine all one-step candidates within budget. Only then
        // deepen promising residuals, preserving shallow search coverage.
        let mut frontier=Vec::new();
        for i in 0..191{
            if work==budget{break}work+=1;
            let (map,bytes)=candidate(i);
            let Some(res)=routing_residual(demand,&map) else{continue};
            let actual=compose_routing(&map,&res)?;
            assert!(actual.iter().zip(demand).all(|(a,d)|*d==Bit::Any||a==d));
            let mut p=compile_routing(&res)?;let cost=p.len();p.pop();p.extend(&bytes);p.push(0xc3);
            if p.len()<best.len(){best=p;}
            if res!=*demand&&cost<best.len(){frontier.push((cost,res,bytes));}
        }
        frontier.sort_by_key(|x|x.0);
        for (_,d,tail) in frontier{
            if work==budget{break}
            if tail.len()+4>=best.len(){continue}
            for i in 0..191{
                if work==budget{break}work+=1;
                let (map,bytes)=candidate(i);
                let Some(res)=routing_residual(&d,&map) else{continue};
                let actual=compose_routing(&map,&res)?;
                assert!(actual.iter().zip(d).all(|(a,b)|b==Bit::Any||*a==b));
                let mut p=compile_routing(&res)?;p.pop();p.extend(bytes);p.extend(&tail);p.push(0xc3);
                if p.len()<best.len(){best=p;}
            }
        }
        Some((best,work))
    }
    #[test]
    fn wide_routing_synthesis(){
        let d=std::array::from_fn(|i|Bit::Input(((7-i/8)*8+i%8) as u8,true));
        let (p,w)=synth_routing(&d,2).unwrap();
        assert_eq!(p.len(),10);assert_eq!(w,2);
        assert!(p.len()<=compile_routing(&d).unwrap().len());
    }
    /// Compose a full-width affine transform followed by a bit routing
    /// transform. Preserve RDI for the routing stage via a register move.
    pub fn compile_mixed(f:Affine,d:&[Bit;64],budget:usize)->Option<(Vec<u8>,usize)>{
        let (mut p,w)=compile(f,budget/2);
        let (q,v)=synth_routing(d,budget-w)?;
        // Constant and identity routing permit eliminating a whole stage.
        if d.iter().all(|b|!matches!(b,Bit::Input(..))){
            return Some((compile_routing(d)?,w+v))
        }
        if d.iter().enumerate().all(|(i,b)|*b==Bit::Any||*b==Bit::Input(i as u8,false)){
            return Some((p,w+v))
        }
        p.pop();p.extend([0x48,0x89,0xc7]);p.extend(q);
        // Bridge carry-free affine maps into the routing domain.
        // For a power-of-two coefficient and an offset below that
        // power, addition cannot carry into any input-dependent bit.
        let bridge=if f.a==0{
            Some(std::array::from_fn(|i|if (f.b>>i)&1==0{Bit::Zero}else{Bit::One}))
        }else if f.a.is_power_of_two()&&f.b<f.a{
            let k=f.a.trailing_zeros() as usize;
            Some(std::array::from_fn(|i|if i>=k{Bit::Input((i-k) as u8,false)}else if (f.b>>i)&1==0{Bit::Zero}else{Bit::One}))
        }else if f.a==u64::MAX&&f.b==u64::MAX{
            Some(std::array::from_fn(|i|Bit::Input(i as u8,true)))
        }else{None};
        let mut work=w+v;
        if let Some(inner)=bridge{
            let composed=compose_routing(d,&inner)?;
            let (candidate,used)=synth_routing(&composed,budget-work)?;
            work+=used;
            if candidate.len()<p.len(){p=candidate;}
        }
        Some((p,work))
    }
    #[test]
    fn wide_mixed_bridge(){
        let d=std::array::from_fn(|i|Bit::Input(i as u8,true));
        let (p,w)=compile_mixed(Affine{a:u64::MAX,b:u64::MAX},&d,0).unwrap();
        assert_eq!(p,vec![0x48,0x89,0xf8,0xc3]);assert_eq!(w,0);
    }
    /// Straight-line SSA-like affine program with up to six SysV inputs.
    /// Normalize all values to coefficient vectors before machine lowering.
    #[derive(Clone,Copy,Debug,PartialEq,Eq)]
    pub enum Value {
        Arg(u8), Constant(u64), Add(usize,usize), Sub(usize,usize), Scale(usize,u64),
    }
    #[derive(Clone,Copy,Debug,PartialEq,Eq)]
    pub enum ProgramError { InvalidArgument, InvalidReference, Empty }
    pub fn normalize_program(program:&[Value])->Result<[u64;7],ProgramError>{
        let mut values:Vec<[u64;7]>=Vec::with_capacity(program.len());
        for &v in program{
            let get=|i:usize|values.get(i).copied().ok_or(ProgramError::InvalidReference);
            let mut row=[0;7];
            match v{
                Value::Arg(i)=>{if i>=6{return Err(ProgramError::InvalidArgument)}row[i as usize]=1;}
                Value::Constant(c)=>row[6]=c,
                Value::Add(a,b)=>{let a=get(a)?;let b=get(b)?;for i in 0..7{row[i]=a[i].wrapping_add(b[i]);}}
                Value::Sub(a,b)=>{let a=get(a)?;let b=get(b)?;for i in 0..7{row[i]=a[i].wrapping_sub(b[i]);}}
                Value::Scale(a,k)=>{let a=get(a)?;for i in 0..7{row[i]=a[i].wrapping_mul(k);}}
            }
            values.push(row);
        }
        values.last().copied().ok_or(ProgramError::Empty)
    }
    /// Emit six-argument affine functions. RAX is the accumulator, R10
    /// is scratch; all argument registers remain available.
    pub fn compile_program(program:&[Value],budget:usize)->Result<Compilation,ProgramError>{
        let f=normalize_program(program)?;
        if f[2..6].iter().all(|&k|k==0){
            let target=Affine2{x:f[0],y:f[1],c:f[6]};
            let baseline_bytes=compile2(target,0).0.len();
            let (bytes,transitions)=compile2(target,budget);
            return Ok(Compilation{bytes,baseline_bytes,transitions})
        }
        let mut best=direct6(f);let baseline_bytes=best.len()+1;
        let mut work=0;
        fn search(f:[u64;7],tail:&[u8],depth:u8,budget:usize,work:&mut usize,best:&mut Vec<u8>){
            if depth==0||*work>=budget||tail.len()+2>=best.len(){return}
            let baseline=direct6(f).len();
            let mut ops=Vec::new();
            let common=f.iter().fold(0,|a,&b|a|b);
            for k in (1..=common.trailing_zeros().min(63)).rev(){ops.push(Op::Shift(k as u8));}
            for k in [3,5,7,9,11,13,17,23,31,63,127,-3,-5,-7]{ops.push(Op::Mul(k));}
            ops.extend([Op::Neg,Op::Not]);
            if let Ok(k)=i32::try_from(f[6] as i64){if k!=0{ops.push(Op::Add(k));}}
            for o in ops{
                if *work>=budget{return}
                *work+=1;
                let step=o.affine();let mut g=[0u64;7];let mut valid=true;
                for i in 0..7{
                    let target=if i==6{f[i].wrapping_sub(step.b)}else{f[i]};
                    match preimage(64,step.a,target){Some(r)=>g[i]=r.base,None=>{valid=false;break}}
                }
                if !valid||g==f{continue}
                for i in 0..7{assert_eq!(g[i].wrapping_mul(step.a).wrapping_add(if i==6{step.b}else{0}),f[i]);}
                let mut suffix=o.bytes();suffix.extend(tail);
                if suffix.len()+2>=best.len(){continue}
                let mut p=direct6(g);let cost=p.len();p.extend(&suffix);
                if p.len()<best.len(){*best=p;}
                if cost<baseline{search(g,&suffix,depth-1,budget,work,best);}
            }
        }
        search(f,&[],3,budget,&mut work,&mut best);
        best.push(0xc3);
        Ok(Compilation{bytes:best,baseline_bytes,transitions:work})
    }
    fn direct6(f:[u64;7])->Vec<u8>{
        if f[2..6].iter().all(|&k|k==0){return direct2(Affine2{x:f[0],y:f[1],c:f[6]})}
        let mut p=constant(f[6]);
        for (i,&k) in f[..6].iter().enumerate(){
            if k==0{continue}
            let reg=[7u8,6,2,1,8,9][i];
            if k==1{p.extend([0x48|(reg>>3)*4,0x01,0xc0|((reg&7)<<3)]);continue}
            // R10 = coefficient * argument, using signed immediates
            // when possible and a full-width constant otherwise.
            if let Ok(v)=i32::try_from(k as i64){
                let rex=0x4c|(reg>>3);
                if i8::try_from(v).is_ok(){p.extend([rex,0x6b,0xd0|(reg&7),v as u8]);}
                else{p.extend([rex,0x69,0xd0|(reg&7)]);p.extend(v.to_le_bytes());}
            }else{
                p.extend([0x49,0xba]);p.extend(k.to_le_bytes());
                p.extend([0x4c|(reg>>3),0x0f,0xaf,0xd0|(reg&7)]);
            }
            p.extend([0x4c,0x01,0xd0]);
        }
        p
    }
    #[test]
    fn six_input_factoring(){
        use Value::*;
        let p=[Arg(0),Arg(2),Add(0,1),Arg(5),Add(2,3),Scale(4,1<<40)];
        let b=compile_program(&p,0).unwrap();
        let o=compile_program(&p,100).unwrap();
        assert!(o.bytes.len()<b.bytes.len());assert!(o.transitions<=100);
    }
    #[test]
    fn program_normalization(){
        use Value::*;
        assert_eq!(normalize_program(&[Arg(5),Arg(0),Add(0,1),Scale(2,3),Sub(3,0)]),Ok([3,0,0,0,0,2,0]));
        assert_eq!(normalize_program(&[Add(0,0)]),Err(ProgramError::InvalidReference));
        assert_eq!(normalize_program(&[Arg(6)]),Err(ProgramError::InvalidArgument));
    }
    /// General straight-line integer SSA, including non-affine operations.
    /// Stack slots are allocated only for values with overlapping lifetimes
    /// that cannot fit in the available caller-saved register set.
    #[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
    pub enum Ssa { Arg(u8), Const(u64), Add(usize,usize), Sub(usize,usize), Mul(usize,usize), And(usize,usize), Or(usize,usize), Xor(usize,usize) }
    impl Ssa {
        // All three passes must agree on which constant can be elided.
        fn immediate(self, program: &[Ssa]) -> Option<(usize, u64)> {
            let (a,b) = self.operands()?;
            let fits = |i:usize| match program[i] {
                Ssa::Const(c) if c == c as i32 as i64 as u64 ||
                    matches!(self, Ssa::Mul(..)) && c.is_power_of_two() => Some(c),
                _ => None,
            };
            if let Some(c) = fits(b) { return Some((a,c)); }
            if matches!(self, Ssa::Sub(..)) { return None; }
            fits(a).map(|c| (b,c))
        }
        fn operands(self)->Option<(usize,usize)>{
            match self{Self::Arg(_)|Self::Const(_)=>None,Self::Add(a,b)|Self::Sub(a,b)|Self::Mul(a,b)|Self::And(a,b)|Self::Or(a,b)|Self::Xor(a,b)=>Some((a,b))}
        }
    }
    #[derive(Clone,Copy,Debug,PartialEq,Eq)]
    enum Location { Reg(u8), Stack(u32) }
    /// Linear scan over SSA lifetimes. Arguments are copied from their
    /// fixed ABI registers; R11 is reserved for lowering; RAX/R10 hold live values.
    pub fn compile_ssa(program:&[Ssa])->Result<Vec<u8>,ProgramError>{
        lower_ssa(program,false)
    }
    fn lower_ssa(program:&[Ssa],coalesce:bool)->Result<Vec<u8>,ProgramError>{
        if program.is_empty(){return Err(ProgramError::Empty)}
        let n=program.len();let mut last:Vec<usize>=(0..n).collect();
        for (i,&v) in program.iter().enumerate(){
            if let Ssa::Arg(a)=v{if a>=6{return Err(ProgramError::InvalidArgument)}}
            if let Some((a,b))=v.operands(){if a>=i||b>=i{return Err(ProgramError::InvalidReference)}last[a]=i;last[b]=i;}
        }
        last[n-1]=n;
        let mut materialize=vec![false;n];materialize[n-1]=true;
        for &v in program{
            if let Some((a,b))=v.operands(){
                if let Some((src,_))=v.immediate(program){materialize[src]=true;}
                else{materialize[a]=true;materialize[b]=true;}
            }
        }

        // Reclaim argument registers after their final ABI read. R11 is scratch.
        let regs=[0u8,10,7,6,2,1,8,9];
        let mut arg_last=[None;6];for (i,v) in program.iter().enumerate(){if let Ssa::Arg(a)=*v{arg_last[a as usize]=Some(i);}}
        let mut swap=vec![false;n];
        let mut loc=Vec::with_capacity(n);let mut owners=[None;8];let mut slots=0usize;
        // Linked lists of spills expiring at each instruction. Avoid scanning
        // every occupied slot for every spill under high register pressure.
        let mut expires=vec![None;n+1];
        let mut next=Vec::new();
        let mut free=None;
        for i in 0..n{
            if i>0 {
                let mut head=expires[i-1];
                while let Some(slot)=head {
                    head=next[slot];next[slot]=free;free=Some(slot);
                }
            }
            if matches!(program[i],Ssa::Const(_))&&!materialize[i]{loc.push(Location::Reg(11));continue}
            for owner in &mut owners{if owner.is_some_and(|j:usize|last[j]<i){*owner=None;}}
            // Coalesce the final ABI read only. Until then that register
            // is reserved, even across other occurrences of the argument.
            if coalesce {
                if let Ssa::Arg(a)=program[i] {
                    let k=a as usize+2;
                    if arg_last[k-2]==Some(i) && owners[k].is_none(){
                        owners[k]=Some(i);loc.push(Location::Reg(regs[k]));continue
                    }
                }
            }
            // Reuse a dying left operand in place. The right operand
            // remains readable, including when both operands alias.
            if let Some((a,b))=program[i].operands(){
                // Canonical SSA ordering can put a still-live operand first,
                // or force an extra return move. Prefer a dying RAX.
                let imm=program[i].immediate(program);
                swap[i]=imm.is_none() && !matches!(program[i],Ssa::Sub(..))
                    && last[b]==i && matches!(loc[b],Location::Reg(_))
                    && (last[a]!=i || loc[b]==Location::Reg(0) || matches!(loc[a],Location::Stack(_)));
                let left=imm.map_or(if swap[i]{b}else{a},|(src,_)|src);
                if last[left]==i{if let Location::Reg(r)=loc[left]{
                    if r!=11{
                    let k=regs.iter().position(|&v|v==r).unwrap();
                    if owners[k]==Some(left){owners[k]=Some(i);loc.push(Location::Reg(r));continue}
                }}}
            }
            if let Some(r)=owners.iter().enumerate().position(|(r,o)|o.is_none()&&(r<2||arg_last[r-2].is_none_or(|j|j<=i))){owners[r]=Some(i);loc.push(Location::Reg(regs[r]));}
            else{
                let slot=if let Some(k)=free { free=next[k];k }
                    else { slots+=1;next.push(None);slots-1 };
                next[slot]=expires[last[i]];
                expires[last[i]]=Some(slot);
                if slot>i32::MAX as usize/8-1{return Err(ProgramError::InvalidReference)}
                loc.push(Location::Stack((slot*8) as u32));
            }
        }
        let frame=(slots*8) as u32;
        let mut p=Vec::new();
        if frame!=0{if frame<=127{p.extend([0x48,0x83,0xec,frame as u8]);}else{p.extend([0x48,0x81,0xec]);p.extend(frame.to_le_bytes());}}
        fn mov(p:&mut Vec<u8>,dst:u8,src:u8){if dst!=src{p.extend([0x48|((src>>3)<<2)|(dst>>3),0x89,0xc0|((src&7)<<3)|(dst&7)]);}}
        fn load(p:&mut Vec<u8>,dst:u8,l:Location){match l{Location::Reg(r)=>mov(p,dst,r),Location::Stack(d)=>{p.extend([0x48|((dst>>3)<<2),0x8b,(if d==0{0x04}else if d<=127{0x44}else{0x84})|((dst&7)<<3),0x24]);if d!=0{if d<=127{p.push(d as u8)}else{p.extend(d.to_le_bytes())}}}}}
        fn save(p:&mut Vec<u8>,l:Location,src:u8){match l{Location::Reg(r)=>mov(p,r,src),Location::Stack(d)=>{p.extend([0x48|((src>>3)<<2),0x89,(if d==0{0x04}else if d<=127{0x44}else{0x84})|((src&7)<<3),0x24]);if d!=0{if d<=127{p.push(d as u8)}else{p.extend(d.to_le_bytes())}}}}}
        for (i,&v) in program.iter().enumerate(){
            if matches!(v,Ssa::Const(_))&&!materialize[i]{continue}
            let dst=match loc[i]{Location::Reg(r)=>r,Location::Stack(_)=>11};
            match v{
                Ssa::Arg(a)=>mov(&mut p,dst,[7,6,2,1,8,9][a as usize]),
                Ssa::Const(c)=>{if c==0{if dst>=8{p.push(0x45)}p.extend([0x31,0xc0|((dst&7)<<3)|(dst&7)]);}else if c<=u32::MAX as u64{if dst>=8{p.push(0x41)}p.push(0xb8|(dst&7));p.extend((c as u32).to_le_bytes());}else if c==c as i32 as i64 as u64{p.extend([0x48|(dst>>3),0xc7,0xc0|(dst&7)]);p.extend((c as u32).to_le_bytes());}else{p.extend([0x48|(dst>>3),0xb8|(dst&7)]);p.extend(c.to_le_bytes());}}
                _=>{
                    let (a,b)=v.operands().unwrap();
                    let (a,b)=if swap[i]{(b,a)}else{(a,b)};
                    // Immediate operands are legal only when the full
                    // 64-bit value equals the sign-extended encoding.
                    if let Some((src,c))=v.immediate(program){
                            load(&mut p,dst,loc[src]);
                            let short=c==(c as i8 as i64 as u64);
                            // Local encoding-aware residual: a power-of-two
                            // multiplier is exactly a shift modulo 2^64.
                            // Negative one is exactly NEG.
                            if matches!(v,Ssa::Mul(..))&&(c.is_power_of_two()||c==u64::MAX){
                                if c==u64::MAX{p.extend([0x48|(dst>>3),0xf7,0xd8|(dst&7)]);}
                                else{let shift=c.trailing_zeros() as u8;
                                    if shift==1{p.extend([0x48|(dst>>3),0xd1,0xe0|(dst&7)]);}
                                    else if shift!=0{p.extend([0x48|(dst>>3),0xc1,0xe0|(dst&7),shift]);}
                                }
                                save(&mut p,loc[i],dst);continue
                            }
                            p.push(0x48|(dst>>3));
                            if matches!(v,Ssa::Mul(..)){
                                // IMUL reg,reg,imm: both REX.R and REX.B.
                                if dst>=8{*p.last_mut().unwrap()|=4;}
                                p.extend([if short{0x6b}else{0x69},0xc0|((dst&7)<<3)|(dst&7)]);
                            }else{
                                let ext=match v{Ssa::Add(..)=>0,Ssa::Or(..)=>1,Ssa::And(..)=>4,Ssa::Sub(..)=>5,Ssa::Xor(..)=>6,_=>unreachable!()};
                                p.extend([if short{0x83}else{0x81},0xc0|(ext<<3)|(dst&7)]);
                            }
                            if short{p.push(c as u8)}else{p.extend((c as u32).to_le_bytes());}
                            save(&mut p,loc[i],dst);continue
                    }
                    load(&mut p,dst,loc[a]);
                    let op=match v{Ssa::Add(..)=>0x03,Ssa::Sub(..)=>0x2b,Ssa::And(..)=>0x23,Ssa::Or(..)=>0x0b,Ssa::Xor(..)=>0x33,Ssa::Mul(..)=>0xaf,_=>unreachable!()};
                    let mul=matches!(v,Ssa::Mul(..));
                    match loc[b]{
                        Location::Reg(r)=>{p.push(0x48|((dst>>3)<<2)|(r>>3));if mul{p.push(0x0f)}p.extend([op,0xc0|((dst&7)<<3)|(r&7)]);}
                        Location::Stack(d)=>{p.push(0x48|((dst>>3)<<2));if mul{p.push(0x0f)}p.extend([op,(if d==0{0x04}else if d<=127{0x44}else{0x84})|((dst&7)<<3),0x24]);if d!=0{if d<=127{p.push(d as u8)}else{p.extend(d.to_le_bytes())}}}
                    }
                }
            }
            save(&mut p,loc[i],dst);
        }
        load(&mut p,0,loc[n-1]);
        if frame!=0{if frame<=127{p.extend([0x48,0x83,0xc4,frame as u8]);}else{p.extend([0x48,0x81,0xc4]);p.extend(frame.to_le_bytes());}}
        p.push(0xc3);Ok(p)
    }
    #[test]
    fn ssa_register_reclamation(){
        use Ssa::*;
        let p=[Arg(0),Arg(1),Arg(2),Arg(3),Arg(4),Arg(5),Add(0,1),Add(2,3),Add(4,5),Add(6,7),Add(9,8)];
        let bytes=compile_ssa(&p).unwrap();
        assert!(!bytes.starts_with(&[0x48,0x83,0xec]));
        assert!(!bytes.starts_with(&[0x48,0x81,0xec]));
    }
    #[test]
    fn immediate_only_constants_do_not_spill(){
        use Ssa::*;
        let mut p=vec![Arg(0)];
        for i in 1..=32{p.push(Const(i));}
        let mut x=0;
        for i in 1..=32{p.push(Add(x,i));x=p.len()-1;}
        let bytes=compile_ssa(&p).unwrap();
        assert!(!bytes.starts_with(&[0x48,0x83,0xec]));
        assert!(!bytes.starts_with(&[0x48,0x81,0xec]));
        assert!(bytes.len()<=132);
    }
    /// Canonicalize pure integer SSA before liveness analysis. Aliases
    /// retain the original value index; the final copy is represented
    /// as an addition of zero if the result aliases an earlier node.
    fn simplify_ssa(program:&[Ssa])->Vec<Ssa>{
        let mut out=Vec::new();let mut map=Vec::new();
        let mut known:Vec<Option<u64>>=Vec::new();
        let mut intern=std::collections::HashMap::new();
        for &v in program{
            let mut op=match v{
                Ssa::Add(a,b)=>Ssa::Add(map[a],map[b]),Ssa::Sub(a,b)=>Ssa::Sub(map[a],map[b]),
                Ssa::Mul(a,b)=>Ssa::Mul(map[a],map[b]),Ssa::And(a,b)=>Ssa::And(map[a],map[b]),
                Ssa::Or(a,b)=>Ssa::Or(map[a],map[b]),Ssa::Xor(a,b)=>Ssa::Xor(map[a],map[b]),_=>v};
            if let Some((a,b))=op.operands(){
                let x=known[a];let y=known[b];
                if let (Some(x),Some(y))=(x,y){
                    op=Ssa::Const(match op{Ssa::Add(..)=>x.wrapping_add(y),Ssa::Sub(..)=>x.wrapping_sub(y),Ssa::Mul(..)=>x.wrapping_mul(y),Ssa::And(..)=>x&y,Ssa::Or(..)=>x|y,Ssa::Xor(..)=>x^y,_=>unreachable!()});
                }else{
                    let alias=match op{
                        Ssa::Add(..)|Ssa::Or(..)|Ssa::Xor(..) if x==Some(0)=>Some(b),
                        Ssa::Add(..)|Ssa::Sub(..)|Ssa::Or(..)|Ssa::Xor(..) if y==Some(0)=>Some(a),
                        Ssa::Mul(..) if x==Some(1)=>Some(b),Ssa::Mul(..) if y==Some(1)=>Some(a),
                        Ssa::And(..) if x==Some(u64::MAX)=>Some(b),Ssa::And(..) if y==Some(u64::MAX)=>Some(a),
                        Ssa::And(..)|Ssa::Or(..) if a==b=>Some(a),_=>None};
                    if let Some(i)=alias{map.push(i);continue}
                    if matches!(op,Ssa::Sub(..)|Ssa::Xor(..))&&a==b||matches!(op,Ssa::Mul(..)|Ssa::And(..))&&(x==Some(0)||y==Some(0)){op=Ssa::Const(0);}
                    else if matches!(op,Ssa::Or(..))&&(x==Some(u64::MAX)||y==Some(u64::MAX)){op=Ssa::Const(u64::MAX);}
                    else if a>b{op=match op{Ssa::Add(..)=>Ssa::Add(b,a),Ssa::Mul(..)=>Ssa::Mul(b,a),Ssa::And(..)=>Ssa::And(b,a),Ssa::Or(..)=>Ssa::Or(b,a),Ssa::Xor(..)=>Ssa::Xor(b,a),_=>op};}
                }
            }
            if let Some(&i)=intern.get(&op){map.push(i);continue}
            let i=out.len();intern.insert(op,i);map.push(i);out.push(op);known.push(if let Ssa::Const(c)=op{Some(c)}else{None});
        }
        let result=*map.last().unwrap();
        if result+1!=out.len(){let z=out.len();out.push(Ssa::Const(0));out.push(Ssa::Add(result,z));}
        out
    }
    #[test]
    fn ssa_canonicalization(){
        use Ssa::*;
        let p=[Arg(0),Arg(1),Mul(0,1),Mul(1,0),Sub(2,3),Add(0,4)];
        let o=optimize_ssa(&p,100).unwrap();
        assert!(o.bytes.len()<=4);
        let p=[Arg(0),Const(0),And(0,1),Const(7),Add(2,3)];
        let o=optimize_ssa(&p,100).unwrap();
        assert!(o.bytes.len()<=6);
    }
    /// Recognize a complete single-input bit-routing expression.
    /// Combining two unrelated input bits is deliberately rejected.
    fn recognize_routing(p:&[Ssa])->Option<(u8,[Bit;64])>{
        let mut arg=None;let mut maps:Vec<[Bit;64]>=Vec::new();
        for &v in p{
            let m=match v{
                Ssa::Arg(a)=>{if arg.is_some_and(|x|x!=a){return None}arg=Some(a);std::array::from_fn(|i|Bit::Input(i as u8,false))}
                Ssa::Const(c)=>std::array::from_fn(|i|if c>>i&1==0{Bit::Zero}else{Bit::One}),
                Ssa::And(a,b)|Ssa::Or(a,b)|Ssa::Xor(a,b)=>{
                    let mut m=[Bit::Zero;64];
                    for i in 0..64{
                        let x=maps[a][i];let y=maps[b][i];
                        let inv=|x|match x{Bit::Zero=>Bit::One,Bit::One=>Bit::Zero,Bit::Input(j,n)=>Bit::Input(j,!n),Bit::Any=>Bit::Any};
                        m[i]=match v{
                            Ssa::And(..)=>if x==Bit::Zero||y==Bit::Zero{Bit::Zero}else if x==Bit::One{y}else if y==Bit::One||x==y{x}else if inv(x)==y{Bit::Zero}else{return None},
                            Ssa::Or(..)=>if x==Bit::One||y==Bit::One{Bit::One}else if x==Bit::Zero{y}else if y==Bit::Zero||x==y{x}else if inv(x)==y{Bit::One}else{return None},
                            _=>if x==Bit::Zero{y}else if y==Bit::Zero{x}else if x==Bit::One{inv(y)}else if y==Bit::One{inv(x)}else if x==y{Bit::Zero}else if inv(x)==y{Bit::One}else{return None},
                        };
                    }m
                }
                _=>return None,
            };maps.push(m);
        }
        Some((arg.unwrap_or(0),*maps.last()?))
    }
    /// Discover affine chains rooted at arbitrary SSA values, including
    /// nonlinear operations. Rebuild only single-use chains so shared
    /// intermediate values are never duplicated.
    fn affine_subregions(p:&[Ssa])->Vec<Ssa>{
        let mut uses=vec![0usize;p.len()];
        for &v in p{if let Some((a,b))=v.operands(){uses[a]+=1;uses[b]+=1;}}
        let mut out=Vec::new();let mut map=Vec::new();
        let mut forms:Vec<Option<(usize,u64,u64)>>=Vec::new();
        for (i,&v) in p.iter().enumerate(){
            let c=|j:usize|if let Ssa::Const(c)=p[j]{Some(c)}else{None};
            let step=match v{
                Ssa::Add(a,b)=>c(b).map(|k|(a,1,k)).or_else(||c(a).map(|k|(b,1,k))),
                Ssa::Sub(a,b)=>c(b).map(|k|(a,1,k.wrapping_neg())).or_else(||c(a).map(|k|(b,u64::MAX,k))),
                Ssa::Mul(a,b)=>c(b).map(|k|(a,k,0)).or_else(||c(a).map(|k|(b,k,0))),
                _=>None,
            };
            let form=step.map(|(j,a,b)|{
                if uses[j]==1{if let Some((root,x,y))=forms[j]{return (root,a.wrapping_mul(x),a.wrapping_mul(y).wrapping_add(b))}}
                (j,a,b)
            });
            forms.push(form);
            if let Some((root,a,b))=form{
                let mut r=map[root];
                if a!=1{let k=out.len();out.push(Ssa::Const(a));out.push(Ssa::Mul(r,k));r=k+1;}
                if b!=0{let k=out.len();out.push(Ssa::Const(b));out.push(Ssa::Add(r,k));r=k+1;}
                map.push(r);
            }else{
                map.push(out.len());
                out.push(match v{
                    Ssa::Add(a,b)=>Ssa::Add(map[a],map[b]),Ssa::Sub(a,b)=>Ssa::Sub(map[a],map[b]),
                    Ssa::Mul(a,b)=>Ssa::Mul(map[a],map[b]),Ssa::And(a,b)=>Ssa::And(map[a],map[b]),
                    Ssa::Or(a,b)=>Ssa::Or(map[a],map[b]),Ssa::Xor(a,b)=>Ssa::Xor(map[a],map[b]),_=>v});
            }
            debug_assert_eq!(map.len(),i+1);
        }
        let r=*map.last().unwrap();
        if r+1!=out.len(){let k=out.len();out.push(Ssa::Const(0));out.push(Ssa::Add(r,k));}
        out
    }
    /// Optimize general SSA through dead-value elimination and affine
    /// recognition. Unsupported nonlinear expressions retain native SSA lowering.
    pub fn optimize_ssa(program:&[Ssa],budget:usize)->Result<Compilation,ProgramError>{
        Ok(regions::prepare(program)?.run(regions::Stage::Global,budget)?.compilation)
    }
    fn compact_ssa(program:&[Ssa],result:usize)->Vec<Ssa>{
        let n=program.len();let mut live=vec![false;n];live[result]=true;
        for i in (0..n).rev(){if live[i]{if let Some((a,b))=program[i].operands(){live[a]=true;live[b]=true;}}}
        let mut remap=vec![0;n];let mut compact=Vec::new();
        for (i,&v) in program.iter().enumerate(){
            if !live[i]{continue}
            remap[i]=compact.len();
            compact.push(match v{
                Ssa::Add(a,b)=>Ssa::Add(remap[a],remap[b]),Ssa::Sub(a,b)=>Ssa::Sub(remap[a],remap[b]),
                Ssa::Mul(a,b)=>Ssa::Mul(remap[a],remap[b]),Ssa::And(a,b)=>Ssa::And(remap[a],remap[b]),
                Ssa::Or(a,b)=>Ssa::Or(remap[a],remap[b]),Ssa::Xor(a,b)=>Ssa::Xor(remap[a],remap[b]),_=>v});
        }
        compact
    }
    // Whole-expression recognition and direct lowering are part of the
    // conventional incumbent. Never enter a nested legacy search here.
    fn conventional(compact:&[Ssa],baseline:Vec<u8>)->Result<Compilation,ProgramError>{
        let baseline_bytes=baseline.len();let mut bytes=compile_ssa(compact)?;
        if baseline.len()<bytes.len(){bytes=baseline;}
        if let Some((arg,d))=recognize_routing(compact){
            if let Some((mut candidate,transitions))=synth_routing(&d,0){
                if arg!=0{
                    let r=[7u8,6,2,1,8,9][arg as usize];
                    let mut prefix=vec![0x48|((r>>3)<<2),0x89,0xc7|((r&7)<<3)];
                    prefix.append(&mut candidate);candidate=prefix;
                }
                if candidate.len()<bytes.len(){bytes=candidate;}
                return Ok(Compilation{bytes,baseline_bytes,transitions})
            }
        }
        let mut affine:Vec<Value>=Vec::new();let mut constants:Vec<Option<u64>>=Vec::new();
        for &v in compact{
            let (op,c)=match v{
                Ssa::Arg(a)=>(Value::Arg(a),None),Ssa::Const(c)=>(Value::Constant(c),Some(c)),
                Ssa::Add(a,b)=>(Value::Add(a,b),constants[a].zip(constants[b]).map(|(a,b)|a.wrapping_add(b))),
                Ssa::Sub(a,b)=>(Value::Sub(a,b),constants[a].zip(constants[b]).map(|(a,b)|a.wrapping_sub(b))),
                Ssa::Mul(a,b)=>if let Some(k)=constants[a]{(Value::Scale(b,k),constants[b].map(|b|b.wrapping_mul(k)))}else if let Some(k)=constants[b]{(Value::Scale(a,k),constants[a].map(|a|a.wrapping_mul(k)))}else{return Ok(Compilation{bytes,baseline_bytes,transitions:0})},
                _=>return Ok(Compilation{bytes,baseline_bytes,transitions:0}),
            };
            affine.push(op);constants.push(c);
        }
        let candidate=compile_program(&affine,0)?;
        if candidate.bytes.len()<bytes.len(){bytes=candidate.bytes;}
        Ok(Compilation{bytes,baseline_bytes,transitions:candidate.transitions})
    }
    #[test]
    fn nonlinear_affine_subregion(){
        use Ssa::*;
        let p=[Arg(0),Arg(1),Mul(0,1),Const(3),Mul(2,3),Const(5),Add(4,5),Const(7),Mul(6,7),Const(11),Add(8,9)];
        let o=optimize_ssa(&p,100).unwrap();
        assert!(o.bytes.len()<o.baseline_bytes);
    }
    #[test]
    fn routing_all_arguments(){
        for arg in 0..6{
            let p=[Ssa::Arg(arg),Ssa::Const(u64::MAX),Ssa::Xor(0,1)];
            let o=optimize_ssa(&p,100).unwrap();
            assert!(o.bytes.len()<=o.baseline_bytes);
            assert!(o.transitions>0);
        }
    }
    #[test]
    fn general_ssa_affine_dispatch(){
        use Ssa::*;
        let p=[Arg(0),Const(4),Arg(1),Mul(1,2),Add(0,3),Const(7),Add(4,5)];
        let o=optimize_ssa(&p,100).unwrap();
        assert_eq!(o.bytes,vec![0x48,0x8d,0x44,0xb7,7,0xc3]);
        assert!(o.bytes.len()<o.baseline_bytes);
    }
    /// A typed compiler-facing expression for the supported full-width
    /// semantic domains. All operations wrap modulo 2^64.
    #[derive(Clone,Debug,PartialEq,Eq)]
    pub enum Expression {
        Affine(Affine),
        Affine2(Affine2),
        Routing([Bit;64]),
        Mixed(Affine,[Bit;64]),
    }
    #[derive(Clone,Debug,PartialEq,Eq)]
    pub struct Compilation {
        pub bytes:Vec<u8>,
        pub baseline_bytes:usize,
        pub transitions:usize,
    }
    #[derive(Clone,Copy,Debug,PartialEq,Eq)]
    pub enum CompileError { InvalidRouting }
    /// Unified entry point with a shared transition budget and explicit
    /// error reporting. Output is a raw SysV x86-64 leaf function.
    pub fn compile_expression(e:&Expression,budget:usize)->Result<Compilation,CompileError>{
        let (baseline,bytes,transitions)=match e{
            Expression::Affine(f)=>{let b=compile(*f,0).0;let(p,w)=compile(*f,budget);(b,p,w)}
            Expression::Affine2(f)=>{let b=compile2(*f,0).0;let(p,w)=compile2(*f,budget);(b,p,w)}
            Expression::Mixed(f,d)=>{let b=compile_mixed(*f,d,0).ok_or(CompileError::InvalidRouting)?.0;let(p,w)=compile_mixed(*f,d,budget).ok_or(CompileError::InvalidRouting)?;(b,p,w)}
            Expression::Routing(d)=>{let b=compile_routing(d).ok_or(CompileError::InvalidRouting)?;let(p,w)=synth_routing(d,budget).ok_or(CompileError::InvalidRouting)?;(b,p,w)}
        };
        let baseline_bytes=baseline.len();
        let bytes=if bytes.len()<=baseline_bytes{bytes}else{baseline};
        Ok(Compilation{bytes,baseline_bytes,transitions})
    }
    #[test]
    fn expression_contract(){
        let e=Expression::Affine2(Affine2{x:1,y:4,c:7});
        let p=compile_expression(&e,0).unwrap();
        assert_eq!(p.bytes.len(),6);assert_eq!(p.transitions,0);
        let mut d=[Bit::Any;64];d[0]=Bit::Input(64,false);
        assert_eq!(compile_expression(&Expression::Routing(d),10),Err(CompileError::InvalidRouting));
    }
    /// Two independent full-width SysV arguments, RDI and RSI.
    #[derive(Clone,Copy,Debug,PartialEq,Eq)]
    pub struct Affine2 {pub x:u64,pub y:u64,pub c:u64}
    impl Affine2 {
        pub fn eval(self,x:u64,y:u64)->u64{self.x.wrapping_mul(x).wrapping_add(self.y.wrapping_mul(y)).wrapping_add(self.c)}
    }
    fn direct2(f:Affine2)->Vec<u8>{
        if f.y==0{return direct(Affine{a:f.x,b:f.c})}
        // Compute x term in RAX and y term in RCX. Preserve both inputs.
        let mut p=direct(Affine{a:f.x,b:0});
        if f.y==1{p.extend([0x48,0x01,0xf0]);}
        else{
            if let Ok(k)=i32::try_from(f.y as i64){
                if i8::try_from(k).is_ok(){p.extend([0x48,0x6b,0xce,k as u8]);}
                else{p.extend([0x48,0x69,0xce]);p.extend(k.to_le_bytes());}
            }else{p.extend([0x48,0xb9]);p.extend(f.y.to_le_bytes());p.extend([0x48,0x0f,0xaf,0xce]);}
            p.extend([0x48,0x01,0xc8]);
        }
        if f.c!=0{
            if let Ok(k)=i32::try_from(f.c as i64){p.extend(Op::Add(k).bytes());}
            else{p.extend([0x48,0xb9]);p.extend(f.c.to_le_bytes());p.extend([0x48,0x01,0xc8]);}
        }
        if f.x==0{
            let mut q=vec![0x48,0x89,0xf7];q.extend(direct(Affine{a:f.y,b:f.c}));
            if q.len()<p.len(){p=q;}
        }
        if let Ok(d)=i32::try_from(f.c as i64){
            for (a,b,base,index) in [(f.x,f.y,7u8,6u8),(f.y,f.x,6u8,7u8)]{
                if a==1&&b.is_power_of_two()&&b<=8{
                    let sib=((b.trailing_zeros() as u8)<<6)|(index<<3)|base;
                    let mut q=vec![0x48,0x8d];
                    if d==0{q.extend([0x04,sib]);}else if i8::try_from(d).is_ok(){q.extend([0x44,sib,d as u8]);}else{q.extend([0x84,sib]);q.extend(d.to_le_bytes());}
                    if q.len()<p.len(){p=q;}
                }
            }
        }
        p
    }
    /// Exact modular residuals for two independent arguments.
    pub fn compile2(f:Affine2,budget:usize)->(Vec<u8>,usize){
        let mut best=direct2(f);let mut work=0;
        fn search(f:Affine2,tail:&[u8],depth:u8,budget:usize,work:&mut usize,best:&mut Vec<u8>){
            if depth==0||tail.len()+2>=best.len()||*work>=budget{return}
            let baseline=direct2(f).len();
            let mut ops=Vec::new();
            for k in (1..=(f.x|f.y|f.c).trailing_zeros().min(63)).rev(){ops.push(Op::Shift(k as u8));}
            for k in [3,5,7,9,11,13,17,23,31,63,127,-3,-5,-7]{ops.push(Op::Mul(k));}
            ops.extend([Op::Neg,Op::Not]);
            if let Ok(k)=i32::try_from(f.c as i64){if k!=0{ops.push(Op::Add(k));}}
            for o in ops{
                if *work>=budget{return}
                *work+=1;let step=o.affine();
                let Some(x)=preimage(64,step.a,f.x) else{continue};
                let Some(y)=preimage(64,step.a,f.y) else{continue};
                let Some(c)=preimage(64,step.a,f.c.wrapping_sub(step.b)) else{continue};
                let g=Affine2{x:x.base,y:y.base,c:c.base};
                if g==f{continue}
                assert_eq!(g.x.wrapping_mul(step.a),f.x);
                assert_eq!(g.y.wrapping_mul(step.a),f.y);
                assert_eq!(g.c.wrapping_mul(step.a).wrapping_add(step.b),f.c);
                let mut suffix=o.bytes();suffix.extend(tail);
                if suffix.len()+2>=best.len(){continue}
                let mut p=direct2(g);let cost=p.len();p.extend(&suffix);
                if p.len()<best.len(){*best=p;}
                if cost<baseline{search(g,&suffix,depth-1,budget,work,best);}
            }
        }
        search(f,&[],3,budget,&mut work,&mut best);
        best.push(0xc3);(best,work)
    }
    #[test]
    fn wide_two_inputs(){
        assert_eq!(compile2(Affine2{x:1,y:4,c:7},0).0,vec![0x48,0x8d,0x44,0xb7,7,0xc3]);
        let f=Affine2{x:1<<40,y:4<<40,c:7<<40};
        assert!(compile2(f,100).0.len()<compile2(f,0).0.len());
    }

}
pub mod work;
pub mod function;
pub mod rv64;
