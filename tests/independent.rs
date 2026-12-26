//! Forward oracle on complete truth tables. No symbolic multiplication,
//! preimage solving, affine composition or optimizer cost model is used.
use psrs::{
    synthesis::{synth_with_memo, OPS},
    wide::{expression_report, Bit, Expression},
    work::{Kind, Outcome},
    Affine,
};
use std::collections::HashMap;
fn execute(bytes: &[u8], x: u8, mask: u8) -> u8 {
    let y = match bytes {
        [0x31, 0xc0] => 0,
        [0xf7, 0xd8] => x.wrapping_neg(),
        [0xf7, 0xd0] => !x,
        [0xd1, 0xe0] => x << 1,
        [0xc1, 0xe0, k] => x << k,
        [0x83, 0xc0, k] => x.wrapping_add(*k),
        [0x6b, 0xc0, k] => x.wrapping_mul(*k),
        [0xff, 0xc0] => x.wrapping_add(1),
        [0xff, 0xc8] => x.wrapping_sub(1),
        [0x8d, 4, sib] if sib & 63 == 0 => x.wrapping_add(x << (sib >> 6)),
        _ => panic!("unexpected instruction {bytes:x?}"),
    };
    y & mask
}
#[test]
fn bounded_truth_tables() {
    for w in 1..=6 {
        let mask = (1u8 << w) - 1;
        let id: Vec<_> = (0..=mask).collect();
        let mut levels = vec![vec![]; 10];
        levels[0].push((id.clone(), vec![]));
        let mut seen = HashMap::new();
        for cost in 0..levels.len() {
            for (table, path) in std::mem::take(&mut levels[cost]) {
                if seen.contains_key(&table) {
                    continue;
                }
                seen.insert(table.clone(), cost);
                // Deliberately make the incumbent suboptimal. Otherwise a solver
                // that never improves its input could pass this entire oracle.
                let mut baseline = path.clone();
                baseline.extend([psrs::synthesis::Op::Not; 2]);
                let result = synth_with_memo(w, baseline, 1_000_000, true);
                assert_eq!(result.outcome, Outcome::Optimal);
                let mut actual = id.clone();
                let mut size = 0;
                for op in result.best {
                    let code = op.bytes();
                    size += code.len();
                    for x in &mut actual {
                        *x = execute(&code, *x, mask)
                    }
                }
                assert_eq!(table, actual);
                assert_eq!(size, cost);
                for &op in OPS {
                    let bytes = op.bytes();
                    let n = cost + bytes.len();
                    if n >= levels.len() {
                        continue;
                    }
                    let t = table.iter().map(|&x| execute(&bytes, x, mask)).collect();
                    let mut q = path.clone();
                    q.push(op);
                    levels[n].push((t, q))
                }
            }
        }
    }
}
#[test]
fn nested_expression_exhaustion() {
    let d = std::array::from_fn(|i| Bit::Input(((7 - i / 8) * 8 + i % 8) as u8, true));
    let f = Affine {
        a: 3 << 40,
        b: 7 << 40,
    };
    for e in [
        Expression::Routing(d),
        Expression::Mixed(f, d),
        Expression::Affine(f),
    ] {
        let mut last = usize::MAX;
        for n in [0, 1, 32, 64, 100, 512, 1024, 4096, 500000, usize::MAX] {
            let r = expression_report(&e, n).unwrap();
            assert_eq!(r, expression_report(&e, n).unwrap());
            assert!(r.work.used() <= n);
            assert_eq!(r.outcome == Outcome::Exhausted, r.work.exhausted());
            assert!(r.compilation.bytes.len() <= last);
            last = r.compilation.bytes.len();
            if n == usize::MAX {
                assert!(r.work.count(Kind::Verify) > 0);
                assert_eq!(r.outcome, Outcome::Heuristic);
            }
        }
    }
}

#[test]
fn register_search_cannot_replenish_a_failed_reservation() {
    use psrs::register::{optimize_metered, Op::*, RegionContract};
    use psrs::work::Work;
    let mut meter = Work::new(9);
    let pair = [Mul(0, 7), Mul(0, 11)];
    let mut c = RegionContract {
        live_out: [true; 5],
        flags_live: false,
    };
    optimize_metered(&pair, c, &mut meter).unwrap();
    assert!(meter.exhausted());
    let saved = meter.clone();
    c.live_out = [true, false, false, false, false];
    let q = optimize_metered(&pair, c, &mut meter).unwrap();
    assert_eq!(meter, saved);
    assert_eq!(q.len(), 2);
    // A large region neither expands the grammar at zero budget nor
    // permits an unbounded native recursion depth.
    let p = vec![Add(0, 1); 100000];
    for n in [0, 10000] {
        let mut w = Work::new(n);
        let _ = optimize_metered(&p, c, &mut w).unwrap();
        assert!(w.used() <= n);
    }
}

#[test]
fn legacy_domain_budgets_and_invalid_operands() {
    use psrs::{mixed as m, multi, routing as r, synthesis as a};
    let identity = r::identity();
    let mut invalid = identity;
    invalid[3] = r::Bit::Input(32, false);
    assert!(r::residual(&invalid, &identity).is_none());
    assert!(r::residual(&identity, &invalid).is_none());
    let demand = m::Demand::Affine(32, Affine { a: 3, b: 1 });
    assert!(m::synth(demand, vec![m::Op::Affine(a::Op::LeaDisp(64, 1))], 1).is_none());
    for n in [0, 1, 2, 9, 32, 100, 512, 2048, 10000] {
        let (_, w) = m::compile_metered(
            demand,
            vec![m::Op::Affine(a::Op::Mul(3)), m::Op::Affine(a::Op::Inc)],
            n,
        )
        .unwrap();
        assert!(w.used() <= n);
        let (_, work) = multi::synth_metered(
            multi::Affine2 {
                x: 397,
                y: 101,
                c: 7,
            },
            n,
        );
        assert!(work.used() <= n);
        let q = r::synth(vec![r::Op::Shl(1), r::Op::Shr(1)], u32::MAX, n);
        assert!(q.work.used() <= n);
        assert_eq!(q.work.exhausted(), q.incomplete);
    }
}
