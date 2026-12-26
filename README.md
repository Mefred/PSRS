# PSRS

Partial Semantic Residual Synthesis is a dependency-free Rust research compiler.
It works backwards from observable results, derives compatible prefixes, then
compares actual machine-code bytes. The primary target is x86-64 System V.
There is also a restricted RV64I+C affine leaf emitter.

**Experimental.** Use trusted inputs and a controlled execution environment.
The compiler emits raw machine code. It supplies no sandbox, linker, unwind
tables, or proof of general optimality.

## Try it

```sh
cargo test
cargo test --release
cargo run --release --example benchmark
cargo run --release --example study -- rows 72405831 > stages.csv
```

```rust
use psrs::wide::{regions::{prepare, Stage}, Ssa::*};

let p = [Arg(0), Arg(1), Mul(0,1), Const(37), Mul(2,3),
         Const(3700), Add(4,5), Xor(6,1)];
let result = prepare(&p).unwrap().run(Stage::Global, 4096).unwrap();
assert!(result.compilation.bytes.len() <= result.compilation.baseline_bytes);
assert!(result.work.used() <= 4096);
```

## Entry points

| API | Contract |
|---|---|
| `wide::regions::prepare` and `Prepared::run` | Pure wrapping u64 SSA, six ABI arguments, last definition returned |
| `function::compile` and `function::optimize` | Typed x86-64 blocks, edge arguments, calls, memory and loops |
| `wide::expression_report` | Full-width affine, bit routing and mixed targets |
| `synthesis::synth_with_memo` | Finite EAX grammar with demanded low bits, explicit proof status |
| `register::optimize_metered` and `region::compile_function` | Older five-register 32-bit machine with explicit live-outs and flags |
| `rv64::compile` | Wrapping affine u64 leaf, a0 input and output, a1 scratch |

Read the [research results and reproduction guide](docs/research.md),
[work and correctness contracts](docs/contracts.md), and
[implementation checklist](docs/implementation.md). The [raw measurements](benchmarks/results)
include stage, size, process, runtime and restricted oracle data.
