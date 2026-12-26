#![cfg(all(target_arch="x86_64",target_os="linux"))]
use psrs::synthesis::*;
use std::ffi::c_void;
unsafe extern "C" {
    fn mmap(addr:*mut c_void,len:usize,prot:i32,flags:i32,fd:i32,offset:i64)->*mut c_void;
    fn mprotect(addr:*mut c_void,len:usize,prot:i32)->i32;
    fn munmap(addr:*mut c_void,len:usize)->i32;
}
fn check(p:&[Op],w:u32) {
    let mut code=vec![0x89,0xf8]; // mov eax,edi (SysV ABI)
    for &op in p {code.extend(op.bytes());}
    code.push(0xc3);
    let target=p.iter().fold(identity(w),|v,o|compose(o.affine(),v,w));
    let mask=(1u64<<w)-1;
    unsafe {
        let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);
        assert_ne!(mem as isize,-1);
        std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
        assert_eq!(mprotect(mem,4096,5),0);
        let f:extern "C" fn(u32)->u32=std::mem::transmute(mem);
        let mut x=0x12345678u32;
        for input in [0,1,2,u32::MAX,0x80000000,0x7fffffff] {
            assert_eq!(f(input) as u64 & mask,target.a.wrapping_mul(input as u64).wrapping_add(target.b)&mask);
        }
        for _ in 0..64 {
            x=x.wrapping_mul(1664525).wrapping_add(1013904223);
            assert_eq!(f(x) as u64 & mask,target.a.wrapping_mul(x as u64).wrapping_add(target.b)&mask);
        }
        assert_eq!(munmap(mem,4096),0);
    }
}
#[test]
fn native_encodings() {
    for &op in OPS {check(&[op],32);}
    for &a in OPS {for &b in OPS {
        for w in [4,16,32] {
            let s=synth(w,vec![a,b],1000);
            check(&s.best,w);
        }
    }}
}

#[test]
fn native_abi_functions() {
    let mut seed=123456789u64;
    let mut targets=vec![];
    for _ in 0..512 {
        seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let a=seed>>32;let b=seed&0xffffffff;let k=a%255+1;
        targets.extend([(a,b),(k,k*(b%255)),(k<<1,0)]);
    }
    for a in [0,1,2,3,5,9,37,0xffffffff] {
        for b in [0,1,42,127,128,0xffffff80,0xffffffff,0x12345678] {targets.push((a,b));}
    }
    for (a,b) in targets {
        let code=psrs::abi::compile(psrs::Affine{a,b},1000);
        unsafe {
            let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);
            assert_ne!(mem as isize,-1);
            std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
            assert_eq!(mprotect(mem,4096,5),0);
            let f:extern "C" fn(u32)->u32=std::mem::transmute(mem);
            let mut x=0x12345678u32;
            for input in [0,1,2,u32::MAX,0x80000000,0x7fffffff] {
                assert_eq!(f(input),(a.wrapping_mul(input as u64).wrapping_add(b)) as u32);
            }
            for _ in 0..64 {
                x=x.wrapping_mul(1664525).wrapping_add(1013904223);
                assert_eq!(f(x),(a.wrapping_mul(x as u64).wrapping_add(b)) as u32);
            }
            assert_eq!(munmap(mem,4096),0);
        }
    }
}

