import csv
import subprocess
import tempfile
from pathlib import Path
import sys
import time
import statistics

rows = list(csv.DictReader(sys.stdin))
def expression(r):
    a,b=int(r["a"]),int(r["b"])
    if r["family"].startswith("multi-"): return f"x * UINT32_C({a}) + y * UINT32_C({b}) + UINT32_C({int(r['c'])})"
    n=a%31+1
    if r["family"]=="masks": return f"(x & UINT32_C({a})) ^ UINT32_C({b})"
    if r["family"]=="rotate": return f"((x << {n}) | (x >> {32-n})) & UINT32_C({b})"
    if r["family"]=="shift": return f"~((x >> {n}) | UINT32_C({b}))"
    return f"x * UINT32_C({a}) + UINT32_C({b})"
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    source = root / "targets.c"
    args = "uint32_t x, uint32_t y" if rows[0]["family"].startswith("multi-") else "uint32_t x"
    source.write_text("#include <stdint.h>\n" + "\n".join(
        f"uint32_t f{r['id']}({args}) {{ return {expression(r)}; }}"
        for r in rows))
    for compiler in ("gcc", "clang"):
        print(subprocess.check_output([compiler, "--version"], text=True).splitlines()[0], file=sys.stderr)
        for opt in ("-Os", "-Oz"):
            obj = root / "targets.o"
            times = []
            for _ in range(5):
                start = time.perf_counter_ns()
                subprocess.run([compiler, opt, "-fno-stack-protector", "-fno-asynchronous-unwind-tables",
                            "-fcf-protection=none", "-c", str(source), "-o", str(obj)], check=True)
                times.append(time.perf_counter_ns()-start)
            print(f"{compiler}{opt}: median compile ns={int(statistics.median(times))}", file=sys.stderr)
            sizes = {}
            for line in subprocess.check_output(["nm", "-S", "--defined-only", str(obj)], text=True).splitlines():
                parts = line.split()
                if len(parts) == 4 and parts[3].startswith("f"):
                    sizes[parts[3][1:]] = int(parts[1], 16)
            for r in rows:
                r[compiler + opt] = sizes[r["id"]]
for family in sorted({r["family"] for r in rows} | {"all"}):
    group = [r for r in rows if family == "all" or r["family"] == family]
    for key in ("gcc-Os","gcc-Oz","clang-Os","clang-Oz"):
        p = [int(r["psrs_bytes"]) for r in group]
        c = [int(r[key]) for r in group]
        print(f"{family},{key},psrs={sum(p)},compiler={sum(c)},wins={sum(a<b for a,b in zip(p,c))},ties={sum(a==b for a,b in zip(p,c))},losses={sum(a>b for a,b in zip(p,c))}", file=sys.stderr)
writer = csv.DictWriter(sys.stdout, fieldnames=list(rows[0]))
writer.writeheader()
writer.writerows(rows)
