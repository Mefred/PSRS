use psrs::function::{Bin::*, Exit::*, Inst::*, *};
use Type::{Bool, Ptr};
const W: Type = Type::I64;
const D: Type = Type::I32;
fn edge(block: usize, args: &[Id]) -> Edge {
    Edge {
        block,
        args: args.to_vec(),
    }
}
fn block(params: &[Type], body: Vec<Inst>, exit: Exit) -> Block {
    Block {
        params: params.to_vec(),
        body,
        exit,
    }
}
fn fun(blocks: Vec<Block>) -> Function {
    Function { blocks, result: W }
}

#[test]
fn validate_every_block_and_reference() {
    let bad = |blocks, e| assert_eq!(compile(&fun(blocks)).unwrap_err(), e);
    bad(vec![], Error::Empty);
    bad(
        vec![block(&[W], vec![Binary(Add, 0, 1)], Return(0))],
        Error::InvalidRef,
    );
    bad(
        vec![block(&[W], vec![I32(4), Binary(Sub, 0, 1)], Return(2))],
        Error::InvalidType,
    );
    bad(
        vec![block(&[W], vec![], Jump(edge(1, &[0])))],
        Error::InvalidEdge,
    );
    bad(
        vec![block(&[W], vec![], Jump(edge(0, &[])))],
        Error::InvalidEdge,
    );
    bad(
        vec![
            block(&[W], vec![], Jump(edge(1, &[0]))),
            block(&[Ptr], vec![I64(0)], Return(1)),
        ],
        Error::InvalidType,
    );
    bad(
        vec![
            block(&[W], vec![], Return(0)),
            block(
                &[Ptr],
                vec![Load {
                    base: 0,
                    disp: 0,
                    ty: Bool,
                }],
                Return(1),
            ),
        ],
        Error::InvalidType,
    );
    bad(
        vec![block(
            &[Ptr, W],
            vec![Store {
                base: 0,
                disp: 0,
                value: 1,
            }],
            Return(2),
        )],
        Error::InvalidRef,
    );
    bad(
        vec![block(
            &[W],
            vec![Call {
                address: 1,
                args: vec![0; 7],
            }],
            Return(1),
        )],
        Error::InvalidCall,
    );
    bad(
        vec![block(
            &[W],
            vec![Call {
                address: 0,
                args: vec![],
            }],
            Return(1),
        )],
        Error::InvalidCall,
    );
    bad(
        vec![block(
            &[W],
            vec![],
            Branch {
                condition: 0,
                yes: edge(0, &[0]),
                no: edge(0, &[0]),
            },
        )],
        Error::InvalidType,
    );
    bad(
        vec![block(
            &[W],
            vec![Load {
                base: 0,
                disp: 0,
                ty: W,
            }],
            Return(1),
        )],
        Error::InvalidType,
    );
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod common;
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod native {
    use super::*;
    use common::Native;
    #[test]
    fn loop_phi_parallel_cycles() {
        let f = fun(vec![
            block(
                &[W, W, W],
                vec![I64(0), Compare(Cond::Eq, 2, 3)],
                Branch {
                    condition: 4,
                    yes: edge(2, &[0]),
                    no: edge(1, &[0, 1, 2]),
                },
            ),
            block(
                &[W, W, W],
                vec![I64(1), Binary(Sub, 2, 3)],
                Jump(edge(0, &[1, 0, 4])),
            ),
            block(&[W], vec![], Return(0)),
        ]);
        let code = compile(&f).unwrap();
        assert_eq!(code.frame_bytes, 0);
        assert!(code.short_branches >= 2);
        let m = Native::new(&code.bytes);
        let call: extern "C" fn(u64, u64, u64) -> u64 = unsafe { std::mem::transmute(m.0) };
        for n in 0..100 {
            assert_eq!(call(17, 89, n), if n % 2 == 0 { 17 } else { 89 })
        }
    }

    #[test]
    fn memory_loop_and_aliases() {
        let f = fun(vec![
            block(&[Ptr, W], vec![I64(0)], Jump(edge(1, &[0, 1, 2]))),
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
        ]);
        let m = Native::new(&compile(&f).unwrap().bytes);
        let call: extern "C" fn(*const u64, u64) -> u64 = unsafe { std::mem::transmute(m.0) };
        let words: Vec<u64> = (0u64..256)
            .map(|x| x.wrapping_mul(0xabcdef1234567890))
            .collect();
        for n in 0..=words.len() {
            assert_eq!(
                call(words.as_ptr(), n as u64),
                words[..n].iter().copied().fold(0, u64::wrapping_add)
            );
        }
        let f = fun(vec![block(
            &[Ptr, Ptr, W],
            vec![
                Store {
                    base: 0,
                    disp: 128,
                    value: 2,
                },
                Truncate(2),
                Store {
                    base: 1,
                    disp: -4,
                    value: 4,
                },
                Load {
                    base: 0,
                    disp: 128,
                    ty: W,
                },
            ],
            Return(6),
        )]);
        let m = Native::new(&compile(&f).unwrap().bytes);
        let call: extern "C" fn(*mut u8, *mut u8, u64) -> u64 = unsafe { std::mem::transmute(m.0) };
        for i in 122..141 {
            let mut bytes = [0u8; 160];
            let mut expected = bytes;
            let k = 0xabcdef01fedcba98u64;
            expected[128..136].copy_from_slice(&k.to_le_bytes());
            expected[i..i + 4].copy_from_slice(&(k as u32).to_le_bytes());
            let v = call(bytes.as_mut_ptr(), bytes[i + 4..].as_mut_ptr(), k);
            assert_eq!(bytes, expected);
            assert_eq!(
                v,
                u64::from_le_bytes(expected[128..136].try_into().unwrap())
            );
        }
    }

    #[test]
    fn long_edges_and_materialized_flags() {
        for cond in [Cond::Less, Cond::UnsignedLess, Cond::Eq, Cond::Ne] {
            let f = fun(vec![
                block(
                    &[W, W],
                    vec![
                        Truncate(0),
                        Truncate(1),
                        Compare(cond, 2, 3),
                        Binary(Mul, 0, 1),
                    ],
                    Branch {
                        condition: 4,
                        yes: edge(2, &[2]),
                        no: edge(1, &[3]),
                    },
                ),
                block(
                    &[D],
                    {
                        let mut p = vec![Extend {
                            value: 0,
                            signed: false,
                        }];
                        p.extend(vec![I64(0x1234567889abcdef); 32]);
                        p
                    },
                    Return(1),
                ),
                block(
                    &[D],
                    vec![Extend {
                        value: 0,
                        signed: true,
                    }],
                    Return(1),
                ),
            ]);
            let code = compile(&f).unwrap();
            assert!(code.long_branches > 0);
            let m = Native::new(&code.bytes);
            let call: extern "C" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(m.0) };
            for a in [0u32, 1, u32::MAX, 0x80000000] {
                for b in [0u32, 2, u32::MAX, 0x7fffffff] {
                    let yes = match cond {
                        Cond::Less => (a as i32) < b as i32,
                        Cond::UnsignedLess => a < b,
                        Cond::Eq => a == b,
                        Cond::Ne => a != b,
                    };
                    assert_eq!(
                        call(a as u64 | 1 << 52, b as u64),
                        if yes {
                            a as i32 as i64 as u64
                        } else {
                            b as u64
                        }
                    );
                }
            }
        }
    }

    #[test]
    fn call_alignment_and_live_through() {
        // Read entry RSP mod 16, clobber a caller-saved register.
        let check = Native::new(&[0x48, 0x89, 0xe0, 0x83, 0xe0, 15, 0x31, 0xff, 0xc3]);
        extern "C" fn combine(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64) -> u64 {
            a ^ b.rotate_left(8)
                ^ c.rotate_left(16)
                ^ d.rotate_left(24)
                ^ e.rotate_left(32)
                ^ f.rotate_left(40)
        }
        let mut p = vec![
            Call {
                address: check.0 as u64,
                args: vec![],
            },
            Call {
                address: combine as *const () as u64,
                args: vec![1, 2, 0, 5, 3, 4],
            },
            Binary(Add, 7, 6),
        ];
        for x in 0..6 {
            p.push(Binary(Add, 5 + p.len(), x))
        }
        let f = fun(vec![block(&[W; 6], p, Return(14))]);
        let code = compile(&f).unwrap();
        assert_eq!(code.frame_bytes % 16, 8);
        let m = Native::new(&code.bytes);
        let call: extern "C" fn(u64, u64, u64, u64, u64, u64) -> u64 =
            unsafe { std::mem::transmute(m.0) };
        for x in [1, 0, 1 << 63, u64::MAX] {
            assert_eq!(
                call(x, 2, 3, 4, 5, 6),
                combine(2, 3, x, 6, 4, 5).wrapping_add(28).wrapping_add(x)
            );
        }
    }

    #[test]
    fn randomized_width_and_pressure() {
        let mut seed = 49u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed ^ (seed >> 31)
        };
        for narrow in [false, true] {
            for _ in 0..96 {
                let mut body = vec![];
                let mut values: Vec<_> = (0..6).map(|_| next()).collect();
                let args = values.clone();
                let mask = if narrow { u32::MAX as u64 } else { u64::MAX };
                for _ in 0..48 {
                    let k = next() & mask;
                    body.push(if narrow { I32(k as u32) } else { I64(k) });
                    values.push(k);
                }
                for i in 0..48 {
                    let x = next() as usize % values.len();
                    let y = i + 6;
                    let (a, b) = (values[x], values[y]);
                    let (op, v) = match next() % 6 {
                        0 => (Add, a.wrapping_add(b)),
                        1 => (Sub, a.wrapping_sub(b)),
                        2 => (Mul, a.wrapping_mul(b)),
                        3 => (And, a & b),
                        4 => (Or, a | b),
                        _ => (Xor, a ^ b),
                    };
                    body.push(Binary(op, x, y));
                    values.push(v & mask);
                }
                for i in 54..101 {
                    body.push(Binary(Add, i, values.len() - 1));
                    values.push(values[i].wrapping_add(*values.last().unwrap()) & mask);
                }
                if narrow {
                    body.push(Extend {
                        value: values.len() - 1,
                        signed: false,
                    })
                }
                let ret = body.len() + 5;
                let code = compile(&fun(vec![block(
                    &[if narrow { D } else { W }; 6],
                    body,
                    Return(ret),
                )]))
                .unwrap();
                assert!(code.frame_bytes > 127);
                let m = Native::new(&code.bytes);
                let call: extern "C" fn(u64, u64, u64, u64, u64, u64) -> u64 =
                    unsafe { std::mem::transmute(m.0) };
                assert_eq!(
                    call(args[0], args[1], args[2], args[3], args[4], args[5]),
                    *values.last().unwrap()
                );
            }
        }
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn residuals_across_blocks_and_effect_boundaries() {
    let f = fun(vec![
        block(
            &[Ptr, W, W],
            vec![
                Load {
                    base: 0,
                    disp: 0,
                    ty: W,
                },
                Binary(Mul, 3, 1),
                I64(0xabcdeffffffffff0),
                Binary(Xor, 4, 5),
                I64(0xabcdeffffffffff0),
                Binary(Xor, 6, 7),
                Store {
                    base: 0,
                    disp: 0,
                    value: 8,
                },
                Compare(Cond::UnsignedLess, 1, 2),
            ],
            Branch {
                condition: 10,
                yes: edge(1, &[8, 4, 2]),
                no: edge(2, &[8]),
            },
        ),
        block(
            &[W, W, W],
            vec![
                I64(0xdeadbeef00000001),
                Binary(Mul, 0, 3),
                I64(255),
                Binary(And, 4, 5),
                Binary(Add, 6, 1),
                Binary(Xor, 7, 2),
            ],
            Return(8),
        ),
        block(&[W], vec![], Return(0)),
    ]);
    let mut last = usize::MAX;
    for budget in [0, 1, 10, 100, 500, 1000, 2000, 10000, usize::MAX] {
        let r = optimize(&f, budget).unwrap();
        let code = &r.code.bytes;
        assert!(r.work.used() <= budget);
        assert!(code.len() <= last);
        last = code.len();
        if budget == usize::MAX {
            assert!(r.accepted >= 2);
            assert!(code.len() < r.conventional_bytes)
        }
        let m = common::Native::new(code);
        let call: extern "C" fn(*mut u64, u64, u64) -> u64 = unsafe { std::mem::transmute(m.0) };
        for a in [0, 1, 255, 1 << 63, u64::MAX] {
            for b in [0, 2, 0xffffffff, u64::MAX] {
                let mut x = 0x12345678abcdef01u64;
                let v = x.wrapping_mul(a);
                assert_eq!(
                    call(&mut x, a, b),
                    if a < b {
                        v.wrapping_add(v & 255) ^ b
                    } else {
                        v
                    }
                );
                assert_eq!(x, v);
            }
        }
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn immediate_widths_and_extended_registers() {
    for k in [
        0,
        1,
        u64::MAX,
        127,
        128,
        0x7fffffff,
        0x80000000,
        0xffffffff,
        0xffffffff80000000,
        0xffffffffffffff80,
        1 << 63,
    ] {
        for op in [Add, Sub, Mul, And, Or, Xor] {
            for narrow in [true, false] {
                let ty = if narrow { D } else { W };
                let literal = if narrow { I32(k as u32) } else { I64(k) };
                let mut ops = vec![literal, Binary(op, 5, 6)];
                if narrow {
                    ops.push(Extend {
                        value: 7,
                        signed: false,
                    });
                }
                let index = 5 + ops.len();
                let f = fun(vec![block(&[ty; 6], ops, Return(index))]);
                for code in [compile(&f).unwrap(), optimize(&f, 4096).unwrap().code] {
                    let m = common::Native::new(&code.bytes);
                    let call: extern "C" fn(u64, u64, u64, u64, u64, u64) -> u64 =
                        unsafe { std::mem::transmute(m.0) };
                    for x in [0u64, 1, 1 << 63, 0xdeadbeef87654321, u64::MAX] {
                        let expected = match op {
                            Add => x.wrapping_add(k),
                            Sub => x.wrapping_sub(k),
                            Mul => x.wrapping_mul(k),
                            And => x & k,
                            Or => x | k,
                            Xor => x ^ k,
                        };
                        assert_eq!(
                            call(0, 0, 0, 0, 0, x),
                            if narrow {
                                expected as u32 as u64
                            } else {
                                expected
                            }
                        );
                    }
                }
            }
        }
    }
}