#[test]
fn native_routing_functions(){
    use psrs::routing::{self,Op};
    fn reference(p:&[Op],mut x:u32)->u32{
        for &o in p {x=match o {
            Op::Not=>!x,Op::Shl(n)=>x.wrapping_shl(n as u32),
            Op::Shr(n)=>x.wrapping_shr(n as u32),
            Op::Rol(n)=>x.rotate_left(n as u32),Op::Ror(n)=>x.rotate_right(n as u32),
            Op::And(m)=>x&m,Op::Or(m)=>x|m,Op::Xor(m)=>x^m,
        }}x
    }
    for n in 0..32u8 {for m in [0,1,127,128,0x12345678,0x80000000,u32::MAX] {
        for p in [vec![Op::Rol(n),Op::And(m),Op::Xor(!m)],
                  vec![Op::Shr(n),Op::Or(m),Op::Not],
                  vec![Op::Shl(n),Op::Xor(m),Op::Ror(3)]] {
            let code=routing::compile(p.clone(),1000);
            unsafe {
                let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);
                assert_ne!(mem as isize,-1);
                std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
                assert_eq!(mprotect(mem,4096,5),0);
                let f:extern "C" fn(u32)->u32=std::mem::transmute(mem);
                for x in [0,u32::MAX,0xaaaaaaaa,0x55555555] {
                    assert_eq!(f(x),reference(&p,x));
                }
                for i in 0..32 {for x in [1u32<<i,!(1u32<<i)] {
                    assert_eq!(f(x),reference(&p,x));
                }}
                assert_eq!(munmap(mem,4096),0);
            }
        }
    }}
}

#[test]
fn native_mixed_functions(){
    use psrs::{mixed::{self,Demand,Op as M},routing::Op as R};
    for k in 1..32u8 {
        let a=0u32.wrapping_sub(1u32<<k);
        let d=Demand::Affine(32,psrs::Affine{a:a as u64,b:u32::MAX as u64});
        let p=vec![M::Affine(Op::Shift(k)),M::Routing(R::Not)];
        let code=mixed::compile(d,p,1000).unwrap();
        unsafe {
            let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);
            assert_ne!(mem as isize,-1);
            std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
            assert_eq!(mprotect(mem,4096,5),0);
            let f:extern "C" fn(u32)->u32=std::mem::transmute(mem);
            let mut x=123456789u32;
            for _ in 0..256 {
                x=x.wrapping_mul(1664525).wrapping_add(1013904223);
                assert_eq!(f(x),!(x<<k));
            }
            assert_eq!(munmap(mem,4096),0);
        }
    }
}

#[test]
fn native_two_input_functions(){
    use psrs::multi::{Affine2,synth,compile};
    for a in [0,1,2,3,4,8,37,128,u32::MAX] {
        for b in [0,1,2,4,8,37,128,u32::MAX] {
            for c in [0,1,42,128,0x12345678,u32::MAX] {
                let target=Affine2{x:a,y:b,c};
                let (code,work)=synth(target,1000);
                assert!(work<=1000);assert!(code.len()<=compile(target).len());
                unsafe {
                    let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);
                    assert_ne!(mem as isize,-1);
                    std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
                    assert_eq!(mprotect(mem,4096,5),0);
                    let f:extern "C" fn(u32,u32)->u32=std::mem::transmute(mem);
                    let mut x=123456789u32;let mut y=987654321u32;
                    for _ in 0..128 {
                        x=x.wrapping_mul(1664525).wrapping_add(1013904223);
                        y=y.rotate_left(7).wrapping_add(x);
                        assert_eq!(f(x,y),target.eval(x,y));
                    }
                    assert_eq!(munmap(mem,4096),0);
                }
            }
        }
    }
}

#[test]
fn native_register_regions(){
    use psrs::register::{self,Op as R};
    for k in [0,1,3,37,128,u32::MAX] {for c in [0,1,42,128,0x12345678,u32::MAX] {for scale in 0..4 {
        let p=[R::Mov(0,4),R::Mul(0,k),R::Lea(1,3,2,scale,c),R::Add(0,1)];
        let(q,w)=register::synth(&p,1000);
        assert!(w<=1000);
        let mut code:Vec<u8>=q.iter().flat_map(|o|o.bytes()).collect();
        assert!(code.len()<=p.iter().map(|o|o.bytes().len()).sum::<usize>());
        code.push(0xc3);
        unsafe {
            let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);
            assert_ne!(mem as isize,-1);
            std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
            assert_eq!(mprotect(mem,4096,5),0);
            let f:extern "C" fn(u32,u32,u32)->u32=std::mem::transmute(mem);
            let mut x=123456789u32;
            for _ in 0..128 {
                x=x.wrapping_mul(1664525).wrapping_add(1013904223);
                let y=x.rotate_left(11);let z=x.rotate_right(7)^0xabcdef01;
                assert_eq!(f(x,y,z),x.wrapping_mul(k).wrapping_add(y).wrapping_add(z<<scale).wrapping_add(c));
            }
            assert_eq!(munmap(mem,4096),0);
        }
    }}}
}

