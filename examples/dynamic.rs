use psrs::{Affine,synthesis::*};
use std::time::Instant;
fn main(){
    let mut targets=Vec::new();
    let mut seed=123456789u64;
    for _ in 0..512 {
        seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let a=(seed>>32) as u32;
        let b=seed as u32;
        targets.push(("wide",Affine{a:a as u64,b:b as u64}));
        let k=(a%255+1) as u64;
        let c=(b%255) as u64;
        targets.push(("factored",Affine{a:k,b:k*c}));
        targets.push(("shifted",Affine{a:k<<1,b:0}));
    }
    println!("family,mode,budget,cases,baseline_bytes,result_bytes,transitions,incomplete,elapsed_ns");
    for family in ["wide","factored","shifted"] {
        for dynamic in [false,true] {for budget in [0,10,100,1000] {
            let mut base=0;let mut result=0;let mut transitions=0;let mut incomplete=0;let mut cases=0;
            let start=Instant::now();
            for &(kind,f) in &targets {
                if kind!=family {continue}
                let p=derive(32,f);base+=cost(&p);
                let s=if dynamic{synth_dynamic(32,f,budget)}else{synth(32,p,budget)};
                result+=cost(&s.best);transitions+=s.transitions;incomplete+=s.incomplete as usize;cases+=1;
            }
            println!("{family},{},{budget},{cases},{base},{result},{transitions},{incomplete},{}",if dynamic{"dynamic"}else{"fixed"},start.elapsed().as_nanos());
        }}
    }
}
