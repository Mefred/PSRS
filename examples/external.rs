use psrs::{Affine,abi};
fn main(){
    let mut seed=123456789u64;
    println!("id,family,a,b,psrs_bytes");
    let mut elapsed=0u128;
    let mut family_ns=[0u128;3];
    for i in 0..512 {
        seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let a=seed>>32;let b=seed&0xffffffff;
        let k=a%255+1;let c=b%255;
        for (j,(family,a,b)) in [("wide",a,b),("factored",k,k*c),("shifted",k<<1,0)].into_iter().enumerate(){
            let start=std::time::Instant::now();
            let code=abi::compile(Affine{a,b},1000);
            let ns=start.elapsed().as_nanos();
            elapsed+=ns;
            family_ns[j]+=ns;
            println!("{},{family},{a},{b},{}",i*3+j,code.len());
        }
    }
    eprintln!("PSRS synthesis and emission ns={elapsed}");
    for (family,ns) in ["wide","factored","shifted"].into_iter().zip(family_ns){eprintln!("PSRS {family} ns={ns}");}
}
