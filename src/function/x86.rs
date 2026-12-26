use super::*;
const ABI: [u8; 6] = [7, 6, 2, 1, 8, 9];
const REGS: [u8; 7] = [7, 6, 2, 1, 8, 9, 10];
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Loc {
    Reg(u8),
    Slot(usize),
}
use Loc::*;
struct Allocation {
    places: Vec<Loc>,
    slots: usize,
    immediate: Vec<Option<i32>>,
}

/// Each edge explicitly names the live-ins. Reserve identical parameter
/// registers across blocks where possible. Values crossing a call go to
/// frame slots because every allocatable register is caller-saved.
fn allocate(b: &Block, info: &Info) -> Allocation {
    let n = info.types.len();
    let mut owners = [None; 7];
    // Attach a single-use literal to the consuming instruction. The same
    // decision controls lifetime allocation and actual emission. Do not
    // silently sign-extend a positive u64 above i32::MAX.
    let mut immediate = vec![None; n];
    let mut folded = vec![false; n];
    for (j, op) in b.body.iter().enumerate() {
        let x = match *op {
            Inst::Binary(_, _, x) | Inst::Compare(_, _, x) | Inst::Offset { bytes: x, .. } => x,
            _ => continue,
        };
        if x < b.params.len() || info.uses[x] != 1 {
            continue;
        }
        let k = match b.body[x - b.params.len()] {
            Inst::I32(c) => Some(c as i32),
            Inst::I64(c) => i32::try_from(c as i64).ok(),
            _ => None,
        };
        if k.is_some() {
            immediate[j + b.params.len()] = k;
            folded[x] = true;
        }
    }
    let mut places = Vec::with_capacity(n);
    let mut slots = 0;
    let mut free = Vec::new();
    let mut expires = vec![Vec::new(); n + 1];
    let mut calls = info.calls.iter().copied().peekable();
    for i in 0..n {
        if i != 0 {
            free.append(&mut expires[i - 1]);
        }
        while calls.peek().is_some_and(|&c| c <= i) {
            calls.next();
        }
        if folded[i] || info.types[i] == Type::Unit {
            // No register owner: this value can never be read as a location.
            places.push(Reg(0));
            continue;
        }
        let across = calls.peek().is_some_and(|&c| c < info.last[i]);
        let reg = if across {
            None
        } else if i < b.params.len() {
            Some(i)
        } else {
            for owner in &mut owners {
                if owner.is_some_and(|x: usize| info.last[x] < i) {
                    *owner = None;
                }
            }
            let reuse = match b.body[i - b.params.len()] {
                Inst::Binary(_, a, _) | Inst::Offset { base: a, .. } if info.last[a] == i => {
                    owners.iter().position(|o| *o == Some(a))
                }
                _ => None,
            };
            reuse.or_else(|| owners.iter().position(Option::is_none))
        };
        if let Some(k) = reg {
            owners[k] = Some(i);
            places.push(Reg(REGS[k]));
        } else {
            let slot = free.pop().unwrap_or_else(|| {
                slots += 1;
                slots - 1
            });
            expires[info.last[i].max(i)].push(slot);
            places.push(Slot(slot));
        }
    }
    Allocation {
        places,
        slots,
        immediate,
    }
}

