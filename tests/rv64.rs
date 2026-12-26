//! Independent decoder for the emitted RV64I+C subset.
use psrs::{rv64::compile, Affine};
fn execute(bytes: &[u8], x: u64) -> u64 {
    let mut regs = [0u64; 32];
    regs[10] = x;
    regs[11] = 0xdeadbeef;
    let mut p = 0;
    loop {
        let v = u16::from_le_bytes(bytes[p..p + 2].try_into().unwrap());
        p += 2;
        if v == 0x8082 {
            assert_eq!(p, bytes.len());
            return regs[10];
        }
        let d = ((v >> 7) & 31) as usize;
        assert!(d == 10 || d == 11);
        let src = ((v >> 2) & 31) as usize;
        let imm = (((v >> 7) & 32) | (v >> 2 & 31)) as u64;
        let signed = ((imm << 58) as i64 >> 58) as u64;
        match (v & 3, v >> 13) {
            (1, 0) => regs[d] = regs[d].wrapping_add(signed),
            (1, 2) => regs[d] = signed,
            (2, 0) => {
                assert_ne!(imm, 0);
                regs[d] <<= imm
            }
            (2, 4) if src != 0 => {
                regs[d] = if v & 0x1000 == 0 {
                    regs[src]
                } else {
                    regs[d].wrapping_add(regs[src])
                }
            }
            (3, _) => {
                let inst = u32::from_le_bytes(bytes[p - 2..p + 2].try_into().unwrap());
                p += 2;
                let a = regs[(inst as usize >> 15) & 31];
                regs[d] = match inst & 0x707f {
                    0x13 => a.wrapping_add((inst as i32 >> 20) as u64),
                    0x33 if inst >> 25 == 0x20 => a.wrapping_sub(regs[(inst as usize >> 20) & 31]),
                    _ => panic!("invalid RV64 instruction {inst:x}"),
                };
            }
            _ => panic!("invalid compressed instruction {v:x}"),
        }
    }
}
#[test]
fn encoding_and_signed_immediate_boundaries() {
    // Cross-checked with clang -target riscv64 -march=rv64ic
    assert_eq!(compile(Affine { a: 1, b: 0 }, 0).bytes, [0x82, 0x80]);
    assert_eq!(
        compile(
            Affine {
                a: 0,
                b: (-32i64) as u64
            },
            0
        )
        .bytes,
        [1, 0x55, 0x82, 0x80]
    );
    assert_eq!(
        compile(Affine { a: 3, b: u64::MAX }, 0).bytes,
        [0xaa, 0x85, 6, 5, 0x2e, 0x95, 0x7d, 0x15, 0x82, 0x80]
    );
    for a in [0, 1, 3, 5, 1 << 63, u64::MAX, u64::MAX - 1] {
        for b in [
            -2049,
            -2048,
            -33,
            -32,
            -1,
            0,
            1,
            31,
            32,
            2047,
            2048,
            i64::MAX,
            i64::MIN,
        ] {
            let f = Affine { a, b: b as u64 };
            for n in [0, 1, 16, 64, 512] {
                let r = compile(f, n);
                for x in [0, 1, 1 << 63, u64::MAX] {
                    assert_eq!(execute(&r.bytes, x), a.wrapping_mul(x).wrapping_add(f.b));
                }
            }
        }
    }
}
#[test]
fn verify_full_width_residuals() {
    let f = Affine {
        a: 3 << 40,
        b: 7 << 40,
    };
    let q = compile(f, 1000);
    assert!(q.bytes.len() < q.baseline_bytes);
    let mut seed = 0x5f3759dfu64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        seed ^ (seed >> 31)
    };
    for _ in 0..512 {
        let f = Affine {
            a: next(),
            b: next(),
        };
        let mut prev = usize::MAX;
        for n in [0, 13, 55, 200, 1000] {
            let r = compile(f, n);
            assert!(r.work.used() <= n && r.bytes.len() <= prev);
            prev = r.bytes.len();
            for _ in 0..12 {
                let x = next();
                assert_eq!(execute(&r.bytes, x), f.a.wrapping_mul(x).wrapping_add(f.b));
            }
        }
    }
}