#[test]
fn native_constructive_signed_factors(){
 use psrs::multi::{Affine2,synth};
 for k in [-127i32,-37,-23,-8,-3,3,23,37,127] {
  for a in [-129i32,-11,1,7,128] {for b in [-128i32,-2,1,8,129]{
   let target=Affine2{x:k.wrapping_mul(a) as u32,y:k.wrapping_mul(b) as u32,c:k.wrapping_mul(-17) as u32};
   let(code,w)=synth(target,0);assert_eq!(w,0);
   unsafe{
    let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);
    assert_ne!(mem as isize,-1);
    std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
    assert_eq!(mprotect(mem,4096,5),0);
    let f:extern "C" fn(u32,u32)->u32=std::mem::transmute(mem);
    let mut x=123456789u32;
    for _ in 0..128{
      x=x.wrapping_mul(1664525).wrapping_add(1013904223);
      let y=x.rotate_left(13)^0x87654321;
      assert_eq!(f(x,y),target.eval(x,y));
    }
    assert_eq!(munmap(mem,4096),0);
   }
  }}
 }
}

#[test]
fn native_modular_residuals(){
 use psrs::multi::{Affine2,synth};
 for k in [3u32,23,127,(-37i32) as u32]{
  for a in [0x55555555u32,0x80000001,0xffffffff,0x12345678]{
   for b in [0xaaaaaaab_u32,0x7fffffff,0x87654321,17]{
    let target=Affine2{x:k,y:k.wrapping_mul(a),c:k.wrapping_mul(b)};
    let (code,w)=synth(target,0);assert_eq!(w,0);
    unsafe{
     let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);
     assert_ne!(mem as isize,-1);
     std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
     assert_eq!(mprotect(mem,4096,5),0);
     let f:extern "C" fn(u32,u32)->u32=std::mem::transmute(mem);
     let mut x=123456789u32;
     for _ in 0..128{
      x=x.wrapping_mul(1664525).wrapping_add(1013904223);
      let y=x.rotate_left(13)^0x87654321;
      assert_eq!(f(x,y),target.eval(x,y));
     }
     assert_eq!(munmap(mem,4096),0);
    }
   }
  }
 }
}

