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
