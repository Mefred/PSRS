# PSRS research prototype

Hypothesis: backward demand-projected residual synthesis can approach byte-optimal instruction selection under small deterministic work and footprint budgets. Novelty and performance are unverified.

State: (D, R, M, E), representing observable demand, residual constraint, machine state and encoding context. Initial implementation covers only unary modular affine residual algebra, not the full synthesis engine.

For s*z = a mod 2^w, let t = min(v2(s), w). Reject if a is not divisible by 2^t. Otherwise divide by 2^t and invert the remaining odd coefficient modulo 2^(w-t). Represent all preimages as a congruence class rather than enumerating them. Handle zero coefficient separately.

Next: exact x86-64 instruction forms and encoding costs; bounded backward DFS with verified incumbent; independent exhaustive oracle; operation and memory budgets; bit routing; restricted RV64I+C. Compare against byte-aware baseline and matched compiler/assembly cases. Never treat incomplete exploration as infeasibility. No persistent database or external solver in production.

The current exhaustive small-width tests check the algebra against direct enumeration. They do not establish synthesis optimality or compilation speed.
