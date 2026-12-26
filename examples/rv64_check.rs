//! Emit a standalone Linux RV64 self-checking assembly translation unit.
//! The host computes expected values using wrapping integer arithmetic.
use psrs::{rv64, Affine};
fn main() {
    println!(".text\n.global _start\n_start:");
    let mut seed = 37u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        seed ^ (seed >> 17)
    };
    for i in 0..256 {
        let f = match i % 4 {
            0 => Affine {
                a: next(),
                b: next(),
            },
            1 => Affine {
                a: 3 << 40,
                b: next() << 40,
            },
            2 => Affine {
                a: u64::MAX,
                b: next(),
            },
            _ => Affine { a: 0, b: next() },
        };
        let code = rv64::compile(f, 512).bytes;
        for x in [0, 1, u64::MAX, 1 << 63, next()] {
            let z = f.a.wrapping_mul(x).wrapping_add(f.b);
            println!(
                "li a0,{}\ncall fn{i}\nli t0,{}\nbeq t0,a0,1f\nli a0,1\nj exit\n1:",
                x as i64, z as i64
            );
        }
        println!("j 2f\nfn{i}:");
        for byte in code {
            println!(".byte {byte}")
        }
        println!("2:");
    }
    println!("li a0,0\nexit:\nli a7,93\necall");
}
