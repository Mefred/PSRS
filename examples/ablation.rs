use psrs::{Affine,abi,multi::{Affine2,compile,synth}};
use std::time::Instant;
fn main(){
    let mut seed=123456789u64;
    let mut single=Vec::new();let mut dual=Vec::new();let mut bitwise=Vec::new();
    for _ in 0..512 {
        seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let a=seed>>32;let b=seed&0xffffffff;let k=a%255+1;let c=b%255;
        single.extend([Affine{a,b},Affine{a:k,b:k*c},Affine{a:k<<1,b:0}]);
        let a=a as u32;let b=b as u32;let k=a%127+1;let l=b%127+1;
        use psrs::routing::Op;
        let n=(a%31+1) as u8;
        bitwise.extend([vec![Op::And(a),Op::Xor(b)],vec![Op::Rol(n),Op::And(b)],vec![Op::Shr(n),Op::Or(b),Op::Not]]);
        dual.extend([Affine2{x:a,y:b,c:a^b},Affine2{x:k,y:1<<(b%4),c:b%255},Affine2{x:k*3,y:l*3,c:(b%127)*3}]);
    }
    println!("domain,budget,cases,bytes,median_ns");
    for budget in [0,10,100,1000] {
        for domain in ["affine","multi","multi-baseline","bitwise"] {
            let mut times=Vec::new();let mut total=0;
            for _ in 0..5 {
                let start=Instant::now();
                total=if domain=="affine" {
                    single.iter().map(|&f|abi::compile(f,budget).len()).sum::<usize>()
                }else if domain=="bitwise" {
                    bitwise.iter().map(|p|psrs::routing::compile(p.clone(),budget).len()).sum()
                }else if domain=="multi-baseline"{
                    dual.iter().map(|&f|compile(f).len()).sum()
                }else{
                    dual.iter().map(|&f|synth(f,budget).0.len()).sum()
                };
                std::hint::black_box(total);
                times.push(start.elapsed().as_nanos());
            }
            times.sort_unstable();
            println!("{domain},{budget},1536,{total},{}",times[2]);
        }
    }
}