#[test]
fn native_cfg_memory_and_branches(){
 use psrs::region::{self,Block,Inst,Terminator};
 use psrs::register::{Op,RegionContract};
 // SysV: RDI pointer, ESI selector. Branch on zero after subtraction.
 for offset in [0,4,124,128,256]{
    let p=[
        Block{instructions:vec![Inst::Pure(Op::Mov(0,3)),Inst::Pure(Op::Sub(0,3)),Inst::Pure(Op::Add(0,3))],terminator:Terminator::Branch{yes:2,no:1}},
        Block{instructions:vec![Inst::Load{dst:0,base:4,offset},Inst::Pure(Op::Add(0,3)),Inst::Store{src:0,base:4,offset}],terminator:Terminator::Return},
        Block{instructions:vec![Inst::Load{dst:0,base:4,offset},Inst::Pure(Op::Imm(2,42))],terminator:Terminator::Return}
    ];
    let c=RegionContract{live_out:[true,false,false,false,false],flags_live:false};
    for code in [region::emit(&p).unwrap(),region::compile_function(&p,c,1000).unwrap().bytes]{
        unsafe{
            let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);assert_ne!(mem as isize,-1);
            std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
            assert_eq!(mprotect(mem,4096,5),0);
            let f:extern "C" fn(*mut u32,u32)->u32=std::mem::transmute(mem);
            for x in [0u32,1,127,128,u32::MAX,0x80000000]{
                for v in [0u32,1,42,u32::MAX]{
                    let mut data=[0u32;65];data[offset as usize/4]=v;
                    let expected=v.wrapping_add(x);
                    assert_eq!(f(data.as_mut_ptr(),x),expected);
                    assert_eq!(data[offset as usize/4],expected);
                }
            }
            assert_eq!(munmap(mem,4096),0);
        }
    }
 }
}
#[test]
fn native_cfg_countdown(){
 use psrs::region::{self,Block,Inst,Terminator};
 use psrs::register::{Op,RegionContract};
 let p=[
    Block{instructions:vec![Inst::Pure(Op::Mov(0,4)),Inst::Pure(Op::Imm(1,0)),Inst::Pure(Op::Add(0,1))],terminator:Terminator::Branch{yes:2,no:1}},
    Block{instructions:vec![Inst::Pure(Op::Imm(1,1)),Inst::Pure(Op::Sub(0,1))],terminator:Terminator::Branch{yes:2,no:1}},
    Block{instructions:vec![],terminator:Terminator::Return}
 ];
 let c=RegionContract{live_out:[true,false,false,false,false],flags_live:false};
 let code=region::compile_function(&p,c,1000).unwrap().bytes;
 unsafe{
    let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);assert_ne!(mem as isize,-1);
    std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
    assert_eq!(mprotect(mem,4096,5),0);
    let f:extern "C" fn(u32)->u32=std::mem::transmute(mem);
    for x in 0..128{assert_eq!(f(x),0);}
    assert_eq!(munmap(mem,4096),0);
 }
}

#[test]
fn native_ordinary_memory_randomized(){
 use psrs::region::{self,Block,Inst,Terminator,OrdinaryMemory};
 use psrs::register::{Op,RegionContract};
 let mut seed=123456789u32;
 for _ in 0..256{
    let mut next=||{seed=seed.wrapping_mul(1664525).wrapping_add(1013904223);seed};
    let mut p=vec![Inst::Pure(Op::Mov(0,3)),Inst::Pure(Op::Imm(1,0)),Inst::Pure(Op::Imm(2,0))];
    for _ in 0..32{
        let r=(next()%4) as usize;let offset=(next()%25) as i32;
        p.push(match (next()>>16)%5{
            0=>Inst::Store{src:r,base:4,offset},
            1=>Inst::Load{dst:r,base:4,offset},
            2=>Inst::Pure(Op::Imm(r,next())),
            3=>Inst::Pure(Op::Add(r,(next()%4) as usize)),
            _=>Inst::Fence,
        });
    }
    let blocks=[Block{instructions:p.clone(),terminator:Terminator::Return}];
    let c=RegionContract{live_out:[true,false,false,false,false],flags_live:false};
    let compiled=region::compile_ordinary_function(&blocks,c,100,OrdinaryMemory).unwrap();
    assert!(compiled.bytes.len()<=compiled.baseline_bytes);
    unsafe{
        let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);assert_ne!(mem as isize,-1);
        std::ptr::copy_nonoverlapping(compiled.bytes.as_ptr(),mem.cast::<u8>(),compiled.bytes.len());
        assert_eq!(mprotect(mem,4096,5),0);
        let f:extern "C" fn(*mut u8,u32)->u32=std::mem::transmute(mem);
        for _ in 0..32{
            let input=next();let mut data:[u8;32]=std::array::from_fn(|_|(next()>>24) as u8);
            let mut expected=data;let mut r=[0u32,0,0,input,0];
            for &i in &p{match i{
                Inst::Store{src,offset,..}=>{let o=offset as usize;expected[o..o+4].copy_from_slice(&r[src].to_le_bytes());}
                Inst::Load{dst,offset,..}=>{let o=offset as usize;r[dst]=u32::from_le_bytes(expected[o..o+4].try_into().unwrap());}
                Inst::Pure(Op::Mov(d,s))=>r[d]=r[s],
                Inst::Pure(Op::Imm(d,v))=>r[d]=v,
                Inst::Pure(Op::Add(d,s))=>r[d]=r[d].wrapping_add(r[s]),
                Inst::Fence=>{},
                _=>unreachable!(),
            }}
            assert_eq!(f(data.as_mut_ptr(),input),r[0]);
            assert_eq!(data,expected);
        }
        assert_eq!(munmap(mem,4096),0);
    }
 }
}

