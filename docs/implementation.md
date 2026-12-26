# Production checklist

The audit started on main at 9afdf6f with both workflows green. The original
SSA path produced one pure u64 result. Its whole-expression dispatcher
abandoned synthesis at the first nonlinear operation. A separate physical
register CFG implemented 32-bit operations and branch-on-ZF. The old SSA
sweep showed no aggregate improvement with added search on three of four
families. A new native regression reproduced a baseline constant-pair
miscompile on 1 + 0x80000000.

## Implemented and checked

- [x] Share immediate selection between materialization, allocation and
      encoding. Recycle spill slots without repeatedly scanning all slots.
- [x] Meter the finite and dynamic affine, two-input, routing, mixed,
      register, standalone full-width, general SSA, typed CFG and RV64
      searches. Keep conventional lowering and final validation separate.
- [x] Label finite-grammar proofs, size-limit infeasibility, heuristic
      completion and exhaustion. Test padded witnesses against decoded
      concrete truth tables and a separate forward symbolic oracle.
- [x] Discover two-leaf affine cuts and single-leaf pointwise routes inside
      nonlinear graphs. Stop at shared definitions, support masked projection
      and two exact arithmetic/bitwise bridges, and remeasure final bytes.
- [x] Compare coalesced and register-demand schedules with a separate
      nonsynthesis control. Avoid duplicating shared work.
- [x] Compile block-local typed SSA with simultaneous edge transfers, loops,
      signed and unsigned comparisons, calls, caller-save spills, 32/64-bit
      memory operations and branch relaxation. Recompile whole functions to
      score block-local I64 rewrites while retaining effects.
- [x] Exercise malformed operands, overflow, aliasing, partial writes,
      extended registers, register pressure, flag consumers, calls and loops
      with independent and native checks on Linux x86-64.
- [x] Reuse modular residuals on RV64I+C unary functions. Verify with an
      independent decoder and QEMU 10.0.13.
- [x] Archive raw multi-stage measurements with C, Cranelift and handwritten
      comparisons. Repeat on the latest implementation and compare every
      function size, work count and checksum.

## Critical path

1. **Whole-function size.** The four CFG cases totaled 126 bytes against 79
   with Clang -Oz. Improve loop and edge layout, addressing modes, live-range
   splitting and return coalescing. Measure the cost of full reallocation per
   trial. The present allocator fixes block-entry homes and only spills
   values across calls or under local pressure.
2. **Correctness gates.** Add an independent typed CFG interpreter with
   bounded randomized terminating loops, guard-page memory tests, fault
   order checks, external ABI suites and fuzzing of every public constructor.
   Current checks are finite. Raw code is unsafe to run on untrusted input.
3. **Semantic breadth.** Extend cut discovery beyond two leaves to joint
   multi-output constraints and arbitrary bit permutations. Add precise
   demanded-bit propagation across joins, effects and calls. Search across
   shared computations only with explicit accounting for any duplication.
4. **Work and latency.** Reduce conventional preparation costs and full
   trial rescans, test adaptive work distribution, and expose consistent
   diagnostics on remaining compatibility APIs. Audit reservation tightness
   and put explicit input and memory ceilings around production entry points.
5. **Backend completeness.** Support larger signatures, stack arguments,
   probes, relocation and object emission, unwind information, volatile and
   atomic effects, broader integer operations and cross-function layout.
   Extend RV64 beyond leaf expressions and measure native hardware.
6. **Research validity.** Freeze new families before tuning. Compare on
   independent applications, matched frontend boundaries, multiple machines
   and independently reviewed assembly. Compare with other synthesizers and
   review prior work before making any novelty claim.

See [execution contracts](contracts.md) and [measurements](research.md).
