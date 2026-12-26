# Compiler and search contracts

## Backward reasoning

For an observed low width w and a candidate suffix sz+d, solve each coefficient
of the desired affine form independently, subtracting d from the offset first.
Let t be the smaller of w and the number of trailing zeros in s. A right-hand
side not divisible by 2^t has no preimage. Otherwise there are w−t fixed low
bits. Divide by 2^t and multiply by the inverse of the remaining odd part.
The zero multiplier fixes no bits when feasible. One Newton-lifted inverse
serves every coefficient of a suffix. The general preimage API returns the
whole congruence class. Heuristic emitters can choose a signed representative
to fit a sign-extended immediate and verify it by forward multiplication.

A general SSA cut has at most two independent leaves. A nonlinear product,
a shared intermediate or a typed boundary can be a leaf. Fan-out stops
expansion, and replacing a definition redirects all consumers at once. The
pointwise bit domain represents each output by its value for input zero and
one. The two truth tables derive a keep mask and an XOR mask. Independent
input bits cannot be combined by this representation. Supported bridges
include complement, toggling the top bit, and projection through a retained
AND mask. Keeping all low bits through the highest observed bit is safe even
for sparse masks and arithmetic carries.

The search scans candidate roots in reverse definition order. It proposes
a shared power of two, normalized forms, then short and coefficient-derived
factors. It rejects some proposals using an immediate-size heuristic.
Overlaps use greedy strict improvement, with one current plan per definition.
Every accepted change is reallocated and re-encoded. This can miss interacting
improvements. The final pure DAG schedule uses a Sethi–Ullman rank and emits
each definition once. Typed functions retain effect order. No equivalent
rule permits moving a load across a possibly aliasing store.

## Work

`Work` measures deterministic algorithmic units. Charge before entering a
bounded operation or reserve a scan before its loop. A failed reservation is
sticky, leaves any unused units unspent, and prevents replacement by the
unfinished trial. An exact fit can complete normally. Increasing the budget
extends a deterministic search prefix for the same stage.

| Category | Examples of charged units |
|---|---|
| Expand | Enter a state, inspect a root or schedule a stack entry |
| Generate | Generate a suffix, inspect a grammar element or a bit of a candidate map |
| Residual | Construct a quotient, solve a coefficient or pull back a bit |
| Translate | Visit an SSA definition, convert a bridge bit or rebuild a plan |
| Verify | Forward-check a coefficient, compare a bit or validate an observation |
| Memo | Probe or update a bounded entry, compare a plan or scan a bounded frontier |
| Bound | Evaluate a cost predicate or inspect a candidate in a lower bound |
| Lower | Lower a bounded target template, scan one allocation pass or reserve layout work |

Units are abstract operations with bounded internal work. Some scans reserve
a conservative maximum, including frame and branch layout in function
trials. Counts are neither hardware instruction counts nor a time or memory
limit. The budget controls optional search. Input validation, construction of
the incumbent, compulsory final checks, returning bytes and ordinary compiler
passes are separate costs, all included in end-to-end timings. In particular
`prepare` runs simplification, CSE, affine-chain normalization and direct
whole-expression lowering. The historical 32-bit two-input incumbent includes
its fixed constructive divisor policy (`multi::constructive`). Direct routing,
carry-free baseline translation and ABI templates also run at zero budget.
A zero search budget therefore does not mean raw lowering. Use the explicit
baseline for that comparison.

A `Work` ledger is shared across all candidate regions of a run, nested
full-width stages, register flag barriers and CFG blocks. The mixed 32-bit
ABI alternative passes on the existing ledger. `wide::Compilation.transitions`
now exposes work consumed for compatibility. The older `Search.transitions`
fields count actual attempted transitions separately from `Search.work`.
Pre-migration sweep budgets are not comparable with these units.

## Proof scope and fallback

- `Optimal` is restricted to the explicitly finite `synthesis::OPS` grammar,
  EAX input/output, 1–32 demanded low bits and dead flags. The incumbent must
  belong to that grammar. Completed states use the exact residual and width
  as their key. Losing a direct-mapped entry only loses pruning.
- `Search::meets_limit` can return `Infeasible` only after the restricted
  minimum is proved greater than the requested byte cap. A failed suffix
  congruence rules out that suffix alone.
- Other completed searches are heuristic. Interrupted searches keep the
  incumbent. Older convenience APIs returning tuples expose fewer diagnostics.
  Use reports or metered entry points when exhaustion matters.
- Verification is algebraic at the plan level. The actual encoders and ABI
  still rely on tests. There is no proof-producing machine-code verifier.
  The trusted low-level algebra and instruction APIs have preconditions on
  widths, register indices and legal encodings. Validate untrusted IR at the
  compiler-facing boundaries. The pure SSA and typed CFG entry points reject
  invalid references, including dead ones.

## Execution contracts

Typed blocks number parameters first, then every instruction, including
stores with unusable Unit result. Cross-block values pass only via explicit
edge arguments. A block has at most six parameters. Entry accepts I32, I64 and
Ptr, with Bool permitted on internal edges. Returns are I32, I64 or Ptr.
Integer arithmetic wraps. The upper half of an I32 is unspecified until
explicit extension. Branches observe explicit comparisons. Only an adjacent,
unshared comparison may be consumed directly as machine flags.

Block parameters get ABI registers or spill slots. Edges use parallel copies
with cycle handling. Values live through calls occupy frame slots. Calls take
zero to six I64/Ptr register arguments and return I64. The caller must provide
a valid, fixed-signature, nonvariadic process-local SysV address. RSP is
16-byte aligned before CALL. Frames above 4096 bytes are rejected. No stack
arguments, dynamic frames, stack probes, unwind metadata, floating point,
atomics, exception edges, arbitrary relocations or Windows ABI are supported.

Loads and stores are ordinary 32- or 64-bit operations at a pointer plus
signed displacement. All are retained, including dead-result loads, and calls
may alias everything. The host must supply valid storage and enough stack.
The older physical-register optimizer offers an explicit opt-in ordinary
memory contract for forwarding and store removal. Its observables and
32-bit write semantics differ from the typed IR. Raw code is for trusted
execution only.
