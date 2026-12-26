"""Recompute the stage and process medians in docs/research.md."""
from collections import defaultdict
import csv
import gzip
from pathlib import Path
import statistics
import sys

root = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("benchmarks/results/72405831")


def read(stem):
    path = root / (stem + ".csv")
    with (path.open() if path.exists() else gzip.open(str(path) + ".gz", "rt")) as f:
        return list(csv.DictReader(f))


def median_total(rows, field):
    times = defaultdict(int)
    for row in rows:
        times[row["rep"]] += int(row[field] or 0)
    return statistics.median(times.values())


rows = read("stages")
ids = {r["id"] for r in rows if r["stage"] == "Control"}
print("stage,functions,bytes,work,exhausted,total_ns,optimization_ns")
for stage in ["Baseline", "Conventional", "Control", "Constructive", "Search", "Mixed", "Global"]:
    group = [r for r in rows if r["stage"] == stage and r["id"] in ids]
    first = [r for r in group if r["rep"] == "0"]
    counts = [sum(int(r[k]) for r in first) for k in ("bytes", "work", "exhausted")]
    print(stage, len(first), *counts, median_total(group, "total_ns"),
          median_total(group, "optimization_ns"), sep=",")

cold = read("cold")
runtime = read("runtime")
print("backend,compile_ns,peak_kib,object_bytes,executable_bytes,runtime_ns")
for name in dict.fromkeys(r["backend"] for r in cold):
    commands = [r for r in cold if r["backend"] == name]
    stats = [statistics.median(int(r[k]) for r in commands)
             for k in ("total_ns", "peak_kib", "object_bytes", "executable_bytes")]
    calls = [r for r in runtime if r["backend"] == name]
    print(name, *stats, median_total(calls, "ns_per_32768"), sep=",")