#[test]
fn native_wide_affine(){
 let mut seed=0x123456789abcdef0u64;
 let mut next=||{seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);seed};
 let mut targets=Vec::new();
 for _ in 0..256{
    let a=next();let b=next();let shift=(a%64) as u32;
    targets.extend([(a,b),(a%127,b%127),(a.wrapping_shl(shift),b.wrapping_shl(shift)),(0,b)]);
 }
 for a in [0,1,2,3,u64::MAX,1<<63]{for b in [0,1,u64::MAX,1<<63,0xffffffff,0x80000000]{targets.push((a,b));}}
 for (a,b) in targets{
    let target=psrs::Affine{a,b};
    let (code,w)=psrs::wide::compile(target,100);
    assert!(w<=100);assert!(code.len()<=psrs::wide::compile(target,0).0.len());
    unsafe{
        let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);assert_ne!(mem as isize,-1);
        std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
        assert_eq!(mprotect(mem,4096,5),0);
        let f:extern "C" fn(u64)->u64=std::mem::transmute(mem);
        for x in [0,1,u64::MAX,1<<63,0xffffffff,0x100000000]{assert_eq!(f(x),a.wrapping_mul(x).wrapping_add(b));}
        for _ in 0..64{let x=next();assert_eq!(f(x),a.wrapping_mul(x).wrapping_add(b));}
        assert_eq!(munmap(mem,4096),0);
    }
 }
}

#[test]
fn native_wide_two_inputs(){
 use psrs::wide::{Affine2,compile2};
 let mut seed=0x123456789abcdef0u64;
 let mut next=||{seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);seed};
 for i in 0..1024{
    let (a,b,c)=(next(),next(),next());
    let k=(i%64) as u32;
    let target=match i%4{
        0=>Affine2{x:a,y:b,c},
        1=>Affine2{x:a%127,y:b%127,c:c%127},
        2=>Affine2{x:a<<k,y:b<<k,c:c<<k},
        _=>Affine2{x:1,y:1<<(i%4),c:c%256},
    };
    let(code,w)=compile2(target,100);
    assert!(w<=100);assert!(code.len()<=compile2(target,0).0.len());
    unsafe{
        let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);assert_ne!(mem as isize,-1);
        std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
        assert_eq!(mprotect(mem,4096,5),0);
        let f:extern "C" fn(u64,u64)->u64=std::mem::transmute(mem);
        for _ in 0..64{let x=next();let y=next();assert_eq!(f(x,y),target.eval(x,y));}
        assert_eq!(munmap(mem,4096),0);
    }
 }
}

#[test]
fn native_wide_bits(){
 let mut seed=0xabcdef0123456789u64;
 let mut next=||{seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);seed};
 for rotation in 0..64{
    for keep in [0,1,0xff,0xffffffff,0x80000000,0xffffffff80000000,u64::MAX,0xaaaaaaaaaaaaaaaa,next()]{
        for flip in [0,1,0xffffffff,u64::MAX,next()]{
            let code=psrs::wide::compile_bits(rotation,keep,flip);
            unsafe{
                let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);assert_ne!(mem as isize,-1);
                std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
                assert_eq!(mprotect(mem,4096,5),0);
                let f:extern "C" fn(u64)->u64=std::mem::transmute(mem);
                for x in [0,1,u64::MAX,1<<63,next(),next(),next(),next()]{
                    assert_eq!(f(x),(x.rotate_left(rotation)&keep)^flip);
                }
                assert_eq!(munmap(mem,4096),0);
            }
        }
    }
 }
}

