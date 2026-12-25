use psrs::routing::{self,Op};
fn main(){
    println!("id,family,a,b,psrs_bytes");
    let mut seed=123456789u64;
    let mut elapsed=0u128;
    for i in 0..512 {
        seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let a=(seed>>32) as u32;let b=seed as u32;
        let n=(a%31+1) as u8;
        for (j,(family,p)) in [
            ("masks",vec![Op::And(a),Op::Xor(b)]),
            ("rotate",vec![Op::Rol(n),Op::And(b)]),
            ("shift",vec![Op::Shr(n),Op::Or(b),Op::Not]),
        ].into_iter().enumerate(){
            let start=std::time::Instant::now();
            let code=routing::compile(p,1000);
            elapsed+=start.elapsed().as_nanos();
            println!("{},{family},{a},{b},{}",i*3+j,code.len());
        }
    }
    eprintln!("PSRS bitwise synthesis and emission ns={elapsed}");
}
