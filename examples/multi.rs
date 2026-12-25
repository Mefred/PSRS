use psrs::multi::{Affine2,synth,compile};
fn main(){
    println!("id,family,a,b,c,psrs_bytes,baseline_bytes,transitions");
    let mut seed=123456789u64;
    let mut elapsed=0u128;
    for i in 0..512 {
        seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let a=(seed>>32) as u32;let b=seed as u32;
        let k=a%127+1;let l=b%127+1;
        for (j,(family,f)) in [
            ("multi-wide",Affine2{x:a,y:b,c:a^b}),
            ("multi-scaled",Affine2{x:k,y:1<<(b%4),c:b%255}),
            ("multi-factored",Affine2{x:k*3,y:l*3,c:(b%127)*3}),
            ("multi-signed",Affine2{x:k.wrapping_mul(0u32.wrapping_sub(l)),y:l.wrapping_mul(l),c:0u32.wrapping_sub(l*17)}),
            ("multi-modular",Affine2{x: k|1,y:(k|1).wrapping_mul(b),c:(k|1).wrapping_mul(a)}),
            ("multi-mixed",Affine2{x:a%257,y:0u32.wrapping_sub(b%257),c:a^b}),
        ].into_iter().enumerate(){
            let start=std::time::Instant::now();
            let (code,work)=synth(f,1000);
            elapsed+=start.elapsed().as_nanos();
            println!("{},{family},{},{},{},{},{},{}",i*6+j,f.x,f.y,f.c,code.len(),compile(f).len(),work);
        }
    }
    eprintln!("PSRS multi-input synthesis and emission ns={elapsed}");
}