#[test]
fn native_wide_routing(){
 use psrs::wide::{Bit,compile_routing};
 let mut seed=0x9e3779b97f4a7c15u64;
 let mut next=||{seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);seed^(seed>>29)};
 for _ in 0..256{
    let d:[Bit;64]=std::array::from_fn(|_|{let v=next();match v%5{0=>Bit::Any,1=>Bit::Zero,2=>Bit::One,_=>Bit::Input(((v>>8)%64) as u8,v&128!=0)}});
    let code=compile_routing(&d).unwrap();
    assert!(code.len()<4096);
    unsafe{
        let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);assert_ne!(mem as isize,-1);
        std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
        assert_eq!(mprotect(mem,4096,5),0);
        let f:extern "C" fn(u64)->u64=std::mem::transmute(mem);
        for _ in 0..64{
            let x=next();let y=f(x);
            for (i,&b) in d.iter().enumerate(){
                let expected=match b{Bit::Any=>continue,Bit::Zero=>false,Bit::One=>true,Bit::Input(j,inv)=>((x>>j)&1!=0)^inv};
                assert_eq!((y>>i)&1!=0,expected);
            }
        }
        assert_eq!(munmap(mem,4096),0);
    }
 }
}

#[test]
fn native_wide_mixed(){
 use psrs::{Affine,wide::{Bit,compile_mixed}};
 let mut seed=0x9e3779b97f4a7c15u64;
 let mut next=||{seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);seed^(seed>>29)};
 for i in 0..512{
    let k=i%64;
    let a=match i%4{0=>0,1=>1u64<<k,2=>u64::MAX,_=>next()};
    let b=match i%4{1=>next()&(a-1),2=>u64::MAX,_=>next()};
    let f=Affine{a,b};
    let d:[Bit;64]=std::array::from_fn(|_|{let v=next();match v%5{0=>Bit::Any,1=>Bit::Zero,2=>Bit::One,_=>Bit::Input(((v>>8)%64) as u8,v&128!=0)}});
    let (code,w)=compile_mixed(f,&d,100).unwrap();assert!(w<=100);
    assert!(code.len()<4096);
    unsafe{
        let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);assert_ne!(mem as isize,-1);
        std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
        assert_eq!(mprotect(mem,4096,5),0);
        let run:extern "C" fn(u64)->u64=std::mem::transmute(mem);
        for _ in 0..64{
            let x=next();let y=run(x);let z=a.wrapping_mul(x).wrapping_add(b);
            for (j,&bit) in d.iter().enumerate(){
                let expected=match bit{Bit::Any=>continue,Bit::Zero=>false,Bit::One=>true,Bit::Input(n,inv)=>((z>>n)&1!=0)^inv};
                assert_eq!((y>>j)&1!=0,expected);
            }
        }
        assert_eq!(munmap(mem,4096),0);
    }
 }
}

#[test]
fn native_wide_program(){
 use psrs::wide::{Value,compile_program};
 let mut seed=0x123456789abcdef0u64;
 let mut next=||{seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);seed^(seed>>31)};
 for i in 0..512{
    let shift=if i%2==0{(i%63)+1}else{0};
    let coeff:[u64;6]=std::array::from_fn(|j|(match (i+j)%4{0=>0,1=>1,2=>next()%255,_=>next()})<<shift);
    let c=next()<<shift;
    let mut program=vec![Value::Constant(c)];let mut acc=0;
    for (j,&k) in coeff.iter().enumerate(){
        let a=program.len();program.push(Value::Arg(j as u8));program.push(Value::Scale(a,k));
        program.push(Value::Add(acc,a+1));acc=a+2;
    }
    let p=compile_program(&program,100).unwrap();assert!(p.transitions<=100);assert!(p.bytes.len()<=compile_program(&program,0).unwrap().bytes.len());
    unsafe{
        let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);assert_ne!(mem as isize,-1);
        std::ptr::copy_nonoverlapping(p.bytes.as_ptr(),mem.cast::<u8>(),p.bytes.len());
        assert_eq!(mprotect(mem,4096,5),0);
        let f:extern "C" fn(u64,u64,u64,u64,u64,u64)->u64=std::mem::transmute(mem);
        for _ in 0..64{
            let x:[u64;6]=std::array::from_fn(|_|next());
            let expected=coeff.iter().zip(x).fold(c,|v,(&k,x)|v.wrapping_add(k.wrapping_mul(x)));
            assert_eq!(f(x[0],x[1],x[2],x[3],x[4],x[5]),expected);
        }
        assert_eq!(munmap(mem,4096),0);
    }
 }
}

