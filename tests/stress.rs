//! Differential coverage shared by both full-width lowering paths.
#![cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod common;

#[test]
fn cross_backend_random_dags() {
    use f::{Bin, Inst, Type};
    use psrs::{function as f, wide as w};
    use w::Ssa::*;

    let mut seed = 0x7321_5edb_ed3d_a341u64;
    let mut next = || {
        seed = seed.wrapping_mul(0x5851f42d4c957f2d).wrapping_add(1);
        seed ^ (seed >> 25)
    };
    for seq in 0..8192 {
        let mut s: Vec<_> = (0..6).map(Arg).collect();
        let mut p = vec![];
        let mut values: Vec<u64> = (0..6).map(|_| next()).collect();
        for i in 6..(25 + next() as usize % 80) {
            let a = next() as usize % i;
            let b = if next() % 2 == 0 {
                i - 1
            } else {
                next() as usize % i
            };
            let (x, y) = (values[a], values[b]);
            let t = match next() % 9 {
                0 => (Add(a, b), Inst::Binary(Bin::Add, a, b), x.wrapping_add(y)),
                1 => (Sub(a, b), Inst::Binary(Bin::Sub, a, b), x.wrapping_sub(y)),
                2 => (Mul(a, b), Inst::Binary(Bin::Mul, a, b), x.wrapping_mul(y)),
                3 => (And(a, b), Inst::Binary(Bin::And, a, b), x & y),
                4 => (Or(a, b), Inst::Binary(Bin::Or, a, b), x | y),
                5 => (Xor(a, b), Inst::Binary(Bin::Xor, a, b), x ^ y),
                _ => {
                    let k = match next() % 6 {
                        0 => 1u64 << (next() % 64),
                        1 => u64::MAX,
                        2 => next() as i8 as u64,
                        3 => next() as i32 as u64,
                        4 => 0,
                        _ => next(),
                    };
                    (Const(k), Inst::I64(k), k)
                }
            };
            s.push(t.0);
            p.push(t.1);
            values.push(t.2);
        }
        let root = values.len() - 1;
        let graph = f::Function {
            blocks: vec![f::Block {
                params: vec![Type::I64; 6],
                body: p,
                exit: f::Exit::Return(root),
            }],
            result: Type::I64,
        };
        let budget = next() as usize % 16000;
        for (stage, code) in [
            w::compile_ssa(&s).unwrap(),
            w::optimize_ssa(&s, budget).unwrap().bytes,
            f::compile(&graph).unwrap().bytes,
            f::optimize(&graph, budget).unwrap().code.bytes,
        ]
        .into_iter()
        .enumerate()
        {
            let m = common::Native::new(&code);
            let run: extern "C" fn(u64, u64, u64, u64, u64, u64) -> u64 =
                unsafe { std::mem::transmute(m.0) };
            let result = run(
                values[0], values[1], values[2], values[3], values[4], values[5],
            );
            assert_eq!(
                result, values[root],
                "case {seq} stage {stage} budget {budget} {s:?}"
            );
        }
    }
}

#[test]
fn loop_phi_permutations_and_fanout() {
    use psrs::function::{Bin::*, Exit::*, Inst::*, *};

    let mut seed = 137957217u64;
    let mut rand = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        seed ^ (seed >> 29)
    };
    let block = |n, body, exit| Block {
        params: vec![Type::I64; n],
        body,
        exit,
    };
    let edge = |block, args| Edge { block, args };
    for case in 0..2048 {
        let mut picks: Vec<usize> = (0..5).collect();
        for j in 0..5 {
            if case % 2 == 0 {
                picks.swap(j, rand() as usize % 5)
            } else {
                picks[j] = rand() as usize % 5
            }
        }
        let m = rand() | 1;
        let end = rand() as usize % 5;
        let mut args = picks.clone();
        args.push(7);
        let fun = Function {
            result: Type::I64,
            blocks: vec![
                block(
                    6,
                    vec![I64(0), Compare(Cond::Eq, 5, 6)],
                    Branch {
                        condition: 7,
                        yes: edge(2, vec![end]),
                        no: edge(1, (0..6).collect()),
                    },
                ),
                block(
                    6,
                    vec![I64(1), Binary(Sub, 5, 6), I64(m), Binary(Mul, 0, 8)],
                    Jump(edge(
                        0,
                        args.into_iter()
                            .map(|a| if a == 0 { 9 } else { a })
                            .collect(),
                    )),
                ),
                block(1, vec![], Return(0)),
            ],
        };
        let code = optimize(&fun, rand() as usize % 2048).unwrap().code;
        let native = common::Native::new(&code.bytes);
        let f: extern "C" fn(u64, u64, u64, u64, u64, u64) -> u64 =
            unsafe { std::mem::transmute(native.0) };
        let mut state: [u64; 5] = std::array::from_fn(|_| rand());
        let [a, b, c, d, e] = state;
        for n in 0..32 {
            assert_eq!(
                f(a, b, c, d, e, n),
                state[end],
                "case {case} step {n} {picks:?}"
            );
            state[0] = state[0].wrapping_mul(m);
            state = std::array::from_fn(|i| state[picks[i]]);
        }
    }
}
