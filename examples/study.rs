//! Frozen workload generator. Emit raw repeated stage timings, a portable
//! instruction listing for the external compilers, or one assembly batch.
use psrs::{
    function as cfg,
    wide::{
        compile_ssa,
        regions::{prepare, Stage::*},
        Ssa::{self, *},
    },
};
use std::{fmt::Write, hint::black_box, time::Instant};
const BUDGET: usize = 4096;
const REPS: usize = 5;
fn next(s: &mut u64) -> u64 {
    *s = s
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *s ^ (*s >> 27)
}
fn program(family: &str, seed: u64) -> Vec<Ssa> {
    let mut state = seed;
    let mut rand = || next(&mut state);
    let mut p = vec![Arg(0), Arg(1), Arg(2), Mul(0, 1)];
    let a = rand() % 109 + 3;
    let b = rand() % 120 + 2;
    let k = rand() % 45 + 15;
    match family {
        "common_shift" => p.extend([
            Const(a << k),
            Mul(3, 4),
            Const(b << k),
            Mul(2, 6),
            Add(5, 7),
            Xor(8, 3),
        ]),
        "odd_factor" => p.extend([
            Const(a | 1),
            Mul(3, 4),
            Const((a | 1) * b),
            Add(5, 6),
            Xor(7, 2),
        ]),
        "masked" => p.extend([
            Const(rand()),
            Mul(3, 4),
            Const(rand()),
            Add(5, 6),
            Const((1 << k) - 1),
            And(7, 8),
            Xor(9, 2),
        ]),
        "routes" => p.extend([
            Const(rand()),
            Xor(3, 4),
            Const(rand()),
            Or(5, 6),
            Const(rand()),
            And(7, 8),
            Add(9, 2),
        ]),
        "pressure" => {
            for i in 0..20 {
                let n = p.len();
                p.extend([Const(rand()), Xor(i % 3, n)]);
            }
            let mut x = 5;
            for i in 1..20 {
                p.push(Add(x, 5 + i * 2));
                x = p.len() - 1;
            }
        }
        "random_dag" => {
            for _ in 0..32 {
                let n = p.len();
                let x = rand() as usize % n;
                let y = rand() as usize % n;
                p.push(match rand() % 7 {
                    0 => Const(rand()),
                    1 => Add(x, y),
                    2 => Sub(x, y),
                    3 => Mul(x, y),
                    4 => And(x, y),
                    5 => Or(x, y),
                    _ => Xor(x, y),
                });
            }
        }
        // Integer luminance numerator, BT.601 fixed-point approximation.
        "luma" => p.extend([
            Const(77),
            Mul(0, 4),
            Const(150),
            Mul(1, 6),
            Const(29),
            Mul(2, 8),
            Add(5, 7),
            Add(10, 9),
            Const(128),
            Add(11, 12),
        ]),
        _ => unreachable!(),
    }
    p
}
fn function(name: &str) -> cfg::Function {
    use cfg::{
        Bin::*,
        Block, Cond, Edge,
        Exit::*,
        Inst::*,
        Type::{Ptr, I64 as W},
    };
    let edge = |block, args: &[usize]| Edge {
        block,
        args: args.to_vec(),
    };
    let block = |params: &[cfg::Type], body, exit| Block {
        params: params.to_vec(),
        body,
        exit,
    };
    let blocks = match name {
        "sum" => vec![
            block(&[Ptr, W, W], vec![], Jump(edge(1, &[0, 1, 2]))),
            block(
                &[Ptr, W, W],
                vec![I64(0), Compare(Cond::Eq, 1, 3)],
                Branch {
                    condition: 4,
                    yes: edge(3, &[2]),
                    no: edge(2, &[0, 1, 2]),
                },
            ),
            block(
                &[Ptr, W, W],
                vec![
                    Load {
                        base: 0,
                        disp: 0,
                        ty: W,
                    },
                    Binary(Add, 2, 3),
                    I64(8),
                    Offset { base: 0, bytes: 5 },
                    I64(1),
                    Binary(Sub, 1, 7),
                ],
                Jump(edge(1, &[6, 8, 4])),
            ),
            block(&[W], vec![], Return(0)),
        ],
        // Unit-stride reduction adapted from Netlib DDOT to modular u64.
        "dot" => vec![
            block(&[Ptr, W, Ptr], vec![I64(0)], Jump(edge(1, &[0, 1, 2, 3]))),
            block(
                &[Ptr, W, Ptr, W],
                vec![I64(0), Compare(Cond::Eq, 1, 4)],
                Branch {
                    condition: 5,
                    yes: edge(3, &[3]),
                    no: edge(2, &[0, 1, 2, 3]),
                },
            ),
            block(
                &[Ptr, W, Ptr, W],
                vec![
                    Load {
                        base: 0,
                        disp: 0,
                        ty: W,
                    },
                    Load {
                        base: 2,
                        disp: 0,
                        ty: W,
                    },
                    Binary(Mul, 4, 5),
                    Binary(Add, 3, 6),
                    I64(8),
                    Offset { base: 0, bytes: 8 },
                    Offset { base: 2, bytes: 8 },
                    I64(1),
                    Binary(Sub, 1, 11),
                ],
                Jump(edge(1, &[9, 12, 10, 7])),
            ),
            block(&[W], vec![], Return(0)),
        ],
        // musl wcslen scanning semantics with an explicit element counter.
        "wcslen" => vec![
            block(&[Ptr, W, W], vec![I64(0)], Jump(edge(1, &[0, 3]))),
            block(
                &[Ptr, W],
                vec![
                    Load {
                        base: 0,
                        disp: 0,
                        ty: cfg::Type::I32,
                    },
                    I32(0),
                    Compare(Cond::Eq, 2, 3),
                ],
                Branch {
                    condition: 4,
                    yes: edge(3, &[1]),
                    no: edge(2, &[0, 1]),
                },
            ),
            block(
                &[Ptr, W],
                vec![
                    I64(4),
                    Offset { base: 0, bytes: 2 },
                    I64(1),
                    Binary(Add, 1, 4),
                ],
                Jump(edge(1, &[3, 5])),
            ),
            block(&[W], vec![], Return(0)),
        ],
        "distance" => vec![
            block(
                &[W, W, W],
                vec![Compare(Cond::UnsignedLess, 0, 1)],
                Branch {
                    condition: 3,
                    yes: edge(2, &[0, 1]),
                    no: edge(1, &[0, 1]),
                },
            ),
            block(&[W, W], vec![Binary(Sub, 0, 1)], Return(2)),
            block(&[W, W], vec![Binary(Sub, 1, 0)], Return(2)),
        ],
        _ => unreachable!(),
    };
    cfg::Function { blocks, result: W }
}
fn listing(p: &[Ssa]) -> String {
    let mut s = String::new();
    for &v in p {
        match v {
            Arg(i) => write!(s, "a{i};").unwrap(),
            Const(c) => write!(s, "c{c};").unwrap(),
            Add(a, b) | Sub(a, b) | Mul(a, b) | And(a, b) | Or(a, b) | Xor(a, b) => {
                let op = match v {
                    Add(..) => '+',
                    Sub(..) => '-',
                    Mul(..) => '*',
                    And(..) => '&',
                    Or(..) => '|',
                    _ => '^',
                };
                write!(s, "{op}{a}:{b};").unwrap()
            }
        }
    }
    s
}
fn assembly(id: usize, bytes: &[u8]) {
    let mut data = String::new();
    for &b in bytes {
        write!(data, "{b},").unwrap()
    }
    data.pop();
    println!(".globl f{id}\n.type f{id},@function\nf{id}:\n.byte {data}\n.size f{id},.-f{id}");
}
fn main() {
    let mut args = std::env::args().skip(1);
    let batch = args.next().as_deref() == Some("asm");
    let seed: u64 = args
        .next()
        .unwrap_or_else(|| "818316957".into())
        .parse()
        .unwrap();
    if batch {
        println!(".text")
    } else {
        println!("id,family,seed,stage,rep,bytes,work,exhausted,total_ns,optimization_ns,listing")
    }
    let mut id = 0;
    for name in [
        "common_shift",
        "odd_factor",
        "masked",
        "routes",
        "random_dag",
        "pressure",
        "luma",
    ] {
        for j in 0..if name == "luma" { 1 } else { 32 } {
            let s = seed.wrapping_add(j);
            let p = program(name, s);
            if batch {
                let code = prepare(&p)
                    .unwrap()
                    .run(Global, BUDGET)
                    .unwrap()
                    .compilation
                    .bytes;
                assembly(id, &code);
            } else {
                let ir = listing(&p);
                for rep in 0..REPS {
                    let t = Instant::now();
                    let baseline = compile_ssa(black_box(&p)).unwrap();
                    let time = t.elapsed().as_nanos();
                    println!(
                        "{id},{name},{s},Baseline,{rep},{},0,0,{time},,{}",
                        black_box(baseline).len(),
                        if rep == 0 { &ir } else { "" }
                    );
                    let stages = [Conventional, Control, Constructive, Search, Mixed, Global];
                    for i in 0..stages.len() {
                        let stage = stages[(i + rep) % stages.len()];
                        let t = Instant::now();
                        let prep = prepare(black_box(&p)).unwrap();
                        let start = Instant::now();
                        let r = black_box(prep.run(stage, BUDGET).unwrap());
                        let opt = start.elapsed().as_nanos();
                        let time = t.elapsed().as_nanos();
                        println!(
                            "{id},{name},{s},{stage:?},{rep},{},{},{},{time},{opt},",
                            r.compilation.bytes.len(),
                            r.work.used(),
                            u8::from(r.work.exhausted())
                        );
                    }
                }
            }
            id += 1;
        }
    }
    for name in ["sum", "distance", "dot", "wcslen"] {
        let f = function(name);
        if batch {
            assembly(id, &cfg::optimize(&f, BUDGET).unwrap().code.bytes)
        } else {
            for rep in 0..REPS {
                for stage in ["Baseline", "Conventional", "Global"] {
                    let t = Instant::now();
                    let (bytes, work, exhausted) = if stage == "Baseline" {
                        (cfg::compile(black_box(&f)).unwrap().bytes, 0, 0)
                    } else {
                        let n = if stage == "Global" { BUDGET } else { 0 };
                        let r = cfg::optimize(black_box(&f), n).unwrap();
                        (
                            r.code.bytes,
                            r.work.used(),
                            u8::from(n != 0 && r.work.exhausted()),
                        )
                    };
                    let time = t.elapsed().as_nanos();
                    println!(
                        "{id},{name},0,{stage},{rep},{},{work},{exhausted},{time},,",
                        black_box(bytes).len()
                    );
                }
            }
        }
        id += 1;
    }
    if batch {
        println!(".section .note.GNU-stack,\"\",@progbits")
    }
}
