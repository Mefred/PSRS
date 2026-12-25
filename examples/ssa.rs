use psrs::wide::{Ssa::{self,*},compile_ssa,optimize_ssa};
use std::time::Instant;
fn next(s:&mut u64)->u64{*s=s.wrapping_mul(6364136223846793005).wrapping_add(1);*s}
fn program(family:usize,seed:u64)->Vec<Ssa>{
 let mut s=seed;let mut p:Vec<Ssa>=(0..6).map(Arg).collect();
 match family{
  0=>{let mut x=0;for _ in 0..16{let k=p.len();p.push(Const(next(&mut s)%127));p.push(Mul(x,k));p.push(Const(next(&mut s)%127));p.push(Add(k+1,k+2));x=k+3;}},
  1=>{p.push(Mul(0,1));let mut x=6;for _ in 0..12{let k=p.len();p.push(Const(next(&mut s)%127));p.push(Mul(x,k));p.push(Const(next(&mut s)%127));p.push(Add(k+1,k+2));x=k+3;}p.push(Xor(x,2));},
  2=>{for i in 0..48{let a=(next(&mut s)>>32) as usize%p.len();let b=(next(&mut s)>>32) as usize%p.len();p.push(match i%6{0=>Add(a,b),1=>Sub(a,b),2=>Mul(a,b),3=>And(a,b),4=>Or(a,b),_=>Xor(a,b)});}},
  _=>{for i in 0..32{p.push(Const(next(&mut s)));p.push(Xor(i%6,p.len()-1));}let mut x=7;for i in 1..32{p.push(Add(x,7+2*i));x=p.len()-1;}}
 }p
}
fn main(){
 println!("family,budget,functions,baseline_bytes,optimized_bytes,transitions,baseline_median_ms,median_ms");
 for (family,name) in ["affine_chain","nonlinear_chain","mixed_dag","register_pressure"].iter().enumerate(){
  let inputs:Vec<_>=(0..512).map(|i|program(family,i+1)).collect();
  let baseline:usize=inputs.iter().map(|p|compile_ssa(p).unwrap().len()).sum();
  let mut base_times=Vec::new();for _ in 0..5{let start=Instant::now();for p in &inputs{std::hint::black_box(compile_ssa(std::hint::black_box(p)).unwrap());}base_times.push(start.elapsed().as_secs_f64()*1000.0);}base_times.sort_by(f64::total_cmp);
  for budget in [0,10,100,1000]{
   let mut times=Vec::new();let mut size=0;let mut work=0;
   for _ in 0..5{let start=Instant::now();size=0;work=0;
    for p in &inputs{let o=optimize_ssa(std::hint::black_box(p),budget).unwrap();assert!(o.bytes.len()<=o.baseline_bytes);assert!(o.transitions<=budget);size+=o.bytes.len();work+=o.transitions;std::hint::black_box(o.bytes);}
    times.push(start.elapsed().as_secs_f64()*1000.0);
   }times.sort_by(f64::total_cmp);
   println!("{name},{budget},{},{baseline},{size},{work},{:.6},{:.6}",inputs.len(),base_times[2],times[2]);
  }
 }
}