#[test]
fn native_general_ssa(){
 use psrs::wide::{Ssa,compile_ssa,optimize_ssa};
 let mut seed=0x123456789abcdef0u64;
 let mut next=||{seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);seed^(seed>>31)};
 for _ in 0..256{
    let mut p:Vec<Ssa>=(0..6).map(Ssa::Arg).collect();
    for i in 6..48{
        let a=(next()%i as u64) as usize;let b=(next()%i as u64) as usize;
        p.push(match next()%7{0=>Ssa::Const(next()),1=>Ssa::Add(a,b),2=>Ssa::Sub(a,b),3=>Ssa::Mul(a,b),4=>Ssa::And(a,b),5=>Ssa::Or(a,b),_=>Ssa::Xor(a,b)});
    }
    let baseline=compile_ssa(&p).unwrap();let optimized=optimize_ssa(&p,100).unwrap();assert!(optimized.bytes.len()<=baseline.len());assert!(optimized.transitions<=100);let code=optimized.bytes;assert!(code.len()<4096);
    unsafe{
        let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);assert_ne!(mem as isize,-1);
        std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
        assert_eq!(mprotect(mem,4096,5),0);
        let f:extern "C" fn(u64,u64,u64,u64,u64,u64)->u64=std::mem::transmute(mem);
        for _ in 0..64{
            let x:[u64;6]=std::array::from_fn(|_|next());let mut v:Vec<u64>=Vec::new();
            for &op in &p{
                let r=match op{Ssa::Arg(a)=>x[a as usize],Ssa::Const(c)=>c,Ssa::Add(a,b)=>v[a].wrapping_add(v[b]),Ssa::Sub(a,b)=>v[a].wrapping_sub(v[b]),Ssa::Mul(a,b)=>v[a].wrapping_mul(v[b]),Ssa::And(a,b)=>v[a]&v[b],Ssa::Or(a,b)=>v[a]|v[b],Ssa::Xor(a,b)=>v[a]^v[b]};v.push(r);
            }
            assert_eq!(f(x[0],x[1],x[2],x[3],x[4],x[5]),*v.last().unwrap());
        }
        assert_eq!(munmap(mem,4096),0);
    }
 }
}

#[test]
fn native_wide_routing_search(){
 use psrs::wide::{Bit,compile_routing,synth_routing};
 for k in 1..64usize{
    for kind in 0..4{
        let d:[Bit;64]=std::array::from_fn(|i|{
            let j=if kind&1==0{i.checked_sub(k)}else{(i+k<64).then_some(i+k)};
            match j{None=>Bit::Zero,Some(j)=>Bit::Input((if kind&2==0{j}else{(7-j/8)*8+j%8}) as u8,false)}
        });
        let (code,w)=synth_routing(&d,400).unwrap();assert!(w<=400);
        assert!(code.len()<=compile_routing(&d).unwrap().len());
        unsafe{
            let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);assert_ne!(mem as isize,-1);
            std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());
            assert_eq!(mprotect(mem,4096,5),0);
            let f:extern "C" fn(u64)->u64=std::mem::transmute(mem);
            for i in 0..64{let x=1u64<<i;let z=if kind&2==0{x}else{x.swap_bytes()};let expected=if kind&1==0{z<<k}else{z>>k};assert_eq!(f(x),expected);}
            assert_eq!(munmap(mem,4096),0);
        }
    }
 }
}

