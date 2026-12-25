use psrs::{Affine,synthesis::*};
fn main(){
    let mut seed=123456789u64;
    println!("id,family,a,b,psrs_bytes");
    for i in 0..512 {
        seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let a=seed>>32;let b=seed&0xffffffff;
        let k=a%255+1;let c=b%255;
        for (j,(family,a,b)) in [("wide",a,b),("factored",k,k*c),("shifted",k<<1,0)].into_iter().enumerate(){
            let s=synth_dynamic(32,Affine{a,b},1000);
            // SysV argument in EDI, result in EAX. Include mov eax,edi
            // and ret, even when a more specialized entry could be smaller.
            println!("{},{family},{a},{b},{}",i*3+j,cost(&s.best)+3);
        }
    }
}
