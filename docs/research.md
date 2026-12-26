# PSRS research record

## Question and answer so far

Can backward demand projection and encoding-aware residuals reduce bytes
beyond an ordinary size-aware compiler at modest compilation cost?

**On this restricted corpus, yes for size, at a measurable compile-time
cost.** On 193 straight-line functions with the same scheduling and register
options, enabling synthesis saved 975 bytes (6.14%). The median sum of
in-process compile times grew from 6.57 to 8.94 ms. Most of the improvement
over naive lowering came from conventional optimization and scheduling.
The aggregate advantage over Clang -Oz is small, depends on the mix of
families, and disappears on the four typed CFG cases. The study establishes
neither novelty nor superiority on applications.

See [contracts](contracts.md) for the algorithm, work units and proof scope.
The original audit started at 9afdf6f. The old research note covered only the
affine algebra, while the repository already had multiple synthesis engines,
a general pure SSA allocator and a separate 32-bit physical-register CFG.

## Experimental design

The [raw run](../benchmarks/results/72405831) uses the study code in
cb9c84a. Seed 72405831 was first used after development on other seeds.
This holds out instances only. The hand-designed families and fixed kernels
were known in advance. There are six synthetic families of 32 instances
each, one fixed integer luminance numerator, and four typed functions.
Common shifts, odd factors, masking and bit routes intentionally favor
semantic reasoning. The random DAG family often has dead values. Pressure
accounts for 10,176 of the 15,030 PSRS bytes. Cases share a generator, so
per-case results are correlated.