#[test]
fn native_ssa_immediates(){
 use psrs::wide::{Ssa,compile_ssa};
 for c in [0,1,127,128,255,0x7fffffff,0x80000000,0xffffffff,0xffffffff80000000,1u64<<40,1u64<<63,u64::MAX-127,u64::MAX]{
  for op in 0..6{
   for reverse in [false,true]{
    let (a,b)=if reverse{(1,0)}else{(0,1)};
    let v=match op{0=>Ssa::Add(a,b),1=>Ssa::Sub(a,b),2=>Ssa::Mul(a,b),3=>Ssa::And(a,b),4=>Ssa::Or(a,b),_=>Ssa::Xor(a,b)};
    let code=compile_ssa(&[Ssa::Arg(0),Ssa::Const(c),v]).unwrap();
    unsafe{
     let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);assert_ne!(mem as isize,-1);
     std::ptr::copy_nonoverlapping(code.as_ptr(),mem.cast::<u8>(),code.len());assert_eq!(mprotect(mem,4096,5),0);
     let f:extern "C" fn(u64)->u64=std::mem::transmute(mem);
     for x in [0,1,127,128,0x80000000,0x123456789abcdef0,u64::MAX]{
      let (a,b)=if reverse{(c,x)}else{(x,c)};
      let expected=match op{0=>a.wrapping_add(b),1=>a.wrapping_sub(b),2=>a.wrapping_mul(b),3=>a&b,4=>a|b,_=>a^b};
      assert_eq!(f(x),expected);
     }
     assert_eq!(munmap(mem,4096),0);
    }
   }
  }
 }
}

#[test]
fn native_nonlinear_affine_regions(){
 use psrs::wide::{Ssa::*,optimize_ssa};
 let mut seed=123456789u64;
 for _ in 0..256{
  let mut next=||{seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);seed};
  let a=next();let b=next();let c=next();let d=next();
  let p=[Arg(0),Arg(1),Mul(0,1),Const(a),Mul(2,3),Const(b),Add(4,5),Const(c),Mul(6,7),Const(d),Sub(9,8),Xor(10,2)];
  let o=optimize_ssa(&p,100).unwrap();assert!(o.bytes.len()<=o.baseline_bytes);
  unsafe{
   let mem=mmap(std::ptr::null_mut(),4096,3,0x22,-1,0);assert_ne!(mem as isize,-1);
   std::ptr::copy_nonoverlapping(o.bytes.as_ptr(),mem.cast::<u8>(),o.bytes.len());assert_eq!(mprotect(mem,4096,5),0);
   let f:extern "C" fn(u64,u64)->u64=std::mem::transmute(mem);
   for _ in 0..64{
    let x=next();let y=next();let t=x.wrapping_mul(y);
    assert_eq!(f(x,y),d.wrapping_sub(t.wrapping_mul(a).wrapping_add(b).wrapping_mul(c))^t);
   }
   assert_eq!(munmap(mem,4096),0);
  }
 }
}

#[test]
fn native_constant_pairs() {
    use psrs::wide::{compile_ssa, Ssa::*};
    for a in [1u64, 7, 1 << 40, u64::MAX] {
        for b in [0x80000000, 0x123456789abcdef0, 1 << 63] {
            for (op, expected) in [
                (Add(0, 1), a.wrapping_add(b)),
                (Sub(0, 1), a.wrapping_sub(b)),
                (Mul(0, 1), a.wrapping_mul(b)),
                (And(0, 1), a & b),
                (Or(0, 1), a | b),
                (Xor(0, 1), a ^ b),
            ] {
                let code = compile_ssa(&[Const(a), Const(b), op]).unwrap();
                unsafe {
                    let mem = mmap(std::ptr::null_mut(), 4096, 3, 0x22, -1, 0);
                    assert_ne!(mem as isize, -1);
                    std::ptr::copy_nonoverlapping(code.as_ptr(), mem.cast::<u8>(), code.len());
                    assert_eq!(mprotect(mem, 4096, 5), 0);
                    let f: extern "C" fn() -> u64 = std::mem::transmute(mem);
                    let actual = f();
                    assert_eq!(munmap(mem, 4096), 0);
                    assert_eq!(actual, expected, "{a} {b} {op:?}");
                }
            }
        }
    }
}