fn rex(p: &mut Vec<u8>, wide: bool, r: u8, b: u8) {
    let prefix = 0x40 | ((wide as u8) << 3) | ((r >> 3) << 2) | (b >> 3);
    if prefix != 0x40 {
        p.push(prefix)
    }
}
fn rr(p: &mut Vec<u8>, op: &[u8], wide: bool, dst: u8, src: u8) {
    rex(p, wide, dst, src);
    p.extend(op);
    p.push(0xc0 | ((dst & 7) << 3) | (src & 7));
}
fn mem(p: &mut Vec<u8>, store: bool, wide: bool, reg: u8, base: u8, d: i32) {
    rex(p, wide, reg, base);
    p.push(if store { 0x89 } else { 0x8b });
    let mode = if d == 0 && base & 7 != 5 {
        0
    } else if i8::try_from(d).is_ok() {
        0x40
    } else {
        0x80
    };
    p.push(mode | ((reg & 7) << 3) | (base & 7));
    if base & 7 == 4 {
        p.push(0x24)
    }
    if mode == 0x40 {
        p.push(d as u8)
    } else if mode == 0x80 {
        p.extend(d.to_le_bytes())
    }
}
fn copy(p: &mut Vec<u8>, dst: Loc, src: Loc) {
    if dst == src {
        return;
    }
    match (dst, src) {
        (Reg(d), Reg(s)) => rr(p, &[0x8b], true, d, s),
        (Reg(d), Slot(s)) => mem(p, false, true, d, 4, (s * 8) as i32),
        (Slot(d), Reg(s)) => mem(p, true, true, s, 4, (d * 8) as i32),
        (Slot(_), Slot(_)) => {
            copy(p, Reg(0), src);
            copy(p, dst, Reg(0));
        }
    }
}
/// Parallel phi/call copies. Save a cycle's old destination once, including
/// fan-out. RAX remains free for stack-to-stack copies throughout.
fn parallel(p: &mut Vec<u8>, mut moves: Vec<(Loc, Loc)>) {
    moves.retain(|(d, s)| d != s);
    while !moves.is_empty() {
        if let Some(i) = moves
            .iter()
            .position(|(d, _)| moves.iter().all(|(_, s)| s != d))
        {
            let (d, s) = moves.swap_remove(i);
            copy(p, d, s);
        } else {
            let saved = moves[0].0;
            copy(p, Reg(11), saved);
            for (_, s) in &mut moves {
                if *s == saved {
                    *s = Reg(11)
                }
            }
        }
    }
}
fn reg(p: &mut Vec<u8>, src: Loc, scratch: u8) -> u8 {
    if let Reg(r) = src {
        r
    } else {
        copy(p, Reg(scratch), src);
        scratch
    }
}
fn constant(p: &mut Vec<u8>, r: u8, k: u64) {
    if k == 0 {
        rr(p, &[0x33], false, r, r);
    } else if k <= u32::MAX as u64 {
        rex(p, false, 0, r);
        p.push(0xb8 | (r & 7));
        p.extend((k as u32).to_le_bytes());
    } else if i32::try_from(k as i64).is_ok() {
        rex(p, true, 0, r);
        p.extend([0xc7, 0xc0 | (r & 7)]);
        p.extend((k as u32).to_le_bytes());
    } else {
        rex(p, true, 0, r);
        p.push(0xb8 | (r & 7));
        p.extend(k.to_le_bytes());
    }
}
fn frame(p: &mut Vec<u8>, n: usize, enter: bool) {
    if n == 0 {
        return;
    }
    p.extend([
        0x48,
        if n <= 127 { 0x83 } else { 0x81 },
        if enter { 0xec } else { 0xc4 },
    ]);
    if n <= 127 {
        p.push(n as u8)
    } else {
        p.extend((n as u32).to_le_bytes())
    }
}
fn cc(c: Cond) -> u8 {
    match c {
        Cond::Eq => 4,
        Cond::Ne => 5,
        Cond::Less => 12,
        Cond::UnsignedLess => 2,
    }
}
fn literal(p: &mut Vec<u8>, wide: bool, d: u8, op: &Inst, k: i32) {
    use Bin::*;
    let short = i8::try_from(k).is_ok();
    if matches!(op, Inst::Compare(..)) && k == 0 {
        rr(p, &[0x85], wide, d, d);
        return;
    }
    let ext = match op {
        Inst::Binary(Sub, ..) => 5,
        Inst::Binary(And, ..) => 4,
        Inst::Binary(Or, ..) => 1,
        Inst::Binary(Xor, ..) => 6,
        Inst::Compare(..) => 7,
        _ => 0,
    };
    if matches!(op, Inst::Binary(Mul, ..)) {
        rex(p, wide, d, d);
        p.extend([
            if short { 0x6b } else { 0x69 },
            0xc0 | ((d & 7) << 3) | (d & 7),
        ]);
    } else if (ext == 0 || ext == 5) && matches!(k, -1 | 1) {
        // SSA flags are dead unless produced by an explicit comparison.
        rex(p, wide, 0, d);
        p.extend([
            0xff,
            0xc0 | (d & 7) | if (k < 0) ^ (ext == 5) { 8 } else { 0 },
        ]);
        return;
    } else {
        rex(p, wide, 0, d);
        p.extend([if short { 0x83 } else { 0x81 }, 0xc0 | (ext << 3) | (d & 7)]);
    }
    if short {
        p.push(k as u8)
    } else {
        p.extend(k.to_le_bytes())
    }
}
fn body(p: &mut Vec<u8>, b: &Block, info: &Info, allocation: &Allocation) -> Option<u8> {
    let l = &allocation.places;
    for (j, op) in b.body.iter().enumerate() {
        let i = b.params.len() + j;
        if l[i] == Reg(0) && matches!(op, Inst::I64(_) | Inst::I32(_)) {
            continue;
        }
        let d = match l[i] {
            Reg(r) => r,
            Slot(_) => 0,
        };
        let wide = matches!(info.types[i], Type::I64 | Type::Ptr);
        match *op {
            Inst::I64(k) => constant(p, d, k),
            Inst::I32(k) => constant(p, d, k as u64),
            Inst::Binary(_, a, x) | Inst::Offset { base: a, bytes: x } => {
                let opcode: &[u8] = match op {
                    Inst::Binary(Bin::Sub, ..) => &[0x2b],
                    Inst::Binary(Bin::Mul, ..) => &[0x0f, 0xaf],
                    Inst::Binary(Bin::And, ..) => &[0x23],
                    Inst::Binary(Bin::Or, ..) => &[0x0b],
                    Inst::Binary(Bin::Xor, ..) => &[0x33],
                    _ => &[0x03],
                };
                copy(p, Reg(d), l[a]);
                if let Some(k) = allocation.immediate[i] {
                    literal(p, wide, d, op, k)
                } else {
                    let s = reg(p, l[x], 11);
                    rr(p, opcode, wide, d, s);
                }
            }
            Inst::Compare(c, a, x) => {
                let r = reg(p, l[a], 0);
                if let Some(k) = allocation.immediate[i] {
                    literal(p, info.types[a] == Type::I64, r, op, k)
                } else {
                    let s = reg(p, l[x], 11);
                    rr(p, &[0x3b], info.types[a] == Type::I64, r, s);
                }
                // Only consume flags immediately. A forwarded Boolean needs
                // a materialized value even if it also controls this branch.
                if let Exit::Branch { condition, yes, no } = &b.exit {
                    if *condition == i
                        && i + 1 == l.len()
                        && !yes.args.contains(&i)
                        && !no.args.contains(&i)
                    {
                        return Some(cc(c));
                    }
                }
                p.extend([0x0f, 0x90 | cc(c), 0xc0, 0x0f, 0xb6, 0xc0]);
                copy(p, l[i], Reg(0));
                continue;
            }
            Inst::Extend {
                value,
                signed: true,
            } => {
                let s = reg(p, l[value], 11);
                rr(p, &[0x63], true, d, s);
            }
            Inst::Extend {
                value,
                signed: false,
            }
            | Inst::Truncate(value) => {
                let s = reg(p, l[value], 11);
                rr(p, &[0x8b], false, d, s);
            }
            Inst::Load { base, disp, .. } => {
                let base = reg(p, l[base], 11);
                mem(p, false, wide, d, base, disp);
            }
            Inst::Store { base, disp, value } => {
                let base = reg(p, l[base], 11);
                let s = reg(p, l[value], 0);
                mem(p, true, info.types[value] == Type::I64, s, base, disp);
                continue;
            }
            Inst::Call { address, ref args } => {
                parallel(
                    p,
                    args.iter().zip(ABI).map(|(&x, r)| (Reg(r), l[x])).collect(),
                );
                constant(p, 11, address);
                p.extend([0x41, 0xff, 0xd3]);
                copy(p, l[i], Reg(0));
                continue;
            }
        }
        copy(p, l[i], Reg(d));
    }
    None
}