The four whole functions are an array sum with initial accumulator, unsigned
absolute difference, a two-array dot product and a wide-string scan. The
dot product adapts the unit-stride reduction in
[Netlib DDOT](https://www.netlib.org/blas/ddot.f) to wrapping u64, without
unrolling, floating point, strides or BLAS ABI. The scan follows
[musl v1.2.5 wcslen](https://github.com/ifduyue/musl/blob/v1.2.5/src/string/wcslen.c)
with 32-bit elements and an explicit count. Both are algorithm adaptations.
The handwritten [assembly references](../benchmarks/references.S) were
written for this study. They have no independent expert review or proof of
optimality.

### Matched in-process ablations

A fixed budget of 4,096 abstract work units applies to each optional search.
The timing is the median across five repetitions of the sum of per-function
timers. Optimization time starts after preparation and includes returning
the incumbent. Timers are separate and their medians need not add. All
193 functions were compiled in each row. No Global runs exhausted this
budget. Compilation checksums for the final stage are tested externally.
Intermediate stages also have targeted native differential tests.

| Stage | Function bytes | Work | Total ms | Optional ms |
|---|---:|---:|---:|---:|
| Baseline | 31,685 | 0 | 0.449 | — |
| Conventional | 23,923 | 0 | 5.428 | 0.021 |
| Control | 15,879 | 53,285 | 6.567 | 0.808 |
| Constructive | 23,187 | 33,410 | 6.471 | 1.121 |
| Search | 23,094 | 68,213 | 8.838 | 1.366 |
| Mixed | 22,916 | 80,856 | 8.661 | 1.938 |
| Global | 14,904 | 155,802 | 8.935 | 3.783 |

Baseline already includes register allocation and immediate selection.
Conventional adds CSE, folding, dead-value removal, affine-chain normalization
and direct whole-expression encodings. Constructive adds two-root affine
and bitwise cuts. Search also considers additional multiplicative suffixes.
Mixed adds exact bridges and masked demand projection. Global tries ABI
coalescing and scheduling on both the conventional and improved graphs.
Control is a separate branch from Conventional with the same global options
and no residual synthesis. The four CFG functions use a different pipeline
and only have Baseline, Conventional and Global rows in the raw file.

| Family | Control | Global | Saved |
|---|---:|---:|---:|
| Common shift | 1,094 | 827 | 267 |
| Odd factor | 701 | 608 | 93 |
| Masked | 1,476 | 1,324 | 152 |
| Routes | 1,504 | 1,088 | 416 |
| Random DAG | 898 | 851 | 47 |
| Pressure | 10,176 | 10,176 | 0 |
| Luminance numerator | 30 | 30 | 0 |

A development run on seed 818316957 identified pressure as the primary
aggregate regression. Adding register-demand scheduling reduced that
family from 16,672 to 10,176 bytes. The control above attributes none of
that pressure gain to residual synthesis. Additional bounded search saved
only 93 bytes over constructive generation before bridging. A smaller
default search policy deserves a paired study on independent families.

### Cross-compiler results

All 197 function bodies include returns. The table sums ELF symbol lengths
from nm, excluding inter-symbol alignment, external code, startup and data.
Wins, ties and losses are from the PSRS perspective. The complete stripped
executable uses the same separately compiled C runner and system linker.
It includes runner code, headers, alignment and dynamic linking metadata.
Its page rounding can hide differences in function size.

| Backend | Function bytes | W / T / L | Executable bytes | Run ms |
|---|---:|---:|---:|---:|
| PSRS | 15,030 | — | 55,368 | 33.13 |
| GCC -Os | 15,768 | 108 / 62 / 27 | 55,368 | 26.31 |
| GCC -Oz | 15,757 | 108 / 62 / 27 | 55,368 | 24.98 |
| Clang -Os | 15,323 | 75 / 70 / 52 | 55,400 | 26.48 |
| Clang -Oz | 15,266 | 62 / 67 / 68 | 55,400 | 26.00 |
| rustc Cranelift -Copt-level=s | 42,220 | 197 / 0 / 0 | 92,384 | 141.54 |

Runtime is the median of five summed loop times for 32,768 calls per
function. The common runner includes input generation, loop overhead and a
rolling checksum. All per-function checksums matched on every repetition.
These are smoke measurements on a shared VM, without CPU pinning, a stable
frequency or confidence intervals. Checksums can miss semantic differences.
Cranelift includes the Rust frontend and its own ABI and codegen policies.
The C and Rust sources are separate translations of the same SSA listings,
with explicit wrapping semantics. There is no LTO. GCC identical-code folding
is disabled. The Python harness records commands, compiler flags and seeds.

| Typed kernel | PSRS | GCC -Oz | Clang -Oz | Handwritten |
|---|---:|---:|---:|---:|
| Sum | 31 | 19 | 20 | 19 |
| Distance | 19 | 17 | 17 | 12 |
| Dot product | 48 | 33 | 27 | — |
| Wide-string length | 28 | 14 | 15 | — |

Across these four, PSRS emitted 126 bytes against 83 for GCC -Oz
and 79 for Clang -Oz. The observed total advantage over Clang -Oz is 236 bytes across
all 197 cases. PSRS lost more individual cases than it won. Loop layout,
address selection and edge moves remain substantial gaps.

### Cold processes and footprint

| Backend | Median fresh process to object, ms | Peak KiB | Object bytes |
|---|---:|---:|---:|
| PSRS study generator plus assembler | 25.58 | 18,752 | 21,296 |
| GCC -Os | 593.94 | 27,776 | 22,176 |
| GCC -Oz | 623.28 | 27,904 | 22,168 |
| Clang -Os | 522.49 | 79,880 | 21,600 |
| Clang -Oz | 490.22 | 79,036 | 21,544 |
| rustc Cranelift | 258.05 | 119,840 | 130,368 |

Each row measures all 197 functions through object creation in fresh
processes, excluding linking. PSRS generates IR internally and prints byte
directives (median 13.96 ms), then invokes GCC as assembler driver. C and
Rust frontends read prepared source. The differing input boundaries prevent
a backend speed ratio. Filesystem caches are warm. The Linux wait4 RSS
statistic is a process high-water mark, including startup overhead. The
PSRS row takes the larger peak of two sequential commands. The stripped,
statically optimized Rust study driver is 399,640 bytes, including corpus
generation, output and timing support. Standalone production-compiler size
is unknown. The library has no Cargo dependencies.
A repeat at 01f64aa produced identical per-function sizes, work counts,
exhaustion flags and checksums. The repeat driver measured 399,592 bytes.
The timing tables retain the first run.

## Finite oracle

The [budget sweep](../benchmarks/results/finite.csv) uses a forward
cost-ordered symbolic enumeration through nine bytes. At width 32 with
memoization, the 4,913 three-op inputs have a total optimum of 30,587 bytes.
There are duplicate targets. The sweep shares opcode semantics with the
optimizer. The separate [concrete oracle](../tests/independent.rs) decodes
the bytes, evaluates all inputs at widths 1–6, and challenges the optimizer
with deliberately padded witnesses. The pre-existing forward comparison
also covers widths 1–8.

| Units | Result bytes | Excess | Equal to oracle | Exhausted |
|---:|---:|---:|---:|---:|
| 0 | 38,937 | 8,350 | 2,032 | 4,901 |
| 100 | 34,934 | 4,347 | 2,749 | 4,265 |
| 1,000 | 32,072 | 1,485 | 3,873 | 3,103 |
| 10,000 | 30,587 | 0 | 4,913 | 0 |

An interrupted search can have an optimal incumbent without proof. These
results concern only the finite grammar. No unconstrained x86 or whole
function optimality follows.

## Reproduce

Run on Linux x86-64 with stable Rust, Python 3, GCC, Clang and GNU binutils.
The recorded [versions](../benchmarks/results/72405831/versions.txt) include
the CPU. The optional Cranelift run requires a nightly Rust installation
with rustc-codegen-cranelift-preview. Omit the final flag for the CI variant.

```sh
cargo test
cargo test --release
cargo run --release --example benchmark > finite.csv
cargo build --release --example study
python3 benchmarks/study.py --out study --seed 72405831 --cranelift
python3 benchmarks/summarize.py study
python3 benchmarks/summarize.py
```

The compressed CSVs preserve all raw timings and the input listings.
`summary.csv` includes per-family comparisons and `manual.csv` contains
the two assembly comparisons. Change the seed for future blind runs. The
published instances should now be treated as development data.

### RV64I+C execution check

The independent decoder test is part of cargo test. To also execute 256
generated functions on five boundary/random inputs each, use Clang, the
Rust toolchain's linker and QEMU user mode on Linux x86-64.

```sh
cargo run --example rv64_check > /tmp/psrs-rv.S
clang -target riscv64 -march=rv64ic -c /tmp/psrs-rv.S -o /tmp/psrs-rv.o
"$(rustc --print sysroot)/lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld" \
  -flavor gnu -m elf64lriscv -o /tmp/psrs-rv /tmp/psrs-rv.o
qemu-riscv64 /tmp/psrs-rv
```

A zero exit status indicates agreement with the host's wrapping arithmetic.
The RV64 experiment establishes portability of a restricted affine solver.
It gives no evidence about whole-program portability or native latency.
