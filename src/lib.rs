//! Initial affine residual algebra. No external dependencies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Congruence {
    /// All solutions are base + k * 2^fixed_bits modulo 2^width.
    pub base: u64,
    pub fixed_bits: u32,
}
fn mask(w: u32) -> u64 {
    if w == 64 { u64::MAX } else { (1u64 << w) - 1 }
}
/// Solve s*z = a modulo 2^width, retaining every preimage.
pub fn preimage(width: u32, s: u64, a: u64) -> Option<Congruence> {
    assert!((1..=64).contains(&width));
    let s = s & mask(width);
    let a = a & mask(width);
    let t = s.trailing_zeros().min(width);
    if a & mask(t) != 0 { return None; }
    let n = width - t;
    if n == 0 { return Some(Congruence { base: 0, fixed_bits: 0 }); }
    let odd = s >> t;
    // Newton lifting: each iteration doubles the number of correct bits.
    let mut inv = 1u64;
    for _ in 0..6 {
        inv = inv.wrapping_mul(2u64.wrapping_sub(odd.wrapping_mul(inv)));
    }
    Some(Congruence { base: (a >> t).wrapping_mul(inv) & mask(n), fixed_bits: n })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Affine { pub a: u64, pub b: u64 }
impl Affine {
    pub fn project(self, width: u32) -> Self {
        assert!((1..=64).contains(&width));
        Self { a: self.a & mask(width), b: self.b & mask(width) }
    }
    pub fn residual(self, width: u32, step: Self) -> Option<(Congruence, Congruence)> {
        Some((preimage(width, step.a, self.a)?, preimage(width, step.a, self.b.wrapping_sub(step.b))?))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exhaustive_small_preimages() {
        for w in 1..=6 {
            let m = 1u64 << w;
            for s in 0..m {
                for a in 0..m {
                    let r = preimage(w,s,a);
                    for z in 0..m {
                        let predicted = r.is_some_and(|r| z & mask(r.fixed_bits) == r.base);
                        assert_eq!(predicted, s*z % m == a, "w={w} s={s} a={a} z={z}");
                    }
                }
            }
        }
    }
    #[test]
    fn full_width() {
        assert_eq!(preimage(64, 0, 0), Some(Congruence { base: 0, fixed_bits: 0 }));
        assert_eq!(preimage(64, 4, 3), None);
        let r = preimage(64, 3, u64::MAX).unwrap();
        assert_eq!(r.base.wrapping_mul(3), u64::MAX);
        assert_eq!(r.fixed_bits, 64);
    }
    #[test]
    fn affine_projection_and_residual() {
        assert_eq!(Affine { a:257,b:256 }.project(8), Affine { a:1,b:0 });
        let (a,b) = Affine { a:10,b:7 }.residual(8, Affine { a:5,b:7 }).unwrap();
        assert_eq!((a.base,b.base),(2,0));
    }
}

pub mod synthesis;

pub mod routing;

pub mod bridge;

pub mod mixed;

pub mod abi;

pub mod multi;

pub mod register;

pub mod region;
