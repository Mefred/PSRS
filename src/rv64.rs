//! Restricted little-endian RV64I+C. Unary modular affine leaf functions.
//! a0 is both argument and result, a1 is scratch. No M extension required.
use crate::{
    semantic::Linear,
    work::{Kind::*, Outcome, Work},
    Affine,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compiled {
    pub bytes: Vec<u8>,
    pub baseline_bytes: usize,
    pub work: Work,
    pub outcome: Outcome,
}

#[derive(Clone, Copy)]
enum Op {
    Load(u8, i16),
    Addi(u8, i16),
    Shift(u8, u32),
    Save,
    Add,
    Neg,
}
const A: u8 = 10;
const B: u8 = 11;
impl Op {
    fn encode(self, bytes: &mut Vec<u8>) {
        let ci =
            |fun: u16, r: u8, k: u16| fun | ((k & 32) << 7) | ((r as u16) << 7) | ((k & 31) << 2);
        let short = match self {
            Self::Load(r, k) | Self::Addi(r, k) if (-32..=31).contains(&k) => ci(
                if matches!(self, Self::Load(..)) {
                    0x4001
                } else {
                    1
                },
                r,
                k as u16,
            ),
            Self::Load(r, k) | Self::Addi(r, k) => {
                let rs = if matches!(self, Self::Load(..)) {
                    0
                } else {
                    r as u32
                };
                let word = ((k as u32) << 20) | (rs << 15) | ((r as u32) << 7) | 0x13;
                bytes.extend(word.to_le_bytes());
                return;
            }
            Self::Shift(r, k) => ci(2, r, k as u16),
            Self::Save => 0x85aa, // c.mv a1,a0
            Self::Add => 0x952e,  // c.add a0,a1
            Self::Neg => {
                bytes.extend(0x40a00533u32.to_le_bytes());
                return;
            }
        };
        bytes.extend(short.to_le_bytes())
    }
}
struct Builder<'a> {
    bytes: Vec<u8>,
    state: [Affine; 2],
    work: &'a mut Work,
}
impl Builder<'_> {
    fn emit(&mut self, op: Op) -> Option<()> {
        if !self.work.take(Lower, 1) || !self.work.take(Verify, 1) {
            return None;
        }
        op.encode(&mut self.bytes);
        let ix = |r: u8| (r - A) as usize;
        let [x, y] = self.state;
        match op {
            Op::Load(r, k) => self.state[ix(r)] = Affine { a: 0, b: k as u64 },
            Op::Addi(r, k) => self.state[ix(r)].b = self.state[ix(r)].b.wrapping_add(k as u64),
            Op::Shift(r, k) => {
                let v = &mut self.state[ix(r)];
                v.a <<= k;
                v.b <<= k;
            }
            Op::Save => self.state[1] = x,
            Op::Add => {
                self.state[0] = Affine {
                    a: x.a.wrapping_add(y.a),
                    b: x.b.wrapping_add(y.b),
                }
            }
            Op::Neg => {
                self.state[0] = Affine {
                    a: x.a.wrapping_neg(),
                    b: x.b.wrapping_neg(),
                }
            }
        }
        Some(())
    }
    /// Balanced base 2^12, with a signed 12-bit low digit. The i128
    /// intermediate avoids overflow for i64::MAX with a negative digit.
    fn constant(&mut self, r: u8, v: i64) -> Option<()> {
        if !self.work.take(Generate, 1) {
            return None;
        }
        if (-2048..=2047).contains(&v) {
            return self.emit(Op::Load(r, v as i16));
        }
        let low = ((v << 52) >> 52) as i16;
        self.constant(r, ((v as i128 - low as i128) >> 12) as i64)?;
        self.emit(Op::Shift(r, 12))?;
        if low != 0 {
            self.emit(Op::Addi(r, low))?
        }
        Some(())
    }
    fn scale(&mut self, k: u64) -> Option<()> {
        if !self.work.take(Generate, 1) {
            return None;
        }
        match k {
            0 => return self.emit(Op::Load(A, 0)),
            1 => return Some(()),
            u64::MAX => return self.emit(Op::Neg),
            _ if k.is_power_of_two() => return self.emit(Op::Shift(A, k.trailing_zeros())),
            _ => {}
        }
        let magnitude = (k as i64).unsigned_abs();
        if magnitude.is_power_of_two() {
            self.emit(Op::Shift(A, magnitude.trailing_zeros()))?;
        } else {
            self.emit(Op::Save)?;
            let mut prev = 63 - magnitude.leading_zeros();
            let mut bits = magnitude ^ (1 << prev);
            while bits != 0 {
                if !self.work.take(Generate, 1) {
                    return None;
                }
                let pos = 63 - bits.leading_zeros();
                self.emit(Op::Shift(A, prev - pos))?;
                self.emit(Op::Add)?;
                bits ^= 1 << pos;
                prev = pos;
            }
            if prev != 0 {
                self.emit(Op::Shift(A, prev))?
            }
        }
        if (k as i64) < 0 {
            self.emit(Op::Neg)?
        }
        Some(())
    }
}
fn lower(g: Affine, suffix: u64, target: Affine, work: &mut Work) -> Option<Vec<u8>> {
    let mut b = Builder {
        bytes: Vec::new(),
        state: [Affine { a: 1, b: 0 }, Affine { a: 0, b: 0 }],
        work,
    };
    if g.a == 0 {
        b.constant(A, g.b as i64)?
    } else {
        b.scale(g.a)?;
        if g.b != 0 {
            if (-2048..=2047).contains(&(g.b as i64)) {
                b.emit(Op::Addi(A, g.b as i16))?
            } else {
                b.constant(B, g.b as i64)?;
                b.emit(Op::Add)?
            }
        }
    }
    b.scale(suffix)?;
    if !b.work.take(Verify, 1) {
        return None;
    }
    assert_eq!(b.state[0], target);
    b.bytes.extend([0x82, 0x80]); // c.jr ra
    Some(b.bytes)
}
pub fn compile(f: Affine, budget: usize) -> Compiled {
    let mut bytes = lower(f, 1, f, &mut Work::new(usize::MAX)).unwrap();
    let baseline_bytes = bytes.len();
    let mut work = Work::new(budget);
    if work.take(Expand, 1) {
        let l = Linear::leaf(0)
            .scale(f.a)
            .plus(Linear::constant(f.b))
            .unwrap();
        // Derive a non-injective final shift, then try factoring the
        // entire coefficient. Both use the same congruence solver as x86.
        let factors = [1u64 << l.common_shift(), f.a, u64::MAX];
        for (i, &s) in factors.iter().enumerate() {
            if !work.take(Generate, 1) {
                break;
            }
            if s <= 1 || factors[..i].contains(&s) {
                continue;
            }
            let Some(g) = l.residual(64, s, &mut work) else {
                continue;
            };
            let Some(p) = lower(
                Affine {
                    a: g.k[0],
                    b: g.k[2],
                },
                s,
                f,
                &mut work,
            ) else {
                break;
            };
            if p.len() < bytes.len() {
                bytes = p
            }
        }
    }
    let outcome = if work.exhausted() {
        Outcome::Exhausted
    } else {
        Outcome::Heuristic
    };
    Compiled {
        bytes,
        baseline_bytes,
        work,
        outcome,
    }
}
