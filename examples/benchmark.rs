use psrs::synthesis::*;
use std::{collections::HashMap,time::Instant};
fn oracle(w:u32,max:usize)->HashMap<(u64,u64),usize> {
    let mut levels=vec![Vec::new();max+1];
    let mut out=HashMap::new();
    levels[0].push(identity(w));
    for c in 0..=max {
        for v in std::mem::take(&mut levels[c]) {
            if out.contains_key(&(v.a,v.b)) {continue}
            out.insert((v.a,v.b),c);
            for &op in OPS {
                let n=c+op.len();
                if n<=max {levels[n].push(compose(op.affine(),v,w));}
            }
        }
    }
    out
}
fn main() {
    println!("memo,width,budget,cases,baseline_bytes,result_bytes,optimal_bytes,optimal_cases,incomplete,transitions,rejected,visited,dominated,elapsed_ns");
    for memo in [false,true] {
    for w in [4,8,16,32] {
        let exact=oracle(w,9);
        for budget in [0,10,100,1000,10000] {
            let mut totals=[0usize;10];
            let start=Instant::now();
            for &a in OPS {for &b in OPS {for &c in OPS {
                let p=vec![a,b,c];
                let target=p.iter().fold(identity(w),|v,o|compose(o.affine(),v,w));
                let baseline=cost(&p);
                let s=synth_with_memo(w,p,budget,memo);
                let result=cost(&s.best);
                let optimum=exact[&(target.a,target.b)];
                assert!(optimum<=result && result<=baseline);
                totals[0]+=1; totals[1]+=baseline; totals[2]+=result;
                totals[3]+=optimum; totals[4]+=usize::from(result==optimum);
                totals[5]+=usize::from(s.incomplete); totals[6]+=s.transitions;
                totals[7]+=s.rejected; totals[8]+=s.visited; totals[9]+=s.dominated;
            }}}
            println!("{memo},{w},{budget},{},{},{},{},{},{},{},{},{},{},{}",totals[0],totals[1],totals[2],totals[3],totals[4],totals[5],totals[6],totals[7],totals[8],totals[9],start.elapsed().as_nanos());
        }
    }
}
}
