# Production checklist

Audit base 9afdf6f. Both push workflows passed. Existing general SSA compiles
one pure u64 return. The separate CFG consumes physical registers and ZF with
32-bit arithmetic. Search transitions currently omit variable inner work.

- [x] Reproduce and repair inconsistent constant selection in baseline SSA.
- [ ] Share a deterministic work meter across general SSA regions and nested search.
- [ ] Discover multi-root affine and bitwise regions, project demands, reallocate
      and measure complete encodings, test shared and nonlinear boundaries.
- [ ] Lower typed full-width CFGs with edge arguments, calls, memory and loops.
- [ ] Run native differential tests and malformed-input checks for each path.
- [ ] Measure marginal size and work by stage, archive raw results and limitations.
- [ ] Migrate remaining legacy searches and validate proof status against oracles.
- [ ] Validate a second target and compare against independent production workloads.