struct Piece {
    bytes: Vec<u8>,
    jump: Option<(usize, Option<u8>)>,
    short: bool,
}
impl Piece {
    fn size(&self) -> usize {
        self.bytes.len()
            + match self.jump {
                None => 0,
                Some(_) if self.short => 2,
                Some((_, None)) => 5,
                _ => 6,
            }
    }
}
/// Start with short edges. Widening an edge can only increase the distance
/// of another crossing it. Recompute all offsets after each widening pass.
fn layout(mut parts: Vec<Piece>, frame_bytes: usize) -> Result<Code, Error> {
    let mut offsets = vec![0; parts.len() + 1];
    for (i, b) in parts.iter_mut().enumerate() {
        if b.jump == Some((i + 1, None)) {
            b.jump = None
        }
    }
    loop {
        for (i, b) in parts.iter().enumerate() {
            offsets[i + 1] = offsets[i] + b.size();
            if offsets[i + 1] > i32::MAX as usize {
                return Err(Error::TooLarge);
            }
        }
        let mut changed = false;
        for (i, b) in parts.iter_mut().enumerate() {
            if let Some((t, _)) = b.jump {
                if b.short && i8::try_from(offsets[t] as i64 - offsets[i + 1] as i64).is_err() {
                    b.short = false;
                    changed = true
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut bytes = Vec::with_capacity(offsets[parts.len()]);
    let (mut short_branches, mut long_branches) = (0, 0);
    for (i, b) in parts.into_iter().enumerate() {
        bytes.extend(b.bytes);
        if let Some((t, c)) = b.jump {
            let d = offsets[t] as i32 - offsets[i + 1] as i32;
            if b.short {
                short_branches += 1;
                bytes.extend([c.map_or(0xeb, |v| 0x70 | v), d as u8]);
            } else {
                long_branches += 1;
                if let Some(v) = c {
                    bytes.extend([0x0f, 0x80 | v])
                } else {
                    bytes.push(0xe9)
                }
                bytes.extend(d.to_le_bytes());
            }
        }
    }
    Ok(Code {
        bytes,
        frame_bytes,
        short_branches,
        long_branches,
    })
}
pub fn compile(f: &Function) -> Result<Code, Error> {
    let info = f.analyze()?;
    let alloc: Vec<_> = f
        .blocks
        .iter()
        .zip(&info)
        .map(|(b, i)| allocate(b, i))
        .collect();
    let slots = alloc.iter().map(|a| a.slots).max().unwrap();
    let calls = info.iter().any(|i| !i.calls.is_empty());
    let n = slots * 8 + if calls && slots % 2 == 0 { 8 } else { 0 };
    // No stack probing yet. Reject oversized frames before emitting any code.
    if n > 4096 {
        return Err(Error::TooLarge);
    }
    let mut parts = Vec::new();
    let piece = |bytes, jump| Piece {
        bytes,
        jump,
        short: true,
    };
    let mut entry = Vec::new();
    frame(&mut entry, n, true);
    parallel(
        &mut entry,
        f.blocks[0]
            .params
            .iter()
            .enumerate()
            .map(|(i, _)| (alloc[0].places[i], Reg(ABI[i])))
            .collect(),
    );
    parts.push(piece(entry, None));
    // Branch blocks have a false-edge copy stub and optionally a true-edge
    // stub. Resolve block labels only after all pieces have been created.
    let mut labels = Vec::new();
    let mut local = Vec::new();
    for (i, b) in f.blocks.iter().enumerate() {
        labels.push(parts.len());
        let l = &alloc[i].places;
        let mut p = Vec::new();
        let flags = body(&mut p, b, &info[i], &alloc[i]);
        let edge = |p: &mut Vec<u8>, e: &Edge| {
            parallel(
                p,
                e.args
                    .iter()
                    .enumerate()
                    .map(|(j, &a)| (alloc[e.block].places[j], l[a]))
                    .collect(),
            )
        };
        match &b.exit {
            Exit::Return(x) => {
                copy(&mut p, Reg(0), l[*x]);
                frame(&mut p, n, false);
                p.push(0xc3);
                parts.push(piece(p, None));
            }
            Exit::Jump(e) => {
                edge(&mut p, e);
                parts.push(piece(p, Some((e.block, None))));
            }
            Exit::Branch { condition, yes, no } => {
                let mut c = flags.unwrap_or_else(|| {
                    let r = reg(&mut p, l[*condition], 0);
                    rr(&mut p, &[0x85], false, r, r);
                    5
                });
                let (yes, no) = if yes.block == i + 1 {
                    c ^= 1;
                    (no, yes)
                } else {
                    (yes, no)
                };
                let mut y = Vec::new();
                let mut z = Vec::new();
                edge(&mut y, yes);
                edge(&mut z, no);
                if !y.is_empty() {
                    local.push(parts.len())
                }
                parts.push(piece(p, Some((yes.block, Some(c)))));
                parts.push(piece(z, Some((no.block, None))));
                if !y.is_empty() {
                    parts.push(piece(y, Some((yes.block, None))))
                }
            }
        }
    }
    for (i, b) in parts.iter_mut().enumerate() {
        if let Some((t, _)) = &mut b.jump {
            *t = if local.binary_search(&i).is_ok() {
                i + 2
            } else {
                labels[*t]
            }
        }
    }
    layout(parts, n)
}
