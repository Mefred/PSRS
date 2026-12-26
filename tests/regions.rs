use psrs::wide::{
    regions::{prepare, Stage::*},
    ProgramError,
    Ssa::{self, *},
};
use psrs::work::{Kind, Outcome};
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod common;

fn cases() -> Vec<(Vec<Ssa>, psrs::wide::regions::Stage)> {
    vec![
        // Two independent terms with a common 2^40 quotient, shared
        // nonlinear root is observed again after the affine cut.
        (
            vec![
                Arg(0),
                Arg(1),
                Arg(2),
                Mul(0, 1),
                Const(3 << 40),
                Mul(3, 4),
                Const(5 << 40),
                Mul(2, 6),
                Add(5, 7),
                Xor(8, 3),
            ],
            Constructive,
        ),
        (
            vec![
                Arg(0),
                Arg(1),
                Mul(0, 1),
                Const(0x1234567812345678),
                Xor(2, 3),
                Const(0x1234567812345679),
                Xor(4, 5),
                Add(6, 1),
            ],
            Constructive,
        ),
        (
            vec![
                Arg(0),
                Arg(1),
                Mul(0, 1),
                Const(0x1234567800000003),
                Mul(2, 3),
                Const(0x7f),
                And(4, 5),
                Xor(6, 1),
            ],
            Mixed,
        ),
        (
            vec![
                Arg(0),
                Arg(1),
                Mul(0, 1),
                Const(u64::MAX),
                Xor(2, 3),
                Const(1),
                Add(4, 5),
                Xor(6, 1),
            ],
            Mixed,
        ),
        (
            vec![
                Arg(0),
                Arg(1),
                Mul(0, 1),
                Const(3),
                Mul(2, 3),
                Const(300),
                Add(4, 5),
                Xor(6, 1),
            ],
            Search,
        ),
    ]
}
#[test]
fn marginal_improvements() {
    for (p, stage) in cases() {
        let x = prepare(&p).unwrap();
        let before = x
            .run(
                match stage {
                    Mixed => Search,
                    Search => Constructive,
                    _ => Conventional,
                },
                10000,
            )
            .unwrap();
        let after = x.run(stage, 10000).unwrap();
        assert!(
            after.compilation.bytes.len() < before.compilation.bytes.len(),
            "{stage:?} {p:?} {before:?} {after:?}"
        );
        assert!(after.work.count(Kind::Verify) > 0 && after.accepted > 0);
    }
}
#[test]
fn exhaustion_is_deterministic_and_monotonic() {
    for (p, _) in cases() {
        let x = prepare(&p).unwrap();
        let full = x.run(Global, usize::MAX).unwrap();
        let mut last = full.compilation.baseline_bytes;
        for n in 0..=full.work.used() {
            let r = x.run(Global, n).unwrap();
            assert_eq!(r, x.run(Global, n).unwrap());
            assert_eq!(r.outcome == Outcome::Exhausted, n < full.work.used());
            assert!(r.work.used() <= n && r.compilation.bytes.len() <= last);
            last = r.compilation.bytes.len();
        }
    }
}
#[test]
fn reject_invalid_input_even_when_dead() {
    for (p, e) in [
        (vec![], ProgramError::Empty),
        (vec![Arg(6), Const(0)], ProgramError::InvalidArgument),
        (
            vec![Sub(0, usize::MAX), Const(1)],
            ProgramError::InvalidReference,
        ),
    ] {
        assert_eq!(prepare(&p).err(), Some(e));
    }
}
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn native_residuals_and_spills() {
    fn eval(p: &[Ssa], x: [u64; 6]) -> u64 {
        let mut v: Vec<u64> = Vec::new();
        for op in p {
            v.push(match *op {
                Arg(a) => x[a as usize],
                Const(k) => k,
                Add(a, b) => v[a].wrapping_add(v[b]),
                Sub(a, b) => v[a].wrapping_sub(v[b]),
                Mul(a, b) => v[a].wrapping_mul(v[b]),
                And(a, b) => v[a] & v[b],
                Or(a, b) => v[a] | v[b],
                Xor(a, b) => v[a] ^ v[b],
            });
        }
        *v.last().unwrap()
    }
    let mut seed = 0x993ab5432ff98u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        seed ^ (seed >> 33)
    };
    let mut programs: Vec<_> = cases().into_iter().map(|x| x.0).collect();
    for t in 0..320 {
        let mut p: Vec<_> = (0..6).map(Arg).collect();
        let mut roots = vec![];
        for _ in 0..if t % 32 == 0 { 36 } else { 3 } {
            let k = p.len();
            let a = next() as usize % k;
            let b = next() as usize % k;
            let m = next() % 63 + 1;
            let c = next() << m;
            let d = next() << m;
            p.extend([
                Mul(a, b),
                Const(c),
                Mul(k, k + 1),
                Const(d),
                Mul(b, k + 3),
                Add(k + 2, k + 4),
                Const(if next() & 1 == 0 { u64::MAX } else { 1 << 63 }),
                Xor(k + 5, k + 6),
                Const(next() >> m),
                And(k + 7, k + 8),
                Arg((next() % 6) as u8),
                Sub(k + 9, k + 10),
            ]);
            roots.push(k + 11);
        }
        let mut x = roots[0];
        for &i in &roots[1..] {
            p.push(Xor(x, i));
            x = p.len() - 1;
        }
        programs.push(p);
    }
    for p in programs {
        let prepared = prepare(&p).unwrap();
        for (stage, n) in [
            (Conventional, 0),
            (Constructive, 10000),
            (Global, 131),
            (Global, 50000),
            (Global, usize::MAX),
        ] {
            let r = prepared.run(stage, n).unwrap();
            let code = common::Native::new(&r.compilation.bytes);
            let f: extern "C" fn(u64, u64, u64, u64, u64, u64) -> u64 =
                unsafe { std::mem::transmute(code.0) };
            for i in 0..16 {
                let args = match i {
                    0 => [0; 6],
                    1 => [u64::MAX; 6],
                    2 => [1 << 63; 6],
                    _ => std::array::from_fn(|_| next()),
                };
                let [a, b, c, d, e, g] = args;
                assert_eq!(f(a, b, c, d, e, g), eval(&p, args), "{p:?} {stage:?} {n}");
            }
        }
    }
}

#[test]
fn pressure_scheduling_is_a_separate_control() {
    let mut p = vec![Arg(0), Arg(1)];
    for i in 0..32 {
        p.extend([Const(0xffff0000ffff0000 + i as u64), Xor(i % 2, 2 + i * 2)])
    }
    let mut root = 3;
    for i in 1..32 {
        p.push(Add(root, 3 + i * 2));
        root = p.len() - 1
    }
    let prepared = prepare(&p).unwrap();
    let baseline = prepared.run(Conventional, 0).unwrap();
    let control = prepared.run(Control, 4096).unwrap();
    let full = prepared.run(Global, 4096).unwrap();
    assert!(control.compilation.bytes.len() < baseline.compilation.bytes.len());
    assert_eq!(control.work.count(Kind::Residual), 0);
    assert!(full.compilation.bytes.len() <= control.compilation.bytes.len());
}
